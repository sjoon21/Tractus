//! `tractus transcribe` 종단 변환 파이프라인.

use super::{
    collect_hotwords, find_recording_tracks, model_hint, platform, resolve_asr_spec, unix_sig,
};
use crate::{
    doc_words, emit_event, emit_json_line, fail_cli, model_words, msg, summary_words,
    sync_keywords_quietly, ResolvedEnv,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use tractus_core::attach::{self, AttachError};
use tractus_core::audio::{self, AudioError, SR};
use tractus_core::calendar_event::{load_event, save_event, CalendarEvent};
use tractus_core::deferred::{self, DeferredError};
use tractus_core::diarize;
use tractus_core::doctor::track_of;
use tractus_core::fs_compat;
use tractus_core::models_registry::{capability_locked, find_model, usable, Platform};
use tractus_core::store::{
    build_transcript, find_job, find_meeting_dir, find_transcribed, load_memos, meeting_dir_name,
    new_ulid, note_lock, now_iso, read_transcript, save_transcript, today_date, write_transcript,
    Job, JobChunk, MEMOS_FILE,
};
use tractus_core::vad::MAX_CHUNK_S;
use tractus_core::voices::{
    load_profiles, model_present, suggest, suggestions_to_values, usable_people,
};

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
