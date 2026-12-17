use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::LazyLock;
use tractus_core::pytext::{is_py_space, py_collapse_ws, py_strip};

pub const TEMPERATURE: f64 = 0.2;
pub const TIMEOUT_S: u64 = 300;
pub const TEST_TIMEOUT_S: u64 = 30;
pub const TEST_MAX_TOKENS: u32 = 256;
pub(crate) const PLAN_LIMIT: &str = "usage_limit_exceeded";
pub const HINT_MAX: usize = 200;
const LOOPBACK_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "::1"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmWords {
    pub choose_provider: String,
    pub unknown_provider: String,
    pub bad_base_url: String,
    pub url_userinfo: String,
    pub base_url_required: String,
    pub local_only_denied: String,
    pub missing_env_var: String,
    pub model_required: String,
    pub timeout: String,
    pub connect_failed: String,
    pub empty_choices: String,
    pub invalid_twice: String,
}

impl LlmWords {
    pub fn korean() -> Self {
        Self {
            choose_provider: "AI 공급자를 지정하세요: --provider 또는 TRACTUS_LLM_PROVIDER ({choices})".to_string(),
            unknown_provider: "알 수 없는 AI 공급자 {name}. 가능한 값: {choices}".to_string(),
            bad_base_url: "공급자 주소가 올바르지 않습니다. http:// 또는 https://로 시작하는 주소를 입력하세요 ({var})".to_string(),
            url_userinfo: "공급자 주소에 사용자 이름이나 비밀번호를 넣을 수 없습니다. API 키는 따로 입력하세요".to_string(),
            base_url_required: "공급자 주소가 필요합니다 (AI 공급자: {name}). TRACTUS_LLM_BASE_URL로 지정하세요".to_string(),
            local_only_denied: "로컬 전용 모드(TRACTUS_LOCAL_ONLY)에서는 외부 AI 공급자({name})를 쓸 수 없습니다".to_string(),
            missing_env_var: "{var}가 없습니다. .env.local에 넣거나 환경변수로 지정하세요".to_string(),
            model_required: "기본 AI 모델이 없습니다 (AI 공급자: {name}). --model 또는 TRACTUS_LLM_MODEL로 AI 모델 ID를 지정하세요".to_string(),
            timeout: "{host}에 시간이 너무 오래 걸렸습니다".to_string(),
            connect_failed: "{host}에 연결하지 못했습니다".to_string(),
            empty_choices: "빈 응답 (choices 없음)".to_string(),
            invalid_twice: "{name}/{model} 응답이 2회 연속 검증에 실패했습니다: {error}".to_string(),
        }
    }

    pub fn english() -> Self {
        Self {
            choose_provider: "Choose an AI provider: --provider or TRACTUS_LLM_PROVIDER ({choices})".to_string(),
            unknown_provider: "Unknown AI provider {name}. Valid values: {choices}".to_string(),
            bad_base_url: "The provider URL isn’t valid. Enter a URL that starts with http:// or https:// ({var})".to_string(),
            url_userinfo: "The provider URL can’t include a user name or password. Enter the API key separately".to_string(),
            base_url_required: "A provider URL is required (AI provider: {name}). Set it with TRACTUS_LLM_BASE_URL".to_string(),
            local_only_denied: "Local-only mode (TRACTUS_LOCAL_ONLY) doesn’t allow external AI providers ({name})".to_string(),
            missing_env_var: "{var} is missing. Add it to .env.local or set it as an environment variable".to_string(),
            model_required: "No default AI model (AI provider: {name}). Set an AI model ID with --model or TRACTUS_LLM_MODEL".to_string(),
            timeout: "{host} took too long to respond".to_string(),
            connect_failed: "Couldn’t connect to {host}".to_string(),
            empty_choices: "Empty response (no choices)".to_string(),
            invalid_twice: "The {name}/{model} response failed validation twice in a row: {error}".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmError {
    pub code: &'static str,
    pub message: String,
}

impl LlmError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for LlmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LlmError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyRule {
    Required,
    Optional,
    UnlessLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderGroup {
    Key,
    Account,
    Local,
    Server,
    Cli,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wire {
    #[default]
    Chat,
    Ollama,
    Responses,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ProviderSpec {
    pub id: String,
    pub group: ProviderGroup,
    pub base_url: String,
    pub key_env: Option<String>,
    pub key: KeyRule,
    pub model: Option<String>,
    json_schema: bool,
    temperature: bool,
    #[serde(default)]
    wire: Wire,
}

impl ProviderSpec {
    pub fn env_prefix(&self) -> Option<&str> {
        if self.group == ProviderGroup::Server {
            return None;
        }
        self.key_env.as_deref()?.strip_suffix("_API_KEY")
    }

    pub fn needs_key(&self, base_url: &str) -> bool {
        match self.key {
            KeyRule::Required => true,
            KeyRule::Optional => false,
            KeyRule::UnlessLocal => !is_loopback(base_url),
        }
    }
}

static PROVIDERS: LazyLock<Vec<ProviderSpec>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/providers.json")).expect("valid provider table")
});

pub fn provider_specs() -> &'static [ProviderSpec] {
    &PROVIDERS
}

pub fn provider_spec(id: &str) -> Option<&'static ProviderSpec> {
    PROVIDERS.iter().find(|p| p.id == id)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Provider {
    pub name: &'static str,
    pub base_url: String,
    pub json_schema: bool,
    pub temperature: Option<f64>,
    pub wire: Wire,
}

pub fn find_provider(name: &str) -> Option<Provider> {
    provider_spec(name).map(|p| Provider {
        name: &p.id,
        base_url: p.base_url.clone(),
        json_schema: p.json_schema,
        temperature: p.temperature.then_some(TEMPERATURE),
        wire: p.wire,
    })
}

fn provider_choices() -> String {
    PROVIDERS.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ParsedUrl {
    Ok {
        host: String,
        port: Option<u16>,
    },
    HasUserInfo,
    Invalid,
}

fn split_host_port(hostport: &str) -> Option<(String, Option<u16>)> {
    let (host, port_str) = if let Some(r) = hostport.strip_prefix('[') {
        let (h, after) = r.split_once(']')?;
        let port = if after.is_empty() {
            None
        } else {
            Some(after.strip_prefix(':')?)
        };
        (h, port)
    } else {
        match hostport.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (hostport, None),
        }
    };
    if host.is_empty() {
        return None;
    }
    let port = match port_str {
        None => None,
        Some("") => return None,
        Some(p) if p.bytes().all(|b| b.is_ascii_digit()) => Some(p.parse::<u16>().ok()?),
        Some(_) => return None,
    };
    Some((host.to_string(), port))
}

fn parse_authority_url(raw: &str) -> ParsedUrl {
    let trimmed = py_strip(raw);
    if trimmed
        .chars()
        .any(|c| is_py_space(c) || c.is_control() || c == '\\')
    {
        return ParsedUrl::Invalid;
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("http://") {
        r
    } else if let Some(r) = lower.strip_prefix("https://") {
        r
    } else {
        return ParsedUrl::Invalid;
    };
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    if auth.contains('@') {
        return ParsedUrl::HasUserInfo;
    }
    match split_host_port(auth) {
        Some((host, port)) => ParsedUrl::Ok { host, port },
        None => ParsedUrl::Invalid,
    }
}

pub fn host_of(url: &str) -> String {
    let lower = py_strip(url).to_ascii_lowercase();
    let Some((_, rest)) = lower.split_once("://") else {
        return String::new();
    };
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = auth.rsplit_once('@').map_or(auth, |(_, hp)| hp);
    match split_host_port(hostport) {
        Some((host, port)) => {
            let fmt_host = if host.contains(':') {
                format!("[{host}]")
            } else {
                host
            };
            match port {
                Some(p) => format!("{fmt_host}:{p}"),
                None => fmt_host,
            }
        }
        None => String::new(),
    }
}

pub fn is_loopback(url: &str) -> bool {
    match parse_authority_url(url) {
        ParsedUrl::Ok { host, .. } => LOOPBACK_HOSTS.contains(&host.as_str()),
        ParsedUrl::HasUserInfo | ParsedUrl::Invalid => false,
    }
}

pub fn normalize_base_url(raw: &str, var: &str, words: &LlmWords) -> Result<String, LlmError> {
    let trimmed = py_strip(raw);
    match parse_authority_url(trimmed) {
        ParsedUrl::Ok { .. } => Ok(trimmed.trim_end_matches('/').to_string()),
        ParsedUrl::HasUserInfo => Err(LlmError::new("llm_config", words.url_userinfo.clone())),
        ParsedUrl::Invalid => Err(LlmError::new(
            "llm_config",
            words.bad_base_url.replace("{var}", var),
        )),
    }
}

pub fn is_local_only(env_val: Option<&str>) -> bool {
    let val = env_val.map(|s| py_strip(s).to_ascii_lowercase()).unwrap_or_default();
    !matches!(val.as_str(), "" | "0" | "false" | "no" | "off")
}

fn valid_env_key(k: &str) -> bool {
    let mut b = k.bytes();
    let Some(first) = b.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && b.all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn parse_dotenv_line(line: &str) -> Option<(&str, String)> {
    let line = line.trim_start();
    let line = line.strip_prefix("export ").map(str::trim_start).unwrap_or(line);
    let (k, v) = line.split_once('=')?;
    let key = k.trim_end();
    if !valid_env_key(key) {
        return None;
    }
    let v = v.trim();
    let q = v.chars().next().filter(|c| matches!(c, '"' | '\''));
    let v = match q {
        Some(c) if v.len() >= 2 && v.ends_with(c) => &v[1..v.len() - 1],
        _ if v.starts_with('#') => "",
        _ => v
            .split_once(" #")
            .or_else(|| v.split_once("\t#"))
            .map_or(v, |(a, _)| a)
            .trim_end(),
    };
    Some((key, v.to_string()))
}

pub fn dotenv_value(text: &str, key: &str) -> Option<String> {
    text.lines().rev().find_map(|line| {
        let (k, val) = parse_dotenv_line(line)?;
        (k == key).then_some(val)
    })
}

pub fn resolve_all_env(dirs: &[&Path]) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for dir in dirs.iter().rev() {
        for fname in [".env", ".env.local"] {
            if let Ok(content) = std::fs::read_to_string(dir.join(fname)) {
                for line in content.lines() {
                    if let Some((k, v)) = parse_dotenv_line(line) {
                        if !v.is_empty() {
                            map.insert(k.to_string(), v);
                        }
                    }
                }
            }
        }
    }
    for (k, v) in std::env::vars() {
        if !v.is_empty() {
            map.insert(k, v);
        }
    }
    map
}

static TRACKED_ENV_KEYS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let mut keys: Vec<String> = ["PROVIDER", "BASE_URL", "MODEL", "API_KEY"]
        .iter()
        .map(|k| format!("TRACTUS_LLM_{k}"))
        .collect();
    keys.push("TRACTUS_LOCAL_ONLY".to_string());
    keys.extend(PROVIDERS.iter().filter(|p| p.group == ProviderGroup::Account).filter_map(|p| p.key_env.clone()));
    for prefix in PROVIDERS.iter().filter_map(ProviderSpec::env_prefix) {
        keys.extend(["API_KEY", "BASE_URL", "MODEL"].map(|k| format!("{prefix}_{k}")));
    }
    keys
});

pub fn resolve_env_layers(
    overrides: &[(String, String)],
    dirs: &[&Path],
    process_env: impl Fn(&str) -> Option<String>,
) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for dir in dirs.iter().rev() {
        for fname in [".env", ".env.local"] {
            if let Ok(content) = std::fs::read_to_string(dir.join(fname)) {
                for key in TRACKED_ENV_KEYS.iter() {
                    if let Some(val) = dotenv_value(&content, key).filter(|v| !v.is_empty()) {
                        map.insert(key.to_string(), val);
                    }
                }
            }
        }
    }
    for key in TRACKED_ENV_KEYS.iter() {
        if let Some(val) = process_env(key).filter(|v| !v.is_empty()) {
            map.insert(key.to_string(), val);
        }
    }
    for (k, v) in overrides {
        if !v.is_empty() {
            map.insert(k.clone(), v.clone());
        }
    }
    map
}

pub fn resolve_provider(
    name: Option<&str>,
    model: Option<&str>,
    need_model: bool,
    env: impl Fn(&str) -> Option<String>,
    words: &LlmWords,
) -> Result<(Provider, String, String), LlmError> {
    let selected = env("TRACTUS_LLM_PROVIDER").filter(|s| !s.is_empty());
    let chosen_name = name
        .filter(|s| !s.is_empty())
        .or(selected.as_deref())
        .ok_or_else(|| {
            LlmError::new(
                "llm_config",
                words
                    .choose_provider
                    .replace("{choices}", &provider_choices()),
            )
        })?;
    let (spec, mut provider) = provider_spec(chosen_name)
        .zip(find_provider(chosen_name))
        .ok_or_else(|| {
            LlmError::new(
                "llm_config",
                words
                    .unknown_provider
                    .replace("{name}", &format!("'{chosen_name}'"))
                    .replace("{choices}", &provider_choices()),
            )
        })?;
    let pre = spec.env_prefix();
    let use_global =
        chosen_name == "custom" || selected.as_deref().is_none_or(|s| s == chosen_name);
    let get_pair = |global_var: &str, suffix: &str| -> (String, String) {
        let g = if use_global {
            env(global_var)
                .map(|s| py_strip(&s).to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let s = match pre {
            Some(p) => env(&format!("{p}_{suffix}"))
                .map(|v| py_strip(&v).to_string())
                .unwrap_or_default(),
            None => String::new(),
        };
        (g, s)
    };
    let (g_base, s_base) = get_pair("TRACTUS_LLM_BASE_URL", "BASE_URL");
    if !g_base.is_empty() || !s_base.is_empty() {
        let (raw, var_owned);
        let var = if !g_base.is_empty() {
            raw = g_base.as_str();
            "TRACTUS_LLM_BASE_URL"
        } else {
            raw = s_base.as_str();
            var_owned = format!("{}_BASE_URL", pre.unwrap_or(""));
            var_owned.as_str()
        };
        provider.base_url = normalize_base_url(raw, var, words)?;
    } else if provider.base_url.is_empty() {
        return Err(LlmError::new(
            "llm_config",
            words.base_url_required.replace("{name}", chosen_name),
        ));
    }

    let local_only = is_local_only(env("TRACTUS_LOCAL_ONLY").as_deref());
    if local_only && !is_loopback(&provider.base_url) {
        return Err(LlmError::new(
            "llm_local_only",
            words.local_only_denied.replace("{name}", chosen_name),
        ));
    }

    let api_key = match spec.key_env.as_deref() {
        Some(var) => {
            let val = env(var).unwrap_or_default();
            if val.is_empty() && spec.needs_key(&provider.base_url) {
                return Err(LlmError::new(
                    "llm_config",
                    words.missing_env_var.replace("{var}", var),
                ));
            }
            val
        }
        None => String::new(),
    };

    let (g_model, s_model) = get_pair("TRACTUS_LLM_MODEL", "MODEL");
    let resolved_model = model
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| (!g_model.is_empty()).then_some(g_model))
        .or_else(|| (!s_model.is_empty()).then_some(s_model))
        .or_else(|| spec.model.clone());

    let final_model = match resolved_model {
        Some(m) => m,
        None if need_model => {
            return Err(LlmError::new(
                "llm_config",
                words.model_required.replace("{name}", chosen_name),
            ));
        }
        None => String::new(),
    };

    if local_only && is_cloud_model(&provider, &final_model) {
        return Err(LlmError::new("llm_local_only", words.local_only_denied.replace("{name}", &final_model)));
    }

    Ok((provider, final_model, api_key))
}

fn is_cloud_model(provider: &Provider, model: &str) -> bool {
    provider.wire == Wire::Ollama && (model.ends_with(":cloud") || model.ends_with("-cloud"))
}

static CONTEXT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)context.{0,20}(length|window|size)|too (long|many tokens)|maximum.{0,20}(context|tokens)|prompt is too long",
    )
    .expect("valid regex")
});
static BUSY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)UNAVAILABLE|overloaded|high demand").expect("valid regex"));
static AUTH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:no auth available|auth_unavailable|authentication_error|invalid_api_key|invalid api key|authentication failed)\b",
    )
    .expect("valid regex")
});
static SECRET_KV_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(\b(?:(?:refresh|access|id|session|auth|oauth)[\s_-]*token|api[\s_-]*key|secret[\s_-]*key|client[\s_-]*secret)["']?\s*[:=]\s*["']?|\bbearer\s+["']?)([^\s,;&"'\}\])]+)"#,
    )
    .expect("valid regex")
});
static LONG_TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z0-9_.\-]{24,}").expect("valid regex"));
static MODEL_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9]+(?:[-._][a-z0-9]+)+$").expect("valid regex"));
static FENCE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)```(?:json)?\s*(.*?)\s*```").expect("valid regex"));

const AUTH_CODES: &[&str] = &[
    "auth_unavailable",
    "authentication_error",
    "invalid_api_key",
    "unauthenticated",
];

fn is_model_id_token(token: &str) -> bool {
    !token.starts_with("sk-")
        && MODEL_ID_RE.is_match(token)
        && token.split(['-', '.', '_']).all(|p| p.len() <= 16)
}

fn mask_literal(haystack: &str, needle: &str) -> String {
    if needle.is_empty() {
        return haystack.to_string();
    }
    let mut out = String::with_capacity(haystack.len());
    let mut i = 0;
    while i < haystack.len() {
        if haystack[i..].starts_with(needle) {
            out.push_str("***");
            i += needle.len();
        } else if let Some(ch) = haystack[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

pub fn safe_hint(text: &str, key: &str) -> String {
    let collapsed = py_collapse_ws(text);
    let s = mask_literal(&collapsed, key);
    let kv_masked = SECRET_KV_RE.replace_all(&s, "${1}***");
    let masked = LONG_TOKEN_RE.replace_all(&kv_masked, |caps: &regex::Captures| {
        let tok = &caps[0];
        if is_model_id_token(tok) {
            tok.to_string()
        } else {
            "***".to_string()
        }
    });
    masked.chars().take(HINT_MAX).collect()
}

fn extract_error_fields(body_str: &str) -> (String, Option<String>, Option<String>) {
    if let Ok(mut val) = serde_json::from_str::<Value>(body_str) {
        if let Some(arr) = val.as_array() {
            if let Some(first) = arr.first() {
                val = first.clone();
            }
        }
        if let Some(inner) = val.as_object().and_then(|o| o.get("error")).filter(|v| v.is_object() || v.is_string()) {
            val = inner.clone();
        }
        if let Some(msg) = val.as_str().or_else(|| val.get("detail").and_then(Value::as_str)) {
            return (msg.to_string(), None, None);
        }
        if let Some(obj) = val.as_object() {
            let code = obj.get("code").and_then(Value::as_str).map(String::from);
            let err_type = obj.get("type").and_then(Value::as_str).map(String::from);
            let msg = obj
                .get("message")
                .and_then(|v| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Null => None,
                    other => Some(other.to_string()),
                })
                .unwrap_or_default();
            return (msg, code, err_type);
        }
    }
    (body_str.to_string(), None, None)
}

pub fn extract_hint_and_code(body_str: &str) -> (String, Option<String>) {
    let (msg, code, _) = extract_error_fields(body_str);
    (msg, code)
}

fn is_auth_fields(code: Option<&str>, err_type: Option<&str>, raw_msg: &str) -> bool {
    [code, err_type]
        .into_iter()
        .flatten()
        .any(|c| AUTH_CODES.iter().any(|k| c.eq_ignore_ascii_case(k)))
        || AUTH_RE.is_match(raw_msg)
}

pub fn is_auth_error_body(body_str: &str) -> bool {
    let (raw_msg, code, err_type) = extract_error_fields(body_str);
    is_auth_fields(code.as_deref(), err_type.as_deref(), &raw_msg)
}

pub fn map_http_error(
    status: u16,
    body_str: &str,
    provider: &Provider,
    api_key: &str,
) -> LlmError {
    let host = host_of(&provider.base_url);
    if provider.wire == Wire::Responses {
        let code = match status {
            429 if body_str.contains(PLAN_LIMIT) => Some("chatgpt_limit"),
            401 => Some("chatgpt_signin"),
            403 => Some("chatgpt_denied"),
            _ => None,
        };
        if let Some(code) = code {
            return LlmError::new(code, format!("{host} HTTP {status}"));
        }
    }
    if matches!(status, 401 | 403) {
        return LlmError::new("llm_auth", format!("{host} HTTP {status}"));
    }
    let (raw_msg, err_code, err_type) = extract_error_fields(body_str);
    let body = safe_hint(&raw_msg, api_key);
    let detail = if body.is_empty() {
        format!("{host} HTTP {status}")
    } else {
        format!("{host} HTTP {status}: {body}")
    };
    if is_auth_fields(err_code.as_deref(), err_type.as_deref(), &raw_msg) {
        return LlmError::new("llm_auth", detail);
    }
    if status == 429 {
        return LlmError::new("llm_rate", detail);
    }
    if matches!(status, 503 | 529) || (status >= 500 && BUSY_RE.is_match(&body)) {
        return LlmError::new("llm_busy", detail);
    }
    if status == 404 || err_code.as_deref() == Some("model_not_found") {
        return LlmError::new("llm_model", detail);
    }
    if err_code.as_deref() == Some("context_length_exceeded")
        || (matches!(status, 400 | 413) && CONTEXT_RE.is_match(&body))
    {
        return LlmError::new("llm_context", detail);
    }
    LlmError::new("llm_api", detail)
}

pub fn extract_json(text: &str) -> String {
    if let Some(caps) = FENCE_RE.captures(text) {
        if let Some(m) = caps.get(1) {
            return m.as_str().to_string();
        }
    }
    py_strip(text).to_string()
}
