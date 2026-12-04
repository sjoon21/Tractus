//! AI 다듬기 제안 생성 규칙·조회·수락/거절 정리 (`src/tractus/polish.py` 1:1 이식).

use crate::difflib::{SequenceMatcher, Tag};
use crate::fs_compat;
use crate::minutes;
use crate::prompts::{load as load_prompt, prompt_hash12};
use crate::pytext::{is_py_space, is_unicode_digit, is_unicode_punctuation, py_split_ws};
use crate::store::{json_pretty_1, one_line, seg_text, StoreError};
use chrono::{Local, SecondsFormat};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

pub const FILE: &str = "polish.json";
pub const SCHEMA_VERSION: i64 = 1;
pub const WINDOW_CHARS: usize = 5_000;
pub const FULL_CONTEXT_CHARS: usize = 60_000;
pub const CONTEXT_SEGMENTS: usize = 30;
pub const PARALLEL: usize = 4;
pub const REWRITE_WORDS: usize = 3;
pub const EDGE_CHARS: usize = 10;
pub const EDGE_WORDS: usize = 3;
pub const SHORTEN_MIN: f64 = 0.5;
pub const FILLERS: &[&str] = &["어", "음", "으음", "그", "저", "저기", "뭐", "이제", "아", "에", "막"];

pub fn system_prompt() -> String {
    load_prompt("polish")
        .get("system")
        .cloned()
        .unwrap_or_default()
}

pub fn prompt_hash() -> String {
    prompt_hash12(&system_prompt())
}

pub fn polish_schema() -> Value {
    json!({
        "$defs": {
            "Edit": {
                "additionalProperties": false,
                "properties": {
                    "id": {"description": "고칠 문장의 ID (예: s0012)", "title": "Id", "type": "string"},
                    "text": {"description": "고친 문장 전체", "title": "Text", "type": "string"},
                    "kind": {"enum": ["term", "name", "number", "word", "style"], "title": "Kind", "type": "string"}
                },
                "required": ["id", "text", "kind"],
                "title": "Edit",
                "type": "object"
            }
        },
        "additionalProperties": false,
        "properties": {
            "edits": {"items": {"$ref": "#/$defs/Edit"}, "title": "Edits", "type": "array"}
        },
        "required": ["edits"],
        "title": "Polish",
        "type": "object"
    })
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EditKind {
    Term,
    Name,
    Number,
    Word,
    Style,
}

impl EditKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Term => "term",
            Self::Name => "name",
            Self::Number => "number",
            Self::Word => "word",
            Self::Style => "style",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PolishEdit {
    pub id: String,
    pub text: String,
    pub kind: EditKind,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawPolish {
    edits: Vec<PolishEdit>,
}

pub fn bare(s: &str) -> String {
    let nfc: String = s.nfc().collect();
    let lower: String = nfc.chars().flat_map(|c| c.to_lowercase()).collect();
    lower
        .chars()
        .filter(|&c| !is_py_space(c) && !is_unicode_punctuation(c))
        .collect()
}

pub fn moves_edge(before: &str, text: &str) -> bool {
    let a: Vec<String> = py_split_ws(before).into_iter().map(String::from).collect();
    let b: Vec<String> = py_split_ws(text).into_iter().map(String::from).collect();
    let ops = SequenceMatcher::new(&a, &b, false).get_opcodes();
    if ops.is_empty() {
        return false;
    }
    let kept: HashSet<String> = b.iter().map(|w| bare(w)).collect();
    let fillers: HashSet<&str> = FILLERS.iter().copied().collect();
    for op in [ops[0], ops[ops.len() - 1]] {
        match op.tag {
            Tag::Insert if op.j2 - op.j1 >= EDGE_WORDS => return true,
            Tag::Delete => {
                let removed = a[op.i1..op.i2]
                    .iter()
                    .filter(|w| {
                        let bw = bare(w);
                        !fillers.contains(bw.as_str()) && !kept.contains(&bw)
                    })
                    .count();
                if removed >= EDGE_WORDS {
                    return true;
                }
            }
            Tag::Replace => {
                let la = bare(&a[op.i1..op.i2].join(" ")).chars().count() as isize;
                let lb = bare(&b[op.j1..op.j2].join(" ")).chars().count() as isize;
                if (la - lb).abs() >= EDGE_CHARS as isize {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

pub fn rewrites(before: &str, text: &str) -> bool {
    let a: Vec<String> = py_split_ws(before).into_iter().map(String::from).collect();
    let b: Vec<String> = py_split_ws(text).into_iter().map(String::from).collect();
    let ops = SequenceMatcher::new(&a, &b, false).get_opcodes();
    ops.into_iter().any(|op| {
        op.tag == Tag::Replace
            && (op.i2 - op.i1).max(op.j2 - op.j1) >= REWRITE_WORDS
            && bare(&a[op.i1..op.i2].join(" ")) != bare(&b[op.j1..op.j2].join(" "))
    })
}

pub fn windows(segments: &[Value], limit: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut size = 0usize;
    for (i, s) in segments.iter().enumerate() {
        let n = seg_text(s).chars().count() + 30;
        if size + n > limit && i > start {
            out.push((start, i));
            start = i;
            size = 0;
        }
        size += n;
    }
    out.push((start, segments.len()));
    out
}

pub fn build_window_input(
    transcript: &Value,
    lo: usize,
    hi: usize,
    glossary: &[String],
) -> (String, HashSet<String>) {
    let segs = transcript
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let total_chars: usize = segs.iter().map(|s| seg_text(s).chars().count() + 30).sum();
    let (a, b) = if total_chars <= FULL_CONTEXT_CHARS {
        (0, segs.len())
    } else {
        (
            lo.saturating_sub(CONTEXT_SEGMENTS),
            (hi + CONTEXT_SEGMENTS).min(segs.len()),
        )
    };
    let mut window = transcript.clone();
    if let Some(obj) = window.as_object_mut() {
        obj.insert("segments".to_string(), json!(segs[a..b]));
    }
    let slice = &segs[lo..hi];
    let mut editable = HashSet::new();
    let mut fixed = Vec::new();
    for s in slice {
        let Some(id) = s.get("id").and_then(Value::as_str) else {
            continue;
        };
        if s.get("corrected_text").is_none_or(Value::is_null) {
            editable.insert(id.to_string());
        } else {
            fixed.push(id);
        }
    }
    let first_id = slice
        .first()
        .and_then(|s| s.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let last_id = slice
        .last()
        .and_then(|s| s.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut scope = format!("고칠 수 있는 문장: {first_id}–{last_id}");
    if a < lo || b > hi {
        scope.push_str(" (앞뒤 문장은 문맥으로만 본다)");
    }
    if !fixed.is_empty() {
        scope.push_str(&format!(
            "\n사용자가 이미 고친 문장(고치지 않는다): {}",
            fixed.join(", ")
        ));
    }
    let input = format!("{}\n\n{scope}", minutes::build_input(&window, glossary));
    (input, editable)
}

pub fn check_edits(edits: &[PolishEdit], editable: &HashSet<String>) -> Result<(), String> {
    let mut bad: Vec<&str> = Vec::new();
    let mut seen = HashSet::new();
    let mut dup = false;
    for e in edits {
        if !editable.contains(&e.id) && !bad.contains(&e.id.as_str()) {
            bad.push(&e.id);
        }
        if !seen.insert(&e.id) {
            dup = true;
        }
    }
    if !bad.is_empty() {
        bad.sort_unstable();
        bad.truncate(20);
        return Err(format!("고칠 수 있는 문장이 아닌 ID: {bad:?}"));
    }
    if dup {
        return Err("같은 ID를 두 번 썼다. 문장마다 하나만 쓴다".to_string());
    }
    if edits.iter().any(|e| one_line(&e.text).is_empty()) {
        return Err("빈 문장은 쓸 수 없다".to_string());
    }
    Ok(())
}

pub fn parse_and_check(
    raw_json: &str,
    editable: &HashSet<String>,
) -> Result<Vec<PolishEdit>, String> {
    let parsed: RawPolish =
        serde_json::from_str(raw_json).map_err(|e| format!("Validation error: {e}"))?;
    check_edits(&parsed.edits, editable)?;
    Ok(parsed.edits)
}

fn digit_runs(s: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut cur = String::new();
    for c in s.chars() {
        if is_unicode_digit(c) {
            cur.push(c);
        } else if !cur.is_empty() {
            out.insert(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.insert(cur);
    }
    out
}

pub fn clean_edits(
    transcript: &Value,
    edits: &[PolishEdit],
    mut dropped: Option<&mut BTreeMap<String, usize>>,
) -> Vec<Value> {
    let segs = transcript
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut by_id: HashMap<&str, &Value> = HashMap::with_capacity(segs.len());
    for s in segs {
        if let Some(id) = s.get("id").and_then(Value::as_str) {
            by_id.insert(id, s);
        }
    }
    let mut out = Vec::new();
    for e in edits {
        let Some(&s) = by_id.get(e.id.as_str()) else {
            continue;
        };
        let before = seg_text(s);
        let text = one_line(&e.text);
        let why = if before == text {
            Some("same")
        } else if (bare(&text).chars().count() as f64)
            < SHORTEN_MIN * (bare(&before).chars().count() as f64)
        {
            Some("short")
        } else if moves_edge(&before, &text) {
            Some("edge")
        } else {
            None
        };
        if let Some(reason) = why {
            if let Some(ref mut map) = dropped {
                *map.entry(reason.to_string()).or_insert(0) += 1;
            }
            continue;
        }
        let mut flags = Vec::new();
        let nums_before = digit_runs(&before);
        if digit_runs(&text).into_iter().any(|n| !nums_before.contains(&n)) {
            flags.push("number");
        }
        if rewrites(&before, &text) {
            flags.push("rewrite");
        }
        out.push(json!({
            "id": e.id,
            "start": s.get("start").cloned().unwrap_or(json!(0.0)),
            "before": before,
            "text": text,
            "kind": e.kind.as_str(),
            "flags": flags,
        }));
    }
    out
}

pub fn write(
    dir: &Path,
    transcript: &Value,
    suggestions: &[Value],
    provider: &str,
    model: &str,
    generated_at: Option<&str>,
) -> Result<PathBuf, StoreError> {
    let ts = generated_at
        .map(String::from)
        .unwrap_or_else(|| Local::now().to_rfc3339_opts(SecondsFormat::Secs, false));
    let data = json!({
        "schema_version": SCHEMA_VERSION,
        "meeting_id": transcript.get("meeting_id").cloned().unwrap_or(json!("")),
        "generated_at": ts,
        "provider": provider,
        "model": model,
        "prompt_hash": prompt_hash(),
        "suggestions": suggestions,
    });
    let path = dir.join(FILE);
    fs_compat::write_atomic(&path, &json_pretty_1(&data))?;
    Ok(path)
}

/// 아직 정하지 않은 제안 중 지금도 맞는 것(`before == 현재 세그먼트 텍스트`).
pub fn pending(dir: &Path, transcript: &Value) -> Vec<Value> {
    let raw = match fs::read_to_string(dir.join(FILE)) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let data: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let mid = transcript.get("meeting_id").and_then(Value::as_str);
    if data.get("meeting_id").and_then(Value::as_str) != mid || mid.is_none() {
        return Vec::new();
    }
    let items = match data.get("suggestions").and_then(Value::as_array) {
        Some(arr) => arr,
        None => return Vec::new(),
    };
    let segs = match transcript.get("segments").and_then(Value::as_array) {
        Some(arr) => arr,
        None => return Vec::new(),
    };
    let mut now: HashMap<&str, String> = HashMap::with_capacity(segs.len());
    for s in segs {
        if let Some(id) = s.get("id").and_then(Value::as_str) {
            now.insert(id, seg_text(s));
        }
    }

    items
        .iter()
        .filter(|x| {
            let Some(obj) = x.as_object() else {
                return false;
            };
            let Some(id) = obj.get("id").and_then(Value::as_str) else {
                return false;
            };
            let Some(before) = obj.get("before").and_then(Value::as_str) else {
                return false;
            };
            obj.get("text").and_then(Value::as_str).is_some()
                && now.get(id).is_some_and(|cur| cur == before)
        })
        .cloned()
        .collect()
}

/// 받았거나 버린 제안(`ids`)과 더는 맞지 않는 제안을 `polish.json`에서 뺀다. 남은 수를 돌려주고 0개면 파일을 삭제한다.
pub fn resolve(dir: &Path, transcript: &Value, ids: &HashSet<String>) -> Result<usize, StoreError> {
    let left: Vec<Value> = pending(dir, transcript)
        .into_iter()
        .filter(|x| {
            x.get("id")
                .and_then(Value::as_str)
                .is_none_or(|id| !ids.contains(id))
        })
        .collect();
    let path = dir.join(FILE);
    if left.is_empty() {
        if let Err(e) = fs::remove_file(&path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(StoreError::Io(e.to_string()));
            }
        }
        return Ok(0);
    }
    let raw = fs::read_to_string(&path)?;
    let mut data: Value = serde_json::from_str(&raw)?;
    if let Some(obj) = data.as_object_mut() {
        obj.insert("suggestions".to_string(), json!(left));
    }
    fs_compat::write_atomic(&path, &json_pretty_1(&data))?;
    Ok(left.len())
}
