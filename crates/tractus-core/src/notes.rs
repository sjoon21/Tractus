//! 메모 노트(오디오 없이 직접 쓴 노트)와 제목 바꾸기 (`src/tractus/notes.py` 1:1 이식).

use crate::calendar_event::{save_event, CalendarEvent};
use crate::difflib::{char_ratio, SequenceMatcher, Tag};
use crate::fs_compat;
use crate::pytext::py_strip;
use crate::store::{
    json_pretty_1, meeting_dir_name, memo_lines, new_ulid, one_line, save_transcript, DocWords,
    StoreError, SCHEMA_VERSION,
};
use chrono::{DateTime, Local, SecondsFormat};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub const MAX_TITLE: usize = 120;
pub const MAX_BODY: usize = 200_000;
pub const MAX_LINES: usize = 5000;
pub const MAX_ID: usize = 9999;
pub const PAIR_BUDGET: usize = 100_000;
pub const SIMILAR: f64 = 0.5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DerivedLine {
    pub id: String,
    pub line: usize,
    pub text: String,
}

pub fn clean_title(raw: &str) -> Result<String, StoreError> {
    let title = one_line(raw);
    let count = title.chars().count();
    if count == 0 {
        return Err(StoreError::TitleEmpty);
    }
    if count > MAX_TITLE {
        return Err(StoreError::TitleTooLong);
    }
    Ok(title)
}

pub fn clean_body(raw: &str) -> Result<String, StoreError> {
    let norm = raw.replace("\r\n", "\n").replace('\r', "\n");
    let body: String = norm
        .chars()
        .filter(|&c| {
            !matches!(c, '\u{0000}'..='\u{0008}' | '\u{000b}'..='\u{001f}' | '\u{007f}'..='\u{009f}')
        })
        .collect();
    if body.chars().count() > MAX_BODY {
        return Err(StoreError::BodyTooLong);
    }
    Ok(body)
}

fn line_num_of(id: &str, prefix: &str) -> usize {
    let Some(tail) = id.strip_prefix(prefix) else {
        return 0;
    };
    if tail.is_empty() || !tail.chars().all(|c| c.is_ascii_digit()) {
        return 0;
    }
    tail.parse::<usize>().unwrap_or(0)
}

pub fn derive_lines(
    body: &str,
    old: &[Value],
    mut seq: usize,
    prefix: &str,
) -> Result<(Vec<DerivedLine>, usize), StoreError> {
    let mut rows: Vec<(usize, String)> = Vec::new();
    for (idx, line) in body.split('\n').enumerate() {
        let stripped = py_strip(line);
        if !stripped.is_empty() {
            rows.push((idx + 1, stripped.to_string()));
        }
    }
    if rows.len() > MAX_LINES {
        return Err(StoreError::LinesTooLong);
    }

    let old_texts: Vec<&str> = old
        .iter()
        .map(|s| s.get("text").and_then(Value::as_str).unwrap_or(""))
        .collect();
    let new_texts: Vec<&str> = rows.iter().map(|(_, txt)| txt.as_str()).collect();
    let mut ids: Vec<Option<String>> = vec![None; rows.len()];

    let opcodes = SequenceMatcher::new(&old_texts, &new_texts, false).get_opcodes();
    for op in opcodes {
        if op.tag == Tag::Equal
            || (op.tag == Tag::Replace && (op.i2 - op.i1) == (op.j2 - op.j1))
        {
            for k in 0..(op.i2 - op.i1) {
                ids[op.j1 + k] = old[op.i1 + k]
                    .get("id")
                    .and_then(Value::as_str)
                    .map(String::from);
            }
        } else if op.tag == Tag::Replace && (op.i2 - op.i1) * (op.j2 - op.j1) <= PAIR_BUDGET {
            let mut nxt = op.j1;
            for i in op.i1..op.i2 {
                let mut best: Option<(f64, usize)> = None;
                for (j, new_text) in new_texts.iter().enumerate().take(op.j2).skip(nxt) {
                    let score = char_ratio(old_texts[i], new_text, true);
                    if best.is_none_or(|(bscore, _)| score > bscore) {
                        best = Some((score, j));
                    }
                }
                if let Some((bscore, bj)) = best {
                    if bscore >= SIMILAR {
                        ids[bj] = old[i]
                            .get("id")
                            .and_then(Value::as_str)
                            .map(String::from);
                        nxt = bj + 1;
                    }
                }
            }
        }
    }

    let mut used: HashSet<usize> = ids
        .iter()
        .filter_map(|id| id.as_deref().map(|s| line_num_of(s, prefix)))
        .collect();
    for s in old {
        if let Some(id) = s.get("id").and_then(Value::as_str) {
            seq = seq.max(line_num_of(id, prefix));
        }
    }

    for cur in &mut ids {
        if cur.is_none() {
            let mut n = seq;
            loop {
                n = n % MAX_ID + 1;
                if !used.contains(&n) {
                    break;
                }
            }
            used.insert(n);
            seq = n;
            *cur = Some(format!("{prefix}{n:04}"));
        }
    }

    let lines = rows
        .into_iter()
        .enumerate()
        .map(|(j, (line, text))| DerivedLine {
            id: ids[j].clone().unwrap(),
            line,
            text,
        })
        .collect();
    Ok((lines, seq))
}

pub fn derive_segments(
    body: &str,
    old: &[Value],
    seq: usize,
) -> Result<(Vec<Value>, usize), StoreError> {
    let (lines, next_seq) = derive_lines(body, old, seq, "s")?;
    let segs = lines
        .into_iter()
        .map(|l| {
            json!({
                "id": l.id,
                "start": 0.0,
                "end": 0.0,
                "text": l.text,
                "lang": Value::Null,
                "speaker": Value::Null,
                "corrected_text": Value::Null,
                "words": Value::Null,
                "line": l.line,
            })
        })
        .collect();
    Ok((segs, next_seq))
}

pub fn new_memo(
    title: &str,
    body: &str,
    now_iso: &str,
    meeting_id: &str,
) -> Result<Value, StoreError> {
    let (segments, seq) = derive_segments(body, &[], 0)?;
    Ok(json!({
        "schema_version": SCHEMA_VERSION,
        "kind": "memo",
        "meeting_id": meeting_id,
        "title": title,
        "created_at": now_iso,
        "audio": { "file": Value::Null, "duration_sec": 0, "source": "memo", "sha256": Value::Null },
        "body": body,
        "seg_seq": seq,
        "speakers": {},
        "diarization": Value::Null,
        "segments": segments,
    }))
}

pub fn create_memo(
    meetings: &Path,
    title: Option<&str>,
    body: &str,
    event: Option<&CalendarEvent>,
    default_title_tpl: &str,
    words: &DocWords,
) -> Result<(PathBuf, Value), StoreError> {
    let now: DateTime<Local> = Local::now();
    let title_str = match title.filter(|t| !py_strip(t).is_empty()) {
        Some(t) => clean_title(t)?,
        None => {
            if let Some(ev) = event {
                let sliced: String = ev.title.chars().take(MAX_TITLE).collect();
                clean_title(&sliced)?
            } else {
                default_title_tpl.replace("{time}", &now.format("%H:%M").to_string())
            }
        }
    };
    let clean_b = clean_body(body)?;
    let mid = new_ulid();
    let now_iso = now.to_rfc3339_opts(SecondsFormat::Secs, false);
    let note = new_memo(&title_str, &clean_b, &now_iso, &mid)?;
    let dir = meetings.join(meeting_dir_name(
        &now.date_naive().format("%Y-%m-%d").to_string(),
        &title_str,
        &mid,
    ));
    fs::create_dir_all(&dir)?;
    if let Some(ev) = event {
        save_event(&dir, ev)?;
    }
    save_transcript(&dir, &note, words)?;
    Ok((dir, note))
}

fn memo_seq_of(t: &Value) -> usize {
    let seq_from_memo = t
        .get("memo")
        .and_then(|m| m.get("seq"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let seq_from_key = t
        .get("memo_seq")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let mut max_n = seq_from_memo.max(seq_from_key);
    for m in memo_lines(t) {
        if let Some(id) = m.get("id").and_then(Value::as_str) {
            max_n = max_n.max(line_num_of(id, "m"));
        }
    }
    max_n
}

pub fn apply_body(t: &Value, body: &str) -> Result<(Value, bool), StoreError> {
    let mut new = t.clone();
    let Some(root) = new.as_object_mut() else {
        return Err(StoreError::InvalidInput("transcript must be JSON object".to_string()));
    };
    if t.get("kind").and_then(Value::as_str) == Some("memo") {
        let old_segs = t
            .get("segments")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let old_seq = t.get("seg_seq").and_then(Value::as_u64).unwrap_or(0) as usize;
        let (segments, seq) = derive_segments(body, old_segs, old_seq)?;
        root.insert("body".to_string(), Value::String(body.to_string()));
        root.insert("seg_seq".to_string(), json!(seq));
        root.insert("segments".to_string(), Value::Array(segments));
        let changed = new != *t;
        return Ok((new, changed));
    }

    let seq = memo_seq_of(t);
    if py_strip(body).is_empty() {
        root.remove("memo");
        root.remove("memo_seq");
        if seq > 0 {
            root.insert("memo_seq".to_string(), json!(seq));
        }
        let changed = new != *t;
        return Ok((new, changed));
    }

    let old_lines = memo_lines(t);
    let (lines, next_seq) = derive_lines(body, &old_lines, seq, "m")?;
    root.remove("memo_seq");
    root.insert(
        "memo".to_string(),
        json!({
            "body": body,
            "lines": lines,
            "seq": next_seq,
        }),
    );
    let changed = new != *t;
    Ok((new, changed))
}

pub fn apply_title(t: &Value, title: &str) -> Result<Value, StoreError> {
    let cleaned = clean_title(title)?;
    let mut new = t.clone();
    if let Some(obj) = new.as_object_mut() {
        obj.insert("title".to_string(), Value::String(cleaned));
    }
    Ok(new)
}

fn replace_first_md_heading(text: &str, title: &str, keep_minutes_date: bool) -> String {
    let mut out = String::with_capacity(text.len() + title.len());
    let mut replaced = false;
    for chunk in text.split_inclusive('\n') {
        let (line, nl) = match chunk.strip_suffix('\n') {
            Some(l) => (l, "\n"),
            None => (chunk, ""),
        };
        if !replaced && line.starts_with("# ") {
            replaced = true;
            let rest = &line[2..];
            if keep_minutes_date && is_minutes_prefix(rest) {
                let prefix = &rest[..11];
                out.push_str(&format!("# {prefix}{title}{nl}"));
            } else {
                out.push_str(&format!("# {title}{nl}"));
            }
        } else {
            out.push_str(chunk);
        }
    }
    out
}

fn is_minutes_prefix(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 11
        && b[0] == b'['
        && b[1].is_ascii_digit()
        && b[2].is_ascii_digit()
        && b[3] == b'.'
        && b[4].is_ascii_digit()
        && b[5].is_ascii_digit()
        && b[6] == b'.'
        && b[7].is_ascii_digit()
        && b[8].is_ascii_digit()
        && b[9] == b']'
        && b[10] == b' '
}

fn retitle_pair(sj: &Path, sm: &Path, title: &str) {
    let mut data: Option<Value> = fs::read_to_string(sj)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    if let Some(Value::Object(ref mut obj)) = data {
        if obj.get("title").and_then(Value::as_str) != Some(title) {
            obj.insert("title".to_string(), Value::String(title.to_string()));
            let _ = fs_compat::write_atomic(sj, &json_pretty_1(&Value::Object(obj.clone())));
        }
    }
    let Ok(text) = fs::read_to_string(sm) else {
        return;
    };
    let is_minutes = data
        .as_ref()
        .and_then(|v| v.get("kind"))
        .and_then(Value::as_str)
        == Some("minutes");
    let new_text = replace_first_md_heading(&text, title, is_minutes);
    if new_text != text {
        let _ = fs_compat::write_atomic(sm, &new_text);
    }
}

pub fn retitle_summary(dir: &Path, title: &str) {
    retitle_pair(&dir.join("summary.json"), &dir.join("summary.md"), title);
    let summaries_dir = dir.join("summaries");
    if let Ok(entries) = fs::read_dir(&summaries_dir) {
        let mut jsons: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|ent| ent.path()))
            .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("json"))
            .collect();
        jsons.sort();
        for sj in jsons {
            let sm = sj.with_extension("md");
            retitle_pair(&sj, &sm, title);
        }
    }
}
