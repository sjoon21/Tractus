use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tractus_core::summary_io::{meeting_summary_schema, parse_and_check_summary};
use tractus_llm::workflows::polish_suggest;
use tractus_llm::{
    find_provider, resolve_provider, safe_hint, CancelToken, ChatMessage, LlmClient, LlmWords,
    Provider,
};

const KEY: &str = "test-key-123";

#[derive(Clone, Debug)]
struct RecordedReq {
    method: String,
    path: String,
    auth: Option<String>,
    body: Option<Value>,
}

enum ScriptReply {
    Json {
        status: u16,
        headers: Vec<(String, String)>,
        body: Value,
        delay: Duration,
    },
    MatchJson {
        needle: String,
        status: u16,
        body: Value,
        delay: Duration,
    },
    SseChunks {
        chunks: Vec<(String, Duration)>,
    },
    DripForever,
}

struct MockServer {
    addr: std::net::SocketAddr,
    requests: Arc<Mutex<Vec<RecordedReq>>>,
    queue: Arc<Mutex<VecDeque<ScriptReply>>>,
    shutdown: Arc<std::sync::atomic::AtomicBool>,
}

impl MockServer {
    fn start(replies: Vec<ScriptReply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(false).unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let queue = Arc::new(Mutex::new(VecDeque::from(replies)));
        let shutdown = Arc::new(std::sync::atomic::AtomicBool::new(false));

        let req_clone = Arc::clone(&requests);
        let q_clone = Arc::clone(&queue);
        let shut_clone = Arc::clone(&shutdown);

        std::thread::spawn(move || {
            listener.set_nonblocking(true).ok();
            while !shut_clone.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let reqs = Arc::clone(&req_clone);
                        let q = Arc::clone(&q_clone);
                        std::thread::spawn(move || handle_conn(stream, reqs, q));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            addr,
            requests,
            queue,
            shutdown,
        }
    }

    fn base_url(&self) -> String {
        format!("http://{}/v1", self.addr)
    }

    fn push(&self, reply: ScriptReply) {
        self.queue.lock().unwrap().push_back(reply);
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.shutdown
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

fn handle_conn(
    mut stream: TcpStream,
    requests: Arc<Mutex<Vec<RecordedReq>>>,
    queue: Arc<Mutex<VecDeque<ScriptReply>>>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    let method = parts.first().copied().unwrap_or("").to_string();
    let path = parts.get(1).copied().unwrap_or("").to_string();

    let mut auth = None;
    let mut content_len = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if kl == "authorization" {
                auth = Some(val);
            } else if kl == "content-length" {
                content_len = val.parse().unwrap_or(0);
            }
        }
    }
    let body = if content_len > 0 {
        let mut buf = vec![0u8; content_len];
        let _ = reader.read_exact(&mut buf);
        serde_json::from_slice(&buf).ok()
    } else {
        None
    };

    let body_text = body.as_ref().map(Value::to_string).unwrap_or_default();

    requests.lock().unwrap().push(RecordedReq {
        method,
        path,
        auth,
        body,
    });

    let reply = {
        let mut q = queue.lock().unwrap();
        let matched = q.iter().position(|r| {
            matches!(r, ScriptReply::MatchJson { needle, .. } if body_text.contains(needle.as_str()))
        });
        let popped = match matched {
            Some(idx) => q.remove(idx),
            None => q
                .iter()
                .position(|r| !matches!(r, ScriptReply::MatchJson { .. }))
                .and_then(|idx| q.remove(idx)),
        };
        popped.unwrap_or(ScriptReply::Json {
            status: 500,
            headers: vec![],
            body: json!({"error": {"message": "no scripted reply"}}),
            delay: Duration::ZERO,
        })
    };
    let reply = match reply {
        ScriptReply::MatchJson {
            status,
            body,
            delay,
            ..
        } => ScriptReply::Json {
            status,
            headers: vec![],
            body,
            delay,
        },
        other => other,
    };

    match reply {
        ScriptReply::Json {
            status,
            headers,
            body,
            delay,
        } => {
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
            let payload = serde_json::to_vec(&body).unwrap();
            let mut resp = format!(
                "HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n",
                payload.len()
            );
            for (hk, hv) in headers {
                resp.push_str(&format!("{hk}: {hv}\r\n"));
            }
            resp.push_str("\r\n");
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.write_all(&payload);
        }
        ScriptReply::SseChunks { chunks } => {
            let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n";
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.flush();
            for (chunk, delay) in chunks {
                if !delay.is_zero() {
                    std::thread::sleep(delay);
                }
                let frame = format!("{:X}\r\n{}\r\n", chunk.len(), chunk);
                if stream.write_all(frame.as_bytes()).is_err() {
                    return;
                }
                let _ = stream.flush();
            }
            let _ = stream.write_all(b"0\r\n\r\n");
        }
        ScriptReply::DripForever => {
            let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 100000\r\n\r\n";
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.flush();
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(50));
                if stream.write_all(b" ").is_err() {
                    break;
                }
            }
        }
        ScriptReply::MatchJson { .. } => unreachable!(),
    }
}

fn provider_for(name: &str, base_url: String) -> Provider {
    let mut p = find_provider(name).unwrap();
    p.base_url = base_url;
    p
}

#[test]
fn connection_check_and_provider_temperature_and_limits() {
    let ok_body = json!({
        "id": "x", "object": "chat.completion", "created": 0, "model": "m",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": "OK"}, "finish_reason": "stop"}]
    });
    let empty_body = json!({
        "id": "x", "object": "chat.completion", "created": 0, "model": "m",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": null}, "finish_reason": "length"}]
    });
    let srv = MockServer::start(vec![
        ScriptReply::Json {
            status: 200,
            headers: vec![],
            body: ok_body,
            delay: Duration::ZERO,
        },
        ScriptReply::Json {
            status: 200,
            headers: vec![],
            body: empty_body,
            delay: Duration::ZERO,
        },
        ScriptReply::Json {
            status: 200,
            headers: vec![],
            body: json!({
                "id": "x", "choices": [{"message": {"content": "OK"}}]
            }),
            delay: Duration::ZERO,
        },
    ]);
    let client = LlmClient::new().unwrap();
    let words = LlmWords::korean();

    let openai = provider_for("openai", srv.base_url());
    let res1 = client.check_connection(&openai, "gpt-5", KEY, &words).unwrap();
    assert!(res1.ok && !res1.empty && res1.provider == "openai" && res1.model == "gpt-5");

    let gemini = provider_for("gemini", srv.base_url());
    let res2 = client
        .check_connection(&gemini, "gemini-flash-latest", KEY, &words)
        .unwrap();
    assert!(res2.ok && res2.empty);

    let claude = provider_for("claude", srv.base_url());
    client
        .check_connection(&claude, "claude-sonnet-5-5", KEY, &words)
        .unwrap();

    let reqs = srv.requests.lock().unwrap();
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].path, "/v1/chat/completions");
    assert_eq!(reqs[0].auth.as_deref(), Some("Bearer test-key-123"));
    let b0 = reqs[0].body.as_ref().unwrap();
    assert!(b0.get("max_completion_tokens").is_some() && b0.get("max_tokens").is_none());
    assert!(b0.get("temperature").is_none());

    let b1 = reqs[1].body.as_ref().unwrap();
    assert_eq!(b1["max_tokens"], 256);
    assert_eq!(b1["temperature"], 0.2);

    let b2 = reqs[2].body.as_ref().unwrap();
    assert!(b2.get("temperature").is_none());
}

#[test]
fn http_errors_key_redaction_redirects_and_dripping_timeout() {
    let long_key = "AQ.".to_string() + &"x".repeat(40);
    let srv = MockServer::start(vec![
        ScriptReply::Json {
            status: 401,
            headers: vec![],
            body: json!({"error": {"message": format!("bad key {KEY}")}}),
            delay: Duration::ZERO,
        },
        ScriptReply::Json {
            status: 403,
            headers: vec![],
            body: json!({"error": {"message": format!("forbidden {KEY}")}}),
            delay: Duration::ZERO,
        },
        ScriptReply::Json {
            status: 404,
            headers: vec![],
            body: json!([{"error": {"code": 404, "message": format!("use gemini-3.8-flash key={long_key} {KEY}")}}]),
            delay: Duration::ZERO,
        },
        ScriptReply::Json {
            status: 307,
            headers: vec![("location".into(), "https://evil.example.com/v1".into())],
            body: json!({}),
            delay: Duration::ZERO,
        },
        ScriptReply::DripForever,
    ]);
    let client = LlmClient::new().unwrap();
    let words = LlmWords::korean();
    let custom = provider_for("custom", srv.base_url());

    for _ in 0..2 {
        let e = client.check_connection(&custom, "m", KEY, &words).unwrap_err();
        assert_eq!(e.code, "llm_auth");
        assert!(!e.message.contains(KEY) && !e.message.contains("bad key") && !e.message.contains("forbidden"));
    }

    let e404 = client.check_connection(&custom, "m", KEY, &words).unwrap_err();
    assert_eq!(e404.code, "llm_model");
    assert!(e404.message.contains("gemini-3.8-flash"));
    assert!(!e404.message.contains(&long_key) && !e404.message.contains(KEY));

    let e307 = client.check_connection(&custom, "m", KEY, &words).unwrap_err();
    assert_eq!(e307.code, "llm_api");
    assert!(e307.message.contains("307") && !e307.message.contains(KEY));

    let edrip = client
        .check_connection_with_timeout(&custom, "m", KEY, Duration::from_millis(250), &words)
        .unwrap_err();
    assert_eq!(edrip.code, "llm_conn");
    assert!(edrip.message.contains("오래 걸렸습니다"));

    let sample = "use gemini-3.8-flash-preview-image-generation not Ab3dE5gH7jK9mN1pQ3sT5vX7zB9dF1";
    let h = safe_hint(sample, "");
    assert!(h.contains("gemini-3.8-flash-preview-image-generation"));
    assert!(!h.contains("Ab3dE5gH7jK9mN1pQ3sT5vX7zB9dF1"));
}

#[test]
fn list_models_strips_prefix_sorts_and_retries_503() {
    let srv = MockServer::start(vec![
        ScriptReply::Json {
            status: 503,
            headers: vec![],
            body: json!({"error": {"message": "high demand"}}),
            delay: Duration::ZERO,
        },
        ScriptReply::Json {
            status: 200,
            headers: vec![],
            body: json!({"object": "list", "data": [
                {"id": "models/gemini-b"},
                {"id": "gemini-a"},
                {"id": "models/gemini-a"}
            ]}),
            delay: Duration::ZERO,
        },
    ]);
    let client = LlmClient::new().unwrap().with_retry_delays(5, 20);
    let words = LlmWords::korean();
    let gemini = provider_for("gemini", srv.base_url());
    let got = client.list_models(&gemini, KEY, &words).unwrap();
    assert_eq!(got, vec!["gemini-a", "gemini-b"]);
    assert_eq!(srv.requests.lock().unwrap().len(), 2);
}

#[test]
fn complete_json_retries_503_and_retries_validation_once() {
    let transcript = json!({
        "meeting_id": "01TEST",
        "title": "주간 회의",
        "speakers": {"S1": {"name": "김민수"}},
        "segments": [{"id": "s0001", "start": 0.0, "end": 2.0, "speaker": "S1", "text": "다음 주 배포합니다."}]
    });
    let bad_summary = json!({
        "title": "주간 회의",
        "summary": "요약입니다.",
        "topics": [{"title": "배포", "segment_ids": ["s9999"]}],
        "decisions": [],
        "action_items": []
    });
    let good_summary = json!({
        "title": "주간 회의",
        "summary": "배포 일정을 논의했습니다.",
        "topics": [{"title": "배포", "segment_ids": ["s1"]}],
        "decisions": [{"text": "다음 주 배포", "segment_ids": ["s0001"]}],
        "action_items": []
    });

    let srv = MockServer::start(vec![
        ScriptReply::Json {
            status: 503,
            headers: vec![],
            body: json!({"error": {"message": "high demand", "status": "UNAVAILABLE"}}),
            delay: Duration::ZERO,
        },
        ScriptReply::Json {
            status: 200,
            headers: vec![],
            body: json!({"choices": [{"message": {"content": serde_json::to_string(&bad_summary).unwrap()}}]}),
            delay: Duration::ZERO,
        },
        ScriptReply::Json {
            status: 200,
            headers: vec![],
            body: json!({"choices": [{"message": {"content": format!("```json\n{}\n```", serde_json::to_string(&good_summary).unwrap())}}]}),
            delay: Duration::ZERO,
        },
    ]);

    let client = LlmClient::new().unwrap().with_retry_delays(5, 20);
    let words = LlmWords::korean();
    let upstage = provider_for("upstage", srv.base_url());
    let schema = meeting_summary_schema();
    let res = client
        .complete_json(
            &upstage,
            "solar-pro4",
            KEY,
            "sys",
            "usr",
            "MeetingSummary",
            &schema,
            |raw| parse_and_check_summary(raw, &transcript),
            &words,
        )
        .unwrap();
    assert_eq!(res["topics"][0]["segment_ids"][0], "s0001");

    {
        let reqs = srv.requests.lock().unwrap();
        assert_eq!(reqs.len(), 3);
        assert!(reqs[0].body.as_ref().unwrap().get("response_format").is_some());
        let retry_msgs = reqs[2].body.as_ref().unwrap()["messages"].as_array().unwrap();
        assert_eq!(retry_msgs.len(), 4);
        assert!(retry_msgs[3]["content"]
            .as_str()
            .unwrap()
            .contains("응답이 검증에 실패했습니다"));
    }

    for _ in 0..2 {
        srv.push(ScriptReply::Json {
            status: 200,
            headers: vec![],
            body: json!({"choices": [{"message": {"content": "{not json"}}]}),
            delay: Duration::ZERO,
        });
    }
    let err = client
        .complete_json(
            &upstage,
            "solar-pro4",
            KEY,
            "sys",
            "usr",
            "MeetingSummary",
            &schema,
            |raw| parse_and_check_summary(raw, &transcript),
            &words,
        )
        .unwrap_err();
    assert_eq!(err.code, "llm_invalid");
}

#[test]
fn stream_chat_parses_split_sse_chunks_and_skips_empty_choices() {
    let c1 = json!({"choices": []});
    let c2 = json!({"choices": [{"delta": {"content": "안녕"}}]});
    let c3 = json!({"choices": [{"delta": {"content": "하세요"}}]});
    let part1 = format!("data: {c1}\n\ndata: {c2}\n\nda");
    let part2 = format!("ta: {c3}\r\n\r\ndata: [DONE]\r\n\r\n");

    let srv = MockServer::start(vec![
        ScriptReply::SseChunks {
            chunks: vec![
                (part1, Duration::ZERO),
                (part2, Duration::from_millis(5)),
            ],
        },
        ScriptReply::Json {
            status: 401,
            headers: vec![],
            body: json!({"error": {"message": "nope"}}),
            delay: Duration::ZERO,
        },
    ]);
    let client = LlmClient::new().unwrap();
    let words = LlmWords::korean();
    let custom = provider_for("custom", srv.base_url());
    let mut got = Vec::new();
    client
        .stream_chat(
            &custom,
            "m",
            "",
            &[ChatMessage {
                role: "user".into(),
                content: "hi".into(),
            }],
            |delta| got.push(delta.to_string()),
            &words,
        )
        .unwrap();
    assert_eq!(got, vec!["안녕", "하세요"]);
    {
        let reqs = srv.requests.lock().unwrap();
        let b0 = reqs[0].body.clone().unwrap();
        assert_eq!(b0["stream"], true);
        assert_eq!(reqs[0].auth.as_deref(), Some("Bearer local"));
    }

    let e401 = client
        .stream_chat(
            &custom,
            "m",
            "",
            &[ChatMessage {
                role: "user".into(),
                content: "hi".into(),
            }],
            |_| {},
            &words,
        )
        .unwrap_err();
    assert_eq!(e401.code, "llm_auth");
}

#[test]
fn polish_suggest_runs_windows_in_parallel_and_sorts_by_segment_order() {
    let big = "가나다라마바사아자차카타파하 ".repeat(200);
    let transcript = json!({
        "meeting_id": "01POL",
        "title": "긴 회의",
        "speakers": {},
        "segments": [
            {"id": "s0001", "start": 0.0, "end": 1.0, "text": format!("{big} 첫째")},
            {"id": "s0002", "start": 1.0, "end": 2.0, "text": format!("{big} 둘째")}
        ]
    });
    let srv = MockServer::start(vec![
        ScriptReply::MatchJson {
            needle: "고칠 수 있는 문장: s0001–s0001".into(),
            status: 200,
            body: json!({"choices": [{"message": {"content": serde_json::to_string(&json!({
                "edits": [{"id": "s0001", "text": format!("{big} 첫째."), "kind": "style"}]
            })).unwrap()}}]}),
            delay: Duration::from_millis(30),
        },
        ScriptReply::MatchJson {
            needle: "고칠 수 있는 문장: s0002–s0002".into(),
            status: 200,
            body: json!({"choices": [{"message": {"content": serde_json::to_string(&json!({
                "edits": [{"id": "s0002", "text": format!("{big} 둘째."), "kind": "style"}]
            })).unwrap()}}]}),
            delay: Duration::from_millis(5),
        },
    ]);
    let client = LlmClient::new().unwrap();
    let words = LlmWords::korean();
    let custom = provider_for("custom", srv.base_url());
    let mut events = Vec::new();
    let out = polish_suggest(
        &client,
        &custom,
        "m",
        KEY,
        &transcript,
        &[],
        None,
        |done, total, got, (a, b)| {
            events.push((done, total, got.len(), a.to_string(), b.to_string()));
        },
        &words,
    )
    .unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(out.len(), 2);
    assert_eq!(out[0]["id"], "s0001");
    assert_eq!(out[1]["id"], "s0002");

    let p_loop = resolve_provider(
        Some("custom"),
        Some("llama"),
        true,
        |k| match k {
            "TRACTUS_LLM_BASE_URL" => Some("http://localhost:11434/v1".into()),
            _ => None,
        },
        &words,
    )
    .unwrap();
    assert_eq!(p_loop.0.name, "custom");
    assert_eq!(p_loop.2, "");
}

#[test]
fn stream_chat_cancellable_aborts_promptly_on_cancel() {
    let srv = MockServer::start(vec![ScriptReply::SseChunks {
        chunks: vec![
            ("data: {\"choices\":[{\"delta\":{\"content\":\"첫 \"}}]}\n\n".into(), Duration::ZERO),
            ("data: {\"choices\":[{\"delta\":{\"content\":\"둘\"}}]}\n\n".into(), Duration::from_secs(5)),
        ],
    }]);
    let client = LlmClient::new().unwrap();
    let custom = provider_for("custom", srv.base_url());
    let words = LlmWords::korean();
    let cancel = CancelToken::new();
    let cancel_bg = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        cancel_bg.cancel();
    });
    let t0 = std::time::Instant::now();
    let mut deltas = Vec::new();
    let err = client
        .stream_chat_cancellable(
            &custom,
            "m",
            KEY,
            &[ChatMessage {
                role: "user".into(),
                content: "hi".into(),
            }],
            |d| deltas.push(d.to_string()),
            Some(cancel),
            &words,
        )
        .unwrap_err();
    assert_eq!(err.code, "cancelled");
    assert!(t0.elapsed() < Duration::from_secs(2));
}

#[test]
fn complete_json_does_not_retry_503_auth_unavailable_and_redacts_token() {
    let transcript = json!({
        "meeting_id": "01AUTH",
        "title": "주간 회의",
        "speakers": {"S1": {"name": "김민수"}},
        "segments": [{"id": "s0001", "start": 0.0, "end": 2.0, "speaker": "S1", "text": "다음 주 배포합니다."}]
    });
    let srv = MockServer::start(vec![
        ScriptReply::Json {
            status: 503,
            headers: vec![],
            body: json!({
                "error": {
                    "code": "auth_unavailable",
                    "message": "no auth available; Refresh token: rt_short12345"
                }
            }),
            delay: Duration::ZERO,
        },
        ScriptReply::Json {
            status: 200,
            headers: vec![],
            body: json!({"choices": [{"message": {"content": "{}"}}]}),
            delay: Duration::ZERO,
        },
    ]);

    let client = LlmClient::new().unwrap().with_retry_delays(5, 20);
    let words = LlmWords::korean();
    let custom = provider_for("custom", srv.base_url());
    let schema = meeting_summary_schema();
    let err = client
        .complete_json(
            &custom,
            "claude-sonnet-5-5",
            KEY,
            "sys",
            "usr",
            "MeetingSummary",
            &schema,
            |raw| parse_and_check_summary(raw, &transcript),
            &words,
        )
        .unwrap_err();

    assert_eq!(err.code, "llm_auth");
    assert_eq!(srv.requests.lock().unwrap().len(), 1);
    assert!(err.message.contains("HTTP 503"));
    assert!(err.message.contains("no auth available"));
    assert!(!err.message.contains("rt_short12345"));
}

#[test]
fn stream_chat_does_not_retry_503_authentication_error() {
    let srv = MockServer::start(vec![
        ScriptReply::Json {
            status: 503,
            headers: vec![],
            body: json!({
                "type": "error",
                "error": {
                    "type": "authentication_error",
                    "message": "invalid key"
                }
            }),
            delay: Duration::ZERO,
        },
        ScriptReply::SseChunks {
            chunks: vec![("data: {\"choices\":[{\"delta\":{\"content\":\"안녕\"}}]}\n\n".into(), Duration::ZERO)],
        },
    ]);

    let client = LlmClient::new().unwrap().with_retry_delays(5, 20);
    let words = LlmWords::korean();
    let custom = provider_for("custom", srv.base_url());
    let err = client
        .stream_chat(
            &custom,
            "m",
            KEY,
            &[ChatMessage {
                role: "user".into(),
                content: "hi".into(),
            }],
            |_| {},
            &words,
        )
        .unwrap_err();

    assert_eq!(err.code, "llm_auth");
    assert_eq!(srv.requests.lock().unwrap().len(), 1);
}

#[test]
fn genuine_503_with_token_word_still_retries_and_maps_to_llm_busy() {
    let srv = MockServer::start(vec![
        ScriptReply::Json {
            status: 503,
            headers: vec![],
            body: json!({"error": {"message": "token throughput temporarily exceeded"}}),
            delay: Duration::ZERO,
        },
        ScriptReply::Json {
            status: 200,
            headers: vec![],
            body: json!({"object": "list", "data": [{"id": "m1"}]}),
            delay: Duration::ZERO,
        },
        ScriptReply::Json {
            status: 503,
            headers: vec![],
            body: json!({"error": {"message": "token throughput temporarily exceeded"}}),
            delay: Duration::ZERO,
        },
    ]);

    let client = LlmClient::new().unwrap().with_retry_delays(5, 20);
    let words = LlmWords::korean();
    let custom = provider_for("custom", srv.base_url());

    let models = client.list_models(&custom, KEY, &words).unwrap();
    assert_eq!(models, vec!["m1"]);
    assert_eq!(srv.requests.lock().unwrap().len(), 2);

    let err = client.check_connection(&custom, "m", KEY, &words).unwrap_err();
    assert_eq!(err.code, "llm_busy");
}

#[test]
fn safe_hint_redacts_short_credentials_and_preserves_model_ids() {
    let h1 = safe_hint("no auth available; Refresh token: rt_short123", "");
    assert!(h1.contains("Refresh token: ***"));
    assert!(!h1.contains("rt_short123"));

    let h2 = safe_hint(r#"{"refresh_token": "abc12345", "max_tokens": 4096}"#, "");
    assert!(h2.contains(r#""refresh_token": "***""#));
    assert!(h2.contains(r#""max_tokens": 4096"#));
    assert!(!h2.contains("abc12345"));

    let h3 = safe_hint("Authorization Bearer short_jwt_123 failed", "");
    assert!(h3.contains("Bearer ***"));
    assert!(!h3.contains("short_jwt_123"));

    let h4 = safe_hint("bad sk-ant-ort01-12345678-abcdefgh-87654321 key", "");
    assert!(!h4.contains("sk-ant-ort01"));
    assert!(h4.contains("***"));

    let h5 = safe_hint(
        "use claude-sonnet-5-5 or gemini-3.8-flash-preview-image-generation, max_tokens: 4096",
        "",
    );
    assert!(h5.contains("claude-sonnet-5-5"));
    assert!(h5.contains("gemini-3.8-flash-preview-image-generation"));
    assert!(h5.contains("max_tokens: 4096"));
}

fn reply(status: u16, body: Value) -> ScriptReply {
    ScriptReply::Json { status, headers: vec![], body, delay: Duration::ZERO }
}

#[test]
fn ollama_uses_its_own_chat_route_and_reports_notes_that_do_not_fit() {
    let srv = MockServer::start(vec![
        reply(200, json!({"message": {"role": "assistant", "content": "OK"}, "done": true})),
        reply(400, json!({"error": "request (90000 tokens) exceeds the available context size (65536 tokens), try increasing it"})),
        ScriptReply::SseChunks {
            chunks: vec![
                ("{\"message\":{\"content\":\"안\"},\"done\":false}\n{\"message\":{\"con".into(), Duration::ZERO),
                ("tent\":\"녕\"},\"done\":false}\n{\"message\":{\"content\":\"\"},\"done\":true}\n".into(), Duration::ZERO),
            ],
        },
        ScriptReply::SseChunks { chunks: vec![("{\"error\":\"model runner has unexpectedly stopped\"}\n".into(), Duration::ZERO)] },
    ]);
    let client = LlmClient::new().unwrap();
    let words = LlmWords::korean();
    let p = provider_for("ollama", srv.base_url());
    assert!(client.check_connection(&p, "gemma", "", &words).unwrap().ok);
    assert_eq!(client.check_connection(&p, "gemma", "", &words).unwrap_err().code, "llm_context");
    let ask = [ChatMessage { role: "user".into(), content: "q".into() }];
    let mut out = String::new();
    client.stream_chat(&p, "gemma", "", &ask, |d| out.push_str(d), &words).unwrap();
    assert_eq!(out, "안녕");
    assert!(client.stream_chat(&p, "gemma", "", &ask, |_| {}, &words).unwrap_err().message.contains("unexpectedly stopped"));
    let reqs = srv.requests.lock().unwrap();
    assert!(reqs.iter().all(|r| r.path == "/api/chat" && r.body.as_ref().unwrap()["truncate"] == false));
}

#[test]
fn openrouter_errors_inside_a_200_are_errors() {
    let failed = json!({"error": {"code": 429, "message": "Rate limit exceeded"}});
    let srv = MockServer::start(vec![
        reply(200, failed.clone()),
        ScriptReply::SseChunks {
            chunks: vec![(format!(": OPENROUTER PROCESSING\n\ndata: {{\"choices\":[{{\"delta\":{{\"content\":\"앞\"}}}}]}}\n\ndata: {failed}\n\n"), Duration::ZERO)],
        },
    ]);
    let client = LlmClient::new().unwrap();
    let words = LlmWords::korean();
    let p = provider_for("openrouter", srv.base_url());
    assert_eq!(client.check_connection(&p, "m", KEY, &words).unwrap_err().code, "llm_rate");
    let ask = [ChatMessage { role: "user".into(), content: "q".into() }];
    let mut out = String::new();
    assert_eq!(client.stream_chat(&p, "m", KEY, &ask, |d| out.push_str(d), &words).unwrap_err().code, "llm_rate");
    assert_eq!(out, "앞");
}

#[test]
fn openrouter_code_becomes_a_key_without_leaking_it() {
    use tractus_llm::signin::Attempt;
    let srv = MockServer::start(vec![
        reply(200, json!({"key": "sk-or-v1-abc", "user_id": "u"})),
        reply(400, json!({"error": {"message": "Invalid code secret-code", "code": 400}})),
    ]);
    let client = LlmClient::new().unwrap();
    let attempt = Attempt::new().unwrap();
    assert_eq!(client.openrouter_key(&srv.base_url(), "secret-code", &attempt).unwrap(), "sk-or-v1-abc");
    let e = client.openrouter_key(&srv.base_url(), "secret-code", &attempt).unwrap_err();
    assert_eq!((e.code, e.message.as_str()), ("llm_signin", "HTTP 400"));
    let reqs = srv.requests.lock().unwrap();
    assert_eq!((reqs[0].path.as_str(), reqs[0].auth.as_deref()), ("/v1/auth/keys", None));
    assert_eq!(reqs[0].body, Some(json!({"code": "secret-code", "code_verifier": attempt.verifier, "code_challenge_method": "S256"})));
}

#[test]
fn local_only_refuses_ollama_cloud_models() {
    let env = |model: &'static str| {
        move |k: &str| match k {
            "TRACTUS_LLM_PROVIDER" => Some("ollama".to_string()),
            "TRACTUS_LLM_MODEL" => Some(model.to_string()),
            "TRACTUS_LOCAL_ONLY" => Some("1".to_string()),
            _ => None,
        }
    };
    let words = LlmWords::korean();
    assert!(resolve_provider(None, None, true, env("gemma4:31b"), &words).is_ok());
    for cloud in ["gpt-oss:120b-cloud", "kimi:cloud"] {
        assert_eq!(resolve_provider(None, None, true, env(cloud), &words).unwrap_err().code, "llm_local_only");
    }
}

#[test]
fn chatgpt_answers_stream_and_plan_limits_are_not_retried() {
    let sse = |events: &[Value]| ScriptReply::SseChunks { chunks: events.iter().map(|e| (format!("event: x\ndata: {e}\n\n"), Duration::ZERO)).collect() };
    let delta = |t: &str| json!({"type": "response.output_text.delta", "delta": t});
    let done = json!({"type": "response.completed", "response": {}});
    let fail = |status, body| ScriptReply::Json { status, headers: vec![], body, delay: Duration::ZERO };
    let srv = MockServer::start(vec![
        sse(&[delta("O"), delta("K"), done]),
        sse(&[delta("O")]),
        fail(429, json!({"error": {"code": "subscription_sharing_usage_limit_exceeded", "message": "m"}})),
        fail(403, json!({"detail": "no"})),
        fail(200, json!({"models": [{"slug": "b", "visibility": "list"}, {"slug": "h", "visibility": "hide"}, {"slug": "a", "visibility": "list"}]})),
    ]);
    let client = LlmClient::new().unwrap().with_retry_delays(5, 20);
    let words = LlmWords::korean();
    let p = provider_for("chatgpt", srv.base_url());
    assert!(!client.check_connection(&p, "m", KEY, &words).unwrap().empty);
    let ask = |out: &mut String| client.stream_chat(&p, "m", KEY, &[ChatMessage { role: "user".into(), content: "q".into() }], |t| out.push_str(t), &words);
    let mut out = String::new();
    assert_eq!(ask(&mut out).unwrap_err().code, "llm_api");
    assert_eq!(out, "O");
    assert_eq!(ask(&mut out).unwrap_err().code, "chatgpt_limit");
    assert_eq!(ask(&mut out).unwrap_err().code, "chatgpt_denied");
    assert_eq!(client.list_models(&p, KEY, &words).unwrap(), ["b", "a"]);
    let seen = srv.requests.lock().unwrap();
    assert_eq!(seen.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), ["/v1/responses", "/v1/responses", "/v1/responses", "/v1/responses", "/v1/models"]);
}
