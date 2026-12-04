//! `tractus models list|download|add|remove|move|prune` 및 `tractus doctor` CLI 구현 (`src/tractus/models_cli.py` 1:1 이식).

use crate::ResolvedEnv;
use serde_json::{json, Value};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use tractus_core::doctor::{model_display_name, models_list as build_models_list, report as build_doctor_report};
use tractus_core::fs_compat;
use tractus_core::models_ops::{move_models, prune, remove};
use tractus_core::models_registry::{
    find_model, inspect, resolve_ids, ModelWords, Platform, PRESETS,
};
use tractus_llm::models_download::{DownloadEvent, DownloadOutcome, ModelDownloader};
use tractus_llm::CancelToken;

#[cfg(unix)]
mod unix_sig {
    use super::*;
    pub static CANCEL_REQ: AtomicBool = AtomicBool::new(false);
    pub static LAST_SIG: AtomicI32 = AtomicI32::new(0);

    pub extern "C" fn handle_sig(sig: libc::c_int) {
        if CANCEL_REQ.swap(true, Ordering::SeqCst) {
            unsafe { libc::_exit(128 + sig) };
        }
        LAST_SIG.store(sig, Ordering::SeqCst);
    }
}

fn gb_label(bytes: u64) -> String {
    if bytes >= 100_000_000 {
        format!("{:.1}GB", bytes as f64 / 1e9)
    } else {
        format!("{:.0}MB", bytes as f64 / 1e6)
    }
}

fn emit_json_line(v: &Value) {
    if let Ok(line) = serde_json::to_string(v) {
        let mut out = io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
}

fn emit_event(enabled: bool, v: Value) {
    if enabled {
        emit_json_line(&v);
    }
}

fn fail_cli(events: bool, message: &str, code: &str, model: Option<&str>, exit_code: i32) -> i32 {
    if events {
        let mut obj = serde_json::Map::new();
        obj.insert("event".into(), json!("error"));
        obj.insert("message".into(), json!(message));
        obj.insert("code".into(), json!(code));
        if let Some(m) = model {
            obj.insert("model".into(), json!(m));
        }
        emit_json_line(&Value::Object(obj));
    }
    eprintln!("{message}");
    exit_code
}

fn confirm(prompt: &str, to_stderr: bool) -> bool {
    if to_stderr {
        let mut err = io::stderr().lock();
        let _ = write!(err, "{prompt} [y/N]: ");
        let _ = err.flush();
    } else {
        let mut out = io::stdout().lock();
        let _ = write!(out, "{prompt} [y/N]: ");
        let _ = out.flush();
    }
    let mut buf = String::new();
    if io::stdin().read_line(&mut buf).is_err() {
        return false;
    }
    matches!(buf.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

pub fn run_doctor(env: &ResolvedEnv, args: &[String]) -> i32 {
    let mut as_json = false;
    for a in args {
        match a.as_str() {
            "--json" => as_json = true,
            "-h" | "--help" => {
                println!("사용법: tractus doctor [--json]");
                return 0;
            }
            other => {
                eprintln!("알 수 없는 옵션: {other}");
                return 2;
            }
        }
    }
    let words = ModelWords::korean();
    let w = if env.lang_en {
        ModelWords::english()
    } else {
        words
    };
    let doc = build_doctor_report(&env.doctor_env(), &w);
    if as_json {
        emit_json_line(&serde_json::to_value(&doc).unwrap_or(Value::Null));
        return 0;
    }
    let s = &doc.system;
    let verdict = if s.meets_min {
        "OK".to_string()
    } else if env.lang_en {
        format!("Below minimum requirements: {}", s.problems.join(","))
    } else {
        format!("최소 사양 미달 {}", s.problems.join(","))
    };
    let ver_str = if s.macos_version.is_empty() {
        "-"
    } else {
        s.macos_version.as_str()
    };
    if env.lang_en {
        println!(
            "System: {}, macOS {}, {:.1} GB memory, {} free → {}",
            s.arch,
            ver_str,
            s.memory_gb,
            gb_label(s.disk_free_bytes),
            verdict
        );
    } else {
        println!(
            "시스템: {}, macOS {} , 메모리 {:.1}GB, 남은 공간 {} → {}",
            s.arch,
            ver_str,
            s.memory_gb,
            gb_label(s.disk_free_bytes),
            verdict
        );
    }
    for (name, tool) in [
        ("brew", doc.tools.brew.as_ref()),
        ("ffmpeg", Some(&doc.tools.ffmpeg)),
        ("recorder", Some(&doc.tools.recorder)),
        ("diar_helper", Some(&doc.tools.diar_helper)),
    ] {
        let Some(t) = tool else {
            continue;
        };
        if t.found {
            let detail = t
                .version
                .as_deref()
                .or(t.path.as_deref())
                .unwrap_or("");
            println!("도구 {name}: 있음 {detail}");
        } else {
            println!("도구 {name}: 없음");
        }
    }
    let eff = doc.effective_track.as_deref().unwrap_or("없음");
    println!(
        "변환 엔진: 권장 {}, 지금 쓰는 것 {}",
        doc.recommended_track, eff
    );
    for c in &doc.capabilities {
        let state = if c.ready {
            "준비됨".to_string()
        } else {
            format!("못 씀 (없는 것: {}) → {}", c.missing.join(", "), c.hint)
        };
        println!("기능 {}: {}", c.name, state);
    }
    0
}

pub fn run_models(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus models <list|download|add|remove|move|prune>");
        return 0;
    }
    let words = if env.lang_en {
        ModelWords::english()
    } else {
        ModelWords::korean()
    };
    match args[0].as_str() {
        "list" => cmd_list(env, &args[1..], &words),
        "download" => cmd_download(env, &args[1..], &words),
        "add" => cmd_add(env, &args[1..], &words),
        "remove" => cmd_remove(env, &args[1..], &words),
        "move" => cmd_move(env, &args[1..], &words),
        "prune" => cmd_prune(env, &args[1..], &words),
        other => {
            eprintln!("알 수 없는 models 하위 명령: {other}");
            2
        }
    }
}

fn cmd_list(env: &ResolvedEnv, args: &[String], w: &ModelWords) -> i32 {
    let mut as_json = false;
    for a in args {
        match a.as_str() {
            "--json" => as_json = true,
            "-h" | "--help" => {
                println!("사용법: tractus models list [--json]");
                return 0;
            }
            other => {
                eprintln!("알 수 없는 옵션: {other}");
                return 2;
            }
        }
    }
    let data = build_models_list(&env.doctor_env(), w);
    if as_json {
        emit_json_line(&serde_json::to_value(&data).unwrap_or(Value::Null));
        return 0;
    }
    println!(
        "모델 폴더: {}  (남은 공간 {})",
        data.models_dir,
        gb_label(data.disk_free_bytes)
    );
    for m in &data.models {
        let state_label = match m.state.as_str() {
            "installed" => "설치됨",
            "partial" => "일부만 받음",
            "corrupt" => "손상",
            _ => "없음",
        };
        let level_label = if m.level_note.as_deref() == Some("one_of") {
            "필수 (엔진 중 하나)"
        } else {
            match m.level.as_str() {
                "required" => "필수",
                "recommended" => "권장",
                _ => "선택",
            }
        };
        println!(
            "{:<10} {:<7} {:<11} {:>7}  {} — {}",
            m.id,
            state_label,
            level_label,
            gb_label(m.size_bytes),
            m.name,
            m.purpose
        );
    }
    if !data.unregistered.is_empty() {
        let sum: u64 = data.unregistered.iter().map(|u| u.bytes).sum();
        println!(
            "등록되지 않은 폴더 {}개 ({}): tractus models prune",
            data.unregistered.len(),
            gb_label(sum)
        );
    }
    0
}

fn cmd_download(env: &ResolvedEnv, args: &[String], w: &ModelWords) -> i32 {
    let mut ids = Vec::new();
    let mut preset: Option<String> = None;
    let mut progress_json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                println!("사용법: tractus models download [ID...] [--preset {}] [--progress-json]", PRESETS.join("|"));
                return 0;
            }
            "--progress-json" => progress_json = true,
            "--preset" => {
                i += 1;
                if i >= args.len() {
                    return fail_cli(progress_json, "--preset 값이 필요합니다", "bad_argument", None, 2);
                }
                preset = Some(args[i].clone());
            }
            val => {
                if let Some(p) = val.strip_prefix("--preset=") {
                    preset = Some(p.to_string());
                } else if val.starts_with('-') {
                    return fail_cli(progress_json, &format!("알 수 없는 옵션: {val}"), "bad_argument", None, 2);
                } else {
                    ids.push(val.to_string());
                }
            }
        }
        i += 1;
    }

    let doc_env = env.doctor_env();
    let helper = fs_compat::is_executable(&doc_env.diar_bin);
    let wanted = match resolve_ids(
        &ids,
        preset.as_deref(),
        &env.models_dir,
        Platform::current(),
        doc_env.memory(),
        helper,
        w,
    ) {
        Ok(list) => list,
        Err(msg) => return fail_cli(progress_json, &msg, "bad_argument", None, 2),
    };
    if wanted.is_empty() {
        let msg = if env.lang_en {
            "No models to download. Give model IDs or --preset"
        } else {
            "받을 모델이 없습니다. 모델 ID나 --preset을 지정하세요"
        };
        return fail_cli(progress_json, msg, "bad_argument", None, 2);
    }
    if preset.as_deref() == Some("all") && !helper {
        let msg = if env.lang_en {
            "The helper (tractus-diar) is missing, so the model for 9+ speakers is skipped"
        } else {
            "도우미 프로그램(tractus-diar)이 없어 9명 이상 참석자 구분 모델은 건너뜁니다"
        };
        emit_event(progress_json, json!({"event": "warn", "code": "fluid_skipped", "message": msg}));
        eprintln!("{msg}");
    }

    let installed_before: Vec<String> = wanted
        .iter()
        .filter(|id| {
            find_model(id, &env.models_dir, Platform::current(), w)
                .is_some_and(|m| inspect(&m, &env.models_dir, Some(&doc_env.diar_bin)).installed())
        })
        .cloned()
        .collect();

    let cancel = CancelToken::new();
    #[cfg(unix)]
    let _sig_guard = {
        unix_sig::CANCEL_REQ.store(false, Ordering::SeqCst);
        let prev_term = unsafe { libc::signal(libc::SIGTERM, unix_sig::handle_sig as *const () as libc::sighandler_t) };
        let prev_int = unsafe { libc::signal(libc::SIGINT, unix_sig::handle_sig as *const () as libc::sighandler_t) };
        let c = Arc::clone(&cancel);
        let stop_watch = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop_watch);
        let watcher = std::thread::spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                if unix_sig::CANCEL_REQ.load(Ordering::SeqCst) {
                    c.cancel();
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
        });
        (prev_term, prev_int, stop_watch, Some(watcher))
    };

    let downloader = match ModelDownloader::new() {
        Ok(d) => d,
        Err(e) => return fail_cli(progress_json, &e.message, &e.code, e.model.as_deref(), 1),
    };
    let dl_cfg = env.download_config();
    let res = downloader.download(&wanted, &env.models_dir, &dl_cfg, &cancel, w, &mut |ev| {
        if progress_json {
            emit_json_line(&ev.to_json());
        } else if let DownloadEvent::Stage {
            model,
            index,
            count,
            size_bytes,
        } = ev
        {
            let name = model_display_name(&model, &doc_env, w).unwrap_or(model);
            eprintln!("받는 중 ({index}/{count}): {name} ({})", gb_label(size_bytes));
        }
    });

    #[cfg(unix)]
    {
        let (prev_term, prev_int, stop_watch, watcher) = _sig_guard;
        stop_watch.store(true, Ordering::Relaxed);
        if let Some(h) = watcher {
            let _ = h.join();
        }
        unsafe {
            libc::signal(libc::SIGTERM, prev_term);
            libc::signal(libc::SIGINT, prev_int);
        }
    }

    match res {
        Ok(DownloadOutcome::Cancelled) => {
            emit_event(progress_json, json!({"event": "cancelled"}));
            eprintln!("멈췄습니다. 같은 명령을 다시 실행하면 이어서 받습니다.");
            130
        }
        Ok(DownloadOutcome::Completed(done)) => {
            emit_event(
                progress_json,
                json!({"event": "done", "models": done, "already": installed_before}),
            );
            let extra = if installed_before.is_empty() {
                String::new()
            } else {
                format!(" (이미 설치됨 {}개)", installed_before.len())
            };
            eprintln!("모델 {}개를 받았습니다{extra}", done.len());
            0
        }
        Err(e) => fail_cli(progress_json, &e.message, &e.code, e.model.as_deref(), 1),
    }
}

fn cmd_add(env: &ResolvedEnv, args: &[String], w: &ModelWords) -> i32 {
    if !Platform::current().custom_supported() {
        let msg = if env.lang_en {
            "Adding your own transcription engine isn’t available in the Windows preview yet"
        } else {
            "변환 엔진 직접 추가는 Windows 미리보기에서 아직 쓸 수 없습니다"
        };
        return fail_cli(false, msg, "unsupported_platform", None, 2);
    }
    let mut repo: Option<String> = None;
    let mut revision: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                println!("사용법: tractus models add <REPO> [--revision REV]");
                return 0;
            }
            "--revision" => {
                i += 1;
                if i >= args.len() {
                    return fail_cli(false, "--revision 값이 필요합니다", "bad_argument", None, 2);
                }
                revision = Some(args[i].clone());
            }
            val => {
                if let Some(rev) = val.strip_prefix("--revision=") {
                    revision = Some(rev.to_string());
                } else if val.starts_with('-') {
                    return fail_cli(false, &format!("알 수 없는 옵션: {val}"), "bad_argument", None, 2);
                } else if repo.is_none() {
                    repo = Some(val.to_string());
                } else {
                    return fail_cli(false, &format!("인수가 너무 많습니다: {val}"), "bad_argument", None, 2);
                }
            }
        }
        i += 1;
    }
    let Some(repo) = repo else {
        return fail_cli(false, "저장소 ID를 지정하세요", "bad_argument", None, 2);
    };
    let downloader = match ModelDownloader::new() {
        Ok(d) => d,
        Err(e) => return fail_cli(false, &e.message, &e.code, e.model.as_deref(), 1),
    };
    match downloader.add_custom(&repo, &env.models_dir, revision.as_deref(), &env.download_config(), w) {
        Ok(m) => {
            emit_json_line(&json!({
                "id": m.id,
                "repo": m.repo,
                "revision": m.revision,
                "engine": m.engine,
                "size_bytes": m.size_bytes,
                "license": m.license,
            }));
            0
        }
        Err(e) => {
            let exit_code = if matches!(
                e.code.as_str(),
                "bad_repo" | "unsupported_model" | "unsupported_engine" | "not_found"
            ) {
                2
            } else {
                1
            };
            fail_cli(false, &e.message, &e.code, e.model.as_deref(), exit_code)
        }
    }
}

fn cmd_remove(env: &ResolvedEnv, args: &[String], w: &ModelWords) -> i32 {
    let mut model_id: Option<String> = None;
    let mut yes = false;
    for a in args {
        match a.as_str() {
            "-h" | "--help" => {
                println!("사용법: tractus models remove <ID> [--yes|-y]");
                return 0;
            }
            "--yes" | "-y" => yes = true,
            val if val.starts_with('-') => {
                return fail_cli(false, &format!("알 수 없는 옵션: {val}"), "bad_argument", None, 2);
            }
            val => {
                if model_id.is_none() {
                    model_id = Some(val.to_string());
                } else {
                    return fail_cli(false, &format!("인수가 너무 많습니다: {val}"), "bad_argument", None, 2);
                }
            }
        }
    }
    let Some(raw_id) = model_id else {
        return fail_cli(false, "모델 ID를 지정하세요", "bad_argument", None, 2);
    };
    let doc_env = env.doctor_env();
    let model = match resolve_ids(
        &[raw_id],
        None,
        &env.models_dir,
        Platform::current(),
        doc_env.memory(),
        false,
        w,
    ) {
        Ok(list) => list.into_iter().next().unwrap_or_default(),
        Err(msg) => return fail_cli(false, &msg, "bad_argument", None, 2),
    };
    let display = model_display_name(&model, &doc_env, w).unwrap_or_else(|| model.clone());
    if !yes && !confirm(&format!("{display}({model})을(를) 지울까요?"), false) {
        return 1;
    }
    match remove(&model, &env.models_dir, Platform::current(), w) {
        Ok(res) => {
            emit_json_line(&serde_json::to_value(&res).unwrap_or(Value::Null));
            0
        }
        Err(e) => fail_cli(false, &e.message, &e.code, e.model.as_deref(), 1),
    }
}

fn cmd_move(env: &ResolvedEnv, args: &[String], w: &ModelWords) -> i32 {
    let mut dest: Option<String> = None;
    let mut yes = false;
    for a in args {
        match a.as_str() {
            "-h" | "--help" => {
                println!("사용법: tractus models move <DEST> [--yes|-y]");
                return 0;
            }
            "--yes" | "-y" => yes = true,
            val if val.starts_with('-') => {
                return fail_cli(false, &format!("알 수 없는 옵션: {val}"), "bad_argument", None, 2);
            }
            val => {
                if dest.is_none() {
                    dest = Some(val.to_string());
                } else {
                    return fail_cli(false, &format!("인수가 너무 많습니다: {val}"), "bad_argument", None, 2);
                }
            }
        }
    }
    let Some(dest_str) = dest else {
        return fail_cli(false, "새 모델 폴더를 지정하세요", "bad_argument", None, 2);
    };
    if !yes && !confirm(&format!("{}의 모델을 {dest_str}(으)로 옮길까요?", env.models_dir.display()), false) {
        return 1;
    }
    match move_models(
        &env.models_dir,
        &PathBuf::from(&dest_str),
        &env.home,
        Platform::current(),
        w,
    ) {
        Ok(res) => {
            emit_json_line(&serde_json::to_value(&res).unwrap_or(Value::Null));
            0
        }
        Err(e) => fail_cli(false, &e.message, &e.code, e.model.as_deref(), 1),
    }
}

fn cmd_prune(env: &ResolvedEnv, args: &[String], w: &ModelWords) -> i32 {
    let mut yes = false;
    let mut as_json = false;
    for a in args {
        match a.as_str() {
            "-h" | "--help" => {
                println!("사용법: tractus models prune [--yes|-y] [--json]");
                return 0;
            }
            "--yes" | "-y" => yes = true,
            "--json" => as_json = true,
            other => {
                return fail_cli(false, &format!("알 수 없는 옵션: {other}"), "bad_argument", None, 2);
            }
        }
    }
    let found = tractus_core::models_ops::unregistered(
        &env.models_dir,
        &env.home,
        Platform::current(),
        w,
    );
    for u in &found {
        eprintln!("{:<40} {:>7}", u.name, gb_label(u.bytes));
    }
    if !found.is_empty() && !yes {
        let sum: u64 = found.iter().map(|u| u.bytes).sum();
        if !confirm(
            &format!("위 폴더 {}개({})를 지울까요?", found.len(), gb_label(sum)),
            true,
        ) {
            return 1;
        }
    }
    let result = match prune(&env.models_dir, &env.home, Platform::current(), w) {
        Ok(r) => r,
        Err(e) => return fail_cli(false, &e.message, &e.code, e.model.as_deref(), 1),
    };
    if as_json {
        emit_json_line(&serde_json::to_value(&result).unwrap_or(Value::Null));
        return 0;
    }
    if found.is_empty() {
        println!("지울 폴더가 없습니다");
    } else {
        println!(
            "{}개를 지웠습니다 ({} 확보)",
            result.removed.len(),
            gb_label(result.freed_bytes)
        );
    }
    0
}
