//! AI 다듬기 제안 조회·수락/거절 정리 (`src/tractus/polish.py` 파일 처리 1:1 이식).

use crate::fs_compat;
use crate::store::{json_pretty_1, seg_text, StoreError};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

pub const FILE: &str = "polish.json";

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
