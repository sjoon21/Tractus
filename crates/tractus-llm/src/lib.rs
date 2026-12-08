//! Tractus OpenAI 호환 HTTP/SSE LLM 클라이언트 및 요약·회의록·노트 완성·교정 워크플로.

pub mod client;
pub mod models_download;
pub mod provider;
pub mod workflows;

pub use client::{CancelToken, ChatMessage, ConnectionCheck, LlmClient};
pub use provider::{
    dotenv_value, extract_hint_and_code, extract_json, find_provider, host_of,
    is_auth_error_body, is_local_only, is_loopback, map_http_error, normalize_base_url,
    resolve_all_env, resolve_env_layers, resolve_provider, safe_hint, LlmError, LlmWords,
    Provider, PROVIDER_NAMES,
};
