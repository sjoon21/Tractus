//! `tractus voices <list|enroll|forget|match>` CLI 구현 (`src/tractus/commands/voiceprint.py` 1:1 이식).

use crate::ResolvedEnv;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::io::{self, Write};
use std::path::PathBuf;
use tractus_core::audio::{self, AudioError};
use tractus_core::models_registry::{capability_locked, ModelWords, Platform};
use tractus_core::store::{
    apply_speaker_edit, apply_suggestions, edit_transcript, find_meeting_dir, is_memo,
    is_recorded, note_lock, read_transcript, save_transcript, DocWords, SpeakerEdit, StoreError,
};
use tractus_core::voices::{
    self, forget, forget_from_meetings, load_profiles, model_hint, model_present, needs_reenroll,
    profiles_lock, restore_profiles, save_profiles, speaker_embedding, still_registered, suggest,
    suggestions_to_values, usable_people, VoiceError, MIN_CLIP_S, VOICES_FILE,
};
use tractus_index::Index;
#[cfg(target_os = "macos")]
use tractus_mlx::onnx_mlx::CamppMlxEmbedder as PlatformCamppEmbedder;
#[cfg(not(target_os = "macos"))]
use tractus_onnx::campp::CamppEmbedder as PlatformCamppEmbedder;

const CONSENT_KO: &str = "목소리는 생체정보(개인정보보호법 제23조 민감정보)입니다. 본인이거나 녹음·등록에 동의를 받은 사람만 등록하세요.\n\
동의를 받았으면 --consent를 붙여 다시 실행하세요. 등록한 목소리는 이 Mac의 voices.json에만 저장되고 `tractus voices forget`으로 지웁니다.";

const CONSENT_EN: &str = "Voices are biometric data (sensitive information under Article 23 of Korea’s Personal Information Protection Act). Register only yourself or people who consented to recording and registration.\n\
If you have consent, run again with --consent. Registered voices are stored only in voices.json on this Mac and can be deleted with `tractus voices forget`.";

fn doc_words(lang_en: bool) -> DocWords {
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

fn emit_json_line(v: &Value) {
    if let Ok(line) = serde_json::to_string(v) {
        let mut out = io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
}

fn emit_stage(events: bool, stage: &str) {
    if events {
        emit_json_line(&json!({ "event": "stage", "stage": stage }));
    }
}

fn fail(events: bool, message: &str, code: Option<&str>, exit_code: i32) -> i32 {
    if events {
        let mut obj = serde_json::Map::new();
        obj.insert("event".into(), json!("error"));
        obj.insert("message".into(), json!(message));
        if let Some(c) = code {
            obj.insert("code".into(), json!(c));
        }
        emit_json_line(&Value::Object(obj));
    }
    eprintln!("{message}");
    exit_code
}

fn msg(lang_en: bool, ko: &'static str, en: &'static str) -> &'static str {
    if lang_en { en } else { ko }
}

fn format_store_err(lang_en: bool, err: &StoreError) -> String {
    match err {
        StoreError::NotFound(r) => {
            if lang_en {
                format!("No note matches “{r}”. It may have been deleted or moved.")
            } else {
                format!("‘{r}’에 해당하는 노트가 없습니다. 삭제되었거나 옮겨졌을 수 있습니다.")
            }
        }
        StoreError::Ambiguous {
            reference,
            count,
            names,
        } => {
            let joined = names.join(", ");
            if lang_en {
                format!("{count} notes match “{reference}”: {joined}")
            } else {
                format!("‘{reference}’에 해당하는 노트가 {count}개입니다: {joined}")
            }
        }
        StoreError::SpeakerGone => msg(
            lang_en,
            "참석자를 찾지 못했습니다. 노트를 다시 열어 주세요.",
            "Couldn’t find the speaker. Reopen the note.",
        )
        .to_string(),
        StoreError::SpeakerNameInvalidChars => msg(
            lang_en,
            "이름에 쓸 수 있는 글자가 없습니다 ([ ] < > * _ ` \\ 는 쓸 수 없습니다).",
            "The name contains only characters that can’t be used ([ ] < > * _ ` \\ are not allowed).",
        )
        .to_string(),
        StoreError::SpeakerNameReserved(n) => {
            if lang_en {
                format!("Automatic speaker names like “{n}” can’t be used.")
            } else {
                format!("‘참석자 1’, ‘S1’처럼 자동으로 붙는 이름은 쓸 수 없습니다: {n}")
            }
        }
        other => other.to_string(),
    }
}

fn fail_audio(events: bool, lang_en: bool, e: AudioError) -> i32 {
    match e {
        AudioError::Missing => {
            let text = if cfg!(windows) {
                msg(
                    lang_en,
                    "음성 파일을 읽는 데 필요한 ffmpeg가 없습니다. 터미널에서 winget install Gyan.FFmpeg로 설치하세요.",
                    "ffmpeg is required to read audio files. Run winget install Gyan.FFmpeg in terminal to install it.",
                )
            } else {
                msg(
                    lang_en,
                    "음성 파일을 읽는 데 필요한 ffmpeg가 없습니다. 터미널에서 brew install ffmpeg로 설치하세요.",
                    "ffmpeg is required to read audio files. Run brew install ffmpeg in terminal to install it.",
                )
            };
            fail(events, text, Some("ffmpeg_missing"), 1)
        }
        other => {
            let text = if lang_en {
                format!("Couldn’t read the audio file: {other}")
            } else {
                format!("음성 파일을 읽지 못했습니다: {other}")
            };
            fail(events, &text, Some("audio_failed"), 1)
        }
    }
}

fn check_voices_registered(events: bool, env: &ResolvedEnv) -> Option<i32> {
    let w = if env.lang_en {
        ModelWords::english()
    } else {
        ModelWords::korean()
    };
    if capability_locked("voices", Platform::current(), &w) {
        Some(fail(events, &w.platform_locked, Some("platform"), 2))
    } else {
        None
    }
}

fn load_platform_campp(
    models_dir: &std::path::Path,
) -> Result<Option<PlatformCamppEmbedder>, VoiceError> {
    #[cfg(target_os = "macos")]
    {
        PlatformCamppEmbedder::load_from_models_dir(models_dir)
    }
    #[cfg(not(target_os = "macos"))]
    {
        PlatformCamppEmbedder::load_from_models_dir(models_dir, None)
    }
}

fn load_embedder_or_fail(events: bool, env: &ResolvedEnv) -> Result<PlatformCamppEmbedder, i32> {
    match load_platform_campp(&env.models_dir) {
        Ok(Some(e)) => Ok(e),
        Ok(None) => {
            eprintln!("{}", model_hint(&env.models_dir));
            let text = msg(
                env.lang_en,
                "목소리 인식에 필요한 파일이 없습니다.",
                "The files needed for voice recognition are missing.",
            );
            Err(fail(events, text, None, 1))
        }
        Err(VoiceError::InvalidModel(p, _)) => {
            let text = if env.lang_en {
                format!(
                    "The voice recognition file is invalid. Download it again: {}",
                    p.display()
                )
            } else {
                format!(
                    "목소리 인식 파일이 올바르지 않습니다. 다시 받아 주세요: {}",
                    p.display()
                )
            };
            Err(fail(events, &text, None, 1))
        }
        Err(e) => Err(fail(events, &e.to_string(), None, 1)),
    }
}

fn decode_meeting_pcm(events: bool, env: &ResolvedEnv, dir: &std::path::Path, note: &Value) -> Result<Vec<f32>, i32> {
    let bundled_ffmpeg = env.doctor_env().bundled_ffmpeg;
    let ffmpeg = audio::require_ffmpeg(bundled_ffmpeg.as_deref())
        .map_err(|e| fail_audio(events, env.lang_en, e))?;
    emit_stage(events, "decode");
    let audio_file = note["audio"]["file"].as_str().unwrap_or("audio.ogg");
    let audio_path = dir.join(audio_file);
    audio::decode(&ffmpeg, &[audio_path]).map_err(|e| fail_audio(events, env.lang_en, e))
}

fn resolve_meeting_or_fail(events: bool, env: &ResolvedEnv, reference: &str) -> Result<PathBuf, i32> {
    find_meeting_dir(&env.home.join("meetings"), reference).map_err(|e| {
        let text = format_store_err(env.lang_en, &e);
        fail(events, &text, None, 2)
    })
}

fn run_list(env: &ResolvedEnv, args: &[String]) -> i32 {
    let mut as_json = false;
    for a in args {
        match a.as_str() {
            "--json" => as_json = true,
            "-h" | "--help" => {
                println!("사용법: tractus voices list [--json]");
                return 0;
            }
            other => {
                eprintln!("알 수 없는 옵션: {other}");
                return 2;
            }
        }
    }
    let data = match load_profiles(&env.home) {
        Ok(d) => d,
        Err(e) => {
            let prefix = msg(
                env.lang_en,
                "참석자 목소리 프로필을 읽지 못했습니다:",
                "Couldn’t read speaker voice profiles:",
            );
            eprintln!("{prefix} {e}");
            return 1;
        }
    };
    let rows: Vec<Value> = data
        .people
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "samples": p.samples.len(),
                "created_at": if p.created_at.is_empty() { Value::Null } else { json!(p.created_at) },
            })
        })
        .collect();
    let reenroll = needs_reenroll(&data);
    let present = model_present(&env.models_dir);
    if as_json {
        emit_json_line(&json!({
            "people": rows,
            "reenroll": reenroll,
            "model_present": present,
        }));
        return 0;
    }
    if reenroll {
        eprintln!(
            "{}",
            msg(
                env.lang_en,
                "목소리 모델이 바뀌어 등록된 목소리를 쓸 수 없습니다. 다시 등록하세요 (`tractus voices enroll`).",
                "The voice model changed, so registered voices can’t be used. Register them again (`tractus voices enroll`).",
            )
        );
    }
    if data.people.is_empty() {
        println!(
            "{}",
            msg(
                env.lang_en,
                "등록된 목소리가 없습니다. `tractus voices enroll <노트> S1 --name 이름 --consent`로 등록합니다",
                "No voices registered. Register one with `tractus voices enroll <note> S1 --name NAME --consent`",
            )
        );
        return 0;
    }
    for p in &data.people {
        let date: String = p.created_at.chars().take(10).collect();
        let n = p.samples.len();
        let sample_txt = if env.lang_en {
            if n == 1 {
                "1 sample".to_string()
            } else {
                format!("{n} samples")
            }
        } else {
            format!("표본 {n}개")
        };
        println!("{}\t{sample_txt}\t{date}\t{}", p.name, p.id);
    }
    0
}

fn run_enroll(env: &ResolvedEnv, args: &[String]) -> i32 {
    if let Some(code) = check_voices_registered(false, env) {
        return code;
    }
    let mut name: Option<String> = None;
    let mut consent = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    let mut after_dashdash = false;
    while i < args.len() {
        let a = &args[i];
        if !after_dashdash {
            match a.as_str() {
                "-h" | "--help" => {
                    println!("사용법: tractus voices enroll <노트> <화자라벨> --name <이름> --consent");
                    return 0;
                }
                "--" => {
                    after_dashdash = true;
                    i += 1;
                    continue;
                }
                "--consent" => {
                    consent = true;
                    i += 1;
                    continue;
                }
                "--name" => {
                    i += 1;
                    if i >= args.len() {
                        eprintln!("--name 값이 필요합니다");
                        return 2;
                    }
                    name = Some(args[i].clone());
                    i += 1;
                    continue;
                }
                s if s.starts_with("--name=") => {
                    name = Some(s["--name=".len()..].to_string());
                    i += 1;
                    continue;
                }
                s if s.starts_with('-') => {
                    eprintln!("알 수 없는 옵션: {s}");
                    return 2;
                }
                _ => {}
            }
        }
        positional.push(a.clone());
        i += 1;
    }

    if positional.len() != 2 || name.is_none() {
        eprintln!("사용법: tractus voices enroll <노트> <화자라벨> --name <이름> --consent");
        return 2;
    }
    if !consent {
        eprintln!("{}", if env.lang_en { CONSENT_EN } else { CONSENT_KO });
        return 2;
    }

    let meeting = &positional[0];
    let label = &positional[1];
    let raw_name = name.unwrap();

    let dir = match resolve_meeting_or_fail(false, env, meeting) {
        Ok(d) => d,
        Err(c) => return c,
    };
    let note = match read_transcript(&dir) {
        Ok(t) => t,
        Err(e) => return fail(false, &e.to_string(), None, 1),
    };
    if is_memo(&note) {
        return fail(
            false,
            msg(
                env.lang_en,
                "녹음이 없는 노트라 목소리를 등록할 수 없습니다.",
                "This note has no recording, so voices can’t be registered.",
            ),
            None,
            2,
        );
    }
    if is_recorded(&note) {
        let dw = doc_words(env.lang_en);
        return fail(false, &dw.not_converted, Some("not_converted"), 2);
    }
    let renamed_preview = match apply_speaker_edit(
        &note,
        SpeakerEdit::Rename {
            label,
            name: &raw_name,
        },
    ) {
        Ok(t) => t,
        Err(e) => return fail(false, &format_store_err(env.lang_en, &e), None, 1),
    };
    let clean = renamed_preview["speakers"][label]["name"]
        .as_str()
        .unwrap_or("")
        .to_string();
    if clean.is_empty() {
        return fail(
            false,
            msg(env.lang_en, "이름을 입력하세요.", "Enter a name."),
            None,
            1,
        );
    }

    let embedder = match load_embedder_or_fail(false, env) {
        Ok(e) => e,
        Err(c) => return c,
    };
    let pcm = match decode_meeting_pcm(false, env, &dir, &note) {
        Ok(p) => p,
        Err(c) => return c,
    };
    let segs = note["segments"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let emb = match speaker_embedding(&embedder, &pcm, segs, label) {
        Ok(Some(v)) => v,
        Ok(None) => {
            let text = if env.lang_en {
                format!(
                    "This speaker never talks for {MIN_CLIP_S} seconds or more at a time, so their voice can’t be registered."
                )
            } else {
                format!(
                    "이 참석자가 {MIN_CLIP_S}초 이상 이어서 말한 부분이 없어 목소리를 등록할 수 없습니다."
                )
            };
            return fail(false, &text, None, 1);
        }
        Err(e) => return fail(false, &e.to_string(), None, 1),
    };

    let words = doc_words(env.lang_en);
    let saved_person = match note_lock(&dir, || -> Result<voices::VoicePerson, StoreError> {
        let cur = read_transcript(&dir)?;
        let updated = apply_speaker_edit(
            &cur,
            SpeakerEdit::Rename {
                label,
                name: &clean,
            },
        )?;
        let meeting_id = cur["meeting_id"].as_str().unwrap_or("").to_string();
        let _prof_lock = profiles_lock(&env.home).map_err(|e| StoreError::Io(e.to_string()))?;
        let had_file = env.home.join(VOICES_FILE).exists();
        let prev = load_profiles(&env.home).map_err(|e| StoreError::InvalidInput(e.to_string()))?;
        let (next, person) = voices::enroll(&prev, &clean, &emb, &meeting_id);
        save_profiles(&env.home, &next).map_err(|e| StoreError::Io(e.to_string()))?;
        if let Err(e) = save_transcript(&dir, &updated, &words) {
            let _ = restore_profiles(&env.home, had_file.then_some(&prev));
            return Err(e);
        }
        Ok(person)
    }) {
        Ok(p) => p,
        Err(e) => return fail(false, &format_store_err(env.lang_en, &e), None, 1),
    };

    let _ = Index::open(&env.home).and_then(|mut idx| idx.sync_keywords());
    emit_json_line(&json!({
        "person_id": saved_person.id,
        "name": saved_person.name,
        "samples": saved_person.samples.len(),
    }));
    0
}

fn run_forget(env: &ResolvedEnv, args: &[String]) -> i32 {
    let mut positional: Vec<String> = Vec::new();
    let mut after_dashdash = false;
    for a in args {
        if !after_dashdash {
            match a.as_str() {
                "-h" | "--help" => {
                    println!("사용법: tractus voices forget [--] <이름|ID>");
                    return 0;
                }
                "--" => {
                    after_dashdash = true;
                    continue;
                }
                s if s.starts_with('-') => {
                    eprintln!("알 수 없는 옵션: {s}");
                    return 2;
                }
                _ => {}
            }
        }
        positional.push(a.clone());
    }
    if positional.len() != 1 {
        eprintln!("사용법: tractus voices forget [--] <이름|ID>");
        return 2;
    }
    let ref_str = &positional[0];

    let gone = {
        let _lock = match profiles_lock(&env.home) {
            Ok(g) => g,
            Err(e) => return fail(false, &e.to_string(), None, 1),
        };
        let data = match load_profiles(&env.home) {
            Ok(d) => d,
            Err(e) => {
                let prefix = msg(
                    env.lang_en,
                    "참석자 목소리 프로필을 읽지 못했습니다:",
                    "Couldn’t read speaker voice profiles:",
                );
                eprintln!("{prefix} {e}");
                return 1;
            }
        };
        let (next, gone) = forget(&data, ref_str);
        if !gone.is_empty() {
            if let Err(e) = save_profiles(&env.home, &next) {
                return fail(false, &e.to_string(), None, 1);
            }
        }
        gone
    };

    if !gone.is_empty() {
        forget_from_meetings(&env.home, &gone, &doc_words(env.lang_en));
    }
    emit_json_line(&json!({ "forgotten": gone.len() }));
    0
}

fn run_match(env: &ResolvedEnv, args: &[String]) -> i32 {
    let mut progress_json = false;
    let mut positional: Vec<String> = Vec::new();
    for a in args {
        match a.as_str() {
            "--progress-json" => progress_json = true,
            "-h" | "--help" => {
                println!("사용법: tractus voices match <노트> [--progress-json]");
                return 0;
            }
            s if s.starts_with('-') => {
                eprintln!("알 수 없는 옵션: {s}");
                return 2;
            }
            _ => positional.push(a.clone()),
        }
    }
    if positional.len() != 1 {
        eprintln!("사용법: tractus voices match <노트> [--progress-json]");
        return 2;
    }

    if let Some(code) = check_voices_registered(progress_json, env) {
        return code;
    }

    let dir = match resolve_meeting_or_fail(progress_json, env, &positional[0]) {
        Ok(d) => d,
        Err(c) => return c,
    };
    let note = match read_transcript(&dir) {
        Ok(t) => t,
        Err(e) => return fail(progress_json, &e.to_string(), None, 1),
    };
    if is_recorded(&note) {
        let dw = doc_words(env.lang_en);
        return fail(progress_json, &dw.not_converted, Some("not_converted"), 2);
    }

    let profiles = match load_profiles(&env.home) {
        Ok(d) => d,
        Err(e) => {
            let prefix = msg(
                env.lang_en,
                "참석자 목소리 프로필을 읽지 못했습니다:",
                "Couldn’t read speaker voice profiles:",
            );
            return fail(progress_json, &format!("{prefix} {e}"), None, 1);
        }
    };

    let speakers_obj = note.get("speakers").and_then(Value::as_object);
    let mut confirmed: HashSet<String> = HashSet::new();
    let mut labels: Vec<String> = Vec::new();
    let mut dismissed: BTreeMap<String, HashSet<String>> = BTreeMap::new();

    if let Some(spks) = speakers_obj {
        for (k, v) in spks {
            let name = v.get("name").and_then(Value::as_str);
            if let Some(n) = name.filter(|s| !s.is_empty()) {
                confirmed.insert(n.to_string());
            } else {
                labels.push(k.clone());
            }
            let dis: HashSet<String> = v
                .get("dismissed")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            dismissed.insert(k.clone(), dis);
        }
    }

    let people: Vec<_> = usable_people(&profiles)
        .into_iter()
        .filter(|p| !confirmed.contains(&p.name))
        .collect();

    let mut suggestions = BTreeMap::new();
    if !people.is_empty() && !labels.is_empty() {
        let embedder = match load_embedder_or_fail(progress_json, env) {
            Ok(e) => e,
            Err(c) => return c,
        };
        let pcm = match decode_meeting_pcm(progress_json, env, &dir, &note) {
            Ok(p) => p,
            Err(c) => return c,
        };
        emit_stage(progress_json, "voices");
        let segs = note["segments"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        suggestions = match suggest(&embedder, &pcm, segs, &people, &labels, &dismissed) {
            Ok(s) => s,
            Err(e) => return fail(progress_json, &e.to_string(), None, 1),
        };
    }

    let suggestions = still_registered(&env.home, suggestions);
    let n_suggested = suggestions.len();
    let sug_vals = suggestions_to_values(&suggestions);
    let words = doc_words(env.lang_en);
    if let Err(e) = edit_transcript(&dir, &words, |cur| {
        Ok((apply_suggestions(&cur, &sug_vals), ()))
    }) {
        return fail(progress_json, &format_store_err(env.lang_en, &e), None, 1);
    }

    let meeting_id = note["meeting_id"].as_str().unwrap_or("");
    if progress_json {
        emit_json_line(&json!({
            "event": "done",
            "meeting_id": meeting_id,
            "meeting_dir": dir.to_string_lossy(),
            "suggested": n_suggested,
        }));
    } else {
        emit_json_line(&json!({ "suggested": n_suggested }));
    }
    0
}

pub fn run_voices(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus voices <list|enroll|forget|match>");
        return 0;
    }
    match args[0].as_str() {
        "list" => run_list(env, &args[1..]),
        "enroll" => run_enroll(env, &args[1..]),
        "forget" => run_forget(env, &args[1..]),
        "match" => run_match(env, &args[1..]),
        other => {
            eprintln!("알 수 없는 voices 하위 명령: {other}");
            2
        }
    }
}
