//! `tractus` 네이티브 CLI 및 stdio JSON-RPC MCP 서버 엔트리포인트.

mod cli_ai;
mod cli_edit;
mod cli_index;
mod cli_models;
mod cli_notes;
mod cli_transcribe;
mod cli_voices;
mod mcp;

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use tractus_core::doctor::DoctorEnv;
use tractus_core::models_registry::{
    expand_user_path, resolve_models_dir, user_home_dir, ModelWords, Platform,
};
use tractus_core::store::DocWords;
use tractus_core::summary_io::SummaryWords;
use tractus_index::Index;
use tractus_llm::models_download::DownloadConfig;
use tractus_llm::resolve_all_env;

pub(crate) fn doc_words(lang_en: bool) -> DocWords {
    if lang_en {
        DocWords {
            not_converted: "Not transcribed yet.".to_string(),
            memo: "Memo".to_string(),
            bookmark: "Bookmark".to_string(),
            speaker: "Speaker {n}".to_string(),
        }
    } else {
        DocWords::korean()
    }
}

pub(crate) fn summary_words(lang_en: bool) -> SummaryWords {
    if lang_en {
        SummaryWords::english()
    } else {
        SummaryWords::korean()
    }
}

pub(crate) fn model_words(lang_en: bool) -> ModelWords {
    if lang_en {
        ModelWords::english()
    } else {
        ModelWords::korean()
    }
}

pub(crate) fn msg<'a>(lang_en: bool, ko: &'a str, en: &'a str) -> &'a str {
    if lang_en { en } else { ko }
}

pub(crate) fn emit_json_line(v: &Value) {
    if let Ok(line) = serde_json::to_string(v) {
        let mut out = io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
}

pub(crate) fn emit_event(events: bool, v: Value) {
    if events {
        emit_json_line(&v);
    }
}

pub(crate) fn fail_cli(
    events: bool,
    message: &str,
    code: Option<&str>,
    model: Option<&str>,
    hint: Option<&str>,
    exit_code: i32,
) -> i32 {
    if events {
        let mut obj = serde_json::Map::new();
        obj.insert("event".into(), json!("error"));
        obj.insert("message".into(), json!(message));
        if let Some(c) = code {
            obj.insert("code".into(), json!(c));
        }
        if let Some(m) = model {
            obj.insert("model".into(), json!(m));
        }
        if let Some(h) = hint {
            obj.insert("hint".into(), json!(h));
        }
        emit_json_line(&Value::Object(obj));
    }
    eprintln!("{message}");
    exit_code
}

pub(crate) fn sync_keywords_quietly(home: &Path) {
    let _ = Index::open(home).and_then(|mut idx| idx.sync_keywords());
}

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
        let parent = exe.parent()?;
        if cfg!(windows) {
            if parent
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("runtime"))
            {
                return parent.parent().map(|grand| grand.join("bin").join(name));
            }
            return Some(parent.join("bin").join(name));
        }
        // macOS app bundle:
        // - <App>.app/Contents/MacOS/tractus -> ../Resources/bin/<name>
        // - <App>.app/Contents/Resources/runtime/bin/tractus -> ../../bin/<name>
        if parent.file_name().is_some_and(|n| n == "MacOS") {
            return parent
                .parent()
                .map(|contents| contents.join("Resources").join("bin").join(name));
        }
        if parent.file_name().is_some_and(|n| n == "bin") {
            if let Some(runtime) = parent.parent() {
                if runtime.file_name().is_some_and(|n| n == "runtime") {
                    return runtime.parent().map(|res| res.join("bin").join(name));
                }
            }
        }
        None
    }

    fn bundled_ffmpeg(&self) -> Option<PathBuf> {
        let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
        self.bundled_tool(name)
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
        "tractus {} — Local-first 노트·녹음 CLI\n\n사용법:\n  tractus transcribe [파일] [옵션]\n  tractus align <노트> [--progress-json]\n  tractus live --recording <폴더> [옵션]\n  tractus recording finish <폴더> [--title 제목] [--keep] [--progress-json]\n  tractus notes list [--json]\n  tractus note <new|sample|save|title|meta>\n  tractus folders <list|create|rename|move|delete>\n  tractus marks <노트> save\n  tractus glossary <list|add|remove|rename>\n  tractus speakers <노트> <list|rename|set|merge|dismiss>\n  tractus render [<노트> | --all]\n  tractus segments <노트> edit\n  tractus export <노트> --format <형식> --out <경로> [옵션]\n  tractus obsidian <노트> --vault <폴더> [옵션]\n  tractus search <검색어> [옵션]\n  tractus llm <test|models> [옵션]\n  tractus templates <list|save|delete>\n  tractus summaries <노트> <list|delete>\n  tractus minutes <노트> <show|save>\n  tractus summarize <노트> [옵션]\n  tractus ask [질문] [옵션]\n  tractus polish <노트> <run|show|accept|reject>\n  tractus engines [--json]\n  tractus mcp\n  tractus index [--rebuild]\n  tractus doctor [--json]\n  tractus models <list|download|add|remove|move|prune>\n  tractus voices <list|enroll|forget|match>",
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
        "transcribe" => cli_transcribe::run_transcribe(&env, &args[1..]),
        "align" => cli_transcribe::run_align(&env, &args[1..]),
        "live" => cli_transcribe::run_live(&env, &args[1..]),
        "recording" => cli_transcribe::run_recording(&env, &args[1..]),
        "engines" => cli_transcribe::run_engines(&env, &args[1..]),
        "notes" => cli_notes::run_notes(&env, &args[1..]),
        "note" => cli_notes::run_note(&env, &args[1..]),
        "folders" => cli_notes::run_folders(&env, &args[1..]),
        "marks" => cli_notes::run_marks(&env, &args[1..]),
        "glossary" => cli_edit::run_glossary(&env, &args[1..]),
        "speakers" => cli_edit::run_speakers(&env, &args[1..]),
        "render" => cli_edit::run_render(&env, &args[1..]),
        "segments" => cli_edit::run_segments(&env, &args[1..]),
        "export" => cli_edit::run_export(&env, &args[1..]),
        "obsidian" => cli_edit::run_obsidian(&env, &args[1..]),
        "search" => cli_ai::run_search(&env, &args[1..]),
        "llm" => cli_ai::run_llm(&env, &args[1..]),
        "templates" => cli_ai::run_templates(&env, &args[1..]),
        "summaries" => cli_ai::run_summaries(&env, &args[1..]),
        "minutes" => cli_ai::run_minutes(&env, &args[1..]),
        "summarize" => cli_ai::run_summarize(&env, &args[1..]),
        "ask" => cli_ai::run_ask(&env, &args[1..]),
        "polish" => cli_ai::run_polish(&env, &args[1..]),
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
