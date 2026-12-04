//! 글만 있는 노트에 녹음 덧붙이기 (`src/tractus/attach.py` 1:1 이식).

use crate::deferred::BUILT_KEYS;
use crate::fs_compat;
use crate::notes::derive_lines;
use crate::store::{
    clean_stale_job, is_memo, json_pretty_1, note_lock, read_transcript, save_transcript, DocWords,
    StoreError,
};
use crate::summary_io::{render_generic_md, render_summary_md, SummaryWords, SUMMARIES_DIR};
use chrono::{Local, SecondsFormat};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::path::Path;

pub const ATTACH_FILE: &str = "attach.json";
pub const CHAT_FILE: &str = "chat.json";
const OLD_ONLY_KEYS: &[&str] = &["kind", "body", "seg_seq"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachError {
    HasAudio,
    RemapFailed,
    Store(StoreError),
}

impl fmt::Display for AttachError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HasAudio => write!(f, "target note already has audio"),
            Self::RemapFailed => write!(f, "failed to remap some references"),
            Self::Store(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for AttachError {}

impl From<StoreError> for AttachError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

impl From<std::io::Error> for AttachError {
    fn from(e: std::io::Error) -> Self {
        Self::Store(StoreError::Io(e.to_string()))
    }
}

impl From<serde_json::Error> for AttachError {
    fn from(e: serde_json::Error) -> Self {
        Self::Store(StoreError::Json(e.to_string()))
    }
}

fn is_ulid_26(s: &str) -> bool {
    s.len() == 26 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'Z'))
}

pub fn read_attach_target(rec_dir: &Path) -> Option<String> {
    let raw = fs::read_to_string(rec_dir.join(ATTACH_FILE)).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let mid = val.as_object()?.get("meeting_id")?.as_str()?;
    is_ulid_26(mid).then(|| mid.to_string())
}

pub fn check_target(t: &Value) -> Result<(), AttachError> {
    let has_audio = t
        .get("audio")
        .and_then(Value::as_object)
        .and_then(|a| a.get("file"))
        .and_then(Value::as_str)
        .is_some_and(|f| !f.is_empty());
    if !is_memo(t) || has_audio {
        return Err(AttachError::HasAudio);
    }
    Ok(())
}

pub fn id_map(old: &Value, lines: &[Value]) -> BTreeMap<String, String> {
    let by_line: BTreeMap<i64, String> = lines
        .iter()
        .filter_map(|x| {
            let line = x.get("line").and_then(Value::as_i64)?;
            let id = x.get("id").and_then(Value::as_str)?.to_string();
            Some((line, id))
        })
        .collect();
    let mut out = BTreeMap::new();
    let segs = old
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    for (idx, s) in segs.iter().enumerate() {
        let Some(old_id) = s.get("id").and_then(Value::as_str) else {
            continue;
        };
        let line_opt = s.get("line").and_then(Value::as_i64);
        let mapped = line_opt
            .and_then(|l| by_line.get(&l).cloned())
            .or_else(|| {
                if s.get("line").is_none_or(Value::is_null) {
                    lines
                        .get(idx)
                        .and_then(|x| x.get("id"))
                        .and_then(Value::as_str)
                        .map(String::from)
                } else {
                    None
                }
            });
        if let Some(new_id) = mapped {
            out.insert(old_id.to_string(), new_id);
        }
    }
    out
}

pub fn convert(
    old: &Value,
    built: &Value,
    updated_at: Option<&str>,
) -> Result<(Value, BTreeMap<String, String>), AttachError> {
    let mut out = serde_json::Map::new();
    if let Some(old_obj) = old.as_object() {
        for (k, v) in old_obj {
            if !OLD_ONLY_KEYS.contains(&k.as_str())
                && !BUILT_KEYS.contains(&k.as_str())
                && k != "memo"
            {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    if let Some(bobj) = built.as_object() {
        for &k in BUILT_KEYS {
            if let Some(v) = bobj.get(k) {
                out.insert(k.to_string(), v.clone());
            }
        }
    }
    out.insert(
        "meeting_id".to_string(),
        old.get("meeting_id").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "title".to_string(),
        old.get("title").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "created_at".to_string(),
        old.get("created_at").cloned().unwrap_or(Value::Null),
    );
    let ts = updated_at
        .map(String::from)
        .unwrap_or_else(|| Local::now().to_rfc3339_opts(SecondsFormat::Secs, false));
    out.insert("updated_at".to_string(), Value::String(ts));

    let body = old.get("body").and_then(Value::as_str).unwrap_or("");
    if !body.trim().is_empty() {
        let (lines, seq) = derive_lines(body, &[], 0, "m")?;
        let line_vals: Vec<Value> = lines.iter().map(|l| json!(l)).collect();
        out.insert(
            "memo".to_string(),
            json!({
                "body": body,
                "lines": lines,
                "seq": seq,
            }),
        );
        let map = id_map(old, &line_vals);
        return Ok((Value::Object(out), map));
    }
    Ok((Value::Object(out), BTreeMap::new()))
}

pub fn remap_ids(ids: &[Value], idmap: &BTreeMap<String, String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in ids {
        let Some(s) = item.as_str() else { continue };
        let mapped = idmap
            .get(s)
            .cloned()
            .or_else(|| s.starts_with('m').then(|| s.to_string()));
        if let Some(id) = mapped {
            if seen.insert(id.clone()) {
                out.push(id);
            }
        }
    }
    out
}

pub fn remap_summary(
    dir: &Path,
    idmap: &BTreeMap<String, String>,
    t: &Value,
    words: &SummaryWords,
) -> Result<(), AttachError> {
    let path = dir.join("summary.json");
    if !path.is_file() {
        return Ok(());
    }
    let mut data: Value = serde_json::from_str(&fs::read_to_string(&path)?)?;
    for key in ["topics", "decisions", "action_items"] {
        let arr = data
            .get_mut(key)
            .and_then(Value::as_array_mut)
            .ok_or_else(|| StoreError::InvalidInput(format!("missing {key}")))?;
        for item in arr {
            let obj = item
                .as_object_mut()
                .ok_or_else(|| StoreError::InvalidInput("item must be object".to_string()))?;
            let ids = obj
                .get("segment_ids")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            obj.insert("segment_ids".to_string(), json!(remap_ids(ids, idmap)));
        }
    }
    let provider = data
        .get("provider")
        .and_then(Value::as_str)
        .ok_or_else(|| StoreError::InvalidInput("missing provider".to_string()))?
        .to_string();
    let model = data
        .get("model")
        .and_then(Value::as_str)
        .ok_or_else(|| StoreError::InvalidInput("missing model".to_string()))?
        .to_string();
    let generated_at = data
        .get("generated_at")
        .and_then(Value::as_str)
        .ok_or_else(|| StoreError::InvalidInput("missing generated_at".to_string()))?
        .to_string();

    let md = render_summary_md(&data, t, &provider, &model, &generated_at, words);
    fs_compat::write_atomic(&dir.join("summary.md"), &md)?;
    fs_compat::write_atomic(&path, &json_pretty_1(&data))?;
    Ok(())
}

pub fn remap_generic(
    dir: &Path,
    idmap: &BTreeMap<String, String>,
    t: &Value,
    words: &SummaryWords,
) -> Result<(), AttachError> {
    let sdir = dir.join(SUMMARIES_DIR);
    let Ok(rd) = fs::read_dir(&sdir) else {
        return Ok(());
    };
    let mut paths: Vec<_> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("json"))
        .collect();
    paths.sort();

    let mut bad = false;
    for path in paths {
        let one = (|| -> Result<(), AttachError> {
            let mut data: Value = serde_json::from_str(&fs::read_to_string(&path)?)?;
            let sections = data
                .get_mut("sections")
                .and_then(Value::as_array_mut)
                .ok_or_else(|| StoreError::InvalidInput("missing sections".to_string()))?;
            for sec in sections {
                let items = sec
                    .get_mut("items")
                    .and_then(Value::as_array_mut)
                    .ok_or_else(|| StoreError::InvalidInput("missing items".to_string()))?;
                for it in items {
                    let obj = it
                        .as_object_mut()
                        .ok_or_else(|| StoreError::InvalidInput("item must be object".to_string()))?;
                    let ids = obj
                        .get("segment_ids")
                        .and_then(Value::as_array)
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    obj.insert("segment_ids".to_string(), json!(remap_ids(ids, idmap)));
                }
            }
            let md = render_generic_md(&data, t, words);
            fs_compat::write_atomic(&path.with_extension("md"), &md)?;
            fs_compat::write_atomic(&path, &json_pretty_1(&data))?;
            Ok(())
        })();
        if one.is_err() {
            bad = true;
        }
    }
    if bad {
        return Err(AttachError::RemapFailed);
    }
    Ok(())
}

/// `([ \t]*)\[((?:[0-9A-Z]{26}#)?)(s\d{4})\]` 패턴을 `idmap`에 따라 치환한다.
fn remap_answer_citations(
    answer: &str,
    meeting_id: &str,
    idmap: &BTreeMap<String, String>,
) -> String {
    let bytes = answer.as_bytes();
    let mut out = String::with_capacity(answer.len());
    let mut i = 0usize;
    let own_prefix = format!("{meeting_id}#");
    while i < bytes.len() {
        let mut ws_end = i;
        while ws_end < bytes.len() && matches!(bytes[ws_end], b' ' | b'\t') {
            ws_end += 1;
        }
        if ws_end < bytes.len() && bytes[ws_end] == b'[' {
            let inner_start = ws_end + 1;
            let mut prefix_end = inner_start;
            if inner_start + 27 <= bytes.len()
                && bytes[inner_start + 26] == b'#'
                && bytes[inner_start..inner_start + 26]
                    .iter()
                    .all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'Z'))
            {
                prefix_end = inner_start + 27;
            }
            if prefix_end + 6 <= bytes.len()
                && bytes[prefix_end] == b's'
                && bytes[prefix_end + 1..prefix_end + 5]
                    .iter()
                    .all(u8::is_ascii_digit)
                && bytes[prefix_end + 5] == b']'
            {
                let ws = &answer[i..ws_end];
                let prefix = &answer[inner_start..prefix_end];
                let seg_id = &answer[prefix_end..prefix_end + 5];
                if !prefix.is_empty() && prefix != own_prefix {
                    out.push_str(&answer[i..prefix_end + 6]);
                } else if let Some(new_id) = idmap.get(seg_id) {
                    out.push_str(ws);
                    out.push('[');
                    out.push_str(prefix);
                    out.push_str(new_id);
                    out.push(']');
                }
                i = prefix_end + 6;
                continue;
            }
        }
        let ch = answer[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub fn remap_chat(
    dir: &Path,
    idmap: &BTreeMap<String, String>,
    meeting_id: &str,
) -> Result<(), AttachError> {
    let path = dir.join(CHAT_FILE);
    if !path.is_file() {
        return Ok(());
    }
    let mut data: Value = serde_json::from_str(&fs::read_to_string(&path)?)?;
    let turns = data
        .get_mut("turns")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| StoreError::InvalidInput("missing turns".to_string()))?;

    for turn in turns {
        let Some(tobj) = turn.as_object_mut() else {
            return Err(StoreError::InvalidInput("turn must be object".to_string()).into());
        };
        let old_cites = tobj
            .get("citations")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut new_cites = Vec::new();
        for c in old_cites {
            let Some(mut cobj) = c.as_object().cloned() else {
                new_cites.push(c);
                continue;
            };
            let same_meeting = cobj
                .get("meeting_id")
                .and_then(Value::as_str)
                .unwrap_or(meeting_id)
                == meeting_id;
            let sid_opt = cobj.get("segment_id").and_then(Value::as_str).map(String::from);
            if !same_meeting {
                new_cites.push(Value::Object(cobj));
                continue;
            }
            let Some(sid) = sid_opt else {
                new_cites.push(Value::Object(cobj));
                continue;
            };
            let new_id = idmap
                .get(&sid)
                .cloned()
                .or_else(|| sid.starts_with('m').then_some(sid));
            if let Some(nid) = new_id {
                cobj.insert("segment_id".to_string(), Value::String(nid));
                cobj.insert("start".to_string(), json!(0.0));
                cobj.insert("source".to_string(), json!("memo"));
                new_cites.push(Value::Object(cobj));
            }
        }
        if let Some(ans) = tobj.get("answer").and_then(Value::as_str) {
            let remapped = remap_answer_citations(ans, meeting_id, idmap);
            tobj.insert("answer".to_string(), Value::String(remapped));
        }
        if tobj.get("no_evidence").is_some_and(Value::is_boolean) {
            tobj.insert("no_evidence".to_string(), Value::Bool(new_cites.is_empty()));
        }
        tobj.insert("citations".to_string(), Value::Array(new_cites));
    }

    fs_compat::write_atomic(&path, &json_pretty_1(&data))?;
    Ok(())
}

pub fn finish_append(
    dir: &Path,
    built: &Value,
    doc_words: &DocWords,
    summary_words: &SummaryWords,
    updated_at: Option<&str>,
) -> Result<(Value, bool), AttachError> {
    let mut inner_err: Option<AttachError> = None;
    let res = note_lock(dir, || {
        let old = read_transcript(dir)?;
        if let Err(e) = check_target(&old) {
            inner_err = Some(e);
            return Err(StoreError::InvalidInput("target has audio".to_string()));
        }
        let (new, idmap) = match convert(&old, built, updated_at) {
            Ok(pair) => pair,
            Err(e) => {
                inner_err = Some(e);
                return Err(StoreError::InvalidInput("convert failed".to_string()));
            }
        };
        let mid = old["meeting_id"].as_str().unwrap_or("");
        let mut ok = true;
        if remap_summary(dir, &idmap, &new, summary_words).is_err() {
            ok = false;
        }
        if remap_generic(dir, &idmap, &new, summary_words).is_err() {
            ok = false;
        }
        if remap_chat(dir, &idmap, mid).is_err() {
            ok = false;
        }
        save_transcript(dir, &new, doc_words)?;
        Ok((new, ok))
    });
    match (inner_err, res) {
        (Some(e), _) => Err(e),
        (None, Ok(pair)) => {
            clean_stale_job(dir);
            Ok(pair)
        }
        (None, Err(e)) => Err(AttachError::Store(e)),
    }
}
