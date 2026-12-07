//! 노트 폴더 저장·잠금·화자/텍스트 편집·메모·VTT/Markdown 렌더링.
//! 사용자에게 보이는 문장·기본 단어는 `StoreError`와 `DocWords`로 호출자(`i18n.rs`)에게 맡긴다.

mod job;
mod render;
mod speakers;

pub use job::{
    build_transcript, clean_stale_job, find_job, find_transcribed, write_transcript, Job, JobChunk,
};
pub use render::{
    hms, mark_line, mark_text, markdown_body, markdown_head, markdown_memo, meta_lines,
    render_markdown, render_vtt, stamp, vtt_time, yaml_scalar,
};
pub use speakers::{
    apply_speaker_edit, apply_suggestions, apply_text_edits, clean_name, forget_person, one_line,
    seg_text, speaker_display, speaker_name, SpeakerEdit, TextEdit,
};

use crate::fs_compat;
use crate::pytext::py_strip;
use chrono::{Local, SecondsFormat};
use serde::Serialize;
use serde_json::ser::{PrettyFormatter, Serializer};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use ulid::Ulid;

pub const SR: usize = 16_000;
pub const SCHEMA_VERSION: i64 = 2;
pub const JOB_FILE: &str = ".job.json";
pub const CHUNKS_FILE: &str = ".chunks.jsonl";
pub const LOCK_FILE: &str = ".lock";
pub const MEMOS_FILE: &str = "memos.json";
pub const MEMO_TEXT_MAX: usize = 500;
pub const RECORDED: &str = "recorded";
pub const META_KEYS: &[&str] = &["favorite", "tags", "folder", "updated_at"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocWords {
    pub not_converted: String,
    pub memo: String,
    pub bookmark: String,
    pub speaker: String,
}

impl DocWords {
    pub fn korean() -> Self {
        Self {
            not_converted: "아직 텍스트로 변환하지 않았습니다.".to_string(),
            memo: "메모".to_string(),
            bookmark: "북마크".to_string(),
            speaker: "참석자 {n}".to_string(),
        }
    }

    pub fn english() -> Self {
        Self {
            not_converted: "Not transcribed yet.".to_string(),
            memo: "Memo".to_string(),
            bookmark: "Bookmark".to_string(),
            speaker: "Speaker {n}".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    NotFound(String),
    Ambiguous {
        reference: String,
        count: usize,
        names: Vec<String>,
    },
    IsMemo,
    NotConverted,
    SpeakerGone,
    SegmentGone,
    SameSpeaker,
    SegmentEmpty,
    SpeakerNameInvalidChars,
    SpeakerNameReserved(String),
    TitleEmpty,
    TitleTooLong,
    BodyTooLong,
    LinesTooLong,
    InvalidMarkShape,
    MarkNotFound,
    InvalidInput(String),
    Incomplete(Vec<usize>),
    Io(String),
    Json(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(r) => write!(f, "note not found: {r}"),
            Self::Ambiguous {
                reference,
                count,
                names,
            } => write!(f, "ambiguous note {reference} ({count}): {}", names.join(", ")),
            Self::IsMemo => write!(f, "memo note does not support this operation"),
            Self::NotConverted => write!(f, "note is not transcribed yet"),
            Self::SpeakerGone => write!(f, "speaker not found"),
            Self::SegmentGone => write!(f, "segment not found"),
            Self::SameSpeaker => write!(f, "cannot merge the same speaker"),
            Self::SegmentEmpty => write!(f, "segment text cannot be empty"),
            Self::SpeakerNameInvalidChars => write!(f, "speaker name has only forbidden characters"),
            Self::SpeakerNameReserved(n) => write!(f, "reserved speaker name: {n}"),
            Self::TitleEmpty => write!(f, "title is empty"),
            Self::TitleTooLong => write!(f, "title exceeds maximum length"),
            Self::BodyTooLong => write!(f, "body exceeds maximum length"),
            Self::LinesTooLong => write!(f, "body exceeds maximum lines"),
            Self::InvalidMarkShape => write!(f, "invalid mark payload shape"),
            Self::MarkNotFound => write!(f, "mark not found"),
            Self::InvalidInput(msg) => write!(f, "invalid input: {msg}"),
            Self::Incomplete(chunks) => write!(f, "incomplete chunks: {chunks:?}"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
            Self::Json(msg) => write!(f, "JSON error: {msg}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<io::Error> for StoreError {
    fn from(err: io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err.to_string())
    }
}

/// Python `json.dumps(v, ensure_ascii=False, indent=1)`과 동일한 1칸 들여쓰기 직렬화.
pub fn json_pretty_1(value: &Value) -> String {
    let mut buf = Vec::new();
    let fmt = PrettyFormatter::with_indent(b" ");
    let mut ser = Serializer::with_formatter(&mut buf, fmt);
    let _ = value.serialize(&mut ser);
    String::from_utf8(buf).unwrap_or_default()
}

pub fn now_iso() -> String {
    Local::now().to_rfc3339_opts(SecondsFormat::Secs, false)
}

pub fn today_date() -> String {
    Local::now().date_naive().format("%Y-%m-%d").to_string()
}

pub fn now_hhmm() -> String {
    Local::now().format("%H:%M").to_string()
}

pub fn runtime_of(repo: &str) -> &'static str {
    if crate::models_registry::is_onnx_repo(repo) {
        "onnxruntime"
    } else {
        "mlx-audio"
    }
}


pub fn new_ulid() -> String {
    Ulid::new().to_string()
}

pub fn meeting_dir_name(date: &str, title: &str, meeting_id: &str) -> String {
    let replaced: String = title
        .chars()
        .map(|c| {
            if c.is_whitespace()
                || ('\u{001c}'..='\u{001f}').contains(&c)
                || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut collapsed = String::with_capacity(replaced.len());
    let mut prev_underscore = false;
    for ch in replaced.chars() {
        if ch == '_' {
            if !prev_underscore {
                collapsed.push('_');
            }
            prev_underscore = true;
        } else {
            collapsed.push(ch);
            prev_underscore = false;
        }
    }
    let trimmed = collapsed.trim_matches('_');
    let safe: String = trimmed.chars().take(40).collect();
    let safe = if safe.is_empty() { "meeting" } else { &safe };
    format!("{date}_{safe}_{meeting_id}")
}


pub fn find_meeting_dir(meetings: &Path, reference: &str) -> Result<PathBuf, StoreError> {
    let candidate = PathBuf::from(reference);
    if candidate.join("transcript.json").is_file() {
        clean_stale_job(&candidate);
        return Ok(candidate);
    }
    let r = py_strip(reference);
    let mut hits = Vec::new();
    if !r.is_empty() {
        if let Ok(entries) = fs::read_dir(meetings) {
            let mut dirs: Vec<PathBuf> = entries
                .filter_map(|e| e.ok().map(|ent| ent.path()))
                .collect();
            dirs.sort();
            for d in dirs {
                let name_matches = d
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.contains(r));
                if name_matches && d.join("transcript.json").is_file() {
                    hits.push(d);
                }
            }
        }
    }
    if hits.is_empty() {
        return Err(StoreError::NotFound(r.to_string()));
    }
    if hits.len() > 1 {
        let names = hits
            .iter()
            .take(5)
            .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(String::from))
            .collect();
        return Err(StoreError::Ambiguous {
            reference: r.to_string(),
            count: hits.len(),
            names,
        });
    }
    clean_stale_job(&hits[0]);
    Ok(hits.into_iter().next().unwrap())
}

thread_local! {
    static HELD_LOCKS: RefCell<HashSet<PathBuf>> = RefCell::new(HashSet::new());
}

struct ThreadLockCleanup {
    key: PathBuf,
    _guard: fs_compat::LockGuard,
}

impl Drop for ThreadLockCleanup {
    fn drop(&mut self) {
        HELD_LOCKS.with(|set| {
            set.borrow_mut().remove(&self.key);
        });
    }
}

/// 같은 스레드 안에서 중첩 호출을 허용하는 노트 단위 배타 잠금 (`<dir>/.lock`).
pub fn note_lock<F, R>(dir: &Path, f: F) -> Result<R, StoreError>
where
    F: FnOnce() -> Result<R, StoreError>,
{
    let key = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let already_held = HELD_LOCKS.with(|set| set.borrow().contains(&key));
    if already_held {
        return f();
    }
    let guard = fs_compat::lock_exclusive(&dir.join(LOCK_FILE))?;
    HELD_LOCKS.with(|set| {
        set.borrow_mut().insert(key.clone());
    });
    let _cleanup = ThreadLockCleanup { key, _guard: guard };
    f()
}

pub fn read_transcript(dir: &Path) -> Result<Value, StoreError> {
    let raw = fs::read_to_string(dir.join("transcript.json"))?;
    Ok(serde_json::from_str(&raw)?)
}

pub fn folder_name_for(dir: &Path, t: &Value) -> Option<String> {
    crate::organize::folder_name_for(dir, t)
}

pub fn render_files(dir: &Path, t: &Value, words: &DocWords) -> Result<(), StoreError> {
    let memos = load_memos(dir);
    let folder = folder_name_for(dir, t);
    let md = render_markdown(t, &memos, folder.as_deref(), words);
    fs_compat::write_atomic(&dir.join("transcript.md"), &md)?;
    if !is_memo(t) && !is_recorded(t) {
        let vtt = render_vtt(t, words);
        fs_compat::write_atomic(&dir.join("transcript.vtt"), &vtt)?;
    }
    Ok(())
}

pub fn save_transcript(dir: &Path, t: &Value, words: &DocWords) -> Result<(), StoreError> {
    render_files(dir, t, words)?;
    fs_compat::write_atomic(&dir.join("transcript.json"), &json_pretty_1(t))?;
    Ok(())
}

fn content_without_meta(t: &Value) -> BTreeMap<&str, &Value> {
    let mut map = BTreeMap::new();
    if let Some(obj) = t.as_object() {
        for (k, v) in obj {
            if !META_KEYS.contains(&k.as_str()) {
                map.insert(k.as_str(), v);
            }
        }
    }
    map
}

pub fn edit_transcript<F, R>(dir: &Path, words: &DocWords, f: F) -> Result<R, StoreError>
where
    F: FnOnce(Value) -> Result<(Value, R), StoreError>,
{
    note_lock(dir, || {
        let old = read_transcript(dir)?;
        let (mut new, result) = f(old.clone())?;
        if new != old {
            let content_changed = content_without_meta(&new) != content_without_meta(&old);
            let same_updated = new.get("updated_at") == old.get("updated_at");
            if content_changed && same_updated {
                if let Some(obj) = new.as_object_mut() {
                    let ts = Local::now().to_rfc3339_opts(SecondsFormat::Secs, false);
                    obj.insert("updated_at".to_string(), Value::String(ts));
                }
            }
            save_transcript(dir, &new, words)?;
        }
        Ok(result)
    })
}

pub fn is_memo(t: &Value) -> bool {
    t.get("kind").and_then(Value::as_str) == Some("memo")
}

pub fn is_sample(t: &Value) -> bool {
    t.get("sample").and_then(Value::as_bool) == Some(true)
}

pub fn is_recorded(t: &Value) -> bool {
    t.get("state").and_then(Value::as_str) == Some(RECORDED)
}

pub fn memo_lines(t: &Value) -> Vec<Value> {
    if is_memo(t) {
        return Vec::new();
    }
    let Some(lines) = t
        .get("memo")
        .and_then(|m| m.get("lines"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    lines
        .iter()
        .filter_map(|x| {
            let obj = x.as_object()?;
            let id = obj.get("id").and_then(Value::as_str)?;
            let tail = id.strip_prefix('m')?;
            if tail.is_empty() || !tail.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let line = obj.get("line").and_then(Value::as_i64)?;
            if line < 1 {
                return None;
            }
            let text = obj.get("text").and_then(Value::as_str)?;
            if py_strip(text).is_empty() {
                return None;
            }
            Some(json!({ "id": id, "line": line, "text": text }))
        })
        .collect()
}

pub fn memo_segments(t: &Value) -> Vec<Value> {
    memo_lines(t)
        .into_iter()
        .map(|x| {
            json!({
                "id": x["id"],
                "start": 0.0,
                "end": 0.0,
                "text": x["text"],
                "speaker": Value::Null,
                "line": x["line"],
                "source": "memo",
            })
        })
        .collect()
}

pub fn load_memos(dir: &Path) -> Vec<Value> {
    let Ok(raw) = fs::read_to_string(dir.join(MEMOS_FILE)) else {
        return Vec::new();
    };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let mut out: Vec<Value> = items
        .into_iter()
        .filter(|m| m.get("t").and_then(Value::as_f64).is_some())
        .collect();
    out.sort_by(|a, b| {
        let ta = a.get("t").and_then(Value::as_f64).unwrap_or(0.0);
        let tb = b.get("t").and_then(Value::as_f64).unwrap_or(0.0);
        ta.total_cmp(&tb)
    });
    out
}

pub fn save_memos(
    dir: &Path,
    marks: &Value,
    words: &DocWords,
) -> Result<Vec<Value>, StoreError> {
    let Some(items) = marks.as_array() else {
        return Err(StoreError::InvalidMarkShape);
    };
    note_lock(dir, || {
        let mut left = load_memos(dir);
        let mut out: Vec<Value> = Vec::new();
        for m in items {
            let Some(mobj) = m.as_object() else {
                return Err(StoreError::InvalidMarkShape);
            };
            let Some(t_val) = mobj.get("t").and_then(Value::as_f64) else {
                return Err(StoreError::InvalidMarkShape);
            };
            let Some(kind) = mobj.get("kind").and_then(Value::as_str) else {
                return Err(StoreError::InvalidMarkShape);
            };
            if kind != "memo" && kind != "bookmark" {
                return Err(StoreError::InvalidMarkShape);
            }
            let Some(pos) = left.iter().position(|o| {
                o.get("t").and_then(Value::as_f64) == Some(t_val)
                    && o.get("kind").and_then(Value::as_str) == Some(kind)
            }) else {
                return Err(StoreError::MarkNotFound);
            };
            let mut same = left.remove(pos);
            if kind == "bookmark" {
                if let Some(obj) = same.as_object_mut() {
                    obj.insert("text".to_string(), Value::Null);
                }
                out.push(same);
                continue;
            }
            let raw_text = match mobj.get("text") {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(s)) => s.clone(),
                Some(other) => other.to_string(),
            };
            let cleaned: String = one_line(&raw_text).chars().take(MEMO_TEXT_MAX).collect();
            if !cleaned.is_empty() {
                if let Some(obj) = same.as_object_mut() {
                    obj.insert("text".to_string(), Value::String(cleaned));
                }
                out.push(same);
            }
        }
        out.sort_by(|a, b| {
            let ta = a.get("t").and_then(Value::as_f64).unwrap_or(0.0);
            let tb = b.get("t").and_then(Value::as_f64).unwrap_or(0.0);
            ta.total_cmp(&tb)
        });
        let arr_val = Value::Array(out.clone());
        fs_compat::write_atomic(&dir.join(MEMOS_FILE), &json_pretty_1(&arr_val))?;
        if dir.join("transcript.json").is_file() {
            let tr = read_transcript(dir)?;
            render_files(dir, &tr, words)?;
        }
        Ok(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asr::Segment;
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    fn tmp_dir(prefix: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!(
            "tractus-core-store-{prefix}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample_job(dir: PathBuf) -> Job {
        Job {
            dir,
            meeting_id: "01J9X".to_string(),
            sha256: "abc".to_string(),
            source: "회의.m4a".to_string(),
            title: "회의".to_string(),
            created_at: "2026-10-02T10:00:00+09:00".to_string(),
            duration_sec: 75.0,
            model: "mlx-community/Qwen3-ASR-1.7B-8bit".to_string(),
            track: "standard".to_string(),
            engine: "qwen3".to_string(),
            language: "auto".to_string(),
            hotwords: vec!["WTO".to_string()],
            chunks: vec![(0, SR * 30, None), (SR * 40, SR * 75, None)],
            audio_file: "audio.opus".to_string(),
            diarizer: None,
            suggestions: BTreeMap::new(),
            attach: false,
            convert: false,
        }
    }

    #[test]
    fn job_roundtrip_torn_line_and_resume() {
        let root = tmp_dir("job-rt");
        let meetings = root.join("meetings");
        let m1 = meetings.join("m1");
        let job = sample_job(m1.clone());
        job.save().unwrap();
        job.append(
            0,
            &Segment {
                text: "첫 청크".to_string(),
                lang: Some("ko".to_string()),
                repaired: false,
            },
        )
        .unwrap();

        let resumed = find_job(&meetings, "abc", None, None).unwrap();
        assert_eq!(resumed.chunks, job.chunks);
        assert_eq!(resumed.done().len(), 1);
        assert!(find_job(&meetings, "other", None, None).is_none());

        // 줄바꿈 없이 잘린 기록 뒤에도 다음 append와 done이 살아남는다
        let mut f = OpenOptions::new()
            .append(true)
            .open(m1.join(CHUNKS_FILE))
            .unwrap();
        f.write_all(r#"{"i": 1, "text": "잘린"#.as_bytes()).unwrap();
        drop(f);
        assert_eq!(job.done().len(), 1);

        job.append(
            1,
            &Segment {
                text: "다시 전사".to_string(),
                lang: Some("ko".to_string()),
                repaired: false,
            },
        )
        .unwrap();
        assert_eq!(job.done().len(), 2);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn write_transcript_missing_chunks_and_suggestions() {
        let root = tmp_dir("write-tr");
        let mut job = sample_job(root.join("m1"));
        job.chunks = vec![
            (0, SR * 30, Some("S2".to_string())),
            (SR * 40, SR * 75, Some("S1".to_string())),
        ];
        job.suggestions
            .insert("S1".to_string(), json!({"person_id": "P1", "name": "홍길동", "score": 0.9}));
        job.save().unwrap();
        job.append(
            0,
            &Segment {
                text: "첫 번째".to_string(),
                lang: Some("ko".to_string()),
                repaired: false,
            },
        )
        .unwrap();

        let err = write_transcript(&job, &DocWords::korean()).unwrap_err();
        assert_eq!(err, StoreError::Incomplete(vec![1]));
        assert!(job.dir.join(JOB_FILE).is_file());

        job.append(
            1,
            &Segment {
                text: "두 번째".to_string(),
                lang: Some("ko".to_string()),
                repaired: false,
            },
        )
        .unwrap();
        let tr = write_transcript(&job, &DocWords::korean()).unwrap();
        assert_eq!(tr["asr"]["runtime"], "mlx-audio");
        assert_eq!(tr["speakers"]["S1"]["suggested"]["name"], "홍길동");
        assert_eq!(tr["speakers"]["S2"], json!({"name": null}));
        assert!(!job.dir.join(JOB_FILE).exists());
        assert!(!job.dir.join(CHUNKS_FILE).exists());
        assert!(job.dir.join("transcript.json").is_file());
        assert!(job.dir.join("transcript.md").is_file());
        assert!(job.dir.join("transcript.vtt").is_file());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn legacy_pair_chunks_and_find_modes() {
        let root = tmp_dir("legacy");
        let meetings = root.join("meetings");
        let m1 = meetings.join("2026-10-10_x_01M1");
        fs::create_dir_all(&m1).unwrap();
        fs::write(
            m1.join(JOB_FILE),
            json!({
                "meeting_id": "01M1",
                "sha256": "abc",
                "source": "a.wav",
                "title": "x",
                "created_at": "2026-10-10T10:00:00+09:00",
                "duration_sec": 2.0,
                "model": "voyagar/Qwen3-ASR-1.7B-onnx-int8",
                "track": "standard",
                "language": "auto",
                "chunks": [[0, 16000], [16000, 32000]],
                "convert": true
            })
            .to_string(),
        )
        .unwrap();
        let loaded = Job::load(&m1).unwrap();
        assert_eq!(loaded.chunks, vec![(0, 16000, None), (16000, 32000, None)]);
        assert_eq!(loaded.audio_file, "audio.opus");
        assert_eq!(runtime_of(&loaded.model), "onnxruntime");
        assert!(find_job(&meetings, "abc", None, None).is_none());
        assert!(find_job(&meetings, "abc", None, Some("01M1")).is_some());
        assert!(find_job(&meetings, "abc", Some("01M1"), None).is_none());

        // 변환 완료 노트는 stale .job.json을 청소하고 find_transcribed에 걸린다
        fs::write(
            m1.join("transcript.json"),
            json!({
                "schema_version": 2,
                "meeting_id": "01M1",
                "title": "x",
                "created_at": "2026-10-10T10:00:00+09:00",
                "audio": {"file": "audio.ogg", "duration_sec": 2.0, "source": "a.wav", "sha256": "abc"},
                "speakers": {},
                "segments": []
            })
            .to_string(),
        )
        .unwrap();
        assert!(find_job(&meetings, "abc", None, Some("01M1")).is_none());
        assert!(!m1.join(JOB_FILE).exists());
        assert_eq!(find_transcribed(&meetings, "abc"), Some(m1));
        let _ = fs::remove_dir_all(root);
    }
}
