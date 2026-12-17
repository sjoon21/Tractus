use crate::i18n::tv;
use super::{i18n, llm_key, mcp, models, paths, tray, AppState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use tauri::{AppHandle, State};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub tractus_bin: String,
    pub rec_bin: String,
    pub home: String,
    pub models_dir: String,
    pub fake_recorder: bool,
    pub rec_mode: String,
    pub live_captions: bool,
    pub list_sort: String,
    pub list_order: String,
    pub checkup_done: bool,
    pub tray_enabled: bool,
    pub keep_in_tray: bool,
    pub mini_recorder: bool,
    pub call_detect: bool,
    pub call_autostop: bool,
    pub after_record: String,
    pub llm_default: String,
    pub llm_profiles: BTreeMap<String, llm_key::Profile>,
    pub embedding_model: String,
    pub obsidian_vault: String,
    pub obsidian_audio: bool,
    pub obsidian_auto: bool,
    pub calendar_enabled: bool,
    pub calendar_hidden: Vec<String>,
    pub ui_lang: String,
    pub asr_engine: String,
    pub mcp_live: bool,
    #[serde(skip)]
    pub config_dir: Option<PathBuf>,
    #[serde(skip)]
    pub stale: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        Settings {
            tractus_bin: String::new(),
            rec_bin: String::new(),
            home: var("TRACTUS_HOME").unwrap_or_else(|| "~/Tractus".into()),
            models_dir: String::new(),
            fake_recorder: false,
            rec_mode: "in_person".into(),
            live_captions: false,
            list_sort: "updated".into(),
            list_order: "desc".into(),
            checkup_done: false,
            tray_enabled: true,
            keep_in_tray: true,
            mini_recorder: true,
            call_detect: true,
            call_autostop: false,
            after_record: "ask".into(),
            llm_default: llm_key::DEFAULT_PROVIDER.into(),
            llm_profiles: BTreeMap::new(),
            embedding_model: tractus_core::embed::LocalEmbedKind::Kure.as_str().into(),
            obsidian_vault: String::new(),
            obsidian_audio: false,
            obsidian_auto: false,
            calendar_enabled: false,
            calendar_hidden: vec![],
            ui_lang: "system".into(),
            asr_engine: String::new(),
            mcp_live: false,
            config_dir: None,
            stale: vec![],
        }
    }
}

pub(crate) fn expand(p: &str) -> PathBuf {
    let home = if cfg!(windows) { std::env::var_os("USERPROFILE") } else { std::env::var_os("HOME") };
    match (p.strip_prefix("~/"), home) {
        (Some(rest), Some(h)) => PathBuf::from(h).join(rest),
        _ => PathBuf::from(p),
    }
}

impl Settings {
    pub(crate) fn home(&self) -> PathBuf {
        expand(&self.home)
    }

    pub(crate) fn models_dir_resolved(&self) -> PathBuf {
        tractus_core::models_registry::resolve_models_dir(
            (!self.models_dir.is_empty()).then_some(self.models_dir.as_str()),
            std::env::var("TRACTUS_MODELS_DIR").ok().as_deref(),
            &self.home(),
            tractus_core::models_registry::Platform::current(),
        )
    }

    pub(crate) fn embed_preference(&self) -> tractus_core::embed::LocalEmbedKind {
        tractus_core::embed::LocalEmbedKind::parse(&self.embedding_model)
            .unwrap_or(tractus_core::embed::LocalEmbedKind::Kure)
    }

    pub(crate) fn resolved_local_embed(&self) -> Option<tractus_core::embed::ResolvedLocalEmbed> {
        tractus_core::embed::resolve_local_embed(
            &self.models_dir_resolved(),
            self.embed_preference(),
            tractus_core::models_registry::Platform::current(),
        )
    }

    pub(crate) fn load(raw: Option<&str>) -> Settings {
        let parsed = raw.and_then(|r| serde_json::from_str::<Value>(r).ok()).map(|mut v| {
            llm_key::migrate_llm(&mut v);
            v
        });
        let mut s: Settings = parsed.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        if !llm_key::is_provider(&s.llm_default) {
            s.llm_default = llm_key::DEFAULT_PROVIDER.into();
        }
        s.llm_profiles.retain(|p, _| llm_key::is_provider(p));
        s.embedding_model = tractus_core::embed::LocalEmbedKind::parse(&s.embedding_model)
            .unwrap_or(tractus_core::embed::LocalEmbedKind::Kure)
            .as_str()
            .into();
        for (name, field, bin) in [("tractus_bin", &mut s.tractus_bin, &paths::TRACTUS), ("rec_bin", &mut s.rec_bin, &paths::REC)] {
            if field.is_empty() {
                continue;
            }
            if !expand(field).is_file() {
                s.stale.push(name.into());
                field.clear();
            } else if bin.is_default(field) {
                field.clear();
            }
        }
        s
    }

    pub(crate) fn for_save(mut self) -> Settings {
        for (field, bin) in [(&mut self.tractus_bin, &paths::TRACTUS), (&mut self.rec_bin, &paths::REC)] {
            if bin.is_default(field) {
                field.clear();
            }
        }
        self.stale.clear();
        self
    }

    pub(crate) fn tractus_resolved(&self) -> paths::Resolved {
        paths::TRACTUS.find(&self.tractus_bin)
    }

    pub(crate) fn rec_resolved(&self) -> paths::Resolved {
        paths::REC.find(&self.rec_bin)
    }

    pub(crate) fn tractus_path(&self) -> PathBuf {
        PathBuf::from(self.tractus_resolved().path)
    }

    pub(crate) fn rec_path(&self) -> PathBuf {
        PathBuf::from(self.rec_resolved().path)
    }

    pub(crate) fn child_env(&self) -> Vec<(String, String)> {
        let mut env = vec![
            ("TRACTUS_HOME".into(), self.home().to_string_lossy().into_owned()),
            ("PYTHONUNBUFFERED".into(), "1".into()),
            ("PYTHONIOENCODING".into(), "utf-8".into()),
            ("TYPER_USE_RICH".into(), "0".into()),
        ];
        if cfg!(target_os = "macos") {
            env.push(("PATH".into(), "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin".into()));
        }
        if !self.models_dir.is_empty() {
            env.push(("TRACTUS_MODELS_DIR".into(), expand(&self.models_dir).to_string_lossy().into_owned()));
        }
        env.push(("TRACTUS_REC_BIN".into(), self.rec_resolved().path));
        env.push(self.embed_mode());
        env.push(("TRACTUS_LANG".into(), i18n::lang().into()));
        env
    }

    pub(crate) fn embed_mode(&self) -> (String, String) {
        ("TRACTUS_EMBED".into(), self.embed_preference().as_str().into())
    }

    pub(crate) fn key_saved(&self, provider: &str) -> bool {
        self.config_dir.as_deref().and_then(|d| llm_key::load(d, provider)).is_some()
    }

    fn choice<'a>(&'a self, provider: &'a str) -> llm_key::Choice<'a> {
        let profile = self.llm_profiles.get(provider);
        let own_url = provider != crate::chatgpt::ID;
        llm_key::Choice { provider, base_url: profile.filter(|_| own_url).map_or("", |p| &p.base_url), model: profile.map_or("", |p| &p.model) }
    }

    pub(crate) fn registered(&self) -> Vec<&str> {
        llm_key::all_ids(&self.llm_profiles).filter(|p| llm_key::usable(&self.choice(p), self.key_saved(p))).collect()
    }

    pub(crate) fn default_provider(&self) -> &str {
        let reg = self.registered();
        if reg.contains(&self.llm_default.as_str()) { &self.llm_default } else { reg.first().copied().unwrap_or(&self.llm_default) }
    }

    pub(crate) fn tractus_cwd(&self) -> PathBuf {
        let bin = self.tractus_path();
        let venv_repo = bin
            .parent()
            .filter(|p| p.ends_with(".venv/bin") || p.ends_with(".venv/Scripts"))
            .and_then(Path::parent)
            .and_then(Path::parent);
        let cargo_repo = bin
            .parent()
            .filter(|p| p.ends_with("app/src-tauri/target/release") || p.ends_with("app/src-tauri/target/debug"))
            .and_then(Path::parent)
            .and_then(Path::parent)
            .and_then(Path::parent)
            .and_then(Path::parent)
            .filter(|p| p.join("Cargo.toml").is_file());
        match venv_repo.or(cargo_repo) {
            Some(repo) => repo.to_path_buf(),
            None => {
                let home = self.home();
                let _ = std::fs::create_dir_all(&home);
                home
            }
        }
    }

    pub(crate) fn tractus<S: AsRef<OsStr>>(&self, args: &[S]) -> Command {
        let program = self.tractus_path();
        let mut cmd = crate::procs::command(&program);
        cmd.args(paths::core_args(&program)).args(args).envs(self.child_env()).current_dir(self.tractus_cwd());
        cmd
    }

    pub(crate) fn with_asr_engine(&self, mut args: Vec<String>) -> Vec<String> {
        if args.first().is_some_and(|a| a == "transcribe") && models::valid_id(&self.asr_engine) {
            args.extend(["--engine".to_string(), self.asr_engine.clone()]);
        }
        args
    }

    pub(crate) fn llm_choice<'a>(&'a self, provider: Option<&'a str>) -> Result<llm_key::Choice<'a>, String> {
        match provider {
            Some(p) if !llm_key::is_provider(p) => Err(tv("알 수 없는 AI 공급자입니다: {id}", &[("id", p.to_string())])),
            Some(p) => Ok(self.choice(p)),
            None => Ok(self.choice(self.default_provider())),
        }
    }

    pub(crate) fn mcp_spawn(&self) -> mcp::Spawn {
        let program = self.tractus_path();
        mcp::Spawn {
            args: paths::core_args(&program).iter().copied().chain(["mcp"]).map(String::from).collect(),
            program,
            env: self.child_env(),
            cwd: Some(self.tractus_cwd()),
        }
    }
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings()
}

static SETTINGS_FILE: Mutex<()> = Mutex::new(());

pub(crate) fn patch_settings(path: &Path, merge: impl FnOnce(Option<&str>) -> Result<String, String>) -> Result<(), String> {
    let _held = SETTINGS_FILE.lock().unwrap_or_else(|e| e.into_inner());
    let raw = merge(std::fs::read_to_string(path).ok().as_deref())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(raw.as_bytes())?;
        f.sync_all()
    });
    written.and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        tv("설정을 저장할 수 없습니다\n{e}", &[("e", e.to_string())])
    })
}

fn apply_form(mut cur: Settings, form: Settings) -> Settings {
    (cur.home, cur.models_dir, cur.tractus_bin, cur.rec_bin) = (form.home, form.models_dir, form.tractus_bin, form.rec_bin);
    (cur.fake_recorder, cur.live_captions) = (form.fake_recorder, form.live_captions);
    cur.for_save()
}

#[tauri::command]
pub fn save_settings(app: AppHandle, state: State<'_, AppState>, tray: State<'_, tray::TrayState>, settings: Settings) -> Result<(), String> {
    let settings = apply_form(state.settings(), settings);
    let raw = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?;
    patch_settings(&state.config_path, |_| Ok(raw))?;
    state.mcp.set_spawn(settings.mcp_spawn());
    *state.settings.lock().unwrap() = settings.clone();
    tray.apply(&app, &settings);
    Ok(())
}

fn merge_rec_mode(raw: Option<&str>, mode: &str) -> Result<String, String> {
    if !matches!(mode, "in_person" | "hybrid") {
        return Err(tv("알 수 없는 녹음 방식: {mode}", &[("mode", mode.to_string())]));
    }
    let mut v: Value = raw.and_then(|r| serde_json::from_str(r).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    v["rec_mode"] = json!(mode);
    serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_rec_mode(state: State<'_, AppState>, mode: String) -> Result<(), String> {
    patch_settings(&state.config_path, |raw| merge_rec_mode(raw, &mode))?;
    state.settings.lock().unwrap().rec_mode = mode;
    Ok(())
}

fn merge_asr_engine(raw: Option<&str>, id: Option<&str>) -> Result<String, String> {
    let mut v: Value = raw.and_then(|r| serde_json::from_str(r).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    match id {
        Some(id) if models::valid_id(id) => v["asr_engine"] = json!(id),
        Some(id) => return Err(tv("잘못된 변환 엔진 ID입니다: {id}", &[("id", id.to_string())])),
        None => {
            v.as_object_mut().map(|o| o.remove("asr_engine"));
        }
    }
    serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_asr_engine(state: State<'_, AppState>, id: Option<String>) -> Result<(), String> {
    patch_settings(&state.config_path, |raw| merge_asr_engine(raw, id.as_deref()))?;
    state.settings.lock().unwrap().asr_engine = id.unwrap_or_default();
    Ok(())
}

pub(crate) fn merge_flag(raw: Option<&str>, key: &str, value: bool) -> Result<String, String> {
    let mut v: Value = raw.and_then(|r| serde_json::from_str(r).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    v[key] = json!(value);
    serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_mcp_live(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    patch_settings(&state.config_path, |raw| merge_flag(raw, "mcp_live", enabled))?;
    state.settings.lock().unwrap().mcp_live = enabled;
    Ok(())
}

#[tauri::command]
pub fn ui_lang(state: State<'_, AppState>) -> Value {
    json!({ "pref": state.settings().ui_lang, "lang": i18n::lang() })
}

#[tauri::command]
pub fn set_ui_lang(app: AppHandle, state: State<'_, AppState>, tray: State<'_, tray::TrayState>, pref: String) -> Result<(), String> {
    patch_settings(&state.config_path, |raw| i18n::merge_ui_lang(raw, &pref))?;
    i18n::set(i18n::resolve(&pref, i18n::system_lang().as_deref()));
    state.settings.lock().unwrap().ui_lang = pref;
    tray.relabel(&app);
    Ok(())
}

#[tauri::command]
pub fn set_checkup_done(state: State<'_, AppState>, done: bool) -> Result<(), String> {
    patch_settings(&state.config_path, |raw| merge_flag(raw, "checkup_done", done))?;
    state.settings.lock().unwrap().checkup_done = done;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::ask;
    use std::collections::HashMap;

    #[test]
    fn settings_defaults_and_env() {
        let s = Settings { home: "~/Tractus".into(), models_dir: String::new(), ..Default::default() };
        assert!(s.tractus_bin.is_empty() && s.rec_bin.is_empty());
        assert!(s.tractus_resolved().path.ends_with(if cfg!(windows) {
            "app/src-tauri/target/release/tractus.exe"
        } else {
            "app/src-tauri/target/release/tractus"
        }));
        let env = s.child_env();
        assert!(env.iter().any(|(k, v)| k == "TRACTUS_HOME" && !v.starts_with('~')));
        assert!(!env.iter().any(|(k, _)| k == "TRACTUS_MODELS_DIR"));
        assert!(env.iter().any(|(k, v)| k == "TRACTUS_REC_BIN" && v.ends_with(if cfg!(windows) { "recorder/win/target/release/tractus-rec.exe" } else { "/recorder/.build/release/tractus-rec" })));
        assert!(env.iter().any(|(k, v)| k == "TYPER_USE_RICH" && v == "0"));
        assert!(s.tractus_cwd().join("Cargo.toml").exists());
        let partial: Settings = serde_json::from_str(r#"{"home":"/x"}"#).unwrap();
        assert_eq!(partial.home, "/x");
        assert!(partial.rec_bin.is_empty());
        assert_eq!(partial.rec_mode, "in_person");
        assert_eq!(partial.after_record, "ask");
    }

    #[cfg(unix)]
    #[test]
    fn missing_home_is_created_so_the_core_can_run() {
        let home = std::env::temp_dir().join(format!("tractus-fresh-{}", std::process::id())).join("Tractus");
        let _ = std::fs::remove_dir_all(home.parent().unwrap());
        paths::NO_AUTO.set(true);
        let s = Settings { tractus_bin: "/bin/echo".into(), home: home.to_string_lossy().into_owned(), ..Default::default() };
        let out = s.tractus(&["ok"]).output().expect("없는 폴더에서도 실행된다");
        assert!(out.status.success() && home.is_dir());
        let _ = std::fs::remove_dir_all(home.parent().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn bundled_core_spawns_on_a_mac_without_the_data_folder() {
        let root = std::env::temp_dir().join(format!("tractus-bundle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (exe, core) = (root.join("Tractus.app/Contents/MacOS/tractus-app"), root.join("Tractus.app/Contents/Resources/runtime/bin/tractus"));
        std::fs::create_dir_all(core.parent().unwrap()).unwrap();
        std::fs::write(&core, "#!/bin/sh\npwd -P\n").unwrap();
        std::fs::set_permissions(&core, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let home = root.join("fresh-home/Tractus");
        assert_eq!(paths::TRACTUS.resolve("", None, Some(&exe)).source, "bundle");
        let s = Settings { tractus_bin: core.to_string_lossy().into_owned(), home: home.to_string_lossy().into_owned(), ..Default::default() };
        assert!(!home.exists());
        let out = s.tractus(&["x"]).output().expect("번들 코어 실행이 ENOENT 없이 시작된다");
        assert!(out.status.success(), "{out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), home.canonicalize().unwrap().to_string_lossy());
        assert!(s.tractus_cwd().is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn envs(c: &Command) -> HashMap<String, String> {
        c.get_envs().filter_map(|(k, v)| Some((k.to_str()?.to_string(), v?.to_str()?.to_string()))).collect()
    }

    fn llm_env(s: &Settings, cfg: &Path, provider: Option<&str>, shell: impl Fn(&str) -> Option<String>) -> HashMap<String, String> {
        let mut cmd = s.tractus(&["summarize"]);
        let choice = s.llm_choice(provider).unwrap();
        let key = llm_key::load(cfg, choice.provider);
        let set = ask::llm_config(&[&s.tractus_cwd(), &s.home()], &shell);
        cmd.envs(llm_key::env(&choice, key.as_deref(), &shell, &set));
        envs(&cmd)
    }

    fn profiles(items: &[(&str, &str, &str)]) -> BTreeMap<String, llm_key::Profile> {
        items.iter().map(|(p, b, m)| (p.to_string(), llm_key::Profile { base_url: b.to_string(), model: m.to_string(), ..Default::default() })).collect()
    }

    #[test]
    fn saved_key_reaches_only_llm_commands() {
        let root = std::env::temp_dir().join(format!("tractus-llmenv-{}", std::process::id()));
        let (home, cfg) = (root.join("home"), root.join("config"));
        std::fs::create_dir_all(&home).unwrap();
        paths::NO_AUTO.set(true);
        let s = Settings { tractus_bin: "/x/tractus".into(), home: home.to_string_lossy().into_owned(), config_dir: Some(cfg.clone()), ..Default::default() };
        let none = |_: &str| None;
        let key = || llm_env(&s, &cfg, None, none);
        assert_eq!(key(), envs(&s.tractus(&["summarize"])));
        llm_key::save(&cfg, "upstage", "test-key-123").unwrap();
        let e = key();
        assert_eq!((e["UPSTAGE_API_KEY"].as_str(), e["TRACTUS_LLM_PROVIDER"].as_str()), ("test-key-123", "upstage"));
        std::fs::write(home.join(".env.local"), "TRACTUS_LLM_PROVIDER=openai\nTRACTUS_LLM_BASE_URL=https://elsewhere.example.com/v1\nTRACTUS_LLM_MODEL=gpt-env\n").unwrap();
        let e = key();
        assert_eq!((e["UPSTAGE_API_KEY"].as_str(), e["TRACTUS_LLM_PROVIDER"].as_str(), e["TRACTUS_LLM_BASE_URL"].as_str()), ("test-key-123", "upstage", "https://api.upstage.ai/v1"));
        assert_eq!(e["TRACTUS_LLM_MODEL"], "solar-pro4");
        std::fs::write(home.join(".env.local"), "TRACTUS_LLM_PROVIDER=upstage\nTRACTUS_LLM_BASE_URL=https://elsewhere.example.com/v1\nTRACTUS_LLM_MODEL=solar-env\n").unwrap();
        let e = key();
        assert_eq!((e["TRACTUS_LLM_BASE_URL"].as_str(), e.get("TRACTUS_LLM_MODEL")), ("https://api.upstage.ai/v1", None));
        std::fs::write(home.join(".env.local"), "TRACTUS_LLM_PROVIDER=gemma-local\n").unwrap();
        assert_eq!(key(), envs(&s.tractus(&["summarize"])));
        std::fs::remove_file(home.join(".env.local")).unwrap();
        let shell = |k: &str| match k {
            "UPSTAGE_API_KEY" => Some("from-shell".to_string()),
            "TRACTUS_LLM_PROVIDER" => Some("claude".to_string()),
            _ => None,
        };
        let e = llm_env(&s, &cfg, None, shell);
        assert!(!e.contains_key("UPSTAGE_API_KEY") && e["TRACTUS_LLM_PROVIDER"] == "upstage");
        llm_key::delete(&cfg, "upstage").unwrap();
        assert_eq!(key(), envs(&s.tractus(&["summarize"])));
        llm_key::save(&cfg, "upstage", "test-key-123").unwrap();
        let has_key = |env: &[(String, String)]| env.iter().any(|(k, v)| k.contains("API_KEY") || v.contains("test-key-123"));
        assert!(!has_key(&s.child_env()) && !has_key(&s.mcp_spawn().env));
        assert!(s.child_env().contains(&("TRACTUS_EMBED".into(), "kure".into())));
        assert!(!envs(&s.tractus(&["index"])).values().any(|v| v.contains("test-key-123")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn local_embed_preference_never_injects_api_keys() {
        let root = std::env::temp_dir().join(format!("tractus-embenv-{}", std::process::id()));
        let (home, cfg) = (root.join("home"), root.join("config"));
        std::fs::create_dir_all(&home).unwrap();
        paths::NO_AUTO.set(true);
        for p in ["upstage", "openai", "gemini"] {
            llm_key::save(&cfg, p, &format!("key-for-{p}-0000")).unwrap();
        }
        let base = Settings { tractus_bin: "/x/tractus".into(), home: home.to_string_lossy().into_owned(), config_dir: Some(cfg.clone()), ..Default::default() };
        let qwen = Settings { embedding_model: "qwen".into(), ..base.clone() };
        let secrets = |env: &[(String, String)]| env.iter().filter(|(k, v)| k.contains("API_KEY") || v.contains("key-for-")).map(|(k, _)| k.clone()).collect::<Vec<_>>();
        let cmd_env = |c: &Command| c.get_envs().filter_map(|(k, v)| Some((k.to_str()?.to_string(), v?.to_str()?.to_string()))).collect::<Vec<_>>();
        assert!(secrets(&base.mcp_spawn().env).is_empty() && secrets(&base.child_env()).is_empty() && secrets(&cmd_env(&base.tractus(&["index"]))).is_empty());
        assert!(secrets(&qwen.mcp_spawn().env).is_empty() && secrets(&qwen.child_env()).is_empty());
        assert!(base.child_env().contains(&("TRACTUS_EMBED".into(), "kure".into())));
        assert!(qwen.child_env().contains(&("TRACTUS_EMBED".into(), "qwen".into())));
        assert_eq!(Settings::load(Some(r#"{"embedding_model": "../x"}"#)).embedding_model, "kure");
        assert_eq!(Settings::load(Some(r#"{"embedding_provider": "upstage"}"#)).embedding_model, "kure");
        assert_eq!(Settings::load(Some(r#"{"embedding_model": "qwen"}"#)).embedding_model, "qwen");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn injection_follows_the_selected_provider() {
        let root = std::env::temp_dir().join(format!("tractus-llmsel-{}", std::process::id()));
        let (home, cfg) = (root.join("home"), root.join("config"));
        std::fs::create_dir_all(&home).unwrap();
        paths::NO_AUTO.set(true);
        let none = |_: &str| None;
        let base = Settings { tractus_bin: "/x/tractus".into(), home: home.to_string_lossy().into_owned(), config_dir: Some(cfg.clone()), ..Default::default() };
        for p in ["upstage", "openai", "claude", "gemini", "custom"] {
            llm_key::save(&cfg, p, &format!("key-for-{p}-0000")).unwrap();
        }
        let vars = ["UPSTAGE_API_KEY", "OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY", "TRACTUS_LLM_API_KEY"];
        let all = ["upstage", "openai", "claude", "gemini", "custom"];
        let prof: Vec<(String, String)> = all.iter().map(|p| (format!("https://{p}.example.com/v1"), format!("m-{p}"))).collect();
        let s = Settings { llm_profiles: profiles(&all.iter().zip(&prof).map(|(p, (b, m))| (*p, b.as_str(), m.as_str())).collect::<Vec<_>>()), ..base.clone() };
        for (i, p) in all.iter().enumerate() {
            let e = llm_env(&s, &cfg, Some(p), none);
            assert_eq!(e[vars[i]], format!("key-for-{p}-0000"), "{p}");
            assert_eq!(vars.iter().filter(|v| e.contains_key(**v)).count(), 1, "{p}: 선택한 서비스의 키만");
            assert_eq!((e["TRACTUS_LLM_PROVIDER"].as_str(), e["TRACTUS_LLM_BASE_URL"].as_str(), e["TRACTUS_LLM_MODEL"].as_str()), (*p, prof[i].0.as_str(), prof[i].1.as_str()));
            let has_key = |env: &[(String, String)]| env.iter().any(|(k, v)| k.contains("API_KEY") || v.contains("key-for-") || k.starts_with("TRACTUS_LLM_"));
            assert!(!has_key(&s.child_env()) && !has_key(&s.mcp_spawn().env), "{p}");
            let plain = envs(&s.tractus(&["index"]));
            assert!(!plain.keys().any(|k| k.contains("API_KEY") || k.starts_with("TRACTUS_LLM_")) && !plain.values().any(|v| v.contains("key-for-")), "{p}");
        }
        let d = Settings { llm_default: "gemini".into(), ..s.clone() };
        assert_eq!(llm_env(&d, &cfg, None, none)["TRACTUS_LLM_PROVIDER"], "gemini");
        assert_eq!(d.registered(), all);
        assert!(s.llm_choice(Some("../x")).is_err() && s.llm_choice(Some("gemma-local")).is_err());
        llm_key::delete(&cfg, "gemini").unwrap();
        assert_eq!((d.default_provider(), d.registered().contains(&"gemini")), ("upstage", false));
        std::fs::write(home.join(".env"), "TRACTUS_LLM_BASE_URL=http://127.0.0.1:9/v1\nCLAUDE_BASE_URL=http://127.0.0.1:9/v1\n").unwrap();
        let e = llm_env(&base, &cfg, Some("claude"), none);
        assert!(!e.contains_key("TRACTUS_LLM_MODEL") && e["TRACTUS_LLM_PROVIDER"] == "claude");
        assert_eq!(e["TRACTUS_LLM_BASE_URL"], "https://api.anthropic.com/v1");
        std::fs::remove_file(home.join(".env")).unwrap();
        llm_key::delete(&cfg, "claude").unwrap();
        let e = llm_env(&base, &cfg, Some("claude"), none);
        assert!(!e.keys().any(|k| k.contains("API_KEY")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn llm_settings_defaults_and_migration() {
        let old = Settings::load(Some(r#"{"home": "/x", "rec_mode": "hybrid", "after_record": "later"}"#));
        assert_eq!((old.llm_default.as_str(), old.llm_profiles.len(), old.embedding_model.as_str()), ("upstage", 0, "kure"));
        assert_eq!((old.home.as_str(), old.rec_mode.as_str()), ("/x", "hybrid"));
        let sel = Settings::load(Some(r#"{"llm_provider": "claude", "llm_base_url": "https://x.example.com/v1", "llm_model": "claude-x"}"#));
        assert_eq!(sel.llm_default, "claude");
        assert_eq!(sel.llm_profiles["claude"], llm_key::Profile { base_url: "https://x.example.com/v1".into(), model: "claude-x".into(), ..Default::default() });
        assert_eq!(sel.llm_choice(Some("claude")).unwrap().model, "claude-x");
        assert_eq!(sel.llm_choice(Some("openai")).unwrap().model, "");
        let new = Settings::load(Some(r#"{"llm_default": "gemini", "llm_profiles": {"gemini": {"model": "gemini-flash-latest"}, "../x": {"model": "y"}}}"#));
        assert_eq!((new.llm_default.as_str(), new.llm_profiles.len(), new.llm_profiles["gemini"].base_url.as_str()), ("gemini", 1, ""));
        assert_eq!(Settings::load(Some(r#"{"llm_provider": "../etc"}"#)).llm_default, "upstage");
        assert_eq!(Settings::load(Some(r#"{"llm_default": "../etc"}"#)).llm_default, "upstage");
        assert_eq!(Settings::load(None).llm_default, "upstage");
        let raw = serde_json::to_string(&sel.for_save()).unwrap();
        assert!(raw.contains("llm_profiles") && !raw.contains("key") && !raw.contains("llm_provider") && !raw.contains("config_dir"));
    }

    #[test]
    fn llm_test_runs_the_core_with_injected_env() {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let root = std::env::temp_dir().join(format!("tractus-llmtest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, cfg, bin) = (root.join("home"), root.join("config"), root.join("fake-tractus"));
        std::fs::create_dir_all(&home).unwrap();
        paths::NO_AUTO.set(true);

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mock_url = format!("http://127.0.0.1:{port}/v1");
        let auths: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let fail_mode = Arc::new(std::sync::atomic::AtomicU8::new(0));
        let shut = Arc::new(std::sync::atomic::AtomicBool::new(false));

        let a_ref = Arc::clone(&auths);
        let f_ref = Arc::clone(&fail_mode);
        let s_ref = Arc::clone(&shut);
        std::thread::spawn(move || {
            listener.set_nonblocking(true).ok();
            while !s_ref.load(std::sync::atomic::Ordering::Relaxed) {
                if let Ok((mut stream, _)) = listener.accept() {
                    let a_ref = Arc::clone(&a_ref);
                    let f_ref = Arc::clone(&f_ref);
                    std::thread::spawn(move || {
                        let _ = stream.set_nonblocking(false);
                        let mut reader = BufReader::new(stream.try_clone().unwrap());
                        let mut line = String::new();
                        let _ = reader.read_line(&mut line);
                        let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                        let mut auth = String::new();
                        let mut clen = 0usize;
                        loop {
                            let mut h = String::new();
                            if reader.read_line(&mut h).unwrap_or(0) == 0 { break; }
                            let t = h.trim_end_matches(['\r', '\n']);
                            if t.is_empty() { break; }
                            if let Some((k, v)) = t.split_once(':') {
                                if k.trim().eq_ignore_ascii_case("authorization") { auth = v.trim().to_string(); }
                                if k.trim().eq_ignore_ascii_case("content-length") { clen = v.trim().parse().unwrap_or(0); }
                            }
                        }
                        if clen > 0 {
                            let mut buf = vec![0u8; clen];
                            let _ = reader.read_exact(&mut buf);
                        }
                        a_ref.lock().unwrap().push((path.clone(), auth));
                        let (status, body) = match f_ref.load(std::sync::atomic::Ordering::Relaxed) {
                            1 => (401, r#"{"error":{"message":"boom"}}"#.to_string()),
                            2 => (
                                503,
                                r#"{"error":{"code":"auth_unavailable","message":"no auth available; Refresh token: rt_secret999"}}"#.to_string(),
                            ),
                            _ if path.ends_with("/models") => {
                                (200, r#"{"object":"list","data":[{"id":"models/claude-x"}]}"#.to_string())
                            }
                            _ => (200, r#"{"id":"x","choices":[{"message":{"content":"OK"}}]}"#.to_string()),
                        };
                        let resp = format!(
                            "HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    });
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
        });

        let s = Settings {
            tractus_bin: bin.to_string_lossy().into_owned(),
            home: home.to_string_lossy().into_owned(),
            llm_default: "openai".into(),
            llm_profiles: profiles(&[("claude", &mock_url, "claude-x"), ("openai", &mock_url, "gpt-x")]),
            config_dir: Some(cfg.clone()),
            ..Default::default()
        };
        let none = |_: &str| None;
        llm_key::save(&cfg, "claude", "test-key-123").unwrap();
        llm_key::save(&cfg, "openai", "other-key-4567").unwrap();

        let r = llm_key::run_test_for(&s, Some(&cfg), Some("claude"), none).unwrap();
        assert!(r.ok && r.provider.as_deref() == Some("claude"));
        assert_eq!(r.model.as_deref(), Some("claude-x"));
        assert_eq!(r.host.as_deref(), Some(format!("127.0.0.1:{port}").as_str()));
        assert_eq!(llm_key::run_models_for(&s, Some(&cfg), Some("claude"), none).unwrap().models, ["claude-x"]);
        assert_eq!(llm_key::run_models_for(&s, Some(&cfg), None, none).unwrap().models, ["claude-x"]);
        {
            let recorded = auths.lock().unwrap();
            assert_eq!(recorded[0], ("/v1/chat/completions".into(), "Bearer test-key-123".into()));
            assert_eq!(recorded[1], ("/v1/models".into(), "Bearer test-key-123".into()));
            assert_eq!(recorded[2], ("/v1/models".into(), "Bearer other-key-4567".into()));
        }

        fail_mode.store(1, std::sync::atomic::Ordering::Relaxed);
        let r = llm_key::run_test_for(&s, Some(&cfg), Some("claude"), none).unwrap();
        assert_eq!((r.ok, r.code.as_deref()), (false, Some("llm_auth")));
        assert!(r.message.as_deref().unwrap().contains("HTTP 401"));
        let m = llm_key::run_models_for(&s, Some(&cfg), Some("claude"), none).unwrap();
        assert_eq!((m.models.len(), m.code.as_deref()), (0, Some("llm_auth")));

        fail_mode.store(2, std::sync::atomic::Ordering::Relaxed);
        let before_503 = auths.lock().unwrap().len();
        let r = llm_key::run_test_for(&s, Some(&cfg), Some("claude"), none).unwrap();
        assert_eq!((r.ok, r.code.as_deref()), (false, Some("llm_auth")));
        let msg = r.message.as_deref().unwrap();
        assert!(msg.contains("HTTP 503") && !msg.contains("rt_secret999"));
        let before_models_503 = auths.lock().unwrap().len();
        assert_eq!(before_models_503 - before_503, 1);
        let m = llm_key::run_models_for(&s, Some(&cfg), Some("claude"), none).unwrap();
        assert_eq!((m.models.len(), m.code.as_deref()), (0, Some("llm_auth")));
        assert_eq!(auths.lock().unwrap().len() - before_models_503, 1);

        let custom = Settings { llm_profiles: profiles(&[("custom", "https://gw.example.com/v1", "")]), ..s.clone() };
        let r = llm_key::run_test_for(&custom, Some(&cfg), Some("custom"), none).unwrap();
        assert_eq!(r.code.as_deref(), Some("llm_config"));
        assert_eq!(llm_key::run_models_for(&custom, Some(&cfg), Some("custom"), none).unwrap().code.as_deref(), Some("llm_config"));

        fail_mode.store(0, std::sync::atomic::Ordering::Relaxed);
        let local = Settings { llm_profiles: profiles(&[("custom", &mock_url, "local-m")]), ..s.clone() };
        assert!(llm_key::run_test_for(&local, Some(&cfg), Some("custom"), none).unwrap().ok);
        assert!(llm_key::run_test_for(&local, Some(&cfg), Some("../x"), none).is_err());

        shut.store(true, std::sync::atomic::Ordering::Relaxed);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn asr_engine_is_passed_to_transcribe_only() {
        let mut s = Settings { asr_engine: "custom-buzzasr-korean".into(), ..Settings::default() };
        let v = |a: &[&str]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(s.with_asr_engine(v(&["transcribe", "--recording", "/r", "--progress-json"])), v(&["transcribe", "--recording", "/r", "--progress-json", "--engine", "custom-buzzasr-korean"]));
        assert_eq!(s.with_asr_engine(v(&["summarize", "01A"])), v(&["summarize", "01A"]));
        s.asr_engine = String::new();
        assert_eq!(s.with_asr_engine(v(&["transcribe", "x"])), v(&["transcribe", "x"]));
        s.asr_engine = "--bad".into();
        assert_eq!(s.with_asr_engine(v(&["transcribe", "x"])), v(&["transcribe", "x"]));
    }

    #[test]
    fn asr_engine_setting_is_merged_and_cleared() {
        let set = merge_asr_engine(Some(r#"{"ui_lang":"ko"}"#), Some("asr-lite")).unwrap();
        let v: Value = serde_json::from_str(&set).unwrap();
        assert_eq!((v["asr_engine"].as_str(), v["ui_lang"].as_str()), (Some("asr-lite"), Some("ko")));
        let cleared: Value = serde_json::from_str(&merge_asr_engine(Some(&set), None).unwrap()).unwrap();
        assert!(cleared.get("asr_engine").is_none() && cleared["ui_lang"] == "ko");
        assert!(merge_asr_engine(None, Some("a b")).is_err());
    }

    #[test]
    fn rec_mode_saves_only_its_key() {
        let v: Value = serde_json::from_str(&merge_rec_mode(None, "hybrid").unwrap()).unwrap();
        assert_eq!(v, json!({"rec_mode": "hybrid"}));
        let v: Value = serde_json::from_str(&merge_rec_mode(Some(r#"{"home":"/x","rec_mode":"hybrid"}"#), "in_person").unwrap()).unwrap();
        assert_eq!(v, json!({"home": "/x", "rec_mode": "in_person"}));
        assert!(merge_rec_mode(None, "../etc").is_err());
    }

    #[test]
    fn checkup_flag_saves_only_its_key_and_defaults_to_not_done() {
        let v: Value = serde_json::from_str(&merge_flag(None, "checkup_done", true).unwrap()).unwrap();
        assert_eq!(v, json!({"checkup_done": true}));
        let v: Value = serde_json::from_str(&merge_flag(Some(r#"{"home":"/x","checkup_done":false}"#), "checkup_done", true).unwrap()).unwrap();
        assert_eq!(v, json!({"home": "/x", "checkup_done": true}));
        assert_eq!(serde_json::from_str::<Value>(&merge_flag(Some("not json"), "checkup_done", true).unwrap()).unwrap(), json!({"checkup_done": true}));
        let old: Settings = serde_json::from_str(r#"{"home":"/x"}"#).unwrap();
        assert!(!old.checkup_done);
    }

    fn tmp_file(name: &str) -> String {
        let p = std::env::temp_dir().join(format!("tractus-settings-{name}-{}", std::process::id()));
        std::fs::write(&p, "").unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn load_missing_or_broken_file_is_auto() {
        for raw in [None, Some("not json"), Some("{}")] {
            let s = Settings::load(raw);
            assert!(s.tractus_bin.is_empty() && s.rec_bin.is_empty() && s.stale.is_empty(), "{raw:?}");
        }
    }

    #[test]
    fn load_turns_a_missing_saved_path_into_auto_and_reports_it() {
        let alive = tmp_file("alive");
        let raw = json!({"tractus_bin": "/nonexistent/old/tractus", "rec_bin": alive, "home": "/x"}).to_string();
        let s = Settings::load(Some(&raw));
        assert_eq!((s.tractus_bin.as_str(), s.rec_bin.as_str(), s.home.as_str()), ("", alive.as_str(), "/x"));
        assert_eq!(s.stale, ["tractus_bin"]);
    }

    #[test]
    fn load_turns_a_saved_default_into_auto_without_a_report() {
        let default = paths::TRACTUS.auto(None).into_iter().find(|(src, _)| *src == "repo").unwrap().1;
        if !default.is_file() {
            return;
        }
        let s = Settings::load(Some(&json!({"tractus_bin": default}).to_string()));
        assert!(s.tractus_bin.is_empty() && s.stale.is_empty());
    }

    #[test]
    fn save_never_pins_resolved_defaults_but_keeps_what_the_user_typed() {
        let mine = tmp_file("mine");
        let default = paths::TRACTUS.auto(None).into_iter().find(|(src, _)| *src == "repo").unwrap().1.to_string_lossy().into_owned();
        let saved = Settings { tractus_bin: default, rec_bin: mine.clone(), stale: vec!["x".into()], ..Default::default() }.for_save();
        assert_eq!((saved.tractus_bin.as_str(), saved.rec_bin.as_str()), ("", mine.as_str()));
        assert!(saved.stale.is_empty());
        let raw = serde_json::to_string(&saved).unwrap();
        assert!(!raw.contains("stale") && raw.contains(r#""tractus_bin":"""#));
        assert_eq!(Settings { tractus_bin: "/typed/not/yet".into(), ..Default::default() }.for_save().tractus_bin, "/typed/not/yet");
    }

    #[test]
    fn the_settings_form_saves_only_its_own_keys() {
        let cur = Settings { list_sort: "title".into(), checkup_done: true, home: "/old".into(), ..Settings::default() };
        let form = Settings { list_sort: "updated".into(), checkup_done: false, home: "/new".into(), live_captions: true, ..Settings::default() };
        let out = apply_form(cur, form);
        assert_eq!((out.home.as_str(), out.live_captions), ("/new", true));
        assert_eq!((out.list_sort.as_str(), out.checkup_done), ("title", true));
    }

    #[test]
    fn settings_writes_are_atomic_and_never_lose_a_concurrent_key() {
        let dir = std::env::temp_dir().join(format!("tractus-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        let _ = std::fs::remove_dir_all(&dir);
        let threads: Vec<_> = (0..8)
            .map(|n| {
                let path = path.clone();
                std::thread::spawn(move || patch_settings(&path, |raw| merge_flag(raw, &format!("k{n}"), true)).unwrap())
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!((0..8).all(|n| v[format!("k{n}")] == true), "{v}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
