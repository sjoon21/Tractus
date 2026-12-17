use super::expand;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Resolved {
    pub path: String,
    pub source: &'static str,
}

pub struct Bin {
    env: &'static str,
    bundle: &'static str,
    repo: &'static str,
    known: &'static [&'static str],
}

#[cfg(not(windows))]
pub const TRACTUS: Bin = Bin { env: "TRACTUS_BIN", bundle: "runtime/bin/tractus", repo: "app/src-tauri/target/release/tractus", known: &["~/.local/bin/tractus", "/opt/homebrew/bin/tractus"] };
#[cfg(not(windows))]
pub const REC: Bin = Bin { env: "TRACTUS_REC_BIN", bundle: "bin/tractus-rec", repo: "recorder/.build/release/tractus-rec", known: &[] };
#[cfg(windows)]
pub const TRACTUS: Bin = Bin { env: "TRACTUS_BIN", bundle: "runtime/tractus.exe", repo: "app/src-tauri/target/release/tractus.exe", known: &["~/.local/bin/tractus.exe"] };
#[cfg(windows)]
pub const REC: Bin = Bin { env: "TRACTUS_REC_BIN", bundle: "bin/tractus-rec.exe", repo: "recorder/win/target/release/tractus-rec.exe", known: &[] };

#[cfg(test)]
thread_local! {
    pub static NO_AUTO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).unwrap_or(Path::new("/")).to_path_buf()
}

fn lossy(p: PathBuf) -> String {
    p.to_string_lossy().into_owned()
}

impl Bin {
    fn in_bundle(&self, exe: Option<&Path>) -> Option<PathBuf> {
        let dir = exe?.parent()?;
        #[cfg(not(windows))]
        let dir = dir.parent()?.join("Resources");
        Some(dir.join(self.bundle))
    }

    pub fn auto(&self, exe: Option<&Path>) -> Vec<(&'static str, PathBuf)> {
        #[cfg(test)]
        if NO_AUTO.get() {
            return vec![];
        }
        self.in_bundle(exe).map(|b| ("bundle", b)).into_iter().chain([("repo", repo_root().join(self.repo))]).chain(self.known.iter().map(|k| ("known", expand(k)))).collect()
    }

    pub fn resolve(&self, user: &str, env: Option<String>, exe: Option<&Path>) -> Resolved {
        let user = (!user.is_empty()).then(|| expand(user));
        let env = env.filter(|e| !e.is_empty()).map(|e| expand(&e));
        let hit = user.iter().map(|p| ("custom", p.clone())).chain(env.map(|p| ("env", p))).chain(self.auto(exe)).find(|(_, p)| p.is_file());
        match hit {
            Some((source, p)) => Resolved { path: lossy(p), source },
            None => Resolved { path: lossy(user.unwrap_or_else(|| repo_root().join(self.repo))), source: "none" },
        }
    }

    pub fn find(&self, user: &str) -> Resolved {
        self.resolve(user, std::env::var(self.env).ok(), std::env::current_exe().ok().as_deref())
    }

    pub fn is_default(&self, saved: &str) -> bool {
        let v = expand(saved);
        self.auto(std::env::current_exe().ok().as_deref()).iter().any(|(_, p)| *p == v)
    }
}

pub fn core_args(program: &Path) -> &'static [&'static str] {
    const PYTHON_CORE: &[&str] = &["-I", "-B", "-u", "-X", "utf8", "-m", "tractus.cli"];
    if cfg!(windows) && program.file_name().is_some_and(|n| n.eq_ignore_ascii_case("python.exe")) { PYTHON_CORE } else { &[] }
}

pub fn is_bundled(exe: Option<&Path>) -> bool {
    TRACTUS.in_bundle(exe).is_some_and(|p| p.is_file())
}

#[tauri::command]
pub fn update_available() -> bool {
    checks_updates(std::env::current_exe().ok().as_deref())
}

fn checks_updates(exe: Option<&Path>) -> bool {
    cfg!(target_os = "macos") && is_bundled(exe)
}

pub fn release_notes_url(version: &str, lang: &str) -> Option<String> {
    let v = version.trim_start_matches('v');
    let parts: Vec<&str> = v.split('.').collect();
    let ok = parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.len() <= 4 && p.bytes().all(|b| b.is_ascii_digit()));
    ok.then(|| format!("https://sjoon21.github.io/Tractus/{}releases/v{v}/", if lang == "ko" { "ko/" } else { "" }))
}

pub fn sync_risk(home: &Path) -> Option<&'static str> {
    home.ancestors().find_map(|a| {
        let name = a.file_name()?.to_str()?;
        if a.ends_with("Library/Mobile Documents") {
            Some("iCloud Drive")
        } else if name.starts_with("Dropbox") {
            Some("Dropbox")
        } else if name.starts_with("OneDrive") {
            Some("OneDrive")
        } else if name.starts_with("GoogleDrive") || name == "Google Drive" {
            Some("Google Drive")
        } else if a.join(".obsidian").is_dir() {
            Some("Obsidian")
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn release_notes_url_takes_only_a_version() {
        assert_eq!(release_notes_url("0.4.2", "ko").as_deref(), Some("https://sjoon21.github.io/Tractus/ko/releases/v0.4.2/"));
        assert_eq!(release_notes_url("v0.4.2", "en").as_deref(), Some("https://sjoon21.github.io/Tractus/releases/v0.4.2/"));
        for bad in ["", "0.4", "0.4.2.1", "0.4.x", "../0.4.2", "0.4.2/../../x", "1.2.3-beta", "12345.0.0"] {
            assert_eq!(release_notes_url(bad, "en"), None, "{bad}");
        }
    }

    use super::*;
    use std::fs;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tractus-paths-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn layout(d: &Path, app: &str) -> (PathBuf, PathBuf) {
        if cfg!(windows) {
            (d.join(app).join("app.exe"), d.join(app))
        } else {
            (d.join(format!("{app}.app/Contents/MacOS/app")), d.join(format!("{app}.app/Contents/Resources")))
        }
    }

    fn touch(p: &Path) -> String {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "").unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn user_then_env_then_bundle_in_that_order() {
        let d = tmp("order");
        let (exe, res) = layout(&d, "Tractus");
        let bundled = touch(&res.join(TRACTUS.bundle));
        let (mine, from_env) = (touch(&d.join("mine")), touch(&d.join("env")));
        let r = |user: &str, env: Option<&str>| TRACTUS.resolve(user, env.map(String::from), Some(&exe));
        assert_eq!(r(&mine, Some(&from_env)), Resolved { path: mine.clone(), source: "custom" });
        assert_eq!(r("", Some(&from_env)), Resolved { path: from_env.clone(), source: "env" });
        assert_eq!(r("/nonexistent/x", Some(&from_env)).source, "env");
        assert_eq!(r("/nonexistent/x", Some("/nonexistent/y")), Resolved { path: bundled, source: "bundle" });
        assert_eq!(r("", Some("")).source, "bundle");
    }

    #[test]
    fn bundle_path_is_relative_to_the_running_exe_and_recorder_has_its_own_folder() {
        let d = tmp("bundle");
        let (exe, res) = layout(&d, "A");
        let (core, rec) = (touch(&res.join(TRACTUS.bundle)), touch(&res.join(REC.bundle)));
        assert_eq!(TRACTUS.resolve("", None, Some(&exe)), Resolved { path: core, source: "bundle" });
        assert_eq!(REC.resolve("", None, Some(&exe)), Resolved { path: rec, source: "bundle" });
        NO_AUTO.set(true);
        let none = TRACTUS.resolve("", None, Some(&exe));
        assert_eq!(none.source, "none");
        assert!(none.path.ends_with(TRACTUS.repo), "{}", none.path);
        NO_AUTO.set(false);
    }

    #[test]
    fn is_bundled_only_when_the_core_sits_next_to_the_exe_in_resources() {
        let d = tmp("bundled");
        let (exe, res) = layout(&d, "Tractus");
        assert!(!is_bundled(Some(&exe)), "runtime/ 이 없으면 저장소 빌드다");
        touch(&res.join(TRACTUS.bundle));
        assert!(is_bundled(Some(&exe)));
        assert!(!is_bundled(None));
        assert_eq!(checks_updates(Some(&exe)), cfg!(target_os = "macos"));
    }

    #[test]
    fn core_args_only_for_the_bundled_windows_python() {
        assert!(core_args(Path::new("/x/runtime/bin/tractus")).is_empty());
        assert!(core_args(Path::new("/x/.venv/Scripts/tractus.exe")).is_empty());
        assert_eq!(core_args(Path::new("/x/runtime/python.exe")).ends_with(&["-m", "tractus.cli"]), cfg!(windows));
    }

    #[test]
    fn defaults_are_recognised_so_save_never_pins_them() {
        let repo_default = repo_root().join(TRACTUS.repo).to_string_lossy().into_owned();
        assert!(TRACTUS.is_default(&repo_default));
        assert!(TRACTUS.is_default(TRACTUS.known[0]));
        assert!(!TRACTUS.is_default("/somewhere/else/tractus"));
        assert!(REC.is_default(&repo_root().join(REC.repo).to_string_lossy()));
    }

    #[test]
    fn sync_risk_sees_sync_folders_and_obsidian_vaults() {
        let d = tmp("risk");
        let mk = |rel: &str| {
            let p = d.join(rel);
            fs::create_dir_all(&p).unwrap();
            p
        };
        assert_eq!(sync_risk(&mk("plain/Tractus")), None);
        assert_eq!(sync_risk(&mk("Library/Mobile Documents/com~apple~CloudDocs/Tractus")), Some("iCloud Drive"));
        assert_eq!(sync_risk(&mk("Library/CloudStorage/Dropbox/Tractus")), Some("Dropbox"));
        assert_eq!(sync_risk(&mk("Library/CloudStorage/OneDrive-Personal/x/Tractus")), Some("OneDrive"));
        assert_eq!(sync_risk(&mk("Library/CloudStorage/GoogleDrive-a@b.c/My Drive/Tractus")), Some("Google Drive"));
        let vault = mk("vault/notes/Tractus");
        assert_eq!(sync_risk(&vault), None);
        fs::create_dir_all(d.join("vault/.obsidian")).unwrap();
        assert_eq!(sync_risk(&vault), Some("Obsidian"));
        assert_eq!(sync_risk(&d.join("vault/not-created-yet")), Some("Obsidian"));
    }
}
