//! `tractus transcribe` · `align` · `live` · `recording finish` · `engines` CLI 구현.
//! macOS는 `tractus-mlx`, Windows 등 비-macOS는 `tractus-onnx` 백엔드로 동작한다.

mod pipeline;
mod platform;

pub use pipeline::run_transcribe;

use crate::{
    doc_words, emit_event, emit_json_line, fail_cli, model_words, msg, sync_keywords_quietly,
    ResolvedEnv,
};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tractus_core::asr::note_terms;
use tractus_core::audio::{self, AudioError};
use tractus_core::calendar_event::{load_event, CalendarEvent};
use tractus_core::deferred::{self, DeferredError};
use tractus_core::diarize;
use tractus_core::doctor::track_of;
use tractus_core::glossary;
use tractus_core::models_registry::{
    all_models, capability_locked, find_model, fix_command, inspect, pick_asr, preferred_asr,
    usable, ModelSpec, Platform,
};
use tractus_core::store::{
    find_meeting_dir, is_memo, is_recorded, note_lock, now_hhmm, now_iso, read_transcript,
    save_transcript, today_date,
};

type CliErr = (String, &'static str, i32);
type DiarizeOutcome = (Vec<diarize::LabeledChunk>, Option<Value>);
type AlignOutcome = (Vec<Value>, usize, usize, usize);
type RecordingTracks = (Vec<PathBuf>, String, String, String, Vec<Value>, Option<CalendarEvent>);
type ModelSpecErr = (String, &'static str, Option<String>, Option<String>, i32);

fn model_hint(env: &ResolvedEnv, id: &str) -> String {
    fix_command(
        id,
        Platform::current(),
        env.repo_root.as_deref(),
        &model_words(env.lang_en),
    )
}

fn missing_model_err(
    env: &ResolvedEnv,
    id: &str,
) -> ModelSpecErr {
    (
        format!("변환 모델이 없습니다: {id}"),
        "model_missing",
        Some(id.to_string()),
        Some(model_hint(env, id)),
        2,
    )
}

#[cfg(unix)]
mod unix_sig {
    use super::*;
    pub static CANCEL_REQ: AtomicBool = AtomicBool::new(false);

    pub extern "C" fn handle_sig(sig: libc::c_int) {
        if CANCEL_REQ.swap(true, Ordering::SeqCst) {
            unsafe { libc::_exit(128 + sig) };
        }
    }

    pub fn install() -> (libc::sighandler_t, libc::sighandler_t) {
        CANCEL_REQ.store(false, Ordering::SeqCst);
        unsafe {
            let prev_int = libc::signal(libc::SIGINT, handle_sig as *const () as libc::sighandler_t);
            let prev_term =
                libc::signal(libc::SIGTERM, handle_sig as *const () as libc::sighandler_t);
            (prev_int, prev_term)
        }
    }

    pub fn restore(prev: (libc::sighandler_t, libc::sighandler_t)) {
        unsafe {
            libc::signal(libc::SIGINT, prev.0);
            libc::signal(libc::SIGTERM, prev.1);
        }
    }

    pub fn interrupted() -> bool {
        CANCEL_REQ.load(Ordering::SeqCst)
    }
}

#[cfg(not(unix))]
mod unix_sig {
    pub fn install() -> ((), ()) {
        ((), ())
    }
    pub fn restore(_prev: ((), ())) {}
    pub fn interrupted() -> bool {
        false
    }
}


pub fn run_engines(env: &ResolvedEnv, args: &[String]) -> i32 {
    let mut as_json = false;
    for a in args {
        match a.as_str() {
            "--json" => as_json = true,
            "-h" | "--help" => {
                println!("사용법: tractus engines [--json]");
                return 0;
            }
            other => {
                eprintln!("알 수 없는 옵션: {other}");
                return 2;
            }
        }
    }
    let mw = model_words(env.lang_en);
    let doc = env.doctor_env();
    let plat = Platform::current();
    let rec = preferred_asr(plat, doc.memory());
    let models = all_models(&env.models_dir, plat, &mw);
    let rows: Vec<Value> = models
        .iter()
        .filter(|m| m.engine.is_some())
        .map(|m| {
            let st = inspect(m, &env.models_dir, doc.diar_bin_opt());
            json!({
                "id": m.id,
                "name": m.name,
                "track": track_of(&m.id),
                "engine": m.engine,
                "repo": m.repo,
                "installed": st.installed(),
                "state": st.state.as_str(),
                "custom": m.custom(),
                "recommended": m.id == rec,
            })
        })
        .collect();

    if as_json {
        emit_json_line(&json!({
            "default": rec,
            "default_track": track_of(rec),
            "engines": rows,
        }));
        return 0;
    }
    for r in rows {
        println!(
            "{}\t{}\t{}\t{}",
            r["id"].as_str().unwrap_or(""),
            r["track"].as_str().unwrap_or(""),
            r["state"].as_str().unwrap_or(""),
            r["repo"].as_str().unwrap_or("")
        );
    }
    0
}

pub fn run_recording(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus recording finish <녹음폴더> [--title 제목] [--keep] [--progress-json]");
        return 0;
    }
    if args[0] != "finish" {
        eprintln!("알 수 없는 하위 명령: {}", args[0]);
        return 2;
    }

    let mut rec_arg: Option<String> = None;
    let mut title: Option<String> = None;
    let mut _keep = false;
    let mut events = false;

    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--title" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("--title 뒤에 제목이 필요합니다");
                    return 2;
                };
                title = Some(v.clone());
            }
            "--keep" => _keep = true,
            "--progress-json" => events = true,
            "-h" | "--help" => {
                println!("사용법: tractus recording finish <녹음폴더> [--title 제목] [--keep] [--progress-json]");
                return 0;
            }
            arg if arg.starts_with('-') => {
                eprintln!("알 수 없는 옵션: {arg}");
                return 2;
            }
            pos => {
                if rec_arg.is_some() {
                    eprintln!("녹음 폴더 경로는 하나만 지정하세요");
                    return 2;
                }
                rec_arg = Some(pos.to_string());
            }
        }
        i += 1;
    }

    let Some(rec_str) = rec_arg else {
        eprintln!("사용법: tractus recording finish <녹음폴더> [--title 제목] [--progress-json]");
        return 2;
    };
    let rec = PathBuf::from(&rec_str);
    let doc = env.doctor_env();
    let dw = doc_words(env.lang_en);
    let tpl = msg(env.lang_en, "녹음 {time}", "Recording {time}");
    let meetings = env.home.join("meetings");

    let (dir, mid) = match deferred::finish_recording(
        &rec,
        &meetings,
        title.as_deref(),
        tpl,
        doc.bundled_ffmpeg.as_deref(),
        &dw,
        |stage| emit_event(events, json!({"event": "stage", "stage": stage})),
    ) {
        Ok(res) => res,
        Err(DeferredError::Audio(AudioError::Missing)) => {
            return fail_cli(
                events,
                msg(env.lang_en, "ffmpeg가 필요합니다", "ffmpeg is required."),
                Some("ffmpeg_missing"),
                None,
                None,
                2,
            );
        }
        Err(DeferredError::RecordingMissing(m)) => {
            return fail_cli(
                events,
                &format!("녹음 파일을 찾지 못했습니다: {m}"),
                Some("recording_missing"),
                None,
                None,
                2,
            );
        }
        Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
    };

    sync_keywords_quietly(&env.home);
    let dir_str = fs::canonicalize(&dir)
        .unwrap_or_else(|_| dir.clone())
        .to_string_lossy()
        .into_owned();
    if events {
        emit_json_line(&json!({
            "event": "done",
            "meeting_id": mid,
            "meeting_dir": dir_str,
        }));
    } else {
        println!("{dir_str}");
    }
    0
}

fn find_recording_tracks(rec: &Path) -> Result<RecordingTracks, String> {
    if !rec.is_dir() {
        return Err(format!("녹음 폴더가 없습니다: {}", rec.display()));
    }
    let rec_json = rec.join("recording.json");
    let ev = load_event(rec);
    if rec_json.is_file() {
        let info = deferred::read_recording(&rec_json).map_err(|e| e.to_string())?;
        let tracks: Vec<PathBuf> = info
            .tracks
            .iter()
            .map(|n| rec.join(n))
            .filter(|p| fs::metadata(p).is_ok_and(|m| m.len() > deferred::EMPTY_WAV))
            .collect();
        if tracks.is_empty() {
            return Err(format!("유효한 녹음 트랙이 없습니다: {}", rec.display()));
        }
        let hhmm = info.started.format("%H:%M").to_string();
        let date = info.started.date_naive().format("%Y-%m-%d").to_string();
        let created = info.started.to_rfc3339();
        return Ok((tracks, hhmm, date, created, info.marks, ev));
    }
    let tracks: Vec<PathBuf> = ["mic.wav", "system.wav"]
        .into_iter()
        .map(|n| rec.join(n))
        .filter(|p| fs::metadata(p).is_ok_and(|m| m.len() > deferred::EMPTY_WAV))
        .collect();
    if tracks.is_empty() {
        return Err(format!("유효한 녹음 트랙이 없습니다: {}", rec.display()));
    }
    Ok((tracks, now_hhmm(), today_date(), now_iso(), Vec::new(), ev))
}

fn resolve_asr_spec(
    env: &ResolvedEnv,
    track_arg: Option<&str>,
    engine_arg: Option<&str>,
    model_arg: Option<&str>,
    events: bool,
) -> Result<ModelSpec, ModelSpecErr> {
    let mw = model_words(env.lang_en);
    let doc = env.doctor_env();
    let plat = Platform::current();
    let models = all_models(&env.models_dir, plat, &mw);

    if let Some(mref) = model_arg {
        if let Some(found) = models
            .into_iter()
            .find(|m| m.id == mref || m.repo.as_deref() == Some(mref))
        {
            if !usable(&found, &env.models_dir, doc.diar_bin_opt()) {
                return Err(missing_model_err(env, &found.id));
            }
            return Ok(found);
        }
        return Err((
            format!("등록되지 않은 변환 모델: {mref}"),
            "model_missing",
            Some(mref.to_string()),
            None,
            2,
        ));
    }

    if let Some(eng_id) = engine_arg {
        let Some(found) = models
            .iter()
            .find(|m| m.engine.is_some() && m.id == eng_id)
            .cloned()
        else {
            return Err((
                format!("알 수 없는 변환 엔진: {eng_id}"),
                "bad_input",
                None,
                None,
                2,
            ));
        };
        if usable(&found, &env.models_dir, doc.diar_bin_opt()) {
            return Ok(found);
        }
        if let Some(fb_id) = pick_asr(&env.models_dir, plat, doc.memory(), doc.diar_bin_opt(), &mw) {
            if let Some(fb) = models.into_iter().find(|m| m.id == fb_id) {
                emit_event(
                    events,
                    json!({
                        "event": "warn",
                        "code": "asr_engine_missing",
                        "message": format!("설정한 엔진({eng_id})이 없어 {fb_id}로 변환합니다."),
                    }),
                );
                return Ok(fb);
            }
        }
        return Err(missing_model_err(env, &found.id));
    }

    if let Some(tr) = track_arg {
        let target_id = match tr {
            "standard" | "std" => "asr-std",
            "lite" => "asr-lite",
            other => {
                return Err((
                    format!("알 수 없는 트랙: {other} (standard | lite)"),
                    "bad_input",
                    None,
                    None,
                    2,
                ));
            }
        };
        if let Some(found) = models.into_iter().find(|m| m.id == target_id) {
            if !usable(&found, &env.models_dir, doc.diar_bin_opt()) {
                return Err(missing_model_err(env, &found.id));
            }
            return Ok(found);
        }
        return Err((
            format!("이 운영체제에서는 {tr} 트랙을 지원하지 않습니다"),
            "platform",
            None,
            None,
            2,
        ));
    }

    if let Some(id) = pick_asr(&env.models_dir, plat, doc.memory(), doc.diar_bin_opt(), &mw) {
        if let Some(m) = models.into_iter().find(|x| x.id == id) {
            return Ok(m);
        }
    }
    let rec = preferred_asr(plat, doc.memory()).to_string();
    let hint = model_hint(env, &rec);
    Err((
        format!("설치된 변환 모델이 없습니다: {rec}"),
        "model_missing",
        Some(rec),
        Some(hint),
        2,
    ))
}

fn collect_hotwords(
    home: &Path,
    ev: Option<&CalendarEvent>,
    terms: &[String],
    note_texts: &[&str],
) -> Vec<String> {
    let mut seen = HashSet::<String>::new();
    let mut out = Vec::new();
    let mut push = |w: String| {
        if !w.is_empty() && seen.insert(w.clone()) {
            out.push(w);
        }
    };
    if let Some(e) = ev {
        for a in &e.attendees {
            push(a.clone());
        }
    }
    for t in terms {
        push(t.clone());
    }
    if let Ok(mut g) = glossary::load(&home.join(glossary::FILE)) {
        g.reverse();
        for w in g {
            push(w);
        }
    }
    for w in note_terms(note_texts) {
        push(w);
    }
    out
}


pub fn run_align(env: &ResolvedEnv, args: &[String]) -> i32 {
    let mut target: Option<String> = None;
    let mut events = false;
    for a in args {
        match a.as_str() {
            "--progress-json" => events = true,
            "-h" | "--help" => {
                println!("사용법: tractus align <노트> [--progress-json]");
                return 0;
            }
            arg if arg.starts_with('-') => {
                return fail_cli(events, &format!("알 수 없는 옵션: {arg}"), Some("bad_input"), None, None, 2);
            }
            pos => {
                if target.is_some() {
                    return fail_cli(events, "노트 인수는 하나만 지정하세요", Some("bad_input"), None, None, 2);
                }
                target = Some(pos.to_string());
            }
        }
    }
    let Some(note_ref) = target else {
        return fail_cli(events, "사용법: tractus align <노트> [--progress-json]", Some("bad_input"), None, None, 2);
    };

    let mw = model_words(env.lang_en);
    if capability_locked("align", Platform::current(), &mw) {
        return fail_cli(
            events,
            "단어 정렬은 macOS에서만 지원합니다",
            Some("platform"),
            None,
            None,
            2,
        );
    }

    let dir = match find_meeting_dir(&env.home.join("meetings"), &note_ref) {
        Ok(d) => d,
        Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 2),
    };
    let note = match read_transcript(&dir) {
        Ok(t) => t,
        Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
    };
    if is_memo(&note) {
        return fail_cli(events, "메모 노트는 정렬할 오디오가 없습니다", Some("is_memo"), None, None, 2);
    }
    if is_recorded(&note) {
        return fail_cli(events, &doc_words(env.lang_en).not_converted, Some("not_converted"), None, None, 2);
    }

    let doc = env.doctor_env();
    let ffmpeg = match audio::require_ffmpeg(doc.bundled_ffmpeg.as_deref()) {
        Ok(f) => f,
        Err(_) => return fail_cli(events, "ffmpeg가 필요합니다", Some("ffmpeg_missing"), None, None, 2),
    };
    let audio_file = note["audio"]["file"].as_str().unwrap_or("audio.ogg");
    let audio_path = dir.join(audio_file);
    if !audio_path.is_file() {
        return fail_cli(events, &format!("오디오 파일 없음: {}", audio_path.display()), Some("recording_missing"), None, None, 2);
    }
    emit_event(events, json!({ "event": "stage", "stage": "decode" }));
    let pcm = match audio::decode(&ffmpeg, &[audio_path]) {
        Ok(p) => p,
        Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
    };
    let segs = note["segments"].as_array().cloned().unwrap_or_default();
    let (aligned_segs, aligned, failed, approximate) =
        match platform::align_required(env, &pcm, &segs, events) {
            Ok(res) => res,
            Err((m, code, rc)) => {
                let model = (code == "model_missing").then_some("aligner");
                let hint = model.map(|id| model_hint(env, id));
                return fail_cli(events, &m, Some(code), model, hint.as_deref(), rc);
            }
        };

    let dw = doc_words(env.lang_en);
    if let Err(e) = note_lock(&dir, || {
        let mut cur = read_transcript(&dir)?;
        if let Some(obj) = cur.as_object_mut() {
            obj.insert("segments".to_string(), Value::Array(aligned_segs));
        }
        save_transcript(&dir, &cur, &dw)
    }) {
        return fail_cli(events, &e.to_string(), None, None, None, 1);
    }
    if events {
        emit_json_line(&json!({
            "event": "done",
            "meeting_id": note["meeting_id"],
            "aligned": aligned,
            "failed": failed,
            "approximate": approximate,
        }));
    } else {
        println!("정렬 완료: {aligned}개 (실패 {failed}개, 추정 {approximate}개)");
    }
    0
}

pub fn run_live(env: &ResolvedEnv, args: &[String]) -> i32 {
    let mut rec_arg: Option<String> = None;
    let mut _title_arg: Option<String> = None;
    let mut engine_arg: Option<String> = None;
    let mut language = "auto".to_string();
    let mut terms: Vec<String> = Vec::new();
    let mut speakers_flag = false;
    let mut no_diarize = false;
    let mut _max_speakers: Option<usize> = None;
    let mut force = false;
    let mut events = false;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--recording" => {
                i += 1;
                rec_arg = args.get(i).cloned();
                if rec_arg.is_none() {
                    return fail_cli(events, "--recording 뒤에 경로 필요", Some("bad_input"), None, None, 2);
                }
            }
            "--title" => {
                i += 1;
                _title_arg = args.get(i).cloned();
                if _title_arg.is_none() {
                    return fail_cli(events, "--title 뒤에 제목 필요", Some("bad_input"), None, None, 2);
                }
            }
            "--engine" => {
                i += 1;
                engine_arg = args.get(i).cloned();
                if engine_arg.is_none() {
                    return fail_cli(events, "--engine 뒤에 값 필요", Some("bad_input"), None, None, 2);
                }
            }
            "--language" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return fail_cli(events, "--language 뒤에 값 필요", Some("bad_input"), None, None, 2);
                };
                language = v.clone();
            }
            "--term" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return fail_cli(events, "--term 뒤에 값 필요", Some("bad_input"), None, None, 2);
                };
                terms.push(v.clone());
            }
            "--speakers" => speakers_flag = true,
            "--no-diarize" => {
                no_diarize = true;
                speakers_flag = false;
            }
            "--max-speakers" => {
                i += 1;
                let Some(v) = args.get(i).and_then(|s| s.parse::<usize>().ok()).filter(|&n| n >= 1) else {
                    return fail_cli(events, "--max-speakers는 1 이상 정수여야 합니다", Some("bad_input"), None, None, 2);
                };
                _max_speakers = Some(v);
            }
            "--force" => force = true,
            "--progress-json" => events = true,
            "-h" | "--help" => {
                println!("사용법: tractus live --recording <녹음폴더> [--engine lite|std] [--speakers] [--no-diarize] [--language auto|ko|en] [--term 용어]... [--force] [--progress-json]");
                return 0;
            }
            arg => {
                return fail_cli(events, &format!("알 수 없는 옵션: {arg}"), Some("bad_input"), None, None, 2);
            }
        }
        i += 1;
    }

    if !matches!(language.as_str(), "auto" | "ko" | "en") {
        return fail_cli(events, &format!("지원하지 않는 언어: {language}"), Some("bad_input"), None, None, 2);
    }
    let Some(rec_str) = rec_arg else {
        return fail_cli(events, "--recording <폴더>가 필요합니다", Some("bad_input"), None, None, 2);
    };
    let rec_dir = PathBuf::from(&rec_str);
    let ev = load_event(&rec_dir);
    let hw = collect_hotwords(&env.home, ev.as_ref(), &terms, &[]);
    let enable_spk = speakers_flag && !no_diarize;
    platform::run_live_backend(
        env,
        &rec_dir,
        engine_arg.as_deref(),
        &language,
        &hw,
        enable_spk,
        force,
        events,
    )
}
