//! 노트 폴더 저장·잠금·화자/텍스트 편집·메모·VTT/Markdown 렌더링 (`src/tractus/store.py` 1:1 이식).
//! 사용자에게 보이는 문장·기본 단어는 `StoreError`와 `DocWords`로 호출자(`i18n.rs`)에게 맡긴다.

use crate::align::{remap_words, Word};
use crate::asr::Segment;
use crate::fs_compat;
use crate::pytext::{py_collapse_ws, py_split_ws, py_strip};
use chrono::{Local, SecondsFormat};
use serde::{Deserialize, Deserializer, Serialize, Serializer as SerdeSerializer};
use serde_json::ser::{PrettyFormatter, Serializer};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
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

pub type JobChunk = (usize, usize, Option<String>);

fn round3(v: f64) -> f64 {
    let r = (v * 1000.0).round_ties_even() / 1000.0;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

fn default_engine() -> String {
    "qwen3".to_string()
}

fn default_audio_file() -> String {
    "audio.opus".to_string()
}

fn de_engine<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let opt = Option::<String>::deserialize(d)?;
    Ok(match opt {
        Some(s) if !s.is_empty() => s,
        _ => default_engine(),
    })
}

fn de_audio_file<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let opt = Option::<String>::deserialize(d)?;
    Ok(match opt {
        Some(s) if !s.is_empty() => s,
        _ => default_audio_file(),
    })
}

fn de_hotwords<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(Option::<Vec<String>>::deserialize(d)?.unwrap_or_default())
}

fn de_suggestions<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, Value>, D::Error> {
    Ok(Option::<BTreeMap<String, Value>>::deserialize(d)?.unwrap_or_default())
}

fn de_bool_or_null<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(match v {
        Value::Bool(b) => b,
        Value::Null => false,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    })
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawJobChunk {
    Triple(usize, usize, Option<String>),
    Pair(usize, usize),
}

fn de_chunks<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<JobChunk>, D::Error> {
    let raw = Vec::<RawJobChunk>::deserialize(d)?;
    Ok(raw
        .into_iter()
        .map(|c| match c {
            RawJobChunk::Triple(s, e, spk) => (s, e, spk),
            RawJobChunk::Pair(s, e) => (s, e, None),
        })
        .collect())
}

fn ser_chunks<S: SerdeSerializer>(chunks: &[JobChunk], s: S) -> Result<S::Ok, S::Error> {
    chunks.serialize(s)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct JobFile {
    meeting_id: String,
    sha256: String,
    source: String,
    title: String,
    created_at: String,
    duration_sec: f64,
    model: String,
    track: String,
    #[serde(default = "default_engine", deserialize_with = "de_engine")]
    engine: String,
    language: String,
    #[serde(default, deserialize_with = "de_hotwords")]
    hotwords: Vec<String>,
    #[serde(serialize_with = "ser_chunks", deserialize_with = "de_chunks")]
    chunks: Vec<JobChunk>,
    #[serde(default = "default_audio_file", deserialize_with = "de_audio_file")]
    audio_file: String,
    #[serde(default)]
    diarizer: Option<Value>,
    #[serde(default, deserialize_with = "de_suggestions")]
    suggestions: BTreeMap<String, Value>,
    #[serde(default, deserialize_with = "de_bool_or_null")]
    attach: bool,
    #[serde(default, deserialize_with = "de_bool_or_null")]
    convert: bool,
}

#[derive(Deserialize)]
struct ChunkLine {
    i: usize,
    text: String,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    repaired: bool,
}

/// 진행 중인 전사 작업(`.job.json` + `.chunks.jsonl`).
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub dir: PathBuf,
    pub meeting_id: String,
    pub sha256: String,
    pub source: String,
    pub title: String,
    pub created_at: String,
    pub duration_sec: f64,
    pub model: String,
    pub track: String,
    pub engine: String,
    pub language: String,
    pub hotwords: Vec<String>,
    pub chunks: Vec<JobChunk>,
    pub audio_file: String,
    pub diarizer: Option<Value>,
    pub suggestions: BTreeMap<String, Value>,
    pub attach: bool,
    pub convert: bool,
}

impl Job {
    pub fn save(&self) -> Result<(), StoreError> {
        fs::create_dir_all(&self.dir)?;
        let raw = JobFile {
            meeting_id: self.meeting_id.clone(),
            sha256: self.sha256.clone(),
            source: self.source.clone(),
            title: self.title.clone(),
            created_at: self.created_at.clone(),
            duration_sec: self.duration_sec,
            model: self.model.clone(),
            track: self.track.clone(),
            engine: if self.engine.is_empty() {
                default_engine()
            } else {
                self.engine.clone()
            },
            language: self.language.clone(),
            hotwords: self.hotwords.clone(),
            chunks: self.chunks.clone(),
            audio_file: if self.audio_file.is_empty() {
                default_audio_file()
            } else {
                self.audio_file.clone()
            },
            diarizer: self.diarizer.clone(),
            suggestions: self.suggestions.clone(),
            attach: self.attach,
            convert: self.convert,
        };
        let val = serde_json::to_value(raw)?;
        fs_compat::write_atomic(&self.dir.join(JOB_FILE), &json_pretty_1(&val))?;
        Ok(())
    }

    pub fn load(dir: &Path) -> Result<Self, StoreError> {
        let raw = fs::read_to_string(dir.join(JOB_FILE))?;
        let f: JobFile = serde_json::from_str(&raw)?;
        Ok(Self {
            dir: dir.to_path_buf(),
            meeting_id: f.meeting_id,
            sha256: f.sha256,
            source: f.source,
            title: f.title,
            created_at: f.created_at,
            duration_sec: f.duration_sec,
            model: f.model,
            track: f.track,
            engine: f.engine,
            language: f.language,
            hotwords: f.hotwords,
            chunks: f.chunks,
            audio_file: f.audio_file,
            diarizer: f.diarizer,
            suggestions: f.suggestions,
            attach: f.attach,
            convert: f.convert,
        })
    }

    pub fn append(&self, i: usize, seg: &Segment) -> Result<(), StoreError> {
        fs::create_dir_all(&self.dir)?;
        let line = serde_json::to_string(&json!({
            "i": i,
            "text": seg.text,
            "lang": seg.lang,
            "repaired": seg.repaired,
        }))?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join(CHUNKS_FILE))?;
        // 직전 기록이 잘려 줄바꿈 없이 끝났더라도 새 줄에서 시작해 다음 재개 때 살린다.
        writeln!(f, "\n{line}")?;
        f.sync_data()?;
        Ok(())
    }

    pub fn done(&self) -> BTreeMap<usize, Segment> {
        let mut out = BTreeMap::new();
        let Ok(raw) = fs::read_to_string(self.dir.join(CHUNKS_FILE)) else {
            return out;
        };
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(c) = serde_json::from_str::<ChunkLine>(trimmed) {
                out.insert(
                    c.i,
                    Segment {
                        text: c.text,
                        lang: c.lang,
                        repaired: c.repaired,
                    },
                );
            }
        }
        out
    }
}

pub fn find_job(
    meetings: &Path,
    sha256: &str,
    append_to: Option<&str>,
    into: Option<&str>,
) -> Option<Job> {
    let entries = fs::read_dir(meetings).ok()?;
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for d in dirs {
        if !d.is_dir() {
            continue;
        }
        if d.join("transcript.json").is_file() && !is_job_pending(&d) {
            clean_stale_job(&d);
            continue;
        }
        if !d.join(JOB_FILE).is_file() {
            continue;
        }
        let Ok(job) = Job::load(&d) else {
            continue;
        };
        if job.sha256 != sha256 {
            continue;
        }
        let want = if job.attach {
            append_to == Some(job.meeting_id.as_str())
        } else if job.convert {
            into == Some(job.meeting_id.as_str())
        } else {
            append_to.is_none() && into.is_none()
        };
        if want {
            return Some(job);
        }
    }
    None
}

pub fn find_transcribed(meetings: &Path, sha256: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(meetings).ok()?;
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for d in dirs {
        if !d.is_dir() || !d.join("transcript.json").is_file() {
            continue;
        }
        clean_stale_job(&d);
        let Ok(tr) = read_transcript(&d) else {
            continue;
        };
        if is_recorded(&tr) || is_memo(&tr) {
            continue;
        }
        if tr
            .get("audio")
            .and_then(|a| a.get("sha256"))
            .and_then(Value::as_str)
            == Some(sha256)
        {
            return Some(d);
        }
    }
    None
}

pub fn build_transcript(job: &Job) -> Result<Value, StoreError> {
    let done = job.done();
    let missing: Vec<usize> = (0..job.chunks.len())
        .filter(|i| !done.contains_key(i))
        .collect();
    if !missing.is_empty() {
        return Err(StoreError::Incomplete(missing));
    }
    let mut segments = Vec::new();
    let mut speaker_labels = BTreeMap::<String, ()>::new();
    for (i, (s, e, speaker)) in job.chunks.iter().enumerate() {
        let seg = &done[&i];
        if py_strip(&seg.text).is_empty() {
            continue;
        }
        if let Some(spk) = speaker {
            speaker_labels.insert(spk.clone(), ());
        }
        segments.push(json!({
            "id": format!("s{:04}", segments.len() + 1),
            "start": round3(*s as f64 / SR as f64),
            "end": round3(*e as f64 / SR as f64),
            "text": seg.text,
            "lang": seg.lang,
            "speaker": speaker,
            "corrected_text": Value::Null,
            "words": Value::Null,
        }));
    }
    let mut speakers = BTreeMap::<String, Value>::new();
    for spk in speaker_labels.keys() {
        let mut entry = serde_json::Map::new();
        entry.insert("name".to_string(), Value::Null);
        if let Some(sugg) = job.suggestions.get(spk) {
            entry.insert("suggested".to_string(), sugg.clone());
        }
        speakers.insert(spk.clone(), Value::Object(entry));
    }
    let engine = if job.engine.is_empty() {
        default_engine()
    } else {
        job.engine.clone()
    };
    let audio_file = if job.audio_file.is_empty() {
        default_audio_file()
    } else {
        job.audio_file.clone()
    };
    Ok(json!({
        "schema_version": SCHEMA_VERSION,
        "meeting_id": job.meeting_id,
        "title": job.title,
        "created_at": job.created_at,
        "audio": {
            "file": audio_file,
            "duration_sec": round3(job.duration_sec),
            "source": job.source,
            "sha256": job.sha256,
        },
        "asr": {
            "model": job.model,
            "track": job.track,
            "engine": engine,
            "runtime": runtime_of(&job.model),
            "language": job.language,
            "hotwords": job.hotwords,
        },
        "speakers": speakers,
        "diarization": job.diarizer,
        "segments": segments,
    }))
}

pub fn write_transcript(job: &Job, words: &DocWords) -> Result<Value, StoreError> {
    let t = build_transcript(job)?;
    fs::create_dir_all(&job.dir)?;
    save_transcript(&job.dir, &t, words)?;
    clean_stale_job(&job.dir);
    Ok(t)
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

fn is_job_pending(dir: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(dir.join(JOB_FILE)) else {
        return false;
    };
    let Ok(job) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    let Some(obj) = job.as_object() else {
        return false;
    };
    let Ok(tr) = read_transcript(dir) else {
        return false;
    };
    if obj.get("attach").is_some_and(|v| match v {
        Value::Bool(b) => *b,
        Value::Null => false,
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
    }) {
        return is_memo(&tr);
    }
    let convert_truthy = obj.get("convert").is_some_and(|v| match v {
        Value::Bool(b) => *b,
        Value::Null => false,
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
    });
    convert_truthy && is_recorded(&tr)
}

pub fn clean_stale_job(dir: &Path) {
    if dir.join("transcript.json").is_file() && !is_job_pending(dir) {
        let _ = fs::remove_file(dir.join(JOB_FILE));
        let _ = fs::remove_file(dir.join(CHUNKS_FILE));
    }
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

fn is_c0_or_c1_ctrl(c: char) -> bool {
    ('\u{0000}'..='\u{001f}').contains(&c) || ('\u{007f}'..='\u{009f}').contains(&c)
}

/// 공백·줄바꿈을 한 칸으로 줄이고 제어 문자(C0·C1)를 뺀다 (`store.one_line`).
pub fn one_line(s: &str) -> String {
    let collapsed = py_collapse_ws(s);
    collapsed
        .chars()
        .filter(|&c| !is_c0_or_c1_ctrl(c))
        .collect()
}

fn label_key(label: &str) -> (i64, &str) {
    let mut it = label.chars();
    it.next();
    let tail = it.as_str();
    if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
        (tail.parse::<i64>().unwrap_or(1 << 30), label)
    } else {
        (1 << 30, label)
    }
}

fn speaker_entry(info: Option<&Value>) -> Value {
    let obj = info.and_then(Value::as_object);
    let mut out = serde_json::Map::new();
    let name = obj.and_then(|m| m.get("name")).cloned().unwrap_or(Value::Null);
    let has_name = !name.is_null();
    out.insert("name".to_string(), name);
    if !has_name {
        if let Some(sug) = obj.and_then(|m| m.get("suggested")) {
            if truthy_json(sug) {
                out.insert("suggested".to_string(), sug.clone());
            }
        }
    }
    if let Some(dis) = obj.and_then(|m| m.get("dismissed")) {
        if truthy_json(dis) {
            out.insert("dismissed".to_string(), dis.clone());
        }
    }
    Value::Object(out)
}

fn truthy_json(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

pub(crate) fn speakers_map(old: &serde_json::Map<String, Value>, segments: &[Value]) -> Value {
    let mut used: Vec<String> = Vec::new();
    for s in segments {
        if let Some(spk) = s.get("speaker").and_then(Value::as_str) {
            if !used.iter().any(|x| x == spk) {
                used.push(spk.to_string());
            }
        }
    }
    used.sort_by(|a, b| label_key(a).cmp(&label_key(b)));
    let mut out = serde_json::Map::new();
    for k in used {
        out.insert(k.clone(), speaker_entry(old.get(&k)));
    }
    Value::Object(out)
}

fn is_reserved_speaker_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix('s') {
        r
    } else if let Some(r) = name.strip_prefix("참석자") {
        py_strip(r)
    } else if let Some(r) = lower.strip_prefix("speaker") {
        py_strip(r)
    } else {
        return false;
    };
    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
}

pub fn clean_name(raw: &str) -> Result<Option<String>, StoreError> {
    let stripped_bad: String = raw
        .chars()
        .filter(|&c| !matches!(c, '[' | ']' | '<' | '>' | '*' | '_' | '`' | '\\'))
        .collect();
    let name = one_line(&stripped_bad);
    if !py_strip(raw).is_empty() && name.is_empty() {
        return Err(StoreError::SpeakerNameInvalidChars);
    }
    if is_reserved_speaker_name(&name) {
        return Err(StoreError::SpeakerNameReserved(name));
    }
    if name.is_empty() {
        Ok(None)
    } else {
        Ok(Some(name))
    }
}

pub fn speaker_name(t: &Value, label: Option<&str>) -> Option<String> {
    let label = label.filter(|s| !s.is_empty())?;
    let name = t
        .get("speakers")
        .and_then(|s| s.get(label))
        .and_then(|info| info.get("name"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    Some(name.unwrap_or(label).to_string())
}

pub fn speaker_display(t: &Value, label: Option<&str>, auto_tpl: &str) -> Option<String> {
    let name = speaker_name(t, label)?;
    if let Some(lbl) = label {
        if name == lbl {
            if let Some(num) = name.strip_prefix('S') {
                if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                    return Some(auto_tpl.replace("{n}", num));
                }
            }
        }
    }
    Some(name)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeakerEdit<'a> {
    Rename { label: &'a str, name: &'a str },
    Dismiss { label: &'a str },
    Set { segment: &'a str, label: &'a str },
    Merge { src: &'a str, dst: &'a str },
}

pub fn apply_speaker_edit(t: &Value, edit: SpeakerEdit<'_>) -> Result<Value, StoreError> {
    let mut new = t.clone();
    let Some(root) = new.as_object_mut() else {
        return Err(StoreError::InvalidInput("transcript must be a JSON object".to_string()));
    };
    let mut speakers = root
        .get("speakers")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let diarization = root.get("diarization").cloned().unwrap_or(Value::Null);
    root.insert("schema_version".to_string(), json!(SCHEMA_VERSION));
    root.insert("diarization".to_string(), diarization);

    let known = |lbl: &str, map: &serde_json::Map<String, Value>| -> Result<String, StoreError> {
        if !map.contains_key(lbl) {
            return Err(StoreError::SpeakerGone);
        }
        Ok(lbl.to_string())
    };

    let mut segs = root
        .get("segments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    match edit {
        SpeakerEdit::Rename { label, name } => {
            let lbl = known(label, &speakers)?;
            let cleaned = clean_name(name)?;
            let mut next = serde_json::Map::new();
            if let Some(dis) = speakers.get(&lbl).and_then(|v| v.get("dismissed")) {
                if truthy_json(dis) {
                    next.insert("dismissed".to_string(), dis.clone());
                }
            }
            next.insert(
                "name".to_string(),
                cleaned.map(Value::String).unwrap_or(Value::Null),
            );
            speakers.insert(lbl, Value::Object(next));
        }
        SpeakerEdit::Dismiss { label } => {
            let lbl = known(label, &speakers)?;
            let cur = speakers
                .get(&lbl)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let now_pid = cur
                .get("suggested")
                .and_then(|v| v.get("person_id"))
                .and_then(Value::as_str)
                .map(String::from);
            let mut refused: Vec<Value> = cur
                .get("dismissed")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if let Some(pid) = now_pid {
                let pv = Value::String(pid);
                if !refused.contains(&pv) {
                    refused.push(pv);
                }
            }
            let mut next = serde_json::Map::new();
            next.insert(
                "name".to_string(),
                cur.get("name").cloned().unwrap_or(Value::Null),
            );
            next.insert("dismissed".to_string(), Value::Array(refused));
            speakers.insert(lbl, Value::Object(next));
        }
        SpeakerEdit::Set { segment, label } => {
            let Some(pos) = segs
                .iter()
                .position(|s| s.get("id").and_then(Value::as_str) == Some(segment))
            else {
                return Err(StoreError::SegmentGone);
            };
            let target_lbl = if label == "new" {
                let mut max_n = 0i64;
                for k in speakers.keys() {
                    let (n, _) = label_key(k);
                    if n < (1 << 30) {
                        max_n = max_n.max(n);
                    }
                }
                for s in &segs {
                    if let Some(k) = s.get("speaker").and_then(Value::as_str) {
                        let (n, _) = label_key(k);
                        if n < (1 << 30) {
                            max_n = max_n.max(n);
                        }
                    }
                }
                let lbl = format!("S{}", max_n + 1);
                speakers.insert(lbl.clone(), json!({ "name": Value::Null }));
                lbl
            } else {
                known(label, &speakers)?
            };
            if let Some(sobj) = segs[pos].as_object_mut() {
                sobj.insert("speaker".to_string(), Value::String(target_lbl));
            }
        }
        SpeakerEdit::Merge { src, dst } => {
            let src = known(src, &speakers)?;
            let dst = known(dst, &speakers)?;
            if src == dst {
                return Err(StoreError::SameSpeaker);
            }
            for s in &mut segs {
                if s.get("speaker").and_then(Value::as_str) == Some(src.as_str()) {
                    if let Some(sobj) = s.as_object_mut() {
                        sobj.insert("speaker".to_string(), Value::String(dst.clone()));
                    }
                }
            }
            let s_src = speakers
                .get(&src)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let s_dst = speakers
                .get(&dst)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let mut refused: Vec<Value> = s_dst
                .get("dismissed")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if let Some(arr) = s_src.get("dismissed").and_then(Value::as_array) {
                for item in arr {
                    if !refused.contains(item) {
                        refused.push(item.clone());
                    }
                }
            }
            let dst_has_name = s_dst.get("name").is_some_and(truthy_json);
            let src_has_name = s_src.get("name").is_some_and(truthy_json);
            let next = if !dst_has_name && src_has_name {
                let mut m = serde_json::Map::new();
                m.insert("name".to_string(), s_src["name"].clone());
                m.insert("dismissed".to_string(), Value::Array(refused));
                m
            } else {
                let mut m = s_dst;
                m.insert("dismissed".to_string(), Value::Array(refused));
                m
            };
            speakers.insert(dst, Value::Object(next));
        }
    }

    let next_speakers = speakers_map(&speakers, &segs);
    root.insert("segments".to_string(), Value::Array(segs));
    root.insert("speakers".to_string(), next_speakers);
    Ok(new)
}

/// 이름이 없는 화자의 목소리 제안을 `suggestions`로 바꾼 새 전사 (`store.py::apply_suggestions` 1:1 이식).
/// 이름이 확정된 화자는 건드리지 않고, 거절(`dismissed`)한 사람이나 `suggestions`에 없는 화자의 옛 제안은 지운다.
pub fn apply_suggestions(t: &Value, suggestions: &BTreeMap<String, Value>) -> Value {
    let mut new = t.clone();
    let Some(root) = new.as_object_mut() else {
        return new;
    };
    let old_speakers = root
        .get("speakers")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let segs = root
        .get("segments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut updated = serde_json::Map::new();
    for (k, v) in &old_speakers {
        let obj = v.as_object();
        let refused: HashSet<&str> = obj
            .and_then(|m| m.get("dismissed"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let mut next = serde_json::Map::new();
        if let Some(m) = obj {
            for (ak, av) in m {
                if ak != "suggested" {
                    next.insert(ak.clone(), av.clone());
                }
            }
        }
        if let Some(sug) = suggestions.get(k) {
            let pid = sug.get("person_id").and_then(Value::as_str);
            if !pid.is_some_and(|p| refused.contains(p)) {
                next.insert("suggested".to_string(), sug.clone());
            }
        }
        updated.insert(k.clone(), Value::Object(next));
    }
    let next_speakers = speakers_map(&updated, &segs);
    root.insert("speakers".to_string(), next_speakers);
    new
}

/// 등록을 지운 사람(`person_id` in `gone`)을 가리키는 목소리 제안·거절 기록을 지운 새 전사 (`store.py::forget_person` 1:1 이식).
/// 확정한 이름은 그대로 두고, 해당 기록이 없으면 원본 모양(예: `speakers`가 없는 옛 노트)을 그대로 돌려준다.
pub fn forget_person(t: &Value, gone: &HashSet<String>) -> Value {
    let Some(old_speakers) = t.get("speakers").and_then(Value::as_object) else {
        return t.clone();
    };
    let has_match = old_speakers.values().any(|v| {
        let obj = v.as_object();
        let sug_hit = obj
            .and_then(|m| m.get("suggested"))
            .and_then(|s| s.get("person_id"))
            .and_then(Value::as_str)
            .is_some_and(|pid| gone.contains(pid));
        let dis_hit = obj
            .and_then(|m| m.get("dismissed"))
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .any(|pid| gone.contains(pid))
            });
        sug_hit || dis_hit
    });
    if !has_match {
        return t.clone();
    }

    let mut new = t.clone();
    let Some(root) = new.as_object_mut() else {
        return new;
    };
    let segs = root
        .get("segments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut updated = serde_json::Map::new();
    for (k, v) in old_speakers {
        let obj = v.as_object();
        let mut next = serde_json::Map::new();
        if let Some(m) = obj {
            for (ak, av) in m {
                if ak != "suggested" && ak != "dismissed" {
                    next.insert(ak.clone(), av.clone());
                }
            }
            if let Some(sug) = m.get("suggested") {
                let sug_gone = sug
                    .get("person_id")
                    .and_then(Value::as_str)
                    .is_some_and(|pid| gone.contains(pid));
                if !sug_gone {
                    next.insert("suggested".to_string(), sug.clone());
                }
            }
            if let Some(dis) = m.get("dismissed").and_then(Value::as_array) {
                let kept: Vec<Value> = dis
                    .iter()
                    .filter(|item| item.as_str().is_none_or(|pid| !gone.contains(pid)))
                    .cloned()
                    .collect();
                next.insert("dismissed".to_string(), Value::Array(kept));
            }
        }
        updated.insert(k.clone(), Value::Object(next));
    }
    let next_speakers = speakers_map(&updated, &segs);
    root.insert("speakers".to_string(), next_speakers);
    new
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct TextEdit {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub by: Option<String>,
}

pub fn seg_text(s: &Value) -> String {
    if let Some(corr) = s.get("corrected_text").and_then(Value::as_str) {
        return corr.to_string();
    }
    s.get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

pub fn apply_text_edits(t: &Value, edits: &[TextEdit]) -> Result<(Value, usize), StoreError> {
    let mut new = t.clone();
    let Some(root) = new.as_object_mut() else {
        return Err(StoreError::InvalidInput("transcript must be a JSON object".to_string()));
    };
    let segs = root
        .get_mut("segments")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| StoreError::InvalidInput("segments missing".to_string()))?;

    let mut plan: Vec<(usize, String, bool)> = Vec::with_capacity(edits.len());
    for e in edits {
        let Some(idx) = segs
            .iter()
            .position(|s| s.get("id").and_then(Value::as_str) == Some(e.id.as_str()))
        else {
            return Err(StoreError::SegmentGone);
        };
        let cleaned = one_line(&e.text);
        if cleaned.is_empty() {
            return Err(StoreError::SegmentEmpty);
        }
        plan.push((idx, cleaned, e.by.as_deref() == Some("ai")));
    }

    let mut changed: HashSet<String> = HashSet::new();
    for (idx, text, by_ai) in plan {
        let seg_obj = segs[idx].as_object_mut().ok_or(StoreError::SegmentGone)?;
        let sid = seg_obj
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let raw_text = seg_obj
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let target_corr: Option<String> = if text == one_line(&raw_text) {
            None
        } else {
            Some(text)
        };
        let old_corr = seg_obj
            .get("corrected_text")
            .and_then(Value::as_str)
            .map(String::from);

        if old_corr != target_corr {
            let cur_words_val = seg_obj.get("words").cloned();
            if old_corr.is_none() {
                if let Some(ref wv) = cur_words_val {
                    if !wv.is_null() {
                        seg_obj.insert("words_asr".to_string(), wv.clone());
                    }
                }
            }
            seg_obj.insert(
                "corrected_text".to_string(),
                target_corr
                    .as_ref()
                    .map(|s| Value::String(s.clone()))
                    .unwrap_or(Value::Null),
            );
            let old_words: Option<Vec<Word>> = cur_words_val
                .and_then(|v| (!v.is_null()).then(|| serde_json::from_value(v).ok()).flatten());
            let seg_start = seg_obj
                .get("start")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let seg_end = seg_obj.get("end").and_then(Value::as_f64).unwrap_or(0.0);
            let display_text = target_corr.as_deref().unwrap_or(&raw_text);
            let remapped = remap_words(old_words.as_deref(), display_text, seg_start, seg_end);
            seg_obj.insert(
                "words".to_string(),
                match remapped {
                    Some(ws) => serde_json::to_value(ws)?,
                    None => Value::Null,
                },
            );
            if target_corr.is_none() {
                if let Some(saved_v) = seg_obj.remove("words_asr") {
                    if let Ok(saved_ws) = serde_json::from_value::<Vec<Word>>(saved_v.clone()) {
                        let saved_tokens: Vec<&str> =
                            saved_ws.iter().map(|w| w.text.as_str()).collect();
                        let display_tokens = py_split_ws(display_text);
                        if saved_tokens == display_tokens {
                            seg_obj.insert("words".to_string(), saved_v);
                        }
                    }
                }
            }
            changed.insert(sid.clone());
        }

        if by_ai && target_corr.is_some() {
            seg_obj.insert("corrected_by".to_string(), Value::String("ai".to_string()));
        } else if changed.contains(&sid) {
            seg_obj.remove("corrected_by");
        }
    }

    Ok((new, changed.len()))
}

pub fn hms(sec: f64) -> String {
    let total = (sec as i64).max(0) as u64;
    format!(
        "{:02}:{:02}:{:02}",
        total / 3600,
        (total % 3600) / 60,
        total % 60
    )
}

/// 세그먼트(또는 근거·인용)의 위치 표기: 메모 줄 `메모 n번째 줄` / `n번째 줄`, 일반 세그먼트 `HH:MM:SS` (`store.py::stamp`).
pub fn stamp(s: &Value) -> String {
    let line = s.get("line").and_then(Value::as_i64).filter(|&n| n != 0);
    if s.get("source").and_then(Value::as_str) == Some("memo") {
        if let Some(n) = line {
            return format!("메모 {n}번째 줄"); // i18n-ok: 앱이 검색 결과·MCP 출력에서 읽는다
        }
    }
    if let Some(n) = line {
        return format!("{n}번째 줄"); // i18n-ok: 앱이 검색 결과·MCP 출력에서 읽는다
    }
    let start = s.get("start").and_then(Value::as_f64).unwrap_or(0.0);
    hms(start)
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

pub fn vtt_time(sec: f64) -> String {
    let ms = (sec * 1000.0).round_ties_even().max(0.0) as u64;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        (ms / 60_000) % 60,
        (ms / 1000) % 60,
        ms % 1000
    )
}

pub fn render_vtt(t: &Value, words: &DocWords) -> String {
    let segs = t
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut cues = Vec::new();
    for s in segs {
        let txt = seg_text(s);
        if txt.is_empty() {
            continue;
        }
        let id = s.get("id").and_then(Value::as_str).unwrap_or("");
        let start = s.get("start").and_then(Value::as_f64).unwrap_or(0.0);
        let end = s.get("end").and_then(Value::as_f64).unwrap_or(0.0);
        let voice = match speaker_display(t, s.get("speaker").and_then(Value::as_str), &words.speaker)
        {
            Some(name) => {
                let stripped: String = name
                    .chars()
                    .filter(|&c| !matches!(c, '<' | '>' | '&'))
                    .collect();
                format!("<v {}>", py_collapse_ws(&stripped))
            }
            None => String::new(),
        };
        let body = txt.replace("-->", "→");
        cues.push(format!("{id}\n{} --> {}\n{voice}{body}", vtt_time(start), vtt_time(end)));
    }
    if cues.is_empty() {
        "WEBVTT\n\n\n".to_string()
    } else {
        format!("WEBVTT\n\n{}\n", cues.join("\n\n"))
    }
}

fn is_yaml_bool_word(s: &str) -> bool {
    matches!(
        s.to_ascii_lowercase().as_str(),
        "y" | "n" | "yes" | "no" | "true" | "false" | "on" | "off" | "null" | "~" | "=" | "<<"
    )
}

fn is_yaml_num_or_date(s: &str) -> bool {
    // 0[xob][0-9a-f_]+
    let lower = s.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix("0x")
        .or_else(|| lower.strip_prefix("0o"))
        .or_else(|| lower.strip_prefix("0b"))
    {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_hexdigit() || c == '_') {
            return true;
        }
    }
    // \d{4}-\d\d?-\d\d?
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() == 3
        && parts[0].len() == 4
        && parts[0].chars().all(|c| c.is_ascii_digit())
        && (1..=2).contains(&parts[1].len())
        && parts[1].chars().all(|c| c.is_ascii_digit())
        && (1..=2).contains(&parts[2].len())
        && parts[2].chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    // [-+]?[\d_]*\.?[\d_]*(?:e[-+]?\d+)?
    let mut b = lower.as_str();
    if let Some(r) = b.strip_prefix('+').or_else(|| b.strip_prefix('-')) {
        b = r;
    }
    let (mantissa, exp_part) = match b.split_once('e') {
        Some((m, e)) => (m, Some(e)),
        None => (b, None),
    };
    let dot_parts: Vec<&str> = mantissa.split('.').collect();
    if dot_parts.len() <= 2
        && dot_parts
            .iter()
            .all(|p| p.chars().all(|c| c.is_ascii_digit() || c == '_'))
    {
        let exp_ok = match exp_part {
            None => true,
            Some(e) => {
                let digits = e
                    .strip_prefix('+')
                    .or_else(|| e.strip_prefix('-'))
                    .unwrap_or(e);
                !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
            }
        };
        if exp_ok {
            return true;
        }
    }
    false
}

pub fn yaml_scalar(s: &str) -> String {
    let has_special = s.chars().any(|c| {
        matches!(
            c,
            ':' | '#'
                | '['
                | ']'
                | '{'
                | '}'
                | ','
                | '&'
                | '*'
                | '!'
                | '|'
                | '>'
                | '\''
                | '"'
                | '%'
                | '@'
                | '`'
        )
    });
    let starts_ws = s.chars().next().is_some_and(crate::pytext::is_py_space);
    let ends_ws = s.chars().next_back().is_some_and(crate::pytext::is_py_space);
    let starts_dash_q = s.starts_with('-') || s.starts_with('?');
    let risky = s.is_empty()
        || has_special
        || starts_ws
        || ends_ws
        || starts_dash_q
        || is_yaml_bool_word(s)
        || is_yaml_num_or_date(s);
    if risky {
        serde_json::to_string(s).unwrap_or_else(|_| format!("\"{s}\""))
    } else {
        s.to_string()
    }
}

pub fn meta_lines(t: &Value, folder: Option<&str>) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(arr) = t.get("tags").and_then(Value::as_array) {
        let tags: Vec<String> = arr
            .iter()
            .filter_map(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(yaml_scalar)
            .collect();
        if !tags.is_empty() {
            lines.push(format!("tags: [{}]", tags.join(", ")));
        }
    }
    if t.get("favorite").and_then(Value::as_bool) == Some(true) {
        lines.push("favorite: true".to_string());
    }
    if let Some(f) = folder {
        if !f.is_empty() {
            lines.push(format!("folder: {}", yaml_scalar(f)));
        }
    }
    lines
}

pub fn markdown_head(t: &Value, folder: Option<&str>, words: &DocWords) -> Vec<String> {
    let mid = t.get("meeting_id").and_then(Value::as_str).unwrap_or("");
    let title = t.get("title").and_then(Value::as_str).unwrap_or("");
    let created = t.get("created_at").and_then(Value::as_str).unwrap_or("");

    let mut out = vec![
        "---".to_string(),
        format!("meeting_id: {mid}"),
        format!("title: {}", yaml_scalar(title)),
        format!("created_at: {created}"),
    ];
    if is_memo(t) {
        out.push("kind: memo".to_string());
        out.extend(meta_lines(t, folder));
        out.push("---".to_string());
        out.push(String::new());
        out.push(format!("# {title}"));
        out.push(String::new());
        return out;
    }

    let dur = t
        .get("audio")
        .and_then(|a| a.get("duration_sec"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    out.push(format!("duration: {}", hms(dur)));
    if let Some(asr_model) = t
        .get("asr")
        .and_then(Value::as_object)
        .and_then(|a| a.get("model"))
        .and_then(Value::as_str)
    {
        out.push(format!("asr_model: {asr_model}"));
    }
    if is_recorded(t) {
        out.push("state: recorded".to_string());
    }
    out.extend(meta_lines(t, folder));
    out.push("---".to_string());
    out.push(String::new());
    out.push(format!("# {title}"));
    out.push(String::new());
    if is_recorded(t) {
        out.push(words.not_converted.clone());
        out.push(String::new());
    }
    out
}

pub fn mark_text(m: &Value, words: &DocWords) -> String {
    let label = if m.get("kind").and_then(Value::as_str) == Some("bookmark") {
        &words.bookmark
    } else {
        &words.memo
    };
    match m.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        Some(txt) => format!("({label}) {txt}"),
        None => format!("({label})"),
    }
}

pub fn mark_line(m: &Value, words: &DocWords) -> String {
    let t = m.get("t").and_then(Value::as_f64).unwrap_or(0.0);
    format!("[{}] {}", hms(t), mark_text(m, words))
}

pub fn markdown_body(t: &Value, memos: &[Value], words: &DocWords) -> Vec<String> {
    let segs = t
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if is_memo(t) {
        let mut out = Vec::new();
        for s in segs {
            let txt = seg_text(s);
            if !txt.is_empty() {
                if !out.is_empty() {
                    out.push(String::new());
                }
                out.push(txt);
            }
        }
        return out;
    }

    let mut rows: Vec<(f64, u8, String)> = Vec::new();
    for s in segs {
        let txt = seg_text(s);
        if txt.is_empty() {
            continue;
        }
        let start = s.get("start").and_then(Value::as_f64).unwrap_or(0.0);
        let who = match speaker_display(t, s.get("speaker").and_then(Value::as_str), &words.speaker)
        {
            Some(name) => format!("**{name}**: "),
            None => String::new(),
        };
        rows.push((start, 0, format!("[{}] {who}{txt}", hms(start))));
    }
    for m in memos {
        let ts = m.get("t").and_then(Value::as_f64).unwrap_or(0.0);
        rows.push((ts, 1, mark_line(m, words)));
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    rows.into_iter().map(|r| r.2).collect()
}

pub fn markdown_memo(t: &Value, words: &DocWords) -> Vec<String> {
    let lines = memo_lines(t);
    if lines.is_empty() {
        return Vec::new();
    }
    let mut out = vec![String::new(), format!("## {}", words.memo), String::new()];
    for (i, m) in lines.iter().enumerate() {
        if i > 0 {
            out.push(String::new());
        }
        out.push(
            m.get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        );
    }
    out
}

pub fn render_markdown(
    t: &Value,
    memos: &[Value],
    folder: Option<&str>,
    words: &DocWords,
) -> String {
    let mut lines = markdown_head(t, folder, words);
    if is_memo(t) {
        lines.extend(markdown_body(t, &[], words));
    } else {
        lines.extend(markdown_body(t, memos, words));
        lines.extend(markdown_memo(t, words));
    }
    format!("{}\n", lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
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
