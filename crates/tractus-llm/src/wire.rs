use crate::client::ChatMessage;
use crate::provider::{Provider, Wire};
use serde_json::{json, Map, Value};

const MIN_CONTEXT: usize = 8192;
const MAX_CONTEXT: usize = 262_144;
const ANSWER_TOKENS: usize = 4096;

#[derive(Debug, PartialEq)]
pub(crate) enum StreamItem {
    Skip,
    Delta(String),
    Done,
    Error { status: u16, body: String },
}

pub(crate) struct Ask<'a> {
    pub model: &'a str,
    pub messages: &'a [ChatMessage],
    pub schema: Option<(&'a str, &'a Value)>,
    pub max_tokens: Option<u32>,
    pub stream: bool,
}

pub(crate) fn path(wire: Wire) -> &'static str {
    match wire {
        Wire::Chat => "chat/completions",
        Wire::Ollama => "api/chat",
        Wire::Responses => "responses",
    }
}

pub(crate) fn context_size(messages: &[ChatMessage]) -> usize {
    let chars = || messages.iter().flat_map(|m| m.content.chars());
    let ascii = chars().filter(char::is_ascii).count();
    let tokens = chars().count() - ascii + ascii.div_ceil(2);
    (tokens + ANSWER_TOKENS).next_power_of_two().clamp(MIN_CONTEXT, MAX_CONTEXT)
}

pub(crate) fn body(provider: &Provider, ask: &Ask) -> Value {
    let mut b = Map::new();
    b.insert("model".into(), json!(ask.model));
    if provider.wire != Wire::Responses {
        b.insert("messages".into(), json!(ask.messages));
    }
    match provider.wire {
        Wire::Chat => {
            if ask.stream {
                b.insert("stream".into(), json!(true));
            }
            if let Some(t) = provider.temperature {
                b.insert("temperature".into(), json!(t));
            }
            if let Some(n) = ask.max_tokens {
                let key = if provider.name == "openai" { "max_completion_tokens" } else { "max_tokens" };
                b.insert(key.into(), json!(n));
            }
            let schema = ask.schema.filter(|_| provider.json_schema);
            if let Some((name, schema)) = schema {
                b.insert(
                    "response_format".into(),
                    json!({"type": "json_schema", "json_schema": {"name": name, "strict": true, "schema": schema}}),
                );
            }
            if provider.name == "openrouter" {
                b.insert("provider".into(), json!({"data_collection": "deny", "require_parameters": schema.is_some()}));
            }
        }
        Wire::Ollama => {
            b.insert("stream".into(), json!(ask.stream));
            b.insert("truncate".into(), json!(false));
            let mut options = json!({"num_ctx": context_size(ask.messages)});
            if let Some(t) = provider.temperature {
                options["temperature"] = json!(t);
            }
            if let Some(n) = ask.max_tokens {
                options["num_predict"] = json!(n);
            }
            b.insert("options".into(), options);
            if let Some((_, schema)) = ask.schema {
                b.insert("format".into(), schema.clone());
            }
        }
        Wire::Responses => {
            let (system, input): (Vec<_>, Vec<_>) = ask.messages.iter().partition(|m| m.role == "system");
            if !system.is_empty() {
                b.insert("instructions".into(), json!(system.iter().map(|m| m.content.as_str()).collect::<Vec<_>>().join("\n\n")));
            }
            b.insert("input".into(), json!(input));
            b.insert("store".into(), json!(false));
            b.insert("stream".into(), json!(true));
            if let Some((name, schema)) = ask.schema {
                b.insert("text".into(), json!({"format": {"type": "json_schema", "name": name, "strict": true, "schema": schema}}));
            }
        }
    }
    Value::Object(b)
}

pub(crate) fn error_in(v: &Value) -> Option<(u16, String)> {
    let err = v.get("error").filter(|e| !e.is_null())?;
    let status = err.get("code").and_then(Value::as_u64).and_then(|c| u16::try_from(c).ok()).filter(|c| *c >= 400).unwrap_or(500);
    Some((status, v.to_string()))
}

pub(crate) fn answer(wire: Wire, v: &Value) -> Option<String> {
    let message = match wire {
        Wire::Chat => v.get("choices")?.as_array()?.first()?.get("message"),
        Wire::Ollama => Some(v.get("message")?),
        Wire::Responses => return None,
    };
    Some(message.and_then(|m| m.get("content")).and_then(Value::as_str).unwrap_or("").to_string())
}

fn response_event(v: &Value) -> StreamItem {
    let error = match v["type"].as_str().unwrap_or_default() {
        "response.output_text.delta" => return StreamItem::Delta(v["delta"].as_str().unwrap_or_default().into()),
        "response.completed" => return StreamItem::Done,
        "response.failed" => v["response"]["error"].clone(),
        "response.incomplete" => json!({"code": "incomplete", "message": v["response"]["incomplete_details"]["reason"]}),
        "error" => v.get("error").filter(|e| e.is_object()).unwrap_or(v).clone(),
        _ => return StreamItem::Skip,
    };
    let status = match error["code"].as_str().unwrap_or_default() {
        c if c.contains("limit_exceeded") => 429,
        c if c.contains("unavailable") || c.contains("overloaded") => 503,
        c if c.contains("not_eligible") => 403,
        "context_length_exceeded" => 400,
        _ => 500,
    };
    StreamItem::Error { status, body: json!({"error": error}).to_string() }
}

pub(crate) fn stream_line(wire: Wire, line: &str) -> StreamItem {
    let line = line.trim();
    let data = match wire {
        Wire::Chat | Wire::Responses => match line.strip_prefix("data:") {
            Some(d) => d.trim(),
            None => return StreamItem::Skip,
        },
        Wire::Ollama => line,
    };
    if data == "[DONE]" {
        return StreamItem::Done;
    }
    let Ok(v) = serde_json::from_str::<Value>(data) else {
        return StreamItem::Skip;
    };
    if wire == Wire::Responses {
        return response_event(&v);
    }
    if let Some((status, body)) = error_in(&v) {
        return StreamItem::Error { status, body };
    }
    let text = match wire {
        Wire::Chat => v.pointer("/choices/0/delta/content"),
        _ => v.pointer("/message/content"),
    };
    match text.and_then(Value::as_str) {
        Some(t) if !t.is_empty() => StreamItem::Delta(t.to_string()),
        _ if wire == Wire::Ollama && v["done"] == true => StreamItem::Done,
        _ => StreamItem::Skip,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::find_provider;

    fn msg(content: &str) -> Vec<ChatMessage> {
        vec![ChatMessage { role: "user".into(), content: content.into() }]
    }

    #[test]
    fn ollama_gets_a_context_that_fits_the_note_and_never_truncates() {
        let p = find_provider("ollama").unwrap();
        let schema = json!({"type": "object"});
        let long = msg(&"가".repeat(30_000));
        let b = body(&p, &Ask { model: "m", messages: &long, schema: Some(("s", &schema)), max_tokens: None, stream: false });
        assert_eq!((b["options"]["num_ctx"].as_u64(), b["truncate"].as_bool(), b["stream"].as_bool()), (Some(65_536), Some(false), Some(false)));
        assert_eq!(b["format"], schema);
        assert_eq!(context_size(&msg("hi")), MIN_CONTEXT);
        assert_eq!(context_size(&msg(&"가".repeat(900_000))), MAX_CONTEXT);
    }

    #[test]
    fn openrouter_refuses_hosts_that_collect_data() {
        let p = find_provider("openrouter").unwrap();
        let schema = json!({});
        let m = msg("q");
        let ask = |schema| Ask { model: "m", messages: &m, schema, max_tokens: None, stream: true };
        assert_eq!(body(&p, &ask(None))["provider"], json!({"data_collection": "deny", "require_parameters": false}));
        assert_eq!(body(&p, &ask(Some(("s", &schema))))["provider"], json!({"data_collection": "deny", "require_parameters": true}));
        assert!(body(&find_provider("upstage").unwrap(), &ask(None)).get("provider").is_none());
    }

    #[test]
    fn a_chatgpt_request_stays_inside_what_the_plan_allows() {
        let p = find_provider("chatgpt").unwrap();
        let schema = json!({"type": "object"});
        let m = [("system", "규칙"), ("user", "질문"), ("assistant", "답"), ("user", "다시")].map(|(role, content)| ChatMessage { role: role.into(), content: content.into() });
        let b = body(&p, &Ask { model: "m", messages: &m, schema: Some(("s", &schema)), max_tokens: Some(9), stream: false });
        assert_eq!(
            b,
            json!({
                "model": "m", "instructions": "규칙", "store": false, "stream": true,
                "input": [{"role": "user", "content": "질문"}, {"role": "assistant", "content": "답"}, {"role": "user", "content": "다시"}],
                "text": {"format": {"type": "json_schema", "name": "s", "strict": true, "schema": schema}}
            })
        );
    }

    #[test]
    fn chatgpt_events_end_only_on_completed() {
        let on = |data: &str| stream_line(Wire::Responses, &format!("data: {data}"));
        assert_eq!(stream_line(Wire::Responses, "event: response.created"), StreamItem::Skip);
        assert_eq!(on(r#"{"type":"response.output_text.delta","delta":"a"}"#), StreamItem::Delta("a".into()));
        assert_eq!(on(r#"{"type":"response.output_text.done","text":"a"}"#), StreamItem::Skip);
        assert_eq!(on(r#"{"type":"response.completed","response":{"error":null}}"#), StreamItem::Done);
        for (event, status) in [
            (r#"{"type":"response.failed","response":{"error":{"code":"subscription_sharing_usage_limit_exceeded","message":"m"}}}"#, 429),
            (r#"{"type":"response.failed","response":{"error":{"code":"subscription_sharing_usage_unavailable"}}}"#, 503),
            (r#"{"type":"response.incomplete","response":{"incomplete_details":{"reason":"max_output_tokens"}}}"#, 500),
            (r#"{"type":"error","code":"context_length_exceeded","message":"m"}"#, 400),
        ] {
            assert!(matches!(on(event), StreamItem::Error { status: s, .. } if s == status), "{event}");
        }
    }

    #[test]
    fn stream_lines_of_both_wires() {
        let d = |t: &str| StreamItem::Delta(t.into());
        assert_eq!(stream_line(Wire::Chat, "data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\r\n"), d("a"));
        assert_eq!(stream_line(Wire::Chat, ": OPENROUTER PROCESSING"), StreamItem::Skip);
        assert_eq!(stream_line(Wire::Chat, "data: [DONE]"), StreamItem::Done);
        assert_eq!(stream_line(Wire::Chat, ""), StreamItem::Skip);
        let failed = stream_line(Wire::Chat, r#"data: {"error":{"code":429,"message":"slow"},"choices":[{"delta":{"content":""},"finish_reason":"error"}]}"#);
        assert!(matches!(failed, StreamItem::Error { status: 429, .. }));
        assert_eq!(stream_line(Wire::Ollama, r#"{"message":{"content":"b"},"done":false}"#), d("b"));
        assert_eq!(stream_line(Wire::Ollama, r#"{"message":{"content":""},"done":true,"done_reason":"stop"}"#), StreamItem::Done);
        assert!(matches!(stream_line(Wire::Ollama, r#"{"error":"model crashed"}"#), StreamItem::Error { status: 500, .. }));
    }
}
