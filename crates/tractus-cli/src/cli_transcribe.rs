//! `tractus transcribe` · `align` · `live` · `recording finish` · `engines` CLI 구현.
//! macOS는 `tractus-mlx`, Windows 등 비-macOS는 `tractus-onnx` 백엔드로 동작한다.

use crate::{
    doc_words, emit_event, emit_json_line, fail_cli, model_words, msg, summary_words,
    sync_keywords_quietly, ResolvedEnv,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tractus_core::align::align_segments;
use tractus_core::asr::{note_terms, Transcriber};
use tractus_core::attach::{self, AttachError};
use tractus_core::audio::{self, AudioError, SR};
use tractus_core::calendar_event::{load_event, save_event, CalendarEvent};
use tractus_core::deferred::{self, DeferredError};
use tractus_core::diarize::{self, split_chunks, DiarizerBackend, Turn, FLUID_MIN_CLIP_S};
use tractus_core::doctor::track_of;
use tractus_core::fs_compat;
use tractus_core::glossary;
use tractus_core::live::{
    self, find_tracks, CutKind, Live, LiveEvent, LiveMessages, Mixer, SpeakerTracker, WavTail,
    POLL_S,
};
use tractus_core::models_registry::{
    all_models, capability_locked, find_model, fix_command, inspect, pick_asr, preferred_asr,
    usable, ModelSpec, Platform, FLUID_DIR, STANDARD_MIN_MEMORY,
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
) -> (String, &'static str, Option<String>, Option<String>, i32) {
    (
        format!("변환 모델이 없습니다: {id}"),
        "model_missing",
        Some(id.to_string()),
        Some(model_hint(env, id)),
        2,
    )
}
use tractus_core::store::{
    build_transcript, find_job, find_meeting_dir, find_transcribed, is_memo, is_recorded,
    load_memos, meeting_dir_name, new_ulid, note_lock, now_hhmm, now_iso, read_transcript,
    save_transcript, today_date, write_transcript, Job, JobChunk, MEMOS_FILE,
};
use tractus_core::vad::MAX_CHUNK_S;
use tractus_core::voices::{
    load_profiles, model_present, suggest, suggestions_to_values, usable_people,
};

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

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use tractus_core::asr::{AsrBackend, AsrOutput};
    use tractus_core::voices::VoiceEmbedder;
    use tractus_mlx::asr::MlxAsrBackend;
    use tractus_mlx::forced_aligner::ForcedAlignerMlx;
    use tractus_mlx::nemotron::{NemotronDiarizerMlx, NemotronSpeakerTrack};
    use tractus_mlx::onnx_mlx::CamppMlxEmbedder;
    use tractus_mlx::silero_vad::SileroVadMlx;

    pub type PlatformAsr = MlxAsrBackend;
    pub type PlatformVoiceEmbedder = CamppMlxEmbedder;

    pub fn load_voice_embedder(models_dir: &Path) -> Result<PlatformVoiceEmbedder, String> {
        CamppMlxEmbedder::load_from_models_dir(models_dir)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "화자 목소리 모델이 없습니다".to_string())
    }

    pub fn load_voice_embedder_trait(emb: &PlatformVoiceEmbedder) -> &dyn VoiceEmbedder {
        emb
    }

    pub fn run_vad(vad_dir: &Path, pcm: &[f32], max_s: f64) -> Result<Vec<(usize, usize)>, String> {
        let mut vad = SileroVadMlx::load(vad_dir).map_err(|e| e.to_string())?;
        vad.find_chunks(pcm, max_s).map_err(|e| e.to_string())
    }

    pub fn load_asr(model_dir: &Path) -> Result<Transcriber<PlatformAsr>, String> {
        tractus_mlx::asr::load_transcriber(model_dir).map_err(|e| e.to_string())
    }

    pub fn run_diarize(
        env: &ResolvedEnv,
        raw_chunks: &[(usize, usize)],
        pcm: &[f32],
        mode: &str,
        max_speakers: Option<usize>,
        events: bool,
    ) -> Result<DiarizeOutcome, CliErr> {
        let doc = env.doctor_env();
        let dur = pcm.len() as f64 / SR as f64;
        let fluid_dir = env.models_dir.join(FLUID_DIR);
        let fluid_ok = doc.diar_bin.is_file() && diarize::fluid_models_ok(&fluid_dir);
        let nem_dir = env.models_dir.join(diarize::MODEL_DIR);
        let nem_ok = find_model(
            "diarizer",
            &env.models_dir,
            Platform::current(),
            &model_words(env.lang_en),
        )
        .is_some_and(|m| usable(&m, &env.models_dir, doc.diar_bin_opt()));

        let run_fluid = |bin: &Path| -> Result<(Vec<Turn>, Value), String> {
            let mut f = diarize::load_fluid(bin, &fluid_dir)
                .ok_or_else(|| "Fluid 화자 분리 모델을 불러오지 못했습니다".to_string())?;
            let turns = f.diarize(pcm, max_speakers)?;
            let info = serde_json::to_value(f.info()).map_err(|e| e.to_string())?;
            Ok((turns, info))
        };

        let run_nemotron = || -> Result<(Vec<Turn>, Value), String> {
            let mut n = NemotronDiarizerMlx::load(&nem_dir).map_err(|e| e.to_string())?;
            let turns = n.diarize(pcm, max_speakers)?;
            let info = serde_json::to_value(n.info()).map_err(|e| e.to_string())?;
            Ok((turns, info))
        };

        let warn = |code: &str, message: &str| {
            emit_event(events, json!({"event": "warn", "code": code, "message": message}));
            eprintln!("{message}");
        };

        let picked: Option<(Vec<Turn>, Value)> = match mode {
            "fluid" => {
                if dur < FLUID_MIN_CLIP_S {
                    warn(
                        "fluid_short_clip",
                        msg(
                            env.lang_en,
                            "짧은 녹음(60초 미만)이라 Fluid 화자 구분이 정확하지 않을 수 있습니다.",
                            "Short recording (<60s): Fluid diarization may be less accurate.",
                        ),
                    );
                }
                if !fluid_ok {
                    return Err((
                        "Fluid 화자 분리 모델이나 실행 파일이 없습니다".to_string(),
                        "model_missing",
                        2,
                    ));
                }
                Some(run_fluid(&doc.diar_bin).map_err(|e| (e, "diarize_failed", 1))?)
            }
            "nemotron" => {
                if !nem_ok {
                    return Err((
                        "Nemotron 화자 분리 모델이 없습니다".to_string(),
                        "model_missing",
                        2,
                    ));
                }
                Some(run_nemotron().map_err(|e| (e, "diarize_failed", 1))?)
            }
            _ => {
                if fluid_ok && dur >= FLUID_MIN_CLIP_S {
                    match run_fluid(&doc.diar_bin) {
                        Ok(res) => Some(res),
                        Err(err) => {
                            warn(
                                "diarizer_failed",
                                &format!("Fluid 화자 구분 실패, Nemotron으로 전환합니다: {err}"),
                            );
                            if nem_ok {
                                run_nemotron().ok()
                            } else {
                                None
                            }
                        }
                    }
                } else if nem_ok {
                    match run_nemotron() {
                        Ok(res) => Some(res),
                        Err(err) => {
                            warn("diarizer_failed", &format!("화자 구분 실패, 화자 없이 계속합니다: {err}"));
                            None
                        }
                    }
                } else {
                    None
                }
            }
        };

        Ok(match picked {
            Some((turns, info)) => (split_chunks(raw_chunks, &turns), Some(info)),
            None => (
                raw_chunks
                    .iter()
                    .map(|&(s, e)| diarize::LabeledChunk {
                        start: s,
                        end: e,
                        speaker: None,
                    })
                    .collect(),
                None,
            ),
        })
    }

    pub fn align_if_installed(
        models_dir: &Path,
        pcm: &[f32],
        segs: &[Value],
        events: bool,
    ) -> Result<Option<AlignOutcome>, String> {
        let Some(mut aligner) =
            ForcedAlignerMlx::load_optional(models_dir).map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        emit_event(events, json!({ "event": "stage", "stage": "align" }));
        let res = align_segments(&mut aligner, pcm, segs, None, |done, total| {
            emit_event(
                events,
                json!({"event":"progress","stage":"align","done":done,"total":total}),
            );
        })?;
        Ok(Some(res))
    }

    pub fn align_required(
        env: &ResolvedEnv,
        pcm: &[f32],
        segs: &[Value],
        events: bool,
    ) -> Result<AlignOutcome, CliErr> {
        let mw = model_words(env.lang_en);
        let m = find_model("aligner", &env.models_dir, Platform::current(), &mw).ok_or_else(|| {
            (
                "단어 정렬 모델 정보가 없습니다".to_string(),
                "model_missing",
                2,
            )
        })?;
        if !usable(&m, &env.models_dir, None) {
            return Err((
                "단어 정렬 모델이 설치되지 않았습니다 (`tractus models download aligner`)"
                    .to_string(),
                "model_missing",
                2,
            ));
        }
        let dir = env.models_dir.join(&m.local_dir);
        let mut aligner = ForcedAlignerMlx::load(&dir)
            .map_err(|e| (e.to_string(), "model_load_failed", 1))?;
        emit_event(events, json!({ "event": "stage", "stage": "align" }));
        align_segments(&mut aligner, pcm, segs, None, |done, total| {
            emit_event(
                events,
                json!({"event":"progress","stage":"align","done":done,"total":total}),
            );
        })
        .map_err(|e| (e, "align_failed", 1))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run_live_backend(
        env: &ResolvedEnv,
        rec_dir: &Path,
        engine_arg: Option<&str>,
        language: &str,
        hotwords: &[String],
        speakers_flag: bool,
        force: bool,
        events: bool,
    ) -> i32 {
        let doc = env.doctor_env();
        if !force && doc.memory() < STANDARD_MIN_MEMORY {
            return fail_cli(
                events,
                msg(
                    env.lang_en,
                    "실시간 변환은 메모리 16GB 이상이 필요합니다 (무시하려면 --force).",
                    "Live captions require at least 16GB RAM (pass --force to override).",
                ),
                Some("memory"),
                None,
                None,
                1,
            );
        }

        let mw = model_words(env.lang_en);
        let asr_id = match engine_arg {
            None | Some("lite") => "asr-lite",
            Some("std") => "asr-std",
            Some(other) => {
                return fail_cli(
                    events,
                    &format!("알 수 없는 실시간 엔진: {other} (lite | std)"),
                    Some("bad_input"),
                    None,
                    None,
                    2,
                );
            }
        };

        let Some(vad_spec) = find_model("vad", &env.models_dir, Platform::current(), &mw) else {
            return fail_cli(events, "VAD 모델 정보 없음", Some("model_missing"), Some("vad"), None, 2);
        };
        if !usable(&vad_spec, &env.models_dir, None) {
            let hint = model_hint(env, "vad");
            return fail_cli(
                events,
                "VAD 모델이 없습니다 (`tractus models download vad`)",
                Some("model_missing"),
                Some("vad"),
                Some(&hint),
                2,
            );
        }
        let Some(asr_spec) = find_model(asr_id, &env.models_dir, Platform::current(), &mw) else {
            return fail_cli(events, "ASR 모델 정보 없음", Some("model_missing"), Some(asr_id), None, 2);
        };
        if !usable(&asr_spec, &env.models_dir, None) {
            let hint = model_hint(env, asr_id);
            return fail_cli(
                events,
                &format!("실시간 변환 모델이 없습니다: {asr_id}"),
                Some("model_missing"),
                Some(asr_id),
                Some(&hint),
                2,
            );
        }

        emit_event(events, json!({ "event": "stage", "stage": "live_load" }));
        let mut vad = match SileroVadMlx::load(&env.models_dir.join(&vad_spec.local_dir)) {
            Ok(v) => v,
            Err(e) => return fail_cli(events, &e.to_string(), Some("model_load_failed"), None, None, 1),
        };
        let mut transcriber = match tractus_mlx::asr::load_transcriber(
            &env.models_dir.join(&asr_spec.local_dir),
        ) {
            Ok(t) => t,
            Err(e) => return fail_cli(events, &e.to_string(), Some("model_load_failed"), None, None, 1),
        };

        let spk_tracker: Option<Box<dyn SpeakerTracker>> = if speakers_flag {
            match NemotronSpeakerTrack::load_optional(&env.models_dir) {
                Ok(Some(t)) => Some(Box::new(t)),
                Ok(None) => None,
                Err(e) => {
                    emit_event(
                        events,
                        json!({"event":"warn","code":"diarizer_failed","message":e.to_string()}),
                    );
                    None
                }
            }
        } else {
            None
        };

        let stop = Arc::new(AtomicBool::new(false));
        let prev_sig = unix_sig::install();
        let track_paths = match find_tracks(rec_dir, &stop, live::POLL_S * 40.0) {
            Ok(p) => p,
            Err(e) => {
                unix_sig::restore(prev_sig);
                return fail_cli(events, &e.to_string(), Some("recording_missing"), None, None, 2);
            }
        };
        let tails: Vec<WavTail> = track_paths.into_iter().map(WavTail::new).collect();
        let mixer = Mixer::new(tails);

        let lang_opt: Option<String> = (language != "auto").then(|| language.to_string());
        let hw_owned: Vec<String> = hotwords.to_vec();
        let msgs = if env.lang_en {
            LiveMessages {
                diarizer_failed_prefix: "Live diarization failed; continuing without speakers: "
                    .to_string(),
                live_lagging:
                    "Live captions fell behind and skipped some audio; full recording is unaffected."
                        .to_string(),
            }
        } else {
            LiveMessages::korean()
        };

        let t0 = Instant::now();
        let clock = || t0.elapsed().as_secs_f64();

        let stdin_stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let stdin = io::stdin();
            let mut line = String::new();
            let mut locked = stdin.lock();
            loop {
                line.clear();
                match locked.read_line(&mut line) {
                    Ok(0) => {
                        stdin_stop.store(true, Ordering::SeqCst);
                        break;
                    }
                    Ok(_) => {
                        if line.trim().eq_ignore_ascii_case("stop") {
                            stdin_stop.store(true, Ordering::SeqCst);
                            break;
                        }
                    }
                    Err(_) => {
                        stdin_stop.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            }
        });

        let mut engine = Live::new(
            mixer,
            move |frame| vad.prob_window(frame).map_err(|e| e.to_string()),
            move |pcm_cut| {
                let hw = (!hw_owned.is_empty()).then_some(hw_owned.as_slice());
                let seg = transcriber.transcribe(pcm_cut, lang_opt.as_deref(), hw)?;
                Ok(seg.text)
            },
            move |ev| match ev {
                LiveEvent::Live {
                    kind,
                    id,
                    start,
                    end,
                    text,
                    speaker,
                } => {
                    if events {
                        emit_json_line(&json!({
                            "event": "live",
                            "kind": match kind { CutKind::Partial => "partial", CutKind::Final => "final" },
                            "id": id,
                            "start": start,
                            "end": end,
                            "text": text,
                            "speaker": speaker,
                        }));
                    } else if kind == CutKind::Final {
                        let mm = (start.max(0.0) as u64) / 60;
                        let ss = (start.max(0.0) as u64) % 60;
                        let who = speaker
                            .as_deref()
                            .map(|s| format!("{s}: "))
                            .unwrap_or_default();
                        println!("[{mm:02}:{ss:02}] {who}{text}");
                    }
                }
                LiveEvent::Warning { code, message } => {
                    if events {
                        emit_json_line(&json!({
                            "event": "warn",
                            "code": code,
                            "message": message,
                        }));
                    } else {
                        eprintln!("{message}");
                    }
                }
            },
            clock,
            msgs,
            spk_tracker,
        );

        emit_event(events, json!({ "event": "stage", "stage": "live" }));

        loop {
            if unix_sig::interrupted() || stop.load(Ordering::SeqCst) {
                break;
            }
            match engine.step() {
                Ok(true) => {}
                Ok(false) => {
                    if unix_sig::interrupted() || stop.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_secs_f64(POLL_S));
                }
                Err(e) => {
                    unix_sig::restore(prev_sig);
                    return fail_cli(events, &e, Some("live_failed"), None, None, 1);
                }
            }
        }

        if let Err(e) = engine.finish() {
            unix_sig::restore(prev_sig);
            return fail_cli(events, &e, Some("live_failed"), None, None, 1);
        }
        engine.mixer.close();
        let stats = engine.stats();
        unix_sig::restore(prev_sig);
        emit_event(events, json!({ "event": "done", "stats": stats }));
        0
    }

    #[allow(dead_code)]
    fn _ensure_backend_trait<T: AsrBackend>() {}
    #[allow(dead_code)]
    fn _ensure_output(_o: AsrOutput) {}
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::*;
    use tractus_core::voices::VoiceEmbedder;
    use tractus_onnx::campp::CamppEmbedder;
    use tractus_onnx::qwen3_asr::OnnxQwen3Asr;
    use tractus_onnx::vad::SileroVadOnnx;

    pub type PlatformAsr = OnnxQwen3Asr;
    pub type PlatformVoiceEmbedder = CamppEmbedder;

    pub fn load_voice_embedder(models_dir: &Path) -> Result<PlatformVoiceEmbedder, String> {
        CamppEmbedder::load_from_models_dir(models_dir, None)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "화자 목소리 모델이 없습니다".to_string())
    }

    pub fn load_voice_embedder_trait(emb: &PlatformVoiceEmbedder) -> &dyn VoiceEmbedder {
        emb
    }

    pub fn run_vad(vad_dir: &Path, pcm: &[f32], _max_s: f64) -> Result<Vec<(usize, usize)>, String> {
        let mut vad = SileroVadOnnx::load(vad_dir, None).map_err(|e| e.to_string())?;
        vad.find_chunks(pcm).map_err(|e| e.to_string())
    }

    pub fn load_asr(model_dir: &Path) -> Result<Transcriber<PlatformAsr>, String> {
        let backend = OnnxQwen3Asr::load(model_dir, None).map_err(|e| e.to_string())?;
        Ok(Transcriber::new(backend, tractus_core::asr::EngineFamily::Qwen3))
    }

    pub fn run_diarize(
        _env: &ResolvedEnv,
        raw_chunks: &[(usize, usize)],
        _pcm: &[f32],
        _mode: &str,
        _max_speakers: Option<usize>,
        _events: bool,
    ) -> Result<(Vec<diarize::LabeledChunk>, Option<Value>), (String, &'static str, i32)> {
        let out = raw_chunks
            .iter()
            .map(|&(s, e)| diarize::LabeledChunk {
                start: s,
                end: e,
                speaker: None,
            })
            .collect();
        Ok((out, None))
    }

    pub fn align_if_installed(
        _models_dir: &Path,
        _pcm: &[f32],
        _segs: &[Value],
        _events: bool,
    ) -> Result<Option<(Vec<Value>, usize, usize, usize)>, String> {
        Ok(None)
    }

    pub fn align_required(
        _env: &ResolvedEnv,
        _pcm: &[f32],
        _segs: &[Value],
        _events: bool,
    ) -> Result<(Vec<Value>, usize, usize, usize), (String, &'static str, i32)> {
        Err((
            "단어 정렬은 macOS에서만 지원합니다".to_string(),
            "platform",
            2,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run_live_backend(
        _env: &ResolvedEnv,
        _rec_dir: &Path,
        _engine_arg: Option<&str>,
        _language: &str,
        _hotwords: &[String],
        _speakers_flag: bool,
        _force: bool,
        events: bool,
    ) -> i32 {
        fail_cli(
            events,
            "실시간 변환은 macOS에서만 지원합니다",
            Some("platform"),
            None,
            None,
            2,
        )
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

pub fn run_transcribe(env: &ResolvedEnv, args: &[String]) -> i32 {
    let mut file_arg: Option<String> = None;
    let mut recording_arg: Option<String> = None;
    let mut into_arg: Option<String> = None;
    let mut append_arg: Option<String> = None;
    let mut title_arg: Option<String> = None;
    let mut track_arg: Option<String> = None;
    let mut engine_arg: Option<String> = None;
    let mut model_arg: Option<String> = None;
    let mut language = "auto".to_string();
    let mut terms: Vec<String> = Vec::new();
    let mut no_diarize = false;
    let mut diarizer = "auto".to_string();
    let mut max_speakers: Option<usize> = None;
    let mut no_align = false;
    let mut force = false;
    let mut keep = false;
    let mut events = false;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--recording" => {
                i += 1;
                recording_arg = args.get(i).cloned();
                if recording_arg.is_none() {
                    return fail_cli(events, "--recording 뒤에 경로 필요", Some("bad_input"), None, None, 2);
                }
            }
            "--into" => {
                i += 1;
                into_arg = args.get(i).cloned();
                if into_arg.is_none() {
                    return fail_cli(events, "--into 뒤에 노트 ID/경로 필요", Some("bad_input"), None, None, 2);
                }
            }
            "--append-to" => {
                i += 1;
                append_arg = args.get(i).cloned();
                if append_arg.is_none() {
                    return fail_cli(events, "--append-to 뒤에 노트 ID/경로 필요", Some("bad_input"), None, None, 2);
                }
            }
            "--title" => {
                i += 1;
                title_arg = args.get(i).cloned();
                if title_arg.is_none() {
                    return fail_cli(events, "--title 뒤에 제목 필요", Some("bad_input"), None, None, 2);
                }
            }
            "--track" => {
                i += 1;
                track_arg = args.get(i).cloned();
                if track_arg.is_none() {
                    return fail_cli(events, "--track 뒤에 값 필요", Some("bad_input"), None, None, 2);
                }
            }
            "--engine" => {
                i += 1;
                engine_arg = args.get(i).cloned();
                if engine_arg.is_none() {
                    return fail_cli(events, "--engine 뒤에 값 필요", Some("bad_input"), None, None, 2);
                }
            }
            "--model" => {
                i += 1;
                model_arg = args.get(i).cloned();
                if model_arg.is_none() {
                    return fail_cli(events, "--model 뒤에 값 필요", Some("bad_input"), None, None, 2);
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
            "--no-diarize" => no_diarize = true,
            "--diarizer" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return fail_cli(events, "--diarizer 뒤에 값 필요", Some("bad_input"), None, None, 2);
                };
                diarizer = v.clone();
            }
            "--max-speakers" => {
                i += 1;
                let Some(v) = args.get(i).and_then(|s| s.parse::<usize>().ok()).filter(|&n| n >= 1) else {
                    return fail_cli(events, "--max-speakers는 1 이상 정수여야 합니다", Some("bad_input"), None, None, 2);
                };
                max_speakers = Some(v);
            }
            "--no-align" => no_align = true,
            "--force" => force = true,
            "--keep" => keep = true,
            "--progress-json" => events = true,
            "-h" | "--help" => {
                println!("사용법: tractus transcribe [오디오파일] [--recording 녹음폴더 | --into 노트 | --append-to 노트] [--title 제목] [--track standard|lite] [--engine ID] [--language auto|ko|en] [--term 용어]... [--no-diarize] [--diarizer auto|nemotron|fluid] [--max-speakers N] [--no-align] [--force] [--keep] [--progress-json]");
                return 0;
            }
            arg if arg.starts_with('-') => {
                return fail_cli(events, &format!("알 수 없는 옵션: {arg}"), Some("bad_input"), None, None, 2);
            }
            pos => {
                if file_arg.is_some() {
                    return fail_cli(events, "파일 인수는 하나만 지정하세요", Some("bad_input"), None, None, 2);
                }
                file_arg = Some(pos.to_string());
            }
        }
        i += 1;
    }

    if !matches!(language.as_str(), "auto" | "ko" | "en") {
        return fail_cli(events, &format!("지원하지 않는 언어: {language}"), Some("bad_input"), None, None, 2);
    }
    if !matches!(diarizer.as_str(), "auto" | "nemotron" | "fluid") {
        return fail_cli(events, &format!("지원하지 않는 화자 분리기: {diarizer}"), Some("bad_input"), None, None, 2);
    }

    if into_arg.is_some() && (file_arg.is_some() || recording_arg.is_some() || append_arg.is_some()) {
        return fail_cli(events, "--into는 다른 입력/대상과 함께 쓸 수 없습니다", Some("bad_input"), None, None, 2);
    }
    if file_arg.is_some() && recording_arg.is_some() {
        return fail_cli(events, "파일과 --recording을 동시에 줄 수 없습니다", Some("bad_input"), None, None, 2);
    }
    if file_arg.is_none() && recording_arg.is_none() && into_arg.is_none() {
        return fail_cli(events, "오디오 파일, --recording, 또는 --into를 지정하세요", Some("bad_input"), None, None, 2);
    }

    let mw = model_words(env.lang_en);
    if diarizer != "auto" && capability_locked("diarize", Platform::current(), &mw) {
        return fail_cli(
            events,
            "화자 구분은 macOS에서만 지원합니다",
            Some("platform"),
            None,
            None,
            2,
        );
    }

    let meetings = env.home.join("meetings");
    let dw = doc_words(env.lang_en);
    let sw = summary_words(env.lang_en);

    // 대상 노트 미리 확인 (--into / --append-to)
    let mut into_target: Option<(PathBuf, Value, bool)> = None;
    if let Some(ref into_ref) = into_arg {
        let dir = match find_meeting_dir(&meetings, into_ref) {
            Ok(d) => d,
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 2),
        };
        let note = match read_transcript(&dir) {
            Ok(t) => t,
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
        };
        if let Err(e) = deferred::check_recorded(&note) {
            let code = match e {
                DeferredError::NotRecordedMemo => "not_recorded",
                DeferredError::NotRecordedConverted => "already_converted",
                _ => "bad_input",
            };
            return fail_cli(events, &e.to_string(), Some(code), None, None, 2);
        }
        into_target = Some((dir, note, false));
    }

    let mut append_target: Option<(PathBuf, Value)> = None;
    if let Some(ref app_ref) = append_arg {
        let dir = match find_meeting_dir(&meetings, app_ref) {
            Ok(d) => d,
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 2),
        };
        let note = match read_transcript(&dir) {
            Ok(t) => t,
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
        };
        if let Err(AttachError::HasAudio) = attach::check_target(&note) {
            return fail_cli(
                events,
                msg(env.lang_en, "이미 녹음이 있는 노트입니다.", "Target note already has audio."),
                Some("attach_has_audio"),
                None,
                None,
                2,
            );
        }
        append_target = Some((dir, note));
    }

    // 입력 경로 및 메타 확정
    let rec_path_opt = recording_arg.as_deref().map(PathBuf::from);
    let mut src_paths: Vec<PathBuf> = Vec::new();
    let mut source_label = String::new();
    let mut created_at = now_iso();
    let mut date_str = today_date();
    let mut resolved_title = String::new();
    let mut rec_marks: Vec<Value> = Vec::new();
    let mut event_opt: Option<CalendarEvent> = None;
    let mut note_memo_texts: Vec<String> = Vec::new();

    if let Some((ref dir, ref note, _)) = into_target {
        let (paths, _tr_vals, has_tracks) = match deferred::note_tracks(dir, note) {
            Ok(res) => res,
            Err(e) => return fail_cli(events, &e.to_string(), Some("recording_missing"), None, None, 2),
        };
        if !has_tracks {
            let m = msg(
                env.lang_en,
                "녹음 원본 트랙이 없어 보관한 audio.ogg로 변환합니다",
                "Original recording tracks missing; transcribing audio.ogg.",
            );
            emit_event(events, json!({"event":"warn","code":"tracks_missing","message":m}));
            eprintln!("{m}");
        }
        src_paths = paths;
        source_label = note["audio"]["source"].as_str().unwrap_or("mic").to_string();
        created_at = note["created_at"].as_str().unwrap_or(&created_at).to_string();
        resolved_title = note["title"].as_str().unwrap_or("녹음").to_string();
        event_opt = load_event(dir);
        for m in load_memos(dir) {
            if let Some(txt) = m.get("text").and_then(Value::as_str) {
                if !txt.is_empty() {
                    note_memo_texts.push(txt.to_string());
                }
            }
        }
        if let Some(b) = note.get("memo").and_then(|m| m.get("body")).and_then(Value::as_str) {
            if !b.is_empty() {
                note_memo_texts.push(b.to_string());
            }
        }
    } else if let Some(ref rec) = rec_path_opt {
        let (tracks, hhmm, dt, ca, marks, ev) = match find_recording_tracks(rec) {
            Ok(res) => res,
            Err(e) => return fail_cli(events, &e, Some("recording_missing"), None, None, 2),
        };
        src_paths = tracks;
        source_label = "mic".to_string();
        date_str = dt;
        created_at = ca;
        rec_marks = marks;
        event_opt = ev;
        resolved_title = title_arg
            .clone()
            .or_else(|| event_opt.as_ref().map(|e| e.title.clone()))
            .unwrap_or_else(|| {
                msg(env.lang_en, "녹음 {time}", "Recording {time}").replace("{time}", &hhmm)
            });
        for m in &rec_marks {
            if let Some(txt) = m.get("text").and_then(Value::as_str) {
                if !txt.is_empty() {
                    note_memo_texts.push(txt.to_string());
                }
            }
        }
    } else if let Some(ref fpath) = file_arg {
        let p = PathBuf::from(fpath);
        if !p.is_file() {
            return fail_cli(events, &format!("파일을 찾을 수 없습니다: {fpath}"), Some("bad_input"), None, None, 2);
        }
        source_label = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("audio")
            .to_string();
        resolved_title = title_arg
            .clone()
            .unwrap_or_else(|| {
                p.file_stem()
                    .and_then(|n| n.to_str())
                    .unwrap_or("녹음")
                    .to_string()
            });
        src_paths = vec![p];
    }

    if let Some((_, ref note)) = append_target {
        if let Some(b) = note.get("body").and_then(Value::as_str) {
            if !b.is_empty() {
                note_memo_texts.push(b.to_string());
            }
        }
        if event_opt.is_none() {
            event_opt = load_event(append_target.as_ref().unwrap().0.as_path());
        }
    }

    // FFmpeg 확인 & 디코딩
    let doc = env.doctor_env();
    let ffmpeg = match audio::require_ffmpeg(doc.bundled_ffmpeg.as_deref()) {
        Ok(b) => b,
        Err(_) => {
            return fail_cli(
                events,
                msg(env.lang_en, "ffmpeg가 필요합니다", "ffmpeg is required."),
                Some("ffmpeg_missing"),
                None,
                None,
                2,
            );
        }
    };

    // VAD + ASR 모델 확인
    let Some(vad_spec) = find_model("vad", &env.models_dir, Platform::current(), &mw) else {
        return fail_cli(events, "VAD 모델 정보 없음", Some("model_missing"), Some("vad"), None, 2);
    };
    if !usable(&vad_spec, &env.models_dir, doc.diar_bin_opt()) {
        let hint = model_hint(env, "vad");
        return fail_cli(
            events,
            "VAD 모델이 없습니다 (`tractus models download vad`)",
            Some("model_missing"),
            Some("vad"),
            Some(&hint),
            2,
        );
    }
    let asr_spec = match resolve_asr_spec(
        env,
        track_arg.as_deref(),
        engine_arg.as_deref(),
        model_arg.as_deref(),
        events,
    ) {
        Ok(m) => m,
        Err((m, code, model, hint, rc)) => {
            return fail_cli(events, &m, Some(code), model.as_deref(), hint.as_deref(), rc);
        }
    };

    emit_event(events, json!({ "event": "stage", "stage": "decode" }));
    let sha = match audio::sha256_files(&src_paths) {
        Ok(s) => s,
        Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
    };

    if into_target.is_none() && append_target.is_none() && !force {
        if let Some(existing) = find_transcribed(&meetings, &sha) {
            let mid = read_transcript(&existing)
                .ok()
                .and_then(|t| t["meeting_id"].as_str().map(String::from))
                .unwrap_or_default();
            let dir_s = fs::canonicalize(&existing)
                .unwrap_or(existing)
                .to_string_lossy()
                .into_owned();
            if events {
                emit_json_line(&json!({
                    "event": "done",
                    "meeting_id": mid,
                    "meeting_dir": dir_s,
                    "reused": true,
                }));
            } else {
                println!("{dir_s}");
            }
            return 0;
        }
    }

    let pcm = match audio::decode(&ffmpeg, &src_paths) {
        Ok(p) => p,
        Err(AudioError::NoAudioStream(s) | AudioError::EmptyAudio(s)) => {
            return fail_cli(events, &format!("오디오가 비었거나 스트림이 없습니다: {s}"), Some("empty_audio"), None, None, 2);
        }
        Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
    };
    let duration_sec = pcm.len() as f64 / SR as f64;

    let note_refs: Vec<&str> = note_memo_texts.iter().map(String::as_str).collect();
    let hotwords = collect_hotwords(&env.home, event_opt.as_ref(), &terms, &note_refs);

    let into_mid = into_target
        .as_ref()
        .and_then(|(_, t, _)| t["meeting_id"].as_str().map(String::from));
    let app_mid = append_target
        .as_ref()
        .and_then(|(_, t)| t["meeting_id"].as_str().map(String::from));

    let resumed = find_job(&meetings, &sha, app_mid.as_deref(), into_mid.as_deref());
    let job = if let Some(j) = resumed {
        j
    } else {
        emit_event(events, json!({ "event": "stage", "stage": "vad" }));
        let vad_dir = env.models_dir.join(&vad_spec.local_dir);
        let raw_chunks = match platform::run_vad(&vad_dir, &pcm, MAX_CHUNK_S) {
            Ok(c) => c,
            Err(e) => return fail_cli(events, &e, Some("vad_failed"), None, None, 1),
        };

        let (labeled, diar_info) = if !no_diarize
            && !raw_chunks.is_empty()
            && !capability_locked("diarize", Platform::current(), &mw)
        {
            emit_event(events, json!({ "event": "stage", "stage": "diarize" }));
            match platform::run_diarize(env, &raw_chunks, &pcm, &diarizer, max_speakers, events) {
                Ok(res) => res,
                Err((m, code, rc)) => {
                    return fail_cli(events, &m, Some(code), None, None, rc);
                }
            }
        } else {
            (
                raw_chunks
                    .iter()
                    .map(|&(s, e)| diarize::LabeledChunk {
                        start: s,
                        end: e,
                        speaker: None,
                    })
                    .collect(),
                None,
            )
        };

        let chunks: Vec<JobChunk> = labeled
            .iter()
            .map(|c| (c.start, c.end, c.speaker.clone()))
            .collect();

        // 화자 목소리 후보 추정 (등록된 프로필·임베딩 모델이 있을 때만)
        let mut suggestions = BTreeMap::new();
        let speaker_labels: Vec<String> = {
            let mut set = BTreeMap::<String, ()>::new();
            for c in &chunks {
                if let Some(ref s) = c.2 {
                    set.insert(s.clone(), ());
                }
            }
            set.into_keys().collect()
        };
        if !speaker_labels.is_empty() && model_present(&env.models_dir) {
            if let Ok(profiles) = load_profiles(&env.home) {
                let people = usable_people(&profiles);
                if !people.is_empty() {
                    emit_event(events, json!({ "event": "stage", "stage": "voices" }));
                    if let Ok(emb) = platform::load_voice_embedder(&env.models_dir) {
                        let seg_stub: Vec<Value> = chunks
                            .iter()
                            .enumerate()
                            .map(|(idx, (s, e, spk))| {
                                json!({
                                    "id": format!("s{:04}", idx + 1),
                                    "start": (*s as f64) / (SR as f64),
                                    "end": (*e as f64) / (SR as f64),
                                    "speaker": spk,
                                    "text": " ",
                                })
                            })
                            .collect();
                        if let Ok(smap) = suggest(
                            platform::load_voice_embedder_trait(&emb),
                            &pcm,
                            &seg_stub,
                            &people,
                            &speaker_labels,
                            &BTreeMap::new(),
                        ) {
                            suggestions = suggestions_to_values(&smap);
                        }
                    }
                }
            }
        }

        let (dir, mid) = if let Some((ref d, _, _)) = into_target {
            (d.clone(), into_mid.clone().unwrap())
        } else if let Some((ref d, _)) = append_target {
            (d.clone(), app_mid.clone().unwrap())
        } else {
            let mid = new_ulid();
            let d = meetings.join(meeting_dir_name(&date_str, &resolved_title, &mid));
            (d, mid)
        };

        if let Err(e) = fs::create_dir_all(&dir) {
            return fail_cli(events, &e.to_string(), None, None, None, 1);
        }
        let audio_ogg = dir.join("audio.ogg");
        if !audio_ogg.is_file() {
            let part = dir.join("audio.part.ogg");
            if let Err(e) = audio::encode_opus(&ffmpeg, &src_paths, &part)
                .and_then(|_| fs::rename(&part, &audio_ogg).map_err(AudioError::from))
            {
                let _ = fs::remove_file(&part);
                return fail_cli(events, &e.to_string(), None, None, None, 1);
            }
        }
        if !rec_marks.is_empty() && !dir.join(MEMOS_FILE).is_file() {
            let _ = fs_compat::write_atomic(
                &dir.join(MEMOS_FILE),
                &tractus_core::store::json_pretty_1(&Value::Array(rec_marks.clone())),
            );
        }
        if let Some(ref ev) = event_opt {
            if !dir.join("event.json").is_file() {
                let _ = save_event(&dir, ev);
            }
        }

        let model_repo = asr_spec
            .repo
            .clone()
            .unwrap_or_else(|| asr_spec.id.clone());
        let engine_str = asr_spec
            .engine
            .clone()
            .unwrap_or_else(|| "qwen3".to_string());
        let j = Job {
            dir,
            meeting_id: mid,
            sha256: sha.clone(),
            source: source_label.clone(),
            title: resolved_title.clone(),
            created_at: created_at.clone(),
            duration_sec,
            model: model_repo,
            track: track_of(&asr_spec.id).to_string(),
            engine: engine_str,
            language: language.clone(),
            hotwords: hotwords.clone(),
            chunks,
            audio_file: "audio.ogg".to_string(),
            diarizer: diar_info,
            suggestions,
            attach: append_target.is_some(),
            convert: into_target.is_some(),
        };
        if let Err(e) = j.save() {
            return fail_cli(events, &e.to_string(), None, None, None, 1);
        }
        j
    };

    // ASR 청크 루프 (Ctrl+C 시 이어하기 상태 보존 후 종료 코드 130)
    let mut done_map = job.done();
    let total = job.chunks.len();
    let mut transcriber = match platform::load_asr(&env.models_dir.join(&asr_spec.local_dir)) {
        Ok(t) => t,
        Err(e) => return fail_cli(events, &e, Some("model_load_failed"), Some(&asr_spec.id), None, 1),
    };
    emit_event(events, json!({ "event": "stage", "stage": "asr" }));

    let prev_sig = unix_sig::install();
    let lang_arg = (job.language != "auto").then_some(job.language.as_str());
    let hw_arg = (!job.hotwords.is_empty()).then_some(job.hotwords.as_slice());

    for (idx, &(s, e, _)) in job.chunks.iter().enumerate() {
        if unix_sig::interrupted() {
            unix_sig::restore(prev_sig);
            return fail_cli(
                events,
                msg(env.lang_en, "사용자가 변환을 중단했습니다.", "Transcription interrupted."),
                Some("interrupted"),
                None,
                None,
                130,
            );
        }
        if done_map.contains_key(&idx) {
            continue;
        }
        let i0 = s.min(pcm.len());
        let i1 = e.min(pcm.len()).max(i0);
        let seg = match transcriber.transcribe(&pcm[i0..i1], lang_arg, hw_arg) {
            Ok(s) => s,
            Err(err) => {
                unix_sig::restore(prev_sig);
                return fail_cli(events, &err, Some("asr_failed"), None, None, 1);
            }
        };
        if let Err(err) = job.append(idx, &seg) {
            unix_sig::restore(prev_sig);
            return fail_cli(events, &err.to_string(), None, None, None, 1);
        }
        done_map.insert(idx, seg);
        emit_event(
            events,
            json!({
                "event": "progress",
                "stage": "asr",
                "done": done_map.len(),
                "total": total,
            }),
        );
    }
    unix_sig::restore(prev_sig);

    let note_dir = job.dir.clone();
    let finalized: Value = if into_target.is_some() {
        let built = match build_transcript(&job) {
            Ok(t) => t,
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
        };
        match deferred::finish_convert(&note_dir, &built, &dw, None) {
            Ok(t) => {
                deferred::drop_tracks(&note_dir);
                t
            }
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
        }
    } else if append_target.is_some() {
        let built = match build_transcript(&job) {
            Ok(t) => t,
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
        };
        match attach::finish_append(&note_dir, &built, &dw, &sw, None) {
            Ok((t, ok)) => {
                if !ok {
                    emit_event(
                        events,
                        json!({"event":"warn","code":"remap_partial","message":"일부 요약 참조를 이어 붙이지 못했습니다."}),
                    );
                }
                t
            }
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
        }
    } else {
        match write_transcript(&job, &dw) {
            Ok(t) => t,
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
        }
    };

    if let Some(ref rec) = rec_path_opt {
        if !keep {
            let _ = fs::remove_dir_all(rec);
        }
    }

    // 선택적 단어 정렬 (macOS, --no-align 이 아니고 aligner 설치 시)
    let mut final_seg_count = finalized["segments"]
        .as_array()
        .map_or(0, Vec::len);
    if !no_align && final_seg_count > 0 {
        if let Some(segs) = finalized["segments"].as_array() {
            match platform::align_if_installed(&env.models_dir, &pcm, segs, events) {
                Ok(Some((aligned_segs, _, _, _))) => {
                    let _ = note_lock(&note_dir, || {
                        let mut cur = read_transcript(&note_dir)?;
                        final_seg_count = aligned_segs.len();
                        if let Some(obj) = cur.as_object_mut() {
                            obj.insert("segments".to_string(), Value::Array(aligned_segs));
                        }
                        save_transcript(&note_dir, &cur, &dw)
                    });
                }
                Ok(None) => {}
                Err(e) => {
                    emit_event(
                        events,
                        json!({"event":"warn","code":"align_failed","message":e}),
                    );
                }
            }
        }
    }

    emit_event(events, json!({ "event": "stage", "stage": "index" }));
    sync_keywords_quietly(&env.home);

    let dir_str = fs::canonicalize(&note_dir)
        .unwrap_or_else(|_| note_dir.clone())
        .to_string_lossy()
        .into_owned();
    if events {
        emit_json_line(&json!({
            "event": "done",
            "meeting_id": job.meeting_id,
            "meeting_dir": dir_str,
            "segments": final_seg_count,
        }));
    } else {
        println!("{dir_str}");
    }
    0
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
