use crate::i18n::{t, tv};
use crate::{ask, AppState, BusyGuard, Settings};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use tauri::State;

const PROVIDER_ENV: &str = "TRACTUS_LLM_PROVIDER";
const BASE_URL_ENV: &str = "TRACTUS_LLM_BASE_URL";
const MODEL_ENV: &str = "TRACTUS_LLM_MODEL";
const PROVIDERS: [(&str, &str, &str); 5] = [
    ("upstage", "UPSTAGE_API_KEY", "https://api.upstage.ai/v1"),
    ("openai", "OPENAI_API_KEY", "https://api.openai.com/v1"),
    ("claude", "ANTHROPIC_API_KEY", "https://api.anthropic.com/v1"),
    ("gemini", "GEMINI_API_KEY", "https://generativelanguage.googleapis.com/v1beta/openai"),
    ("custom", "TRACTUS_LLM_API_KEY", ""),
];
pub const DEFAULT_PROVIDER: &str = "upstage";
const MIN_LEN: usize = 5;
const MAX_LEN: usize = 200;
const MODEL_MAX: usize = 200;
const TEST_TARGET: &str = "<llm-test>";

pub fn is_provider(id: &str) -> bool {
    PROVIDERS.iter().any(|(p, ..)| *p == id)
}

pub fn provider_ids() -> impl Iterator<Item = &'static str> {
    PROVIDERS.iter().map(|(p, ..)| *p)
}

pub fn canonical(id: &str) -> Option<&'static str> {
    PROVIDERS.iter().find(|(p, ..)| *p == id).map(|(p, ..)| *p)
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub base_url: String,
    pub model: String,
}

pub fn usable(provider: &str, base_url: &str, key_saved: bool) -> bool {
    key_saved || (provider == "custom" && is_loopback(base_url))
}

pub fn migrate_llm(v: &mut Value) {
    let Some(obj) = v.as_object_mut() else { return };
    let old = ["llm_provider", "llm_base_url", "llm_model"].map(|k| obj.remove(k).and_then(|x| x.as_str().map(String::from)));
    if obj.contains_key("llm_profiles") || obj.contains_key("llm_default") {
        return;
    }
    let [Some(provider), base, model] = old else { return };
    let Some(provider) = canonical(&provider) else { return };
    obj.insert("llm_default".into(), provider.into());
    let (base_url, model) = (base.unwrap_or_default(), model.unwrap_or_default());
    if !base_url.is_empty() || !model.is_empty() {
        obj.insert("llm_profiles".into(), serde_json::json!({ provider: { "base_url": base_url, "model": model } }));
    }
}

fn key_env(provider: &str) -> Option<&'static str> {
    PROVIDERS.iter().find(|(p, ..)| *p == provider).map(|(_, e, _)| *e)
}

pub fn default_url(provider: &str) -> Option<&'static str> {
    PROVIDERS.iter().find(|(p, ..)| *p == provider).map(|(.., u)| *u).filter(|u| !u.is_empty())
}

fn default_model(provider: &str) -> Option<&'static str> {
    match provider {
        "upstage" => Some("solar-pro4"),
        "claude" => Some("claude-sonnet-5-5"),
        "gemini" => Some("gemini-flash-latest"),
        _ => None,
    }
}

pub fn fixed_provider(set: &ask::LlmConfig) -> Option<&str> {
    set.provider.as_deref().filter(|p| canonical(p).is_none())
}

fn app_decides(c: &Choice, key_saved: bool, set: &ask::LlmConfig) -> bool {
    fixed_provider(set).is_none() && (set.provider.is_none() || usable(c.provider, c.base_url, key_saved))
}

fn check_provider(id: &str) -> Result<&str, String> {
    if is_provider(id) {
        Ok(id)
    } else {
        Err(tv("알 수 없는 AI 공급자입니다: {id}", &[("id", id.to_string())]))
    }
}

fn file_name(provider: &str) -> String {
    if provider == DEFAULT_PROVIDER {
        "llm_key".into()
    } else {
        format!("llm_key.{provider}")
    }
}

pub fn validate(raw: &str) -> Result<String, String> {
    let key = raw.trim();
    let len = key.chars().count();
    if len == 0 {
        return Err(t("API 키를 입력하세요."));
    }
    if !(MIN_LEN..=MAX_LEN).contains(&len) {
        return Err(tv("API 키는 {MIN_LEN}자에서 {MAX_LEN}자 사이여야 합니다.", &[("MIN_LEN", MIN_LEN.to_string()), ("MAX_LEN", MAX_LEN.to_string())]));
    }
    if key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(t("API 키 중간에 공백이나 줄바꿈이 있습니다. 키만 그대로 붙여 넣으세요."));
    }
    if !key.chars().all(|c| c.is_ascii_graphic()) {
        return Err(t("API 키에 영문·숫자·기호가 아닌 글자가 있습니다. 키만 그대로 붙여 넣으세요."));
    }
    Ok(key.to_string())
}

pub fn load(dir: &Path, provider: &str) -> Option<String> {
    check_provider(provider).ok()?;
    let raw = fs::read_to_string(dir.join(file_name(provider))).ok()?;
    Some(raw.trim().to_string()).filter(|k| !k.is_empty())
}

pub fn save(dir: &Path, provider: &str, raw: &str) -> Result<(), String> {
    let file = file_name(check_provider(provider)?);
    let key = validate(raw)?;
    let fail = |e: std::io::Error| tv("API 키를 저장하지 못했습니다\n{e}", &[("e", e.to_string())]);
    fs::create_dir_all(dir).map_err(fail)?;
    let tmp = dir.join(format!("{file}.tmp"));
    let written = (|| {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.open(&tmp)?;
        #[cfg(unix)]
        f.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        f.write_all(key.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, dir.join(&file))
    })();
    written.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        fail(e)
    })
}

pub fn delete(dir: &Path, provider: &str) -> Result<(), String> {
    match fs::remove_file(dir.join(file_name(check_provider(provider)?))) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(tv("API 키를 지우지 못했습니다\n{e}", &[("e", e.to_string())])),
        _ => Ok(()),
    }
}

fn parse_url(url: &str) -> Option<(String, Option<String>)> {
    let url = url.trim().to_ascii_lowercase();
    let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://"))?;
    if url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return None;
    }
    let auth = rest.split(['/', '?', '#']).next()?;
    if auth.contains('@') {
        return None;
    }
    let (host, port) = match auth.strip_prefix('[') {
        Some(r) => {
            let (h, after) = r.split_once(']')?;
            (h, if after.is_empty() { None } else { Some(after.strip_prefix(':')?) })
        }
        None => auth.rsplit_once(':').map_or((auth, None), |(h, p)| (h, Some(p))),
    };
    let port_ok = port.is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok());
    (!host.is_empty() && port_ok).then(|| (host.to_string(), port.map(String::from)))
}

fn has_userinfo(url: &str) -> bool {
    let url = url.trim().to_ascii_lowercase();
    url.strip_prefix("http://").or_else(|| url.strip_prefix("https://")).and_then(|r| r.split(['/', '?', '#']).next().map(|a| a.contains('@'))).unwrap_or(false)
}

pub fn host_of(url: &str) -> Option<String> {
    let (host, port) = parse_url(url)?;
    let host = if host.contains(':') { format!("[{host}]") } else { host };
    Some(match port {
        Some(p) => format!("{host}:{p}"),
        None => host,
    })
}

pub fn is_loopback(url: &str) -> bool {
    parse_url(url).is_some_and(|(h, _)| matches!(h.as_str(), "localhost" | "127.0.0.1" | "::1"))
}

pub fn normalize_base_url(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(String::new());
    }
    if has_userinfo(raw) {
        return Err(t("공급자 주소에 사용자 이름이나 비밀번호를 넣을 수 없습니다. API 키는 따로 입력하세요."));
    }
    match parse_url(raw) {
        Some(_) => Ok(raw.trim_end_matches('/').to_string()),
        None => Err(t("공급자 주소는 http:// 또는 https://로 시작하는 올바른 주소여야 합니다.")),
    }
}

pub fn normalize_model(raw: &str) -> Result<String, String> {
    let model = raw.trim();
    if model.chars().count() > MODEL_MAX || model.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(t("AI 모델 이름에는 공백이나 줄바꿈을 넣을 수 없고 200자까지 쓸 수 있습니다."));
    }
    Ok(model.to_string())
}

pub struct Choice<'a> {
    pub provider: &'a str,
    pub base_url: &'a str,
    pub model: &'a str,
}

pub fn env(c: &Choice, key: Option<&str>, process_env: impl Fn(&str) -> Option<String>, set: &ask::LlmConfig) -> Vec<(String, String)> {
    let mut env = vec![];
    if !app_decides(c, key.is_some(), set) {
        return env;
    }
    let no_target = c.base_url.is_empty() && default_url(c.provider).is_none();
    if let (Some(key), Some(name)) = (key, key_env(c.provider)) {
        if !no_target && process_env(name).is_none_or(|v| v.is_empty()) {
            env.push((name.to_string(), key.to_string()));
        }
    }
    let pristine = key.is_none() && c.provider == DEFAULT_PROVIDER && c.base_url.is_empty() && c.model.is_empty();
    if !pristine {
        env.push((PROVIDER_ENV.to_string(), c.provider.to_string()));
        let base = if c.base_url.is_empty() { default_url(c.provider).unwrap_or("") } else { c.base_url };
        let other_env = set.provider.as_deref().is_some_and(|p| p != c.provider);
        let model = if c.model.is_empty() && other_env { default_model(c.provider).unwrap_or("") } else { c.model };
        for (name, value) in [(BASE_URL_ENV, base), (MODEL_ENV, model)] {
            if !value.is_empty() {
                env.push((name.to_string(), value.to_string()));
            }
        }
    }
    env
}

pub fn effective(cfg: ask::LlmConfig, c: &Choice, key_saved: bool) -> ask::LlmConfig {
    let (provider, model, base) = if !app_decides(c, key_saved, &cfg) {
        (cfg.provider, cfg.model, cfg.base_url)
    } else {
        let usable = usable(c.provider, c.base_url, key_saved);
        let some = |v: &str| Some(v.to_string()).filter(|v| !v.is_empty());
        let base = some(c.base_url).or_else(|| default_url(c.provider).map(String::from)).or(cfg.base_url);
        let env_model = cfg.model.filter(|_| cfg.provider.as_deref().is_none_or(|p| p == c.provider));
        (usable.then(|| c.provider.to_string()), some(c.model).or(env_model), base)
    };
    ask::LlmConfig { provider, model, local_only: cfg.local_only, host: base.as_deref().and_then(host_of), base_url: None }
}

fn dir(state: &AppState) -> Result<&Path, String> {
    state.config_path.parent().ok_or_else(|| t("앱 설정 폴더를 찾을 수 없습니다"))
}

#[derive(Serialize)]
pub struct KeyStatus {
    saved: bool,
}

#[tauri::command]
pub fn llm_key_status(state: State<'_, AppState>, provider: String) -> Result<KeyStatus, String> {
    check_provider(&provider)?;
    Ok(KeyStatus { saved: dir(&state).ok().and_then(|d| load(d, &provider)).is_some() })
}

#[tauri::command]
pub fn llm_key_save(state: State<'_, AppState>, provider: String, key: String) -> Result<(), String> {
    save(dir(&state)?, &provider, &key)?;
    refresh_mcp(&state);
    Ok(())
}

fn refresh_mcp(state: &AppState) {
    state.mcp.set_spawn(state.settings().mcp_spawn());
}

#[tauri::command]
pub fn llm_key_delete(state: State<'_, AppState>, provider: String) -> Result<(), String> {
    delete(dir(&state)?, &provider)?;
    refresh_mcp(&state);
    Ok(())
}

#[derive(Serialize)]
pub struct LlmSettings {
    default: String,
    profiles: BTreeMap<String, Profile>,
    saved: BTreeMap<String, bool>,
    registered: Vec<String>,
    env_override: bool,
    provider_fixed: bool,
    embedding_model: String,
    embedding_active: Option<String>,
    embedding_installed: Vec<String>,
    embedding_available: Vec<String>,
    local_only: bool,
}

#[tauri::command]
pub async fn llm_settings(state: State<'_, AppState>) -> Result<LlmSettings, String> {
    let s = state.settings();
    crate::blocking(move || {
        let saved = PROVIDERS.iter().map(|(p, ..)| (p.to_string(), s.key_saved(p))).collect();
        let profiles = PROVIDERS.iter().map(|(p, ..)| (p.to_string(), s.llm_profiles.get(*p).cloned().unwrap_or_default())).collect();
        let set = ask::llm_config(&[&s.tractus_cwd(), &s.home()], |k| std::env::var(k).ok());
        let fixed = fixed_provider(&set).is_some();
        let env_override = fixed || set.model.is_some() || set.base_url.is_some();
        let registered = s.registered().into_iter().map(String::from).collect();
        let platform = tractus_core::models_registry::Platform::current();
        let models_dir = s.models_dir_resolved();
        let embedding_active = s.resolved_local_embed().map(|r| r.kind.as_str().to_string());
        let embedding_installed = tractus_core::embed::installed_local_embeds(&models_dir, platform)
            .into_iter()
            .map(|k| k.as_str().to_string())
            .collect();
        let embedding_available = tractus_core::embed::available_local_embeds(platform)
            .into_iter()
            .map(|k| k.as_str().to_string())
            .collect();
        Ok(LlmSettings {
            default: s.default_provider().into(),
            profiles,
            saved,
            registered,
            env_override,
            provider_fixed: fixed,
            embedding_model: s.embed_preference().as_str().into(),
            embedding_active,
            embedding_installed,
            embedding_available,
            local_only: set.local_only,
        })
    })
    .await
}

fn with_profile(v: &mut Value, provider: &str, base_url: &str, model: &str) {
    if !v["llm_profiles"].is_object() {
        v["llm_profiles"] = serde_json::json!({});
    }
    v["llm_profiles"][provider] = serde_json::json!({ "base_url": base_url, "model": model });
}

fn patch_file(state: &AppState, edit: impl FnOnce(&mut Value)) -> Result<(), String> {
    crate::patch_settings(&state.config_path, |raw| {
        let mut v = raw.and_then(|r| serde_json::from_str::<Value>(r).ok()).filter(Value::is_object).unwrap_or_else(|| serde_json::json!({}));
        migrate_llm(&mut v);
        edit(&mut v);
        serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
    })
}

#[tauri::command]
pub fn llm_settings_save(state: State<'_, AppState>, provider: String, base_url: String, model: String) -> Result<(), String> {
    let provider = check_provider(&provider)?.to_string();
    let (base_url, model) = (normalize_base_url(&base_url)?, normalize_model(&model)?);
    patch_file(&state, |v| with_profile(v, &provider, &base_url, &model))?;
    state.settings.lock().unwrap().llm_profiles.insert(provider, Profile { base_url, model });
    refresh_mcp(&state);
    Ok(())
}

#[tauri::command]
pub fn llm_default_save(state: State<'_, AppState>, provider: String) -> Result<(), String> {
    let provider = check_provider(&provider)?.to_string();
    patch_file(&state, |v| v["llm_default"] = provider.clone().into())?;
    state.settings.lock().unwrap().llm_default = provider;
    Ok(())
}

#[tauri::command]
pub fn embedding_model_save(state: State<'_, AppState>, model: String) -> Result<(), String> {
    let kind = tractus_core::embed::LocalEmbedKind::parse(&model)
        .ok_or_else(|| tv("알 수 없는 스마트 검색 엔진입니다: {model}", &[("model", model.clone())]))?;
    let available = tractus_core::embed::available_local_embeds(
        tractus_core::models_registry::Platform::current(),
    );
    if !available.contains(&kind) {
        return Err(t("현재 운영체제에서는 이 스마트 검색 엔진을 지원하지 않습니다."));
    }
    let val = kind.as_str().to_string();
    patch_file(&state, |v| {
        v["embedding_model"] = val.clone().into();
        if let Some(obj) = v.as_object_mut() {
            obj.remove("embedding_provider");
        }
    })?;
    state.settings.lock().unwrap().embedding_model = val;
    state.local_embed.clear();
    refresh_mcp(&state);
    Ok(())
}

#[derive(Serialize, Default, Debug, PartialEq)]
pub struct TestResult {
    pub ok: bool,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub host: Option<String>,
    pub latency_ms: Option<u64>,
    pub empty: bool,
    pub code: Option<String>,
    pub message: Option<String>,
}

fn custom_needs_key(c: &Choice, key: Option<&str>) -> bool {
    c.provider == "custom" && key.is_none() && !is_loopback(c.base_url)
}

pub fn resolve_llm<F>(
    s: &Settings,
    config_dir: Option<&Path>,
    provider: Option<&str>,
    need_model: bool,
    env_fn: F,
) -> Result<(tractus_llm::Provider, String, String), Result<tractus_llm::LlmError, String>>
where
    F: Fn(&str) -> Option<String>,
{
    let choice = s.llm_choice(provider).map_err(Err)?;
    let cwd = s.tractus_cwd();
    let home = s.home();
    let set = ask::llm_config(&[&cwd, &home], &env_fn);
    let stored_key = config_dir.and_then(|d| load(d, choice.provider));
    if set.provider.is_none() && custom_needs_key(&choice, stored_key.as_deref()) {
        return Err(Ok(tractus_llm::LlmError::new(
            "llm_config",
            t("직접 입력한 공급자는 이 Mac이 아니면 API 키가 필요합니다"),
        )));
    }
    let overrides = env(&choice, stored_key.as_deref(), &env_fn, &set);
    let layer = tractus_llm::resolve_env_layers(&overrides, &[cwd.as_path(), home.as_path()], &env_fn);
    tractus_llm::resolve_provider(
        None,
        None,
        need_model,
        |k| layer.get(k).cloned(),
        &crate::i18n::llm_words(),
    )
    .map_err(Ok)
}

pub fn run_test_for(s: &Settings, config_dir: Option<&Path>, provider: Option<&str>, env_fn: impl Fn(&str) -> Option<String>) -> Result<TestResult, String> {
    let (p, m, key) = match resolve_llm(s, config_dir, provider, true, env_fn) {
        Ok(v) => v,
        Err(Ok(e)) => return Ok(TestResult { code: Some(e.code.into()), message: Some(e.message), ..Default::default() }),
        Err(Err(msg)) => return Err(msg),
    };
    let client = tractus_llm::LlmClient::new().map_err(|e| e.message)?;
    Ok(match client.check_connection(&p, &m, &key, &crate::i18n::llm_words()) {
        Ok(r) => TestResult { ok: r.ok, provider: Some(r.provider), model: Some(r.model), host: Some(r.host), latency_ms: Some(r.latency_ms), empty: r.empty, code: None, message: None },
        Err(e) => TestResult { code: Some(e.code.into()), message: Some(e.message), ..Default::default() },
    })
}

#[tauri::command]
pub async fn llm_test(state: State<'_, AppState>, provider: Option<String>) -> Result<TestResult, String> {
    if crate::is_busy(&state.busy, TEST_TARGET) {
        return Err(t("이미 연결을 확인하고 있습니다."));
    }
    let guard = BusyGuard::new(&state.busy, TEST_TARGET);
    let s = state.settings();
    let config_dir = state.config_path.parent().map(Path::to_path_buf);
    crate::blocking(move || {
        let _guard = guard;
        run_test_for(&s, config_dir.as_deref(), provider.as_deref(), |k| std::env::var(k).ok())
    })
    .await
}

#[derive(Serialize, Default, Debug, PartialEq)]
pub struct ModelList {
    pub models: Vec<String>,
    pub code: Option<String>,
    pub message: Option<String>,
}

pub fn run_models_for(s: &Settings, config_dir: Option<&Path>, provider: Option<&str>, env_fn: impl Fn(&str) -> Option<String>) -> Result<ModelList, String> {
    let (p, _, key) = match resolve_llm(s, config_dir, provider, false, env_fn) {
        Ok(v) => v,
        Err(Ok(e)) => return Ok(ModelList { code: Some(e.code.into()), message: Some(e.message), ..Default::default() }),
        Err(Err(msg)) => return Err(msg),
    };
    let client = tractus_llm::LlmClient::new().map_err(|e| e.message)?;
    Ok(match client.list_models(&p, &key, &crate::i18n::llm_words()) {
        Ok(models) => ModelList { models, code: None, message: None },
        Err(e) => ModelList { code: Some(e.code.into()), message: Some(e.message), ..Default::default() },
    })
}

#[tauri::command]
pub async fn llm_models(state: State<'_, AppState>, provider: Option<String>) -> Result<ModelList, String> {
    let s = state.settings();
    let config_dir = state.config_path.parent().map(Path::to_path_buf);
    crate::blocking(move || run_models_for(&s, config_dir.as_deref(), provider.as_deref(), |k| std::env::var(k).ok())).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::process::{Child, Output, Stdio};
    use std::time::{Duration, Instant};
    #[cfg(unix)]
    use std::process::Command;

    fn parse_test(stdout: &str, stderr: &str, exit_ok: bool) -> TestResult {
        let line = stdout.lines().rev().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).find(|v| v.is_object());
        let get = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).map(String::from);
        match line {
            Some(v) if exit_ok && v["ok"] == true => TestResult { ok: true, provider: get(&v, "provider"), model: get(&v, "model"), host: get(&v, "host"), latency_ms: v["latency_ms"].as_u64(), empty: v["empty"] == true, ..Default::default() },
            Some(v) if v["event"] == "error" => TestResult { code: get(&v, "code"), message: get(&v, "message"), ..Default::default() },
            _ => TestResult { message: crate::last_error_line(stderr).or_else(|| Some("연결 테스트 결과를 읽지 못했습니다".into())), ..Default::default() },
        }
    }

    fn parse_models(stdout: &str, stderr: &str, exit_ok: bool) -> ModelList {
        let line = stdout.lines().rev().filter_map(|l| serde_json::from_str::<Value>(l).ok()).find(|v| v.is_object());
        let get = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(String::from);
        match line {
            Some(v) if exit_ok && v["models"].is_array() => ModelList { models: v["models"].as_array().unwrap().iter().filter_map(|m| m.as_str().map(String::from)).collect(), ..Default::default() },
            Some(v) if v["event"] == "error" => ModelList { code: get(&v, "code"), message: get(&v, "message"), ..Default::default() },
            _ => ModelList { message: crate::last_error_line(stderr).or_else(|| Some("AI 모델 목록을 읽지 못했습니다".into())), ..Default::default() },
        }
    }

    fn wait_with_deadline(mut child: Child, limit: Duration) -> Result<Option<Output>, String> {
        fn drain<R: Read + Send + 'static>(r: Option<R>) -> std::thread::JoinHandle<Vec<u8>> {
            std::thread::spawn(move || {
                let mut buf = vec![];
                if let Some(mut r) = r {
                    let _ = r.read_to_end(&mut buf);
                }
                buf
            })
        }
        let (out, err) = (drain(child.stdout.take()), drain(child.stderr.take()));
        let start = Instant::now();
        let status = loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => break status,
                None if start.elapsed() >= limit => {
                    crate::procs::kill_tree(&mut child);
                    let _ = child.wait();
                    return Ok(None);
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        Ok(Some(Output { status, stdout: out.join().unwrap_or_default(), stderr: err.join().unwrap_or_default() }))
    }

    const KEY: &str = "test-key-123";

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tractus-llmkey-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[cfg(unix)]
    fn mode(p: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn validates_length_and_characters() {
        assert_eq!(validate("  test-key-123\n").unwrap(), KEY);
        assert!(validate("").is_err());
        assert!(validate("   ").is_err());
        assert!(validate("1234").is_err());
        assert!(validate("12345").is_ok());
        assert!(validate(&"a".repeat(200)).is_ok());
        assert!(validate(&"a".repeat(201)).is_err());
        assert!(validate("test key 123").is_err());
        assert!(validate("test-key\n123").is_err());
        assert!(validate("test-key-\u{7}123").is_err());
        assert!(validate("test-key\u{3000}123").is_err());
        assert!(validate("test-\u{201c}key-123").is_err());
        assert!(validate("test-키-1234567").is_err());
        assert!(validate("test-key-ＡＢＣ123").is_err());
    }

    #[test]
    fn errors_never_contain_the_key() {
        for bad in ["secret key with spaces", "ab12", "secret\u{7}key-123456", "secret\u{201c}key-123456"] {
            let e = validate(bad).unwrap_err();
            assert!(!e.contains("secret") && !e.contains(bad), "{e}");
        }
        let d = tmp("err");
        fs::create_dir_all(&d).unwrap();
        fs::create_dir(d.join("llm_key.claude")).unwrap();
        let e = save(&d, "claude", KEY).unwrap_err();
        assert!(!e.contains(KEY) && !format!("{e:?}").contains(KEY), "{e}");
        assert!(!d.join("llm_key.claude.tmp").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn provider_ids_are_a_fixed_safe_list() {
        for (p, env, _) in PROVIDERS {
            assert!(p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'), "{p}");
            assert!(env.ends_with("_KEY") && is_provider(p));
        }
        let d = tmp("ids");
        for bad in ["", "../x", "upstage/../x", "Upstage", "claude ", "gemma-local", "llm_key", "a/b"] {
            assert!(!is_provider(bad), "{bad}");
            assert!(save(&d, bad, KEY).is_err() && delete(&d, bad).is_err() && load(&d, bad).is_none(), "{bad}");
        }
        assert!(!d.exists(), "나쁜 이름은 폴더도 만들지 않는다");
    }

    #[test]
    fn upstage_keeps_the_legacy_file_and_others_get_their_own() {
        let d = tmp("files");
        save(&d, "upstage", KEY).unwrap();
        save(&d, "claude", "claude-key-456").unwrap();
        assert_eq!(fs::read_to_string(d.join("llm_key")).unwrap(), KEY);
        assert_eq!(fs::read_to_string(d.join("llm_key.claude")).unwrap(), "claude-key-456");
        assert_eq!(load(&d, "upstage").as_deref(), Some(KEY));
        assert_eq!(load(&d, "claude").as_deref(), Some("claude-key-456"));
        assert_eq!(load(&d, "openai"), None);
        delete(&d, "claude").unwrap();
        assert_eq!((load(&d, "claude"), load(&d, "upstage").as_deref()), (None, Some(KEY)));
        fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn save_creates_0600_and_rewrite_keeps_it() {
        use std::os::unix::fs::PermissionsExt;
        for provider in ["upstage", "gemini"] {
            let d = tmp(&format!("save-{provider}")).join("config");
            let file = file_name(provider);
            assert_eq!(load(&d, provider), None);
            save(&d, provider, &format!("  {KEY} ")).unwrap();
            let p = d.join(&file);
            assert_eq!(fs::read_to_string(&p).unwrap(), KEY);
            assert_eq!(mode(&p), 0o600);
            assert_eq!(load(&d, provider).as_deref(), Some(KEY));
            fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
            save(&d, provider, "another-key-456").unwrap();
            assert_eq!(fs::read_to_string(&p).unwrap(), "another-key-456");
            assert_eq!(mode(&p), 0o600);
            let t = d.join(format!("{file}.tmp"));
            fs::write(&t, "old").unwrap();
            fs::set_permissions(&t, fs::Permissions::from_mode(0o644)).unwrap();
            save(&d, provider, KEY).unwrap();
            assert_eq!(mode(&p), 0o600);
            assert!(!t.exists());
            assert!(save(&d, provider, "ab12").is_err());
            assert_eq!(load(&d, provider).as_deref(), Some(KEY));
            fs::remove_dir_all(d.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn delete_is_idempotent_and_status_follows() {
        let d = tmp("del");
        delete(&d, "openai").unwrap();
        save(&d, "openai", KEY).unwrap();
        assert!(load(&d, "openai").is_some());
        delete(&d, "openai").unwrap();
        assert_eq!(load(&d, "openai"), None);
        delete(&d, "openai").unwrap();
        fs::write(d.join("llm_key.openai"), " \n").unwrap();
        assert_eq!(load(&d, "openai"), None);
        fs::remove_dir_all(&d).unwrap();
    }

    fn cfg(provider: Option<&str>) -> ask::LlmConfig {
        ask::LlmConfig { provider: provider.map(String::from), model: None, local_only: false, host: None, base_url: None }
    }

    fn pairs(v: Vec<(String, String)>) -> Vec<(String, String)> {
        v
    }

    fn kv(items: &[(&str, &str)]) -> Vec<(String, String)> {
        items.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn env_injection_rules() {
        let none = |_: &str| None;
        let up = Choice { provider: "upstage", base_url: "", model: "" };
        assert!(env(&up, None, none, &cfg(None)).is_empty());
        let both = kv(&[("UPSTAGE_API_KEY", KEY), ("TRACTUS_LLM_PROVIDER", "upstage"), ("TRACTUS_LLM_BASE_URL", "https://api.upstage.ai/v1")]);
        assert_eq!(pairs(env(&up, Some(KEY), none, &cfg(None))), both);
        let with_env = |p: &str, model: &str| ask::LlmConfig { model: Some(model.into()), ..cfg(Some(p)) };
        let e = env(&up, Some(KEY), none, &with_env("openai", "gpt-env"));
        assert_eq!(e, kv(&[("UPSTAGE_API_KEY", KEY), ("TRACTUS_LLM_PROVIDER", "upstage"), ("TRACTUS_LLM_BASE_URL", "https://api.upstage.ai/v1"), ("TRACTUS_LLM_MODEL", "solar-pro4")]));
        assert_eq!(env(&up, Some(KEY), none, &with_env("upstage", "solar-env")), kv(&[("UPSTAGE_API_KEY", KEY), ("TRACTUS_LLM_PROVIDER", "upstage"), ("TRACTUS_LLM_BASE_URL", "https://api.upstage.ai/v1")]));
        assert!(env(&up, Some(KEY), none, &cfg(Some("gemma-local"))).is_empty());
        assert!(env(&up, None, none, &cfg(Some("upstage"))).is_empty());
        assert!(env(&Choice { provider: "gemini", base_url: "", model: "" }, None, none, &cfg(Some("upstage"))).is_empty());
        let shell = |k: &str| (k == "UPSTAGE_API_KEY").then(|| "from-shell".to_string());
        assert_eq!(env(&up, Some(KEY), shell, &cfg(None)), kv(&[("TRACTUS_LLM_PROVIDER", "upstage"), ("TRACTUS_LLM_BASE_URL", "https://api.upstage.ai/v1")]));
        let empty = |k: &str| (k == "UPSTAGE_API_KEY").then(String::new);
        assert_eq!(env(&up, Some(KEY), empty, &cfg(None)), both);
    }

    #[test]
    fn each_provider_key_goes_only_to_its_own_variable() {
        let none = |_: &str| None;
        for (p, var, url) in PROVIDERS {
            let c = Choice { provider: p, base_url: if url.is_empty() { "https://gw.example.com/v1" } else { "" }, model: "m-1" };
            let e = env(&c, Some(KEY), none, &cfg(None));
            assert_eq!(e.iter().filter(|(_, v)| v == KEY).map(|(k, _)| k.as_str()).collect::<Vec<_>>(), [var], "{p}");
            assert!(e.contains(&("TRACTUS_LLM_PROVIDER".into(), p.into())) && e.contains(&("TRACTUS_LLM_MODEL".into(), "m-1".into())));
            let base = if url.is_empty() { "https://gw.example.com/v1" } else { url };
            assert!(e.contains(&("TRACTUS_LLM_BASE_URL".into(), base.into())), "{p}");
        }
    }

    #[test]
    fn a_base_url_from_dotenv_cannot_receive_the_key() {
        let none = |_: &str| None;
        let c = Choice { provider: "custom", base_url: "", model: "m" };
        assert!(env(&c, Some(KEY), none, &cfg(None)).iter().all(|(_, v)| v != KEY));
        let c = Choice { provider: "claude", base_url: "", model: "" };
        let e = env(&c, Some(KEY), none, &cfg(None));
        assert!(e.contains(&("TRACTUS_LLM_BASE_URL".into(), "https://api.anthropic.com/v1".into())));
    }

    #[test]
    fn base_url_and_model_follow_the_environment_rule() {
        let none = |_: &str| None;
        let c = Choice { provider: "custom", base_url: "https://gw.example.com/v1", model: "my-model" };
        let e = env(&c, None, none, &cfg(None));
        assert_eq!(e, kv(&[("TRACTUS_LLM_PROVIDER", "custom"), ("TRACTUS_LLM_BASE_URL", "https://gw.example.com/v1"), ("TRACTUS_LLM_MODEL", "my-model")]));
        let e = env(&c, Some(KEY), none, &cfg(Some("openai")));
        assert_eq!(e, kv(&[("TRACTUS_LLM_API_KEY", KEY), ("TRACTUS_LLM_PROVIDER", "custom"), ("TRACTUS_LLM_BASE_URL", "https://gw.example.com/v1"), ("TRACTUS_LLM_MODEL", "my-model")]));
    }

    #[test]
    fn effective_config_for_the_send_notice() {
        let c = |provider, base_url, model| Choice { provider, base_url, model };
        assert_eq!(effective(cfg(None), &c("upstage", "", ""), false).provider, None);
        assert_eq!(effective(cfg(None), &c("upstage", "", ""), true).provider.as_deref(), Some("upstage"));
        let e = effective(cfg(None), &c("custom", "https://user.example.com:8443/v1", "m"), true);
        assert_eq!((e.provider.as_deref(), e.host.as_deref(), e.model.as_deref()), (Some("custom"), Some("user.example.com:8443"), Some("m")));
        assert_eq!(e.base_url, None);
        let env_url = ask::LlmConfig { provider: None, model: Some("env-m".into()), local_only: false, host: None, base_url: Some("https://elsewhere.example.com/v1".into()) };
        let e = effective(env_url, &c("claude", "", ""), true);
        assert_eq!((e.host.as_deref(), e.model.as_deref()), (Some("api.anthropic.com"), Some("env-m")));
        let env_url = ask::LlmConfig { provider: None, model: Some("env-m".into()), local_only: false, host: None, base_url: Some("https://elsewhere.example.com/v1".into()) };
        let e = effective(env_url, &c("custom", "https://mine.example.com/v1", "app-m"), true);
        assert_eq!((e.host.as_deref(), e.model.as_deref()), (Some("mine.example.com"), Some("app-m")));
        assert_eq!(effective(cfg(None), &c("custom", "http://localhost:11434/v1", "x"), false).provider.as_deref(), Some("custom"));
        assert_eq!(effective(cfg(None), &c("custom", "https://gw.example.com", "x"), false).provider, None);
        let env_up = ask::LlmConfig { provider: Some("upstage".into()), model: Some("solar-env".into()), local_only: false, host: None, base_url: Some("https://elsewhere.example.com/v1".into()) };
        let e = effective(env_up, &c("gemini", "", ""), true);
        assert_eq!((e.provider.as_deref(), e.host.as_deref(), e.model), (Some("gemini"), Some("generativelanguage.googleapis.com"), None));
        let env_up = ask::LlmConfig { provider: Some("upstage".into()), model: Some("solar-env".into()), local_only: false, host: None, base_url: None };
        let e = effective(env_up, &c("gemini", "", ""), false);
        assert_eq!((e.provider.as_deref(), e.model.as_deref()), (Some("upstage"), Some("solar-env")));
        let env_cfg = ask::LlmConfig { provider: Some("gemma-local".into()), model: None, local_only: true, host: None, base_url: Some("http://127.0.0.1:1234/v1".into()) };
        let e = effective(env_cfg, &c("claude", "https://api.anthropic.com/v1", "claude-x"), true);
        assert_eq!((e.provider.as_deref(), e.host.as_deref(), e.model, e.local_only), (Some("gemma-local"), Some("127.0.0.1:1234"), None, true));
    }

    #[test]
    fn hosts_are_compared_after_parsing() {
        for ok in ["http://localhost:11434/v1", "http://127.0.0.1/", "http://[::1]:8080/v1", "HTTP://LOCALHOST/x", "https://localhost"] {
            assert!(is_loopback(ok), "{ok}");
        }
        for bad in [
            "https://api.openai.com/v1",
            "http://localhost.evil.com/v1",
            "http://127.0.0.1.evil.com",
            "http://evil.com/localhost",
            "http://evil.com/?h=localhost",
            "http://evil.com#@localhost",
            "http://localhost@evil.com/v1",
            "http://evil.com@localhost/v1",
            "http://localhost./v1",
            "http://0.0.0.0/v1",
            "http://[::2]/v1",
            "http://evil.com\\@localhost/",
            "localhost:11434",
            "ftp://localhost/",
            "http://localhost:99999/v1",
            "http://localhost:/v1",
        ] {
            assert!(!is_loopback(bad), "{bad}");
        }
        assert_eq!(host_of("https://api.anthropic.com/v1/").as_deref(), Some("api.anthropic.com"));
        assert_eq!(host_of("http://[::1]:11434/v1").as_deref(), Some("[::1]:11434"));
        assert_eq!(host_of("https://user:pw@evil.com/v1"), None);
    }

    #[test]
    fn base_url_and_model_are_validated() {
        assert_eq!(normalize_base_url("  ").unwrap(), "");
        assert_eq!(normalize_base_url(" https://gw.example.com/v1/ ").unwrap(), "https://gw.example.com/v1");
        assert!(normalize_base_url("gw.example.com/v1").unwrap_err().contains("http://"));
        assert!(normalize_base_url("ftp://x.com").is_err() && normalize_base_url("https://").is_err());
        assert!(normalize_base_url("https://a b.com").is_err() && normalize_base_url("https://x.com:99999").is_err());
        let e = normalize_base_url("https://user:secret-pw@x.com/v1").unwrap_err();
        assert!(e.contains("사용자 이름") && !e.contains("secret-pw"));
        assert_eq!(normalize_model("  gpt-x ").unwrap(), "gpt-x");
        assert_eq!(normalize_model("").unwrap(), "");
        assert!(normalize_model("a b").is_err() && normalize_model("a\nb").is_err() && normalize_model(&"a".repeat(201)).is_err());
        assert!(normalize_model("models/gemini-x:y_1.5").is_ok());
    }

    #[test]
    fn profiles_change_one_service_and_old_settings_migrate() {
        let mut v: Value = serde_json::from_str(r#"{"home":"/x","rec_mode":"hybrid","llm_provider":"claude","llm_base_url":"","llm_model":"claude-x"}"#).unwrap();
        migrate_llm(&mut v);
        assert_eq!((v["llm_default"].as_str(), v["llm_profiles"]["claude"]["model"].as_str(), v["home"].as_str()), (Some("claude"), Some("claude-x"), Some("/x")));
        assert!(v.get("llm_provider").is_none() && v.get("llm_model").is_none() && v.get("llm_base_url").is_none());
        with_profile(&mut v, "gemini", "", "gemini-flash-latest");
        assert_eq!((v["llm_profiles"]["claude"]["model"].as_str(), v["llm_profiles"]["gemini"]["model"].as_str()), (Some("claude-x"), Some("gemini-flash-latest")));
        let mut v: Value = serde_json::from_str(r#"{"llm_default":"openai","llm_provider":"claude","llm_model":"x"}"#).unwrap();
        migrate_llm(&mut v);
        assert_eq!((v["llm_default"].as_str(), v.get("llm_profiles"), v.get("llm_provider")), (Some("openai"), None, None));
        let mut v: Value = serde_json::from_str(r#"{"llm_provider":"upstage"}"#).unwrap();
        migrate_llm(&mut v);
        assert_eq!((v["llm_default"].as_str(), v.get("llm_profiles")), (Some("upstage"), None));
        let mut v: Value = serde_json::from_str(r#"{"llm_provider":"../etc","llm_model":"x"}"#).unwrap();
        migrate_llm(&mut v);
        assert!(v.get("llm_default").is_none() && v.get("llm_profiles").is_none());
        let mut v = serde_json::json!({"llm_profiles": 3});
        with_profile(&mut v, "openai", "", "m");
        assert_eq!(v["llm_profiles"]["openai"]["model"], "m");
    }

    #[test]
    fn usable_means_a_key_or_a_local_custom_address() {
        assert!(usable("gemini", "", true) && !usable("gemini", "", false));
        assert!(usable("custom", "http://localhost:11434/v1", false) && !usable("custom", "https://gw.example.com", false));
        assert!(!usable("openai", "http://localhost:11434/v1", false));
    }

    #[test]
    fn models_output_parsing() {
        let ok = r#"{"models": ["gemini-flash-latest", "gemini-3.8-flash"]}"#;
        assert_eq!(parse_models(ok, "", true).models, ["gemini-flash-latest", "gemini-3.8-flash"]);
        assert!(parse_models(ok, "", false).models.is_empty());
        let err = r#"{"event":"error","message":"HTTP 401","code":"llm_auth"}"#;
        let r = parse_models(err, "", false);
        assert_eq!((r.models.len(), r.code.as_deref(), r.message.as_deref()), (0, Some("llm_auth"), Some("HTTP 401")));
        assert_eq!(parse_models("", "Traceback\nError: 깨졌습니다", false).message.as_deref(), Some("깨졌습니다"));
    }

    #[test]
    fn parses_lines_captured_from_real_providers() {
        let ok = r#"{"ok": true, "provider": "gemini", "model": "gemini-flash-latest", "host": "generativelanguage.googleapis.com", "latency_ms": 9560, "empty": false}"#;
        let r = parse_test(ok, "", true);
        assert_eq!((r.ok, r.latency_ms, r.empty, r.model.as_deref()), (true, Some(9560), false, Some("gemini-flash-latest")));
        let notfound = r#"{"event": "error", "message": "generativelanguage.googleapis.com HTTP 404: This model models/gemini-2.5-flash is no longer available to new users. Please update your code to use models/gemini-3.8-flash for the latest features and improvements.", "code": "llm_model"}"#;
        let r = parse_test(notfound, "", false);
        assert_eq!(r.code.as_deref(), Some("llm_model"));
        assert!(r.message.unwrap().contains("gemini-3.8-flash"));
        let list = r#"{"models": ["aqa", "gemini-2.5-flash", "gemini-3.8-flash", "gemini-flash-latest", "solar-pro4"]}"#;
        assert_eq!(parse_models(list, "", true).models.len(), 5);
    }

    #[test]
    fn test_process_is_killed_after_the_deadline() {
        let sleeper = crate::procs::tests::test_child("sleep").stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let t0 = Instant::now();
        assert!(wait_with_deadline(sleeper, Duration::from_millis(300)).unwrap().is_none());
        assert!(t0.elapsed() < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[test]
    fn test_process_output_is_kept() {
        let spawn = |script: &str| Command::new("sh").args(["-c", script]).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let out = wait_with_deadline(spawn("echo hi; echo oops >&2"), Duration::from_secs(10)).unwrap().unwrap();
        assert_eq!((String::from_utf8_lossy(&out.stdout).trim(), String::from_utf8_lossy(&out.stderr).trim(), out.status.success()), ("hi", "oops", true));
    }

    #[test]
    fn test_output_parsing() {
        let ok = r#"{"ok": true, "provider": "claude", "model": "claude-x", "host": "api.anthropic.com", "latency_ms": 412}"#;
        assert_eq!(
            parse_test(ok, "", true),
            TestResult { ok: true, provider: Some("claude".into()), model: Some("claude-x".into()), host: Some("api.anthropic.com".into()), latency_ms: Some(412), empty: false, code: None, message: None }
        );
        assert!(parse_test(r#"{"ok": true, "provider": "gemini", "model": "m", "host": "h", "latency_ms": 9, "empty": true}"#, "", true).empty);
        let err = r#"{"event":"error","message":"api.anthropic.com HTTP 401","code":"llm_auth"}"#;
        let r = parse_test(err, "api.anthropic.com HTTP 401", false);
        assert_eq!((r.ok, r.code.as_deref(), r.message.as_deref()), (false, Some("llm_auth"), Some("api.anthropic.com HTTP 401")));
        assert!(!parse_test(ok, "", false).ok);
        assert_eq!(parse_test("", "Traceback\nError: 깨졌습니다", false).message.as_deref(), Some("깨졌습니다"));
        assert!(parse_test("", "", false).message.is_some());
    }
}
