//! 변환 작업(`.job.json`·`.chunks.jsonl`) 이어하기 및 `transcript.json` 초기 조립.

use super::{
    is_memo, is_recorded, json_pretty_1, read_transcript, runtime_of, save_transcript, DocWords,
    StoreError, CHUNKS_FILE, JOB_FILE, SCHEMA_VERSION, SR,
};
use crate::asr::Segment;
use crate::fs_compat;
use crate::pytext::py_strip;
use serde::{Deserialize, Deserializer, Serialize, Serializer as SerdeSerializer};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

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
