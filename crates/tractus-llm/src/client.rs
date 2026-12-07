//! OpenAI 호환 Chat Completions / Models / SSE 스트리밍 클라이언트 (`reqwest 0.13` + `rustls-platform-verifier`).

use crate::provider::{
    extract_json, host_of, is_loopback, map_http_error, LlmError, LlmWords, Provider,
    TEST_MAX_TOKENS, TEST_TIMEOUT_S, TIMEOUT_S,
};
use futures_util::StreamExt;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, RETRY_AFTER};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use tractus_core::prompts::load as load_prompt;
use tractus_core::pytext::py_strip;

static RING_PROVIDER_INIT: OnceLock<()> = OnceLock::new();
static SHARED_RUNTIME: OnceLock<Arc<tokio::runtime::Runtime>> = OnceLock::new();

pub(crate) fn ensure_ring_provider() {
    RING_PROVIDER_INIT.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

pub(crate) fn shared_runtime() -> Result<Arc<tokio::runtime::Runtime>, LlmError> {
    if let Some(rt) = SHARED_RUNTIME.get() {
        return Ok(Arc::clone(rt));
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| LlmError::new("llm_conn", format!("async runtime init failed: {e}")))?;
    Ok(Arc::clone(SHARED_RUNTIME.get_or_init(|| Arc::new(rt))))
}

/// 진행 중인 LLM 요청·SSE 스트리밍·임베딩 배치를 즉시 중단하는 취소 토큰.
#[derive(Default)]
pub struct CancelToken {
    cancelled: AtomicBool,
    notify: Notify,
}

impl CancelToken {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub async fn cancelled(&self) {
        loop {
            let notified = self.notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

pub(crate) enum RawHttpError {
    Status { status: u16, body: String },
    Timeout,
    Connect,
    InvalidJson(String),
    Cancelled,
}

pub(crate) async fn select_cancel<T>(
    cancel: Option<&CancelToken>,
    fut: impl Future<Output = T>,
) -> Result<T, ()> {
    let Some(tok) = cancel else {
        return Ok(fut.await);
    };
    if tok.is_cancelled() {
        return Err(());
    }
    let cancel_fut = std::pin::pin!(tok.cancelled());
    let work_fut = std::pin::pin!(fut);
    match futures_util::future::select(cancel_fut, work_fut).await {
        futures_util::future::Either::Left(((), _)) => Err(()),
        futures_util::future::Either::Right((out, _)) => Ok(out),
    }
}

fn process_sse_line(line: &str, on_delta: &mut impl FnMut(&str)) -> bool {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let Some(data_str) = trimmed.strip_prefix("data:") else {
        return false;
    };
    let data = data_str.trim();
    if data == "[DONE]" {
        return true;
    }
    if data.is_empty() {
        return false;
    }
    if let Ok(v) = serde_json::from_str::<Value>(data) {
        if let Some(delta) = v
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|c| c.first())
            .and_then(|c| c.get("delta"))
            .and_then(|d| d.get("content"))
            .and_then(Value::as_str)
        {
            if !delta.is_empty() {
                on_delta(delta);
            }
        }
    }
    false
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConnectionCheck {
    pub ok: bool,
    pub provider: String,
    pub model: String,
    pub host: String,
    pub latency_ms: u64,
    pub empty: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Clone)]
pub struct LlmClient {
    http: reqwest::Client,
    http_local: reqwest::Client,
    rt: Arc<tokio::runtime::Runtime>,
    retry_base_ms: u64,
    retry_max_ms: u64,
}

impl LlmClient {
    pub fn new() -> Result<Self, LlmError> {
        ensure_ring_provider();
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| LlmError::new("llm_conn", e.to_string()))?;
        let http_local = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .map_err(|e| LlmError::new("llm_conn", e.to_string()))?;
        let rt = shared_runtime()?;
        Ok(Self {
            http,
            http_local,
            rt,
            retry_base_ms: 500,
            retry_max_ms: 8000,
        })
    }

    fn client_for(&self, provider: &Provider) -> &reqwest::Client {
        if is_loopback(&provider.base_url) {
            &self.http_local
        } else {
            &self.http
        }
    }

    pub fn with_retry_delays(mut self, base_ms: u64, max_ms: u64) -> Self {
        self.retry_base_ms = base_ms;
        self.retry_max_ms = max_ms;
        self
    }

    fn bearer(api_key: &str) -> String {
        let k = if api_key.is_empty() { "local" } else { api_key };
        format!("Bearer {k}")
    }

    fn endpoint(provider: &Provider, path: &str) -> String {
        format!("{}/{}", provider.base_url.trim_end_matches('/'), path.trim_start_matches('/'))
    }

    fn backoff_delay(&self, attempt: usize, retry_after: Option<&reqwest::header::HeaderValue>) -> Duration {
        if let Some(val) = retry_after.and_then(|v| v.to_str().ok()) {
            if let Ok(secs) = val.trim().parse::<f64>() {
                if secs.is_finite() && (0.0..=60.0).contains(&secs) {
                    return Duration::from_millis((secs * 1000.0) as u64);
                }
            }
        }
        let mult = 1u64.checked_shl(attempt as u32).unwrap_or(u64::MAX);
        let ms = self.retry_base_ms.saturating_mul(mult).min(self.retry_max_ms);
        Duration::from_millis(ms)
    }

    fn is_retryable_status(status: u16) -> bool {
        matches!(status, 408 | 409 | 429) || status >= 500
    }

    fn map_reqwest_error(e: &reqwest::Error, provider: &Provider, words: &LlmWords) -> LlmError {
        let host = host_of(&provider.base_url);
        let msg = if e.is_timeout() {
            words.timeout.replace("{host}", &host)
        } else {
            words.connect_failed.replace("{host}", &host)
        };
        LlmError::new("llm_conn", msg)
    }

    #[allow(clippy::too_many_arguments)]
    async fn send_json_raw_with_retries(
        &self,
        method: reqwest::Method,
        url: &str,
        body: Option<&Value>,
        provider: &Provider,
        api_key: &str,
        total_timeout: Duration,
        max_retries: usize,
        cancel: Option<&CancelToken>,
    ) -> Result<Value, RawHttpError> {
        let deadline = Instant::now() + total_timeout;
        for attempt in 0..=max_retries {
            if cancel.is_some_and(CancelToken::is_cancelled) {
                return Err(RawHttpError::Cancelled);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(RawHttpError::Timeout);
            }
            let mut req = self
                .client_for(provider)
                .request(method.clone(), url)
                .header(AUTHORIZATION, Self::bearer(api_key))
                .timeout(remaining);
            if let Some(json_body) = body {
                req = req
                    .header(CONTENT_TYPE, "application/json")
                    .json(json_body);
            }
            let fut = async {
                let resp = req.send().await?;
                let status = resp.status().as_u16();
                let retry_after = resp.headers().get(RETRY_AFTER).cloned();
                let bytes = resp.bytes().await?;
                Ok::<_, reqwest::Error>((status, retry_after, bytes))
            };
            let timed = select_cancel(cancel, tokio::time::timeout(remaining, fut))
                .await
                .map_err(|()| RawHttpError::Cancelled)?;
            match timed {
                Err(_) => return Err(RawHttpError::Timeout),
                Ok(Err(err)) => {
                    if attempt < max_retries && !err.is_builder() {
                        let wait = self.backoff_delay(attempt, None);
                        let rem_after = deadline.saturating_duration_since(Instant::now());
                        if !rem_after.is_zero() {
                            select_cancel(cancel, tokio::time::sleep(wait.min(rem_after)))
                                .await
                                .map_err(|()| RawHttpError::Cancelled)?;
                            continue;
                        }
                    }
                    return Err(if err.is_timeout() {
                        RawHttpError::Timeout
                    } else {
                        RawHttpError::Connect
                    });
                }
                Ok(Ok((status, retry_after, bytes))) => {
                    let body_str = String::from_utf8_lossy(&bytes);
                    if (200..300).contains(&status) {
                        return serde_json::from_str::<Value>(&body_str)
                            .map_err(|e| RawHttpError::InvalidJson(format!("Invalid JSON response: {e}")));
                    }
                    if attempt < max_retries && Self::is_retryable_status(status) {
                        let wait = self.backoff_delay(attempt, retry_after.as_ref());
                        let rem_after = deadline.saturating_duration_since(Instant::now());
                        if !rem_after.is_zero() {
                            select_cancel(cancel, tokio::time::sleep(wait.min(rem_after)))
                                .await
                                .map_err(|()| RawHttpError::Cancelled)?;
                            continue;
                        }
                    }
                    return Err(RawHttpError::Status {
                        status,
                        body: body_str.into_owned(),
                    });
                }
            }
        }
        unreachable!()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn post_json_raw_sync(
        &self,
        url: &str,
        body: &Value,
        provider: &Provider,
        api_key: &str,
        total_timeout: Duration,
        max_retries: usize,
        cancel: Option<&CancelToken>,
    ) -> Result<Value, RawHttpError> {
        self.rt.block_on(self.send_json_raw_with_retries(
            reqwest::Method::POST,
            url,
            Some(body),
            provider,
            api_key,
            total_timeout,
            max_retries,
            cancel,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    async fn send_json_with_retries(
        &self,
        method: reqwest::Method,
        url: &str,
        body: Option<&Value>,
        provider: &Provider,
        api_key: &str,
        total_timeout: Duration,
        max_retries: usize,
        words: &LlmWords,
    ) -> Result<Value, LlmError> {
        match self
            .send_json_raw_with_retries(
                method,
                url,
                body,
                provider,
                api_key,
                total_timeout,
                max_retries,
                None,
            )
            .await
        {
            Ok(v) => Ok(v),
            Err(RawHttpError::Cancelled) => Err(LlmError::new("cancelled", "cancelled")),
            Err(RawHttpError::Timeout) => Err(LlmError::new(
                "llm_conn",
                words.timeout.replace("{host}", &host_of(&provider.base_url)),
            )),
            Err(RawHttpError::Connect) => Err(LlmError::new(
                "llm_conn",
                words.connect_failed.replace("{host}", &host_of(&provider.base_url)),
            )),
            Err(RawHttpError::InvalidJson(msg)) => Err(LlmError::new("llm_api", msg)),
            Err(RawHttpError::Status { status, body }) => {
                Err(map_http_error(status, &body, provider, api_key))
            }
        }
    }

    /// `llm.check_connection` (짧은 단일 요청, 재시도 없음).
    pub fn check_connection(
        &self,
        provider: &Provider,
        model: &str,
        api_key: &str,
        words: &LlmWords,
    ) -> Result<ConnectionCheck, LlmError> {
        self.check_connection_with_timeout(
            provider,
            model,
            api_key,
            Duration::from_secs(TEST_TIMEOUT_S),
            words,
        )
    }

    pub fn check_connection_with_timeout(
        &self,
        provider: &Provider,
        model: &str,
        api_key: &str,
        timeout: Duration,
        words: &LlmWords,
    ) -> Result<ConnectionCheck, LlmError> {
        let limit_key = if provider.name == "openai" {
            "max_completion_tokens"
        } else {
            "max_tokens"
        };
        let mut req_body = serde_json::Map::new();
        req_body.insert("model".to_string(), json!(model));
        req_body.insert(
            "messages".to_string(),
            json!([{"role": "user", "content": "OK라고만 답하세요."}]),
        );
        req_body.insert(limit_key.to_string(), json!(TEST_MAX_TOKENS));
        if let Some(temp) = provider.temperature {
            req_body.insert("temperature".to_string(), json!(temp));
        }
        let url = Self::endpoint(provider, "chat/completions");
        let t0 = Instant::now();
        let val = self.rt.block_on(self.send_json_with_retries(
            reqwest::Method::POST,
            &url,
            Some(&Value::Object(req_body)),
            provider,
            api_key,
            timeout,
            0,
            words,
        ))?;
        let content = val
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|c| c.first())
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let empty = py_strip(content).is_empty();
        Ok(ConnectionCheck {
            ok: true,
            provider: provider.name.to_string(),
            model: model.to_string(),
            host: host_of(&provider.base_url),
            latency_ms: t0.elapsed().as_millis() as u64,
            empty,
        })
    }

    /// `GET <base_url>/models` (`models/` 접두어 제거·중복 제거·정렬).
    pub fn list_models(
        &self,
        provider: &Provider,
        api_key: &str,
        words: &LlmWords,
    ) -> Result<Vec<String>, LlmError> {
        self.list_models_with_timeout(
            provider,
            api_key,
            Duration::from_secs(TEST_TIMEOUT_S),
            words,
        )
    }

    pub fn list_models_with_timeout(
        &self,
        provider: &Provider,
        api_key: &str,
        timeout: Duration,
        words: &LlmWords,
    ) -> Result<Vec<String>, LlmError> {
        let url = Self::endpoint(provider, "models");
        let val = self.rt.block_on(self.send_json_with_retries(
            reqwest::Method::GET,
            &url,
            None,
            provider,
            api_key,
            timeout,
            1,
            words,
        ))?;
        let mut set = std::collections::BTreeSet::new();
        if let Some(items) = val.get("data").and_then(Value::as_array) {
            for item in items {
                if let Some(id) = item.get("id").and_then(Value::as_str) {
                    let clean = id.strip_prefix("models/").unwrap_or(id);
                    if !clean.is_empty() {
                        set.insert(clean.to_string());
                    }
                }
            }
        }
        Ok(set.into_iter().collect())
    }

    /// `llm.complete_json`: 스키마 + strict 검증 후 실패 시 1회 재요청.
    #[allow(clippy::too_many_arguments)]
    pub fn complete_json<T, F>(
        &self,
        provider: &Provider,
        model: &str,
        api_key: &str,
        system: &str,
        user: &str,
        schema_name: &str,
        schema_val: &Value,
        mut parse_and_validate: F,
        words: &LlmWords,
    ) -> Result<T, LlmError>
    where
        F: FnMut(&str) -> Result<T, String>,
    {
        self.complete_json_with_options(
            provider,
            model,
            api_key,
            system,
            user,
            schema_name,
            schema_val,
            &mut parse_and_validate,
            Duration::from_secs(TIMEOUT_S),
            4,
            words,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn complete_json_with_options<T, F>(
        &self,
        provider: &Provider,
        model: &str,
        api_key: &str,
        system: &str,
        user: &str,
        schema_name: &str,
        schema_val: &Value,
        parse_and_validate: &mut F,
        timeout: Duration,
        max_retries: usize,
        words: &LlmWords,
    ) -> Result<T, LlmError>
    where
        F: FnMut(&str) -> Result<T, String>,
    {
        let common = load_prompt("common");
        let schema_str = serde_json::to_string(schema_val).unwrap_or_default();
        let full_system = format!("{system}\n\n{}\n{schema_str}", common["json_schema"]);
        let mut messages = vec![
            json!({"role": "system", "content": full_system}),
            json!({"role": "user", "content": user}),
        ];
        let url = Self::endpoint(provider, "chat/completions");
        let mut last_error = String::new();

        for _ in 0..2 {
            let mut body = serde_json::Map::new();
            body.insert("model".to_string(), json!(model));
            body.insert("messages".to_string(), json!(messages));
            if let Some(temp) = provider.temperature {
                body.insert("temperature".to_string(), json!(temp));
            }
            if provider.json_schema {
                body.insert(
                    "response_format".to_string(),
                    json!({
                        "type": "json_schema",
                        "json_schema": {
                            "name": schema_name,
                            "strict": true,
                            "schema": schema_val,
                        }
                    }),
                );
            }
            let resp = self.rt.block_on(self.send_json_with_retries(
                reqwest::Method::POST,
                &url,
                Some(&Value::Object(body)),
                provider,
                api_key,
                timeout,
                max_retries,
                words,
            ))?;
            let choices = resp.get("choices").and_then(Value::as_array);
            let Some(first) = choices.and_then(|c| c.first()) else {
                last_error = words.empty_choices.clone();
                continue;
            };
            let text = first
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let extracted = extract_json(text);
            match parse_and_validate(&extracted) {
                Ok(parsed) => return Ok(parsed),
                Err(e) => {
                    last_error = e.clone();
                    messages.push(json!({"role": "assistant", "content": text}));
                    messages.push(json!({
                        "role": "user",
                        "content": common["retry"].replace("{error}", &e),
                    }));
                }
            }
        }

        Err(LlmError::new(
            "llm_invalid",
            words
                .invalid_twice
                .replace("{name}", provider.name)
                .replace("{model}", model)
                .replace("{error}", &last_error),
        ))
    }

    /// `llm.stream_chat`: OpenAI 호환 SSE(`stream: true`) 텍스트 델타 스트리밍.
    pub fn stream_chat<F>(
        &self,
        provider: &Provider,
        model: &str,
        api_key: &str,
        messages: &[ChatMessage],
        on_delta: F,
        words: &LlmWords,
    ) -> Result<(), LlmError>
    where
        F: FnMut(&str),
    {
        self.stream_chat_with_options_cancellable(
            provider,
            model,
            api_key,
            messages,
            on_delta,
            Duration::from_secs(TIMEOUT_S),
            4,
            None,
            words,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stream_chat_cancellable<F>(
        &self,
        provider: &Provider,
        model: &str,
        api_key: &str,
        messages: &[ChatMessage],
        on_delta: F,
        cancel: Option<Arc<CancelToken>>,
        words: &LlmWords,
    ) -> Result<(), LlmError>
    where
        F: FnMut(&str),
    {
        self.stream_chat_with_options_cancellable(
            provider,
            model,
            api_key,
            messages,
            on_delta,
            Duration::from_secs(TIMEOUT_S),
            4,
            cancel,
            words,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stream_chat_with_options<F>(
        &self,
        provider: &Provider,
        model: &str,
        api_key: &str,
        messages: &[ChatMessage],
        on_delta: F,
        timeout: Duration,
        max_retries: usize,
        words: &LlmWords,
    ) -> Result<(), LlmError>
    where
        F: FnMut(&str),
    {
        self.stream_chat_with_options_cancellable(
            provider,
            model,
            api_key,
            messages,
            on_delta,
            timeout,
            max_retries,
            None,
            words,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stream_chat_with_options_cancellable<F>(
        &self,
        provider: &Provider,
        model: &str,
        api_key: &str,
        messages: &[ChatMessage],
        mut on_delta: F,
        timeout: Duration,
        max_retries: usize,
        cancel: Option<Arc<CancelToken>>,
        words: &LlmWords,
    ) -> Result<(), LlmError>
    where
        F: FnMut(&str),
    {
        let mut req_body = serde_json::Map::new();
        req_body.insert("model".to_string(), json!(model));
        req_body.insert("messages".to_string(), json!(messages));
        req_body.insert("stream".to_string(), json!(true));
        if let Some(temp) = provider.temperature {
            req_body.insert("temperature".to_string(), json!(temp));
        }
        let body_val = Value::Object(req_body);
        let url = Self::endpoint(provider, "chat/completions");
        let cancel_ref = cancel.as_deref();

        self.rt.block_on(async {
            let deadline = Instant::now() + timeout;
            let mut resp_opt = None;
            for attempt in 0..=max_retries {
                if cancel_ref.is_some_and(CancelToken::is_cancelled) {
                    return Err(LlmError::new("cancelled", "cancelled"));
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(LlmError::new(
                        "llm_conn",
                        words.timeout.replace("{host}", &host_of(&provider.base_url)),
                    ));
                }
                let req = self
                    .client_for(provider)
                    .post(&url)
                    .header(AUTHORIZATION, Self::bearer(api_key))
                    .header(CONTENT_TYPE, "application/json")
                    .timeout(remaining)
                    .json(&body_val);
                let resp = match select_cancel(cancel_ref, req.send()).await {
                    Err(()) => return Err(LlmError::new("cancelled", "cancelled")),
                    Ok(Ok(r)) => r,
                    Ok(Err(e)) => {
                        if attempt < max_retries && !e.is_builder() {
                            let wait = self.backoff_delay(attempt, None);
                            let rem = deadline.saturating_duration_since(Instant::now());
                            if !rem.is_zero() {
                                select_cancel(cancel_ref, tokio::time::sleep(wait.min(rem)))
                                    .await
                                    .map_err(|()| LlmError::new("cancelled", "cancelled"))?;
                                continue;
                            }
                        }
                        return Err(Self::map_reqwest_error(&e, provider, words));
                    }
                };
                let status = resp.status().as_u16();
                if (200..300).contains(&status) {
                    resp_opt = Some(resp);
                    break;
                }
                let retry_after = resp.headers().get(RETRY_AFTER).cloned();
                let bytes = select_cancel(cancel_ref, resp.bytes())
                    .await
                    .map_err(|()| LlmError::new("cancelled", "cancelled"))?
                    .unwrap_or_default();
                if attempt < max_retries && Self::is_retryable_status(status) {
                    let wait = self.backoff_delay(attempt, retry_after.as_ref());
                    let rem = deadline.saturating_duration_since(Instant::now());
                    if !rem.is_zero() {
                        select_cancel(cancel_ref, tokio::time::sleep(wait.min(rem)))
                            .await
                            .map_err(|()| LlmError::new("cancelled", "cancelled"))?;
                        continue;
                    }
                }
                let body_str = String::from_utf8_lossy(&bytes);
                return Err(map_http_error(status, &body_str, provider, api_key));
            }

            let resp = resp_opt.expect("stream response");
            let mut stream = resp.bytes_stream();
            let mut buf: Vec<u8> = Vec::new();
            while let Some(chunk_res) = {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(LlmError::new(
                        "llm_conn",
                        words.timeout.replace("{host}", &host_of(&provider.base_url)),
                    ));
                }
                match select_cancel(cancel_ref, tokio::time::timeout(remaining, stream.next())).await {
                    Err(()) => return Err(LlmError::new("cancelled", "cancelled")),
                    Ok(Err(_)) => {
                        return Err(LlmError::new(
                            "llm_conn",
                            words.timeout.replace("{host}", &host_of(&provider.base_url)),
                        ));
                    }
                    Ok(Ok(item)) => item,
                }
            } {
                let chunk = chunk_res.map_err(|e| Self::map_reqwest_error(&e, provider, words))?;
                buf.extend_from_slice(&chunk);
                while let Some(nl_pos) = buf.iter().position(|&b| b == b'\n') {
                    let line_bytes: Vec<u8> = buf.drain(..=nl_pos).collect();
                    let line = String::from_utf8_lossy(&line_bytes);
                    if process_sse_line(&line, &mut on_delta) {
                        return Ok(());
                    }
                }
            }
            if !buf.is_empty() {
                let line = String::from_utf8_lossy(&buf);
                let _ = process_sse_line(&line, &mut on_delta);
            }
            Ok(())
        })
    }
}
