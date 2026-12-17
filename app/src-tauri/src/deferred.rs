use crate::applog;
use crate::edits::clean_title;
use crate::i18n::{doc_words, t, tv};
use crate::{cancel_index, hold, is_meeting_id, meetings, procs, release, AppState, Cancellable};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, State};
use tractus_core::audio::AudioError;
use tractus_core::deferred::{finish_recording as core_finish_recording, DeferredError};

const AFTER_RECORD: &[&str] = &["ask", "convert", "later"];

pub fn merge_after_record(raw: Option<&str>, value: &str) -> Result<String, String> {
    if !AFTER_RECORD.contains(&value) {
        return Err(tv("알 수 없는 설정입니다: {value}", &[("value", value.to_string())]));
    }
    let mut v: Value = raw.and_then(|r| serde_json::from_str(r).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    v["after_record"] = json!(value);
    serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_after_record(state: State<'_, AppState>, value: String) -> Result<(), String> {
    crate::patch_settings(&state.config_path, |raw| merge_after_record(raw, &value))?;
    state.settings.lock().unwrap().after_record = value;
    Ok(())
}

fn validate_finish(home: &Path, dir: &Path, title: Option<&str>) -> Result<Option<String>, String> {
    if !meetings::is_recording_dir(home, dir) {
        return Err(tv("녹음 폴더가 아닙니다: {path}", &[("path", dir.display().to_string())]));
    }
    match title.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => clean_title(t).map(Some),
        None => Ok(None),
    }
}

fn bundled_ffmpeg_hint() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        return std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|d| d.join("bin").join("ffmpeg.exe")))
            .filter(|p| p.is_file());
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn map_finish_error(rec: &Path, err: DeferredError) -> (String, Option<&'static str>, i32) {
    let rec_str = rec.display().to_string();
    match err {
        DeferredError::RecordingMissing(_) if !rec.is_dir() => (
            tv("녹음 폴더를 찾지 못했습니다: {path}", &[("path", rec_str)]),
            Some("recording_missing"),
            2,
        ),
        DeferredError::RecordingMissing(detail) if detail == rec_str => (
            tv("{path}에 녹음된 소리가 없습니다", &[("path", rec_str)]),
            Some("recording_missing"),
            2,
        ),
        DeferredError::RecordingMissing(detail) => (
            tv("녹음 파일을 찾지 못했습니다 (recording.json): {error}", &[("error", detail)]),
            Some("recording_missing"),
            2,
        ),
        DeferredError::Audio(AudioError::Missing) => (
            t("음성 파일을 읽는 데 필요한 ffmpeg가 없습니다. 터미널에서 brew install ffmpeg로 설치하세요."),
            Some("ffmpeg_missing"),
            1,
        ),
        DeferredError::Audio(other) => (
            tv("음성 파일을 읽지 못했습니다: {error}", &[("error", other.to_string())]),
            Some("audio_failed"),
            1,
        ),
        other => (
            tv("녹음을 저장하지 못했습니다: {error}", &[("error", other.to_string())]),
            None,
            1,
        ),
    }
}

fn convert_args(id: &str) -> Result<Vec<String>, String> {
    if !is_meeting_id(id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.to_string())]));
    }
    Ok(["transcribe", "--into", id, "--progress-json"].map(String::from).to_vec())
}

fn start(app: AppHandle, state: &AppState, args: Vec<String>, kind: &str, job: String, held: &str, cancellable: bool) -> Result<(), String> {
    let cmd = state.settings().tractus(&args);
    let tag = json!({"job": job, "kind": kind}).as_object().unwrap().clone();
    let (busy, key) = (state.busy.clone(), hold(&state.busy, held));
    cancel_index(&state.index);
    let (exit_busy, exit_key) = (busy.clone(), key.clone());
    let (asks, job_key) = (state.asks.clone(), job.clone());
    let mut running = cancellable.then(|| state.asks.lock().unwrap());
    let started = procs::spawn_streaming(cmd, tag, move |ev| {
        if ev["event"] == "exit" {
            if cancellable {
                asks.lock().unwrap().remove(&job_key);
            }
            release(&exit_busy, &exit_key);
        }
        let _ = app.emit("job", ev);
    });
    match started {
        Ok((_stdin, child)) => {
            if let Some(r) = running.as_mut() {
                r.insert(job, Cancellable::Child(child));
            }
            Ok(())
        }
        Err(e) => {
            release(&busy, &key);
            Err(e)
        }
    }
}

#[tauri::command]
pub fn recording_finish(app: AppHandle, state: State<'_, AppState>, dir: String, title: Option<String>, job: String) -> Result<(), String> {
    let home = state.settings().home();
    let rec_dir = PathBuf::from(&dir);
    let clean_t = validate_finish(&home, &rec_dir, title.as_deref())?;
    let key = hold(&state.busy, &dir);
    let busy = state.busy.clone();
    cancel_index(&state.index);
    let ffmpeg_hint = bundled_ffmpeg_hint();
    let default_title_fmt = t("녹음 {time}");
    let words = doc_words();

    std::thread::spawn(move || {
        let meetings_dir = home.join("meetings");
        let res = fs::create_dir_all(&meetings_dir)
            .map_err(|e| DeferredError::Io(e.to_string()))
            .and_then(|()| {
                core_finish_recording(
                    &rec_dir,
                    &meetings_dir,
                    clean_t.as_deref(),
                    &default_title_fmt,
                    ffmpeg_hint.as_deref(),
                    &words,
                    |stage| {
                        let _ = app.emit("job", json!({"job": &job, "kind": "finish", "event": "stage", "stage": stage}));
                    },
                )
            });

        match res {
            Ok((d, mid)) => {
                let abs = fs::canonicalize(&d).unwrap_or(d);
                let _ = app.emit(
                    "job",
                    json!({
                        "job": &job,
                        "kind": "finish",
                        "event": "done",
                        "meeting_id": mid,
                        "meeting_dir": abs.to_string_lossy(),
                    }),
                );
                let _ = app.emit("job", json!({"job": &job, "kind": "finish", "event": "exit", "code": 0, "stderr": ""}));
            }
            Err(err) => {
                let (msg, code, exit_code) = map_finish_error(&rec_dir, err);
                applog::write(&format!("recording_finish failed (code {exit_code}): {msg}"));
                let mut err_ev = json!({"job": &job, "kind": "finish", "event": "error", "message": &msg});
                if let Some(c) = code {
                    err_ev["code"] = json!(c);
                }
                let _ = app.emit("job", err_ev);
                let _ = app.emit("job", json!({"job": &job, "kind": "finish", "event": "exit", "code": exit_code, "stderr": &msg}));
            }
        }
        release(&busy, &key);
    });
    Ok(())
}

#[tauri::command]
pub fn convert_note(app: AppHandle, state: State<'_, AppState>, id: String, job: String) -> Result<(), String> {
    let args = state.settings().with_asr_engine(convert_args(&id)?);
    start(app, &state, args, "convert", job, &id, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finish_validation_and_error_mapping() {
        let home = Path::new("/h");
        let dir = Path::new("/h/recordings/01REC");
        assert_eq!(validate_finish(home, dir, None).unwrap(), None);
        assert_eq!(validate_finish(home, dir, Some("  \n ")).unwrap(), None);
        assert_eq!(validate_finish(home, dir, Some(" -주간\n 회의 ")).unwrap().as_deref(), Some("-주간 회의"));
        assert!(validate_finish(home, dir, Some(&"가".repeat(121))).is_err());
        for bad in ["/etc", "/h/recordings", "/h/recordings/../x", "/h/recordings/01REC/mic.wav", "/h/meetings/01ABC", "rel/01REC"] {
            assert!(validate_finish(home, Path::new(bad), None).is_err(), "{bad}");
        }

        let (msg, code, ec) = map_finish_error(dir, DeferredError::Audio(AudioError::Missing));
        assert_eq!(code, Some("ffmpeg_missing"));
        assert_eq!(ec, 1);
        assert!(msg.contains("ffmpeg"));
    }

    #[test]
    fn convert_command_args() {
        assert_eq!(convert_args("01ABC").unwrap(), ["transcribe", "--into", "01ABC", "--progress-json"]);
        for bad in ["", "../x", "01ABC --force", "a/b", "-x", "01 ABC"] {
            assert!(convert_args(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn after_record_saves_only_its_key_and_rejects_unknown_values() {
        let v: Value = serde_json::from_str(&merge_after_record(None, "later").unwrap()).unwrap();
        assert_eq!(v, json!({"after_record": "later"}));
        let v: Value = serde_json::from_str(&merge_after_record(Some(r#"{"home":"/x","after_record":"ask"}"#), "convert").unwrap()).unwrap();
        assert_eq!(v, json!({"home": "/x", "after_record": "convert"}));
        assert_eq!(serde_json::from_str::<Value>(&merge_after_record(Some("깨진 파일"), "ask").unwrap()).unwrap(), json!({"after_record": "ask"}));
        assert!(merge_after_record(None, "never").is_err() && merge_after_record(None, "").is_err() && merge_after_record(None, "../x").is_err());
    }

    #[test]
    fn old_settings_files_ask_every_time() {
        let s: crate::Settings = serde_json::from_str(r#"{"home":"/x"}"#).unwrap();
        assert_eq!(s.after_record, "ask");
        let s: crate::Settings = serde_json::from_str(r#"{"after_record":"later"}"#).unwrap();
        assert_eq!(s.after_record, "later");
    }
}
