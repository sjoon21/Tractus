use crate::i18n::{t, tv};
use crate::{blocking, paths, procs, AppState, Settings};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tauri::State;
use tractus_core::fs_compat::write_atomic_restricted;

const NAME: &str = "tractus";
const PLUGIN: &str = "tractus@tractus";
const ARGS: [&str; 2] = ["mcp", "--app"];
const RUN_LIMIT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, PartialEq)]
enum AiApp {
    ClaudeCode,
    Codex,
    ClaudeDesktop,
}

const AI_APPS: [AiApp; 3] = [AiApp::ClaudeCode, AiApp::Codex, AiApp::ClaudeDesktop];

impl AiApp {
    fn id(self) -> &'static str {
        match self {
            AiApp::ClaudeCode => "claude-code",
            AiApp::Codex => "codex",
            AiApp::ClaudeDesktop => "claude-desktop",
        }
    }

    fn parse(id: &str) -> Result<Self, String> {
        AI_APPS.into_iter().find(|a| a.id() == id).ok_or_else(|| tv("알 수 없는 AI 앱입니다: {id}", &[("id", id.into())]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum LinkState {
    Missing,
    Off,
    On,
    Other,
    Plugin,
}

#[derive(Debug, Serialize)]
pub struct AiAppLink {
    id: &'static str,
    state: LinkState,
    file: String,
    current: Option<String>,
}

#[derive(Debug, PartialEq)]
struct Entry {
    command: String,
    args: Vec<String>,
}

impl Entry {
    fn read(v: &Value) -> Option<Self> {
        let args = v["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(String::from)).collect();
        Some(Entry { command: v["command"].as_str()?.into(), args })
    }

    fn line(&self) -> String {
        std::iter::once(self.command.as_str()).chain(self.args.iter().map(String::as_str)).collect::<Vec<_>>().join(" ")
    }
}

struct Machine {
    home: PathBuf,
    search: Vec<PathBuf>,
    claude_dir: Option<PathBuf>,
    codex_dir: Option<PathBuf>,
    desktop: Vec<PathBuf>,
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    found.sort();
    found.reverse();
    found
}

impl Machine {
    fn this() -> Option<Self> {
        let home = tractus_core::models_registry::user_home_dir()?;
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let mut search: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
        search.push(home.join(".local/bin"));
        let desktop = if cfg!(windows) {
            search.extend(var("APPDATA").map(|d| d.join("npm")));
            let store = var("LOCALAPPDATA")
                .map(|d| children(&d.join("Packages")))
                .unwrap_or_default()
                .into_iter()
                .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Claude_")))
                .map(|p| p.join("LocalCache/Roaming/Claude"));
            store.chain(var("APPDATA").map(|d| d.join("Claude"))).collect()
        } else {
            search.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
            search.extend([".claude/local", ".npm-global/bin", ".bun/bin", ".volta/bin"].map(|d| home.join(d)));
            search.extend(children(&home.join(".nvm/versions/node")).into_iter().map(|v| v.join("bin")));
            vec![home.join("Library/Application Support/Claude")]
        };
        Some(Machine { claude_dir: var("CLAUDE_CONFIG_DIR"), codex_dir: var("CODEX_HOME"), home, search, desktop })
    }

    fn find(&self, tool: &str) -> Option<PathBuf> {
        let names: Vec<String> = if cfg!(windows) { vec![format!("{tool}.exe"), format!("{tool}.cmd")] } else { vec![tool.into()] };
        self.search.iter().flat_map(|d| names.iter().map(|n| d.join(n))).find(|p| p.is_absolute() && tractus_core::fs_compat::is_executable(p))
    }

    fn run(&self, tool: &str, args: &[&str]) -> Result<String, String> {
        let program = self.find(tool).ok_or_else(|| tv("{name}를 찾지 못했습니다.", &[("name", tool.into())]))?;
        let path: OsString = std::env::join_paths(program.parent().map(Path::to_path_buf).iter().chain(&self.search)).unwrap_or_default();
        let mut cmd = procs::command(&program);
        cmd.args(args).env("PATH", path).current_dir(&self.home).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        for (key, dir) in [("CLAUDE_CONFIG_DIR", &self.claude_dir), ("CODEX_HOME", &self.codex_dir)] {
            if let Some(dir) = dir {
                cmd.env(key, dir);
            }
        }
        let mut child = procs::spawn(&mut cmd).map_err(|e| e.to_string())?;
        let started = Instant::now();
        while child.try_wait().map_err(|e| e.to_string())?.is_none() {
            if started.elapsed() > RUN_LIMIT {
                procs::kill_tree(&mut child);
                let _ = child.wait();
                return Err(tv("{name}가 응답하지 않습니다.", &[("name", tool.into())]));
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        Err(String::from_utf8_lossy(&out.stderr).trim().chars().take(400).collect())
    }

    fn file(&self, app: AiApp) -> PathBuf {
        match app {
            AiApp::ClaudeCode => self.claude_dir.as_ref().unwrap_or(&self.home).join(".claude.json"),
            AiApp::Codex => self.codex_dir.clone().unwrap_or_else(|| self.home.join(".codex")).join("config.toml"),
            AiApp::ClaudeDesktop => self.desktop_dir().unwrap_or(&self.home).join("claude_desktop_config.json"),
        }
    }

    fn desktop_dir(&self) -> Option<&Path> {
        self.desktop.iter().map(PathBuf::as_path).find(|d| d.is_dir())
    }

    fn has_plugin(&self) -> bool {
        let dir = self.claude_dir.clone().unwrap_or_else(|| self.home.join(".claude"));
        read_json(&dir.join("settings.json")).is_ok_and(|v| v["enabledPlugins"][PLUGIN] == true)
    }

    fn entry(&self, app: AiApp) -> Option<Entry> {
        if app == AiApp::Codex {
            let raw = self.run("codex", &["mcp", "get", NAME, "--json"]).ok()?;
            return Entry::read(&serde_json::from_str::<Value>(&raw).ok()?["transport"]);
        }
        Entry::read(&read_json(&self.file(app)).ok()?["mcpServers"][NAME])
    }

    fn installed(&self, app: AiApp) -> bool {
        match app {
            AiApp::ClaudeCode => self.find("claude").is_some(),
            AiApp::Codex => self.find("codex").is_some(),
            AiApp::ClaudeDesktop => self.desktop_dir().is_some(),
        }
    }

    fn status(&self, app: AiApp, ours: &Entry) -> AiAppLink {
        let installed = self.installed(app);
        let entry = installed.then(|| self.entry(app)).flatten();
        let state = match &entry {
            _ if !installed => LinkState::Missing,
            Some(e) if e == ours => LinkState::On,
            Some(_) => LinkState::Other,
            None if app == AiApp::ClaudeCode && self.has_plugin() => LinkState::Plugin,
            None => LinkState::Off,
        };
        let current = entry.filter(|_| state == LinkState::Other).map(|e| e.line());
        AiAppLink { id: app.id(), state, file: self.file(app).to_string_lossy().into_owned(), current }
    }

    fn set(&self, app: AiApp, ours: Option<&Entry>) -> Result<(), String> {
        let add = |tool: &str, options: &[&str], e: &Entry| {
            let command = std::iter::once(e.command.as_str()).chain(e.args.iter().map(String::as_str));
            let args: Vec<&str> = ["mcp", "add", NAME].into_iter().chain(options.iter().copied()).chain(["--"]).chain(command).collect();
            self.run(tool, &args).map(drop)
        };
        match app {
            AiApp::ClaudeCode => {
                if self.entry(app).is_some() {
                    self.run("claude", &["mcp", "remove", "--scope", "user", NAME])?;
                }
                ours.map_or(Ok(()), |e| add("claude", &["--scope", "user"], e))
            }
            AiApp::Codex => match ours {
                Some(e) => add("codex", &[], e),
                None => self.run("codex", &["mcp", "remove", NAME]).map(drop),
            },
            AiApp::ClaudeDesktop => set_in_file(&self.file(app), ours),
        }
    }
}

fn read_json(path: &Path) -> Result<Value, String> {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({})),
        Err(e) => return Err(e.to_string()),
    };
    let raw = raw.trim_start_matches('\u{feff}');
    if raw.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(raw).map_err(|e| e.to_string())
}

fn set_in_file(path: &Path, ours: Option<&Entry>) -> Result<(), String> {
    let broken = |e: String| tv("설정 파일을 읽을 수 없어 고치지 않았습니다: {path}\n{e}", &[("path", path.display().to_string()), ("e", e)]);
    let mut root = match read_json(path).map_err(&broken)? {
        Value::Object(root) => root,
        _ => return Err(broken("not an object".into())),
    };
    let servers = root.entry("mcpServers").or_insert_with(|| Value::Object(Map::new()));
    let servers = servers.as_object_mut().ok_or_else(|| broken("mcpServers".into()))?;
    match ours {
        Some(e) => drop(servers.insert(NAME.into(), json!({ "command": e.command, "args": e.args }))),
        None => drop(servers.remove(NAME)),
    }
    let raw = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    write_atomic_restricted(&real, &format!("{raw}\n")).map_err(|e| tv("설정을 저장할 수 없습니다\n{e}", &[("e", e.to_string())]))
}

fn is_temporary(program: &Path) -> bool {
    let p = program.to_string_lossy();
    cfg!(target_os = "macos") && (p.starts_with("/Volumes/") || p.contains("/AppTranslocation/"))
}

fn ours(s: &Settings) -> Entry {
    let program = s.tractus_path();
    let args = paths::core_args(&program).iter().chain(&ARGS).map(|a| a.to_string()).collect();
    Entry { command: program.to_string_lossy().into_owned(), args }
}

fn machine() -> Result<Machine, String> {
    Machine::this().ok_or_else(|| t("사용자 폴더를 찾을 수 없습니다"))
}

#[tauri::command]
pub async fn ai_apps(state: State<'_, AppState>) -> Result<Vec<AiAppLink>, String> {
    let s = state.settings();
    blocking(move || {
        let (m, ours) = (machine()?, ours(&s));
        Ok(AI_APPS.into_iter().map(|a| m.status(a, &ours)).collect())
    })
    .await
}

#[tauri::command]
pub async fn ai_app_set(state: State<'_, AppState>, id: String, connect: bool) -> Result<AiAppLink, String> {
    let s = state.settings();
    blocking(move || {
        let (app, m, ours) = (AiApp::parse(&id)?, machine()?, ours(&s));
        if connect && is_temporary(Path::new(&ours.command)) {
            return Err(t("Tractus를 응용 프로그램 폴더로 옮긴 뒤 다시 연결하세요."));
        }
        m.set(app, connect.then_some(&ours)).map_err(|e| tv("연결 설정을 바꾸지 못했습니다\n{e}", &[("e", e)]))?;
        Ok(m.status(app, &ours))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine_at(root: &Path) -> Machine {
        let _ = fs::remove_dir_all(root);
        fs::create_dir_all(root.join("Claude")).unwrap();
        Machine { home: root.into(), search: vec![root.join("bin")], claude_dir: None, codex_dir: None, desktop: vec![root.join("missing"), root.join("Claude")] }
    }

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("tractus-connect-{name}-{}", std::process::id()))
    }

    fn entry(command: &str) -> Entry {
        Entry { command: command.into(), args: ARGS.map(String::from).to_vec() }
    }

    #[test]
    fn claude_desktop_file_keeps_everything_else() {
        let root = tmp("desktop");
        let m = machine_at(&root);
        let (app, ours) = (AiApp::ClaudeDesktop, entry("/A/tractus"));
        let file = m.file(app);
        assert_eq!(m.status(app, &ours).state, LinkState::Off);
        fs::write(&file, r#"{"zoom":1,"mcpServers":{"other":{"command":"x","env":{"K":"v"}}},"globalShortcut":"a"}"#).unwrap();
        m.set(app, Some(&ours)).unwrap();
        assert_eq!(m.status(app, &ours).state, LinkState::On);
        let v = read_json(&file).unwrap();
        assert_eq!(v["mcpServers"]["other"], json!({"command": "x", "env": {"K": "v"}}));
        assert_eq!((&v["zoom"], &v["globalShortcut"]), (&json!(1), &json!("a")));

        let moved = m.status(app, &entry("/B/tractus"));
        assert_eq!((moved.state, moved.current.as_deref()), (LinkState::Other, Some("/A/tractus mcp --app")));
        m.set(app, None).unwrap();
        assert_eq!(m.status(app, &ours).state, LinkState::Off);
        assert_eq!(read_json(&file).unwrap()["mcpServers"]["other"]["command"], "x");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_broken_settings_file_is_left_alone() {
        let root = tmp("broken");
        let m = machine_at(&root);
        let file = m.file(AiApp::ClaudeDesktop);
        for bad in ["{ broken", "[]", r#"{"mcpServers":[]}"#] {
            fs::write(&file, bad).unwrap();
            assert!(m.set(AiApp::ClaudeDesktop, Some(&entry("/A/tractus"))).is_err(), "{bad}");
            assert_eq!(fs::read_to_string(&file).unwrap(), bad);
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn claude_code_shows_a_plugin_and_a_missing_tool() {
        let root = tmp("plugin");
        let m = machine_at(&root);
        let ours = entry("/A/tractus");
        assert_eq!(m.status(AiApp::ClaudeCode, &ours).state, LinkState::Missing);
        assert_eq!(m.status(AiApp::Codex, &ours).state, LinkState::Missing);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::create_dir_all(root.join("bin")).unwrap();
            fs::create_dir_all(root.join(".claude")).unwrap();
            let tool = root.join("bin/claude");
            fs::write(&tool, "#!/bin/sh\necho boom >&2\nexit 1\n").unwrap();
            fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(m.status(AiApp::ClaudeCode, &ours).state, LinkState::Off);
            assert_eq!(m.set(AiApp::ClaudeCode, Some(&ours)).unwrap_err(), "boom");
            fs::write(root.join(".claude/settings.json"), r#"{"enabledPlugins":{"tractus@tractus":true}}"#).unwrap();
            assert_eq!(m.status(AiApp::ClaudeCode, &ours).state, LinkState::Plugin);
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_disk_image_path_is_temporary() {
        assert_eq!(is_temporary(Path::new("/Volumes/Tractus/Tractus.app/x")), cfg!(target_os = "macos"));
        assert!(!is_temporary(Path::new("/Applications/Tractus.app/x")));
    }

    #[test]
    #[ignore = "needs the real claude and codex commands"]
    fn real_tools_connect_and_disconnect_in_a_throwaway_home() {
        let root = tmp("real");
        let mut m = Machine::this().unwrap();
        let _ = fs::remove_dir_all(&root);
        for dir in ["claude", "codex"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        (m.claude_dir, m.codex_dir) = (Some(root.join("claude")), Some(root.join("codex")));
        for app in [AiApp::ClaudeCode, AiApp::Codex] {
            assert_eq!(m.status(app, &entry("/A/tractus")).state, LinkState::Off, "{app:?}");
            for exe in ["/A/tractus", "/B with space/tractus"] {
                m.set(app, Some(&entry(exe))).unwrap();
                assert_eq!(m.status(app, &entry(exe)).state, LinkState::On, "{app:?} {exe}");
            }
            assert!(m.file(app).is_file(), "{app:?}");
            m.set(app, None).unwrap();
            assert_eq!(m.status(app, &entry("/A/tractus")).state, LinkState::Off, "{app:?}");
        }
        fs::remove_dir_all(&root).unwrap();
    }
}
