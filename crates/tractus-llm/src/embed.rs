//! Upstage `solar-embedding-2` 임베딩 클라이언트 및 선택 규칙 (`src/tractus/embed.py` 1:1 이식).

use crate::client::{CancelToken, LlmClient, RawHttpError};
use crate::provider::{
    find_provider, host_of, is_local_only, is_loopback, normalize_base_url, LlmError, LlmWords,
    Provider,
};
use serde_json::{json, Value};
use std::time::Duration;
use tractus_core::pytext::py_strip;

pub const UPSTAGE_MODEL_ID: &str = "upstage/solar-embedding-2/1024";
pub const UPSTAGE_QUERY: &str = "solar-embedding-2-query";
pub const UPSTAGE_PASSAGE: &str = "solar-embedding-2-passage";
pub const UPSTAGE_BATCH: usize = 100;
pub const UPSTAGE_MAX_CHARS: usize = 3500;
pub const UPSTAGE_DIM: usize = 1024;
pub const UPSTAGE_TIMEOUT_S: u64 = 60;
pub const LOCAL_EMBED_MODEL_ID: &str =
    "mlx-community/Qwen3-Embedding-0.6B-8bit@407ad232/8bit/1024/Given a web search q";
pub const LOCAL_EMBED_DIR: &str = "qwen3-embedding-0.6b-8bit";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbedWords {
    pub request_failed: String,
    pub bad_response: String,
    pub local_only: String,
}

impl EmbedWords {
    pub fn korean() -> Self {
        Self {
            request_failed: "Upstage 임베딩 호출 실패 ({host} {detail})".to_string(),
            bad_response: "Upstage 임베딩 응답이 맞지 않습니다 (기대: {n}개 x {dim}차원)"
                .to_string(),
            local_only: "로컬 전용 모드(TRACTUS_LOCAL_ONLY)에서는 Upstage를 쓸 수 없습니다"
                .to_string(),
        }
    }

    pub fn english() -> Self {
        Self {
            request_failed: "Upstage smart search request failed ({host} {detail})".to_string(),
            bad_response:
                "Unexpected Upstage smart search response (expected {n} x {dim} dimensions)"
                    .to_string(),
            local_only: "Upstage isn’t available in local-only mode (TRACTUS_LOCAL_ONLY)"
                .to_string(),
        }
    }
}

pub fn embed_mode(env_fn: impl Fn(&str) -> Option<String>) -> &'static str {
    let val = env_fn("TRACTUS_EMBED").unwrap_or_default();
    if py_strip(&val).to_ascii_lowercase() == "upstage" {
        "upstage"
    } else {
        "local"
    }
}

#[derive(Debug, Clone)]
pub struct UpstageEmbedConfig {
    pub provider: Provider,
    pub api_key: String,
}

/// `UPSTAGE_BASE_URL` · `UPSTAGE_API_KEY` · `TRACTUS_LOCAL_ONLY`만으로 Upstage 임베더 설정을 해석한다.
/// 전역 `TRACTUS_LLM_BASE_URL`은 절대 읽지 않는다.
pub fn resolve_upstage_embedder(
    env_fn: impl Fn(&str) -> Option<String>,
    words: &EmbedWords,
    llm_words: &LlmWords,
) -> Result<Option<UpstageEmbedConfig>, String> {
    let mut provider = find_provider("upstage").expect("builtin upstage provider");
    if let Some(raw_base) = env_fn("UPSTAGE_BASE_URL") {
        let trimmed = py_strip(&raw_base);
        if !trimmed.is_empty() {
            provider.base_url = normalize_base_url(trimmed, "UPSTAGE_BASE_URL", llm_words)
                .map_err(|e| e.message)?;
        }
    }
    if is_local_only(env_fn("TRACTUS_LOCAL_ONLY").as_deref()) && !is_loopback(&provider.base_url) {
        return Err(words.local_only.clone());
    }
    let key = env_fn("UPSTAGE_API_KEY").unwrap_or_default();
    if key.is_empty() {
        return Ok(None);
    }
    Ok(Some(UpstageEmbedConfig {
        provider,
        api_key: key,
    }))
}

#[derive(Clone)]
pub struct UpstageEmbedder {
    client: LlmClient,
    provider: Provider,
    api_key: String,
    words: EmbedWords,
    timeout: Duration,
    max_retries: usize,
}

impl UpstageEmbedder {
    pub fn new(client: LlmClient, config: UpstageEmbedConfig, words: EmbedWords) -> Self {
        Self {
            client,
            provider: config.provider,
            api_key: config.api_key,
            words,
            timeout: Duration::from_secs(UPSTAGE_TIMEOUT_S),
            max_retries: 2,
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_retries(mut self, max_retries: usize) -> Self {
        self.max_retries = max_retries;
        self
    }

    pub fn model_id(&self) -> &'static str {
        UPSTAGE_MODEL_ID
    }

    pub fn dim(&self) -> usize {
        UPSTAGE_DIM
    }

    pub fn provider(&self) -> &Provider {
        &self.provider
    }

    fn map_raw_error(&self, err: RawHttpError) -> LlmError {
        if matches!(err, RawHttpError::Cancelled) {
            return LlmError::new("cancelled", "cancelled");
        }
        // 오류 본문·입력 문장·API 키가 절대 남지 않도록 호스트와 상태/유형만 남긴다
        let detail = match err {
            RawHttpError::Status { status, .. } => format!("HTTP {status}"),
            RawHttpError::Timeout => "APITimeoutError".to_string(),
            RawHttpError::Connect | RawHttpError::InvalidJson(_) => "APIConnectionError".to_string(),
            RawHttpError::Cancelled => unreachable!(),
        };
        let host = host_of(&self.provider.base_url);
        let msg = self
            .words
            .request_failed
            .replace("{host}", &host)
            .replace("{detail}", &detail);
        LlmError::new("embed_failed", msg)
    }

    pub fn embed(
        &self,
        texts: &[&str],
        is_query: bool,
        cancel: Option<&CancelToken>,
    ) -> Result<Vec<Vec<f32>>, LlmError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let model = if is_query {
            UPSTAGE_QUERY
        } else {
            UPSTAGE_PASSAGE
        };
        let url = format!(
            "{}/embeddings",
            self.provider.base_url.trim_end_matches('/')
        );
        let mut out = Vec::with_capacity(texts.len());
        for chunk in texts.chunks(UPSTAGE_BATCH) {
            let inputs: Vec<String> = chunk
                .iter()
                .map(|t| {
                    let s: String = t.chars().take(UPSTAGE_MAX_CHARS).collect();
                    if s.is_empty() {
                        " ".to_string()
                    } else {
                        s
                    }
                })
                .collect();
            let body = json!({
                "model": model,
                "input": inputs,
                "encoding_format": "float",
            });
            let val = self
                .client
                .post_json_raw_sync(
                    &url,
                    &body,
                    &self.provider,
                    &self.api_key,
                    self.timeout,
                    self.max_retries,
                    cancel,
                )
                .map_err(|e| self.map_raw_error(e))?;

            let mut parsed: Vec<(usize, Vec<f32>)> = Vec::with_capacity(chunk.len());
            let items = val
                .get("data")
                .and_then(Value::as_array)
                .ok_or_else(|| self.bad_response_err(chunk.len()))?;
            for item in items {
                let idx = item
                    .get("index")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize)
                    .ok_or_else(|| self.bad_response_err(chunk.len()))?;
                let emb_arr = item
                    .get("embedding")
                    .and_then(Value::as_array)
                    .ok_or_else(|| self.bad_response_err(chunk.len()))?;
                if emb_arr.len() != UPSTAGE_DIM {
                    return Err(self.bad_response_err(chunk.len()));
                }
                let mut vec = Vec::with_capacity(UPSTAGE_DIM);
                for x in emb_arr {
                    let Some(f) = x.as_f64() else {
                        return Err(self.bad_response_err(chunk.len()));
                    };
                    vec.push(f as f32);
                }
                parsed.push((idx, vec));
            }
            if parsed.len() != chunk.len() {
                return Err(self.bad_response_err(chunk.len()));
            }
            parsed.sort_by_key(|(idx, _)| *idx);
            for (expected_idx, (got_idx, vec)) in parsed.into_iter().enumerate() {
                if got_idx != expected_idx {
                    return Err(self.bad_response_err(chunk.len()));
                }
                out.push(vec);
            }
        }
        Ok(out)
    }

    fn bad_response_err(&self, n: usize) -> LlmError {
        let msg = self
            .words
            .bad_response
            .replace("{n}", &n.to_string())
            .replace("{dim}", &UPSTAGE_DIM.to_string());
        LlmError::new("embed_bad_response", msg)
    }
}
