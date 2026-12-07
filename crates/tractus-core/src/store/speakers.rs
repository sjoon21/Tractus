//! 화자 이름·제안·편집(`apply_speaker_edit`, `apply_suggestions`, `forget_person`) 및 텍스트 편집(`apply_text_edits`).

use super::{StoreError, SCHEMA_VERSION};
use crate::align::{remap_words, Word};
use crate::pytext::{py_collapse_ws, py_split_ws, py_strip};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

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
