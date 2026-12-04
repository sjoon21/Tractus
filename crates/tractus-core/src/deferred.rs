//! 녹음과 텍스트 변환 분리 (`src/tractus/deferred.py` 1:1 이식).
//! `finish_recording`이 끝난 녹음을 변환 전 노트로 저장하고, `finish_convert`가 나중에 제자리에서 변환 완료로 바꾼다.

use crate::audio::{self, AudioError, SR};
use crate::calendar_event::{load_event, save_event};
use crate::fs_compat;
use crate::pytext::parse_iso_dt;
use crate::store::{
    clean_stale_job, is_memo, is_recorded, json_pretty_1, meeting_dir_name, new_ulid, note_lock,
    read_transcript, save_transcript, DocWords, StoreError, MEMOS_FILE, RECORDED, SCHEMA_VERSION,
};
use chrono::{DateTime, FixedOffset, Local, SecondsFormat};
use serde_json::{json, Value};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub const MARKER: &str = ".finish.json";
pub const TRACKS_DIR: &str = "tracks";
pub const EMPTY_WAV: u64 = 44;
pub const BUILT_KEYS: &[&str] = &[
    "schema_version",
    "audio",
    "asr",
    "speakers",
    "diarization",
    "segments",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeferredError {
    RecordingMissing(String),
    NoteAudioMissing(String),
    NotRecordedConverted,
    NotRecordedMemo,
    Audio(AudioError),
    Store(StoreError),
    Io(String),
}

impl fmt::Display for DeferredError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RecordingMissing(msg) => write!(f, "{msg}"),
            Self::NoteAudioMissing(name) => write!(f, "no recording file in {name}"),
            Self::NotRecordedConverted => write!(f, "note is already transcribed"),
            Self::NotRecordedMemo => write!(f, "memo note cannot be transcribed"),
            Self::Audio(e) => e.fmt(f),
            Self::Store(e) => e.fmt(f),
            Self::Io(msg) => write!(f, "deferred I/O error: {msg}"),
        }
    }
}

impl std::error::Error for DeferredError {}

impl From<AudioError> for DeferredError {
    fn from(e: AudioError) -> Self {
        Self::Audio(e)
    }
}

impl From<StoreError> for DeferredError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

impl From<std::io::Error> for DeferredError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordingInfo {
    pub tracks: Vec<String>,
    pub started: DateTime<FixedOffset>,
    pub marks: Vec<Value>,
}

pub fn read_recording(path: &Path) -> Result<RecordingInfo, DeferredError> {
    let raw = fs::read_to_string(path).map_err(|e| DeferredError::RecordingMissing(e.to_string()))?;
    let rec: Value =
        serde_json::from_str(&raw).map_err(|e| DeferredError::RecordingMissing(e.to_string()))?;
    let tracks_obj = rec
        .get("tracks")
        .and_then(Value::as_object)
        .ok_or_else(|| DeferredError::RecordingMissing("missing tracks".to_string()))?;
    let tracks: Vec<String> = tracks_obj
        .values()
        .map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .collect();
    let started_raw = rec
        .get("started_at")
        .and_then(Value::as_str)
        .ok_or_else(|| DeferredError::RecordingMissing("missing started_at".to_string()))?;
    let parsed = parse_iso_dt(started_raw)
        .ok_or_else(|| DeferredError::RecordingMissing(format!("invalid started_at: {started_raw}")))?;
    let started = parsed.with_timezone(&Local).fixed_offset();
    let marks = rec
        .get("marks")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter(|m| m.is_object() && m.get("t").and_then(Value::as_f64).is_some())
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    Ok(RecordingInfo {
        tracks,
        started,
        marks,
    })
}

fn where_file(name: &str, dirs: &[&Path]) -> Option<PathBuf> {
    for d in dirs {
        let p = d.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn recorded_transcript(
    meeting_id: &str,
    title: &str,
    created_at: &str,
    duration: f64,
    source: &str,
    digest: &str,
) -> Value {
    json!({
        "schema_version": SCHEMA_VERSION,
        "state": RECORDED,
        "meeting_id": meeting_id,
        "title": title,
        "created_at": created_at,
        "audio": {
            "file": "audio.ogg",
            "duration_sec": duration,
            "source": source,
            "sha256": digest,
        },
        "speakers": {},
        "diarization": Value::Null,
        "segments": [],
    })
}

fn find_marker(meetings: &Path, rec_name: &str) -> Option<(PathBuf, Value)> {
    let Ok(rd) = fs::read_dir(meetings) else {
        return None;
    };
    let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for d in dirs {
        let mp = d.join(MARKER);
        if !mp.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&mp) else {
            continue;
        };
        let Ok(mk) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if mk.get("recording").and_then(Value::as_str) == Some(rec_name)
            && mk.get("meeting_id").and_then(Value::as_str).is_some()
        {
            return Some((d, mk));
        }
    }
    None
}

fn cleanup(rec: &Path, note: &Path) {
    if rec.is_dir() {
        if let Ok(rd) = fs::read_dir(rec) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_file() {
                    let _ = fs::remove_file(p);
                }
            }
        }
        let _ = fs::remove_dir(rec);
    }
    let _ = fs::remove_file(note.join(MARKER));
}

fn non_empty_wav(p: &Path) -> bool {
    fs::metadata(p).map(|m| m.len() > EMPTY_WAV).unwrap_or(false)
}

#[allow(clippy::too_many_arguments)]
pub fn finish_recording<F>(
    rec: &Path,
    meetings: &Path,
    title: Option<&str>,
    default_title_fmt: &str,
    ffmpeg_hint: Option<&Path>,
    words: &DocWords,
    mut stage: F,
) -> Result<(PathBuf, String), DeferredError>
where
    F: FnMut(&str),
{
    let rec_name = rec
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| DeferredError::RecordingMissing("invalid recording path".to_string()))?;

    let found = find_marker(meetings, rec_name);
    if let Some((ref d, ref mk)) = found {
        if d.join("transcript.json").is_file() {
            cleanup(rec, d);
            return Ok((d.clone(), mk["meeting_id"].as_str().unwrap_or("").to_string()));
        }
    }

    let found_tracks_dir = found.as_ref().map(|(d, _)| d.join(TRACKS_DIR));
    let mut search_dirs: Vec<&Path> = vec![rec];
    if let Some(ref trd) = found_tracks_dir {
        search_dirs.push(trd.as_path());
    }

    let rec_json_path = where_file("recording.json", &search_dirs)
        .unwrap_or_else(|| rec.join("recording.json"));
    let info = read_recording(&rec_json_path)?;
    let paths: Vec<PathBuf> = info
        .tracks
        .iter()
        .filter_map(|name| where_file(name, &search_dirs))
        .filter(|p| non_empty_wav(p))
        .collect();
    if paths.is_empty() {
        return Err(DeferredError::RecordingMissing(rec.display().to_string()));
    }

    let ffmpeg_bin = audio::require_ffmpeg(ffmpeg_hint)?;
    stage("decode");

    let (d, meeting_id, digest, duration, final_title) = if let Some((found_dir, mk)) = found {
        let mid = mk["meeting_id"].as_str().unwrap_or("").to_string();
        let dig = mk["sha256"].as_str().unwrap_or("").to_string();
        let dur = mk["duration_sec"].as_f64().unwrap_or(0.0);
        let ttl = title
            .map(String::from)
            .unwrap_or_else(|| mk["title"].as_str().unwrap_or("").to_string());
        (found_dir, mid, dig, dur, ttl)
    } else {
        let dig = audio::sha256_files(&paths)?;
        let samples = audio::decode(&ffmpeg_bin, &paths)?;
        let dur = ((samples.len() as f64 / SR as f64) * 100.0).round_ties_even() / 100.0;
        let mid = new_ulid();
        let ev = load_event(rec);
        let ttl = title
            .map(String::from)
            .or_else(|| ev.as_ref().map(|e| e.title.clone()))
            .unwrap_or_else(|| {
                default_title_fmt.replace("{time}", &info.started.format("%H:%M").to_string())
            });
        let date_str = info.started.date_naive().format("%Y-%m-%d").to_string();
        let dir_path = meetings.join(meeting_dir_name(&date_str, &ttl, &mid));
        fs::create_dir_all(&dir_path)?;
        fs_compat::write_atomic(
            &dir_path.join(MARKER),
            &json!({
                "recording": rec_name,
                "meeting_id": mid,
                "title": ttl,
                "sha256": dig,
                "duration_sec": dur,
            })
            .to_string(),
        )?;
        (dir_path, mid, dig, dur, ttl)
    };

    if !d.join("audio.ogg").is_file() {
        stage("encode");
        let part = d.join("audio.part.ogg");
        audio::encode_opus(&ffmpeg_bin, &paths, &part)?;
        fs::rename(&part, d.join("audio.ogg"))?;
    }

    if !info.marks.is_empty() && !d.join(MEMOS_FILE).is_file() {
        fs_compat::write_atomic(&d.join(MEMOS_FILE), &json_pretty_1(&Value::Array(info.marks)))?;
    }
    if let Some(ev) = load_event(rec) {
        save_event(&d, &ev)?;
    }

    let tracks = d.join(TRACKS_DIR);
    fs::create_dir_all(&tracks)?;
    let mut to_copy = paths;
    to_copy.push(rec.join("recording.json"));
    for p in to_copy {
        if p.parent() == Some(rec) && p.is_file() {
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                let part = tracks.join(format!("{name}.part"));
                fs::copy(&p, &part)?;
                fs::rename(&part, tracks.join(name))?;
            }
        }
    }

    let rt = recorded_transcript(
        &meeting_id,
        &final_title,
        &info.started.to_rfc3339_opts(SecondsFormat::Secs, false),
        duration,
        rec_name,
        &digest,
    );
    save_transcript(&d, &rt, words)?;
    cleanup(rec, &d);
    Ok((d, meeting_id))
}

pub fn check_recorded(t: &Value) -> Result<(), DeferredError> {
    if !is_recorded(t) {
        return Err(if is_memo(t) {
            DeferredError::NotRecordedMemo
        } else {
            DeferredError::NotRecordedConverted
        });
    }
    Ok(())
}

pub fn note_tracks(dir: &Path, note: &Value) -> Result<(Vec<PathBuf>, Vec<Value>, bool), DeferredError> {
    let tr = dir.join(TRACKS_DIR);
    let (names, marks) = match read_recording(&tr.join("recording.json")) {
        Ok(info) => (info.tracks, info.marks),
        Err(_) => {
            let mut wavs: Vec<String> = fs::read_dir(&tr)
                .ok()
                .map(|rd| {
                    rd.flatten()
                        .map(|e| e.path())
                        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("wav"))
                        .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            wavs.sort();
            (wavs, Vec::new())
        }
    };
    let paths: Vec<PathBuf> = names
        .iter()
        .map(|n| tr.join(n))
        .filter(|p| p.is_file() && non_empty_wav(p))
        .collect();
    if !paths.is_empty() {
        let missing_memos = if dir.join(MEMOS_FILE).is_file() {
            Vec::new()
        } else {
            marks
        };
        return Ok((paths, missing_memos, true));
    }
    let audio_file = note
        .get("audio")
        .and_then(Value::as_object)
        .and_then(|a| a.get("file"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("audio.ogg");
    let ogg = dir.join(audio_file);
    if !ogg.is_file() {
        let dir_name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        return Err(DeferredError::NoteAudioMissing(dir_name));
    }
    Ok((vec![ogg], Vec::new(), false))
}

pub fn finish_convert(
    dir: &Path,
    built: &Value,
    words: &DocWords,
    updated_at: Option<&str>,
) -> Result<Value, DeferredError> {
    let mut check_err: Option<DeferredError> = None;
    let res = note_lock(dir, || {
        let cur = read_transcript(dir)?;
        if let Err(e) = check_recorded(&cur) {
            check_err = Some(e);
            return Err(StoreError::InvalidInput("not recorded".to_string()));
        }
        let mut new = cur.clone();
        if let (Some(root), Some(bobj)) = (new.as_object_mut(), built.as_object()) {
            for &k in BUILT_KEYS {
                if let Some(v) = bobj.get(k) {
                    root.insert(k.to_string(), v.clone());
                }
            }
            let ts = updated_at
                .map(String::from)
                .unwrap_or_else(|| Local::now().to_rfc3339_opts(SecondsFormat::Secs, false));
            root.insert("updated_at".to_string(), Value::String(ts));
            root.remove("state");
        }
        save_transcript(dir, &new, words)?;
        Ok(new)
    });
    let new = match (check_err, res) {
        (Some(e), _) => return Err(e),
        (None, Ok(n)) => n,
        (None, Err(e)) => return Err(DeferredError::Store(e)),
    };
    clean_stale_job(dir);
    Ok(new)
}

pub fn drop_tracks(dir: &Path) {
    let _ = fs::remove_dir_all(dir.join(TRACKS_DIR));
}
