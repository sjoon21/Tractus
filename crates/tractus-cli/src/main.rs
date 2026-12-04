//! `tractus` 네이티브 CLI 및 stdio JSON-RPC MCP 서버 엔트리포인트.

mod cli_index;
mod cli_models;
mod cli_voices;
mod mcp;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use tractus_core::doctor::DoctorEnv;
use tractus_core::models_registry::{
    expand_user_path, resolve_models_dir, user_home_dir, Platform,
};
use tractus_llm::models_download::DownloadConfig;
use tractus_llm::resolve_all_env;

pub struct ResolvedEnv {
    pub home: PathBuf,
    pub cwd: PathBuf,
    pub models_dir: PathBuf,
    pub lang_en: bool,
    pub env_map: BTreeMap<String, String>,
    pub exe_path: Option<PathBuf>,
    pub repo_root: Option<PathBuf>,
}

impl ResolvedEnv {
    fn resolve() -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let pre_env = resolve_all_env(&[cwd.as_path()]);
        let user_home = user_home_dir();
        let home = pre_env
            .get("TRACTUS_HOME")
            .filter(|v| !v.is_empty())
            .map(|v| expand_user_path(v, user_home.as_deref()))
            .unwrap_or_else(|| expand_user_path("~/Tractus", user_home.as_deref()));

        let env_map = resolve_all_env(&[cwd.as_path(), home.as_path()]);
        let models_dir = resolve_models_dir(
            None,
            env_map.get("TRACTUS_MODELS_DIR").map(String::as_str),
            &home,
            Platform::current(),
        );
        let lang_en = env_map
            .get("TRACTUS_LANG")
            .is_some_and(|v| v.eq_ignore_ascii_case("en"));
        let exe_path = std::env::current_exe().ok();
        let repo_root = detect_repo_root(exe_path.as_deref(), &cwd);
        Self {
            home,
            cwd,
            models_dir,
            lang_en,
            env_map,
            exe_path,
            repo_root,
        }
    }

    pub fn doctor_env(&self) -> DoctorEnv {
        let rec_rel = if cfg!(windows) {
            "recorder/win/target/release/tractus-rec.exe"
        } else {
            "recorder/.build/release/tractus-rec"
        };
        let diar_rel = if cfg!(windows) {
            "recorder/diar/.build/release/tractus-diar.exe"
        } else {
            "recorder/diar/.build/release/tractus-diar"
        };
        let rec_name = if cfg!(windows) {
            "tractus-rec.exe"
        } else {
            "tractus-rec"
        };
        let diar_name = if cfg!(windows) {
            "tractus-diar.exe"
        } else {
            "tractus-diar"
        };

        let rec_bin = self.tool_bin("TRACTUS_REC_BIN", rec_name, rec_rel);
        let diar_bin = self.tool_bin("TRACTUS_DIAR_BIN", diar_name, diar_rel);
        let bundled_ffmpeg = self.bundled_ffmpeg();
        DoctorEnv::from_runtime(
            self.models_dir.clone(),
            self.home.clone(),
            rec_bin,
            diar_bin,
            bundled_ffmpeg,
            self.repo_root.clone(),
        )
    }

    pub fn download_config(&self) -> DownloadConfig {
        let doc = self.doctor_env();
        let mut cfg = DownloadConfig::from_env(Some(doc.diar_bin), self.repo_root.clone());
        if let Some(ep) = self
            .env_map
            .get("HF_ENDPOINT")
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
        {
            cfg.hf_endpoint = Some(ep);
        }
        if let Some(tok) = self
            .env_map
            .get("HF_TOKEN")
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.env_map
                    .get("HUGGING_FACE_HUB_TOKEN")
                    .filter(|s| !s.is_empty())
            })
        {
            cfg.hf_token = Some(tok.clone());
        }
        cfg
    }

    fn tool_bin(&self, env_key: &str, name: &str, repo_rel: &str) -> PathBuf {
        if let Some(val) = self.env_map.get(env_key).filter(|s| !s.is_empty()) {
            return expand_user_path(val, user_home_dir().as_deref());
        }
        let repo_cand = self
            .repo_root
            .as_ref()
            .map(|r| r.join(repo_rel))
            .unwrap_or_else(|| PathBuf::from(repo_rel));
        if let Some(bundle) = self.bundled_tool(name) {
            if bundle.is_file() {
                return bundle;
            }
            if repo_cand.is_file() {
                return repo_cand;
            }
            return if self.repo_root.is_some() {
                repo_cand
            } else {
                bundle
            };
        }
        repo_cand
    }

    fn bundled_tool(&self, name: &str) -> Option<PathBuf> {
        let exe = self.exe_path.as_deref()?;
        if cfg!(windows) {
            let parent = exe.parent()?;
            return Some(parent.join("bin").join(name));
        }
        // macOS app bundle: <App>.app/Contents/MacOS/tractus -> ../Resources/bin/<name>
        // or inside runtime/bin/tractus -> ../../bin/<name>
        let parent = exe.parent()?;
        if parent.file_name().is_some_and(|n| n == "MacOS") {
            if let Some(contents) = parent.parent() {
                return Some(contents.join("Resources").join("bin").join(name));
            }
        }
        None
    }

    fn bundled_ffmpeg(&self) -> Option<PathBuf> {
        if cfg!(windows) {
            self.exe_path
                .as_deref()
                .and_then(Path::parent)
                .map(|p| p.join("bin").join("ffmpeg.exe"))
        } else {
            None
        }
    }
}

fn detect_repo_root(exe: Option<&Path>, cwd: &Path) -> Option<PathBuf> {
    if let Some(ex) = exe {
        let in_bundle = ex
            .components()
            .any(|c| c.as_os_str().to_string_lossy().ends_with(".app"));
        if !in_bundle {
            for anc in ex.ancestors() {
                if anc.join("recorder").join("Package.swift").is_file() {
                    return Some(anc.to_path_buf());
                }
            }
        }
    }
    if cwd.join("recorder").join("Package.swift").is_file() {
        return Some(cwd.to_path_buf());
    }
    None
}

fn print_help() {
    println!(
        "tractus {} — Local-first 노트·녹음 CLI\n\n사용법:\n  tractus mcp\n  tractus index [--rebuild]\n  tractus doctor [--json]\n  tractus models <list|download|add|remove|move|prune>\n  tractus voices <list|enroll|forget|match>",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        print_help();
        return ExitCode::SUCCESS;
    }
    if matches!(args[0].as_str(), "-V" | "--version") {
        println!("tractus {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let env = ResolvedEnv::resolve();
    let code = match args[0].as_str() {
        "mcp" => mcp::run_stdio(env.home, env.cwd, env.models_dir),
        "index" => cli_index::run_index(&env, &args[1..]),
        "doctor" => cli_models::run_doctor(&env, &args[1..]),
        "models" => cli_models::run_models(&env, &args[1..]),
        "voices" => cli_voices::run_voices(&env, &args[1..]),
        other => {
            eprintln!("알 수 없는 명령: {other}");
            2
        }
    };
    ExitCode::from((code & 0xff) as u8)
}
