//! 노트 완성(enhance): 뼈대 수집·검증·섹션 변환·프롬프트/스키마 및 파일 저장.

use super::{
    build_prompt, clean_generic_owners, render_generic_md, summary_paths, RawItem, SummaryWords,
    ENHANCED_KEY, SCHEMA_VERSION_V2,
};
use crate::fs_compat;
use crate::prompts::{ai_prompt, load as load_prompt, prompt_hash12};
use crate::store::{hms, json_pretty_1, load_memos, memo_lines, StoreError};
use chrono::{Local, SecondsFormat};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

// ── 노트 완성 (enhance) ─────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct EnhanceSource {
    pub id: String,
    pub kind: String, // "memo" | "recording_memo" | "bookmark"
    pub text: String,
    pub at: Option<f64>,
}

pub fn enhance_sources(transcript: &Value, dir: &Path) -> Vec<EnhanceSource> {
    let mut out = Vec::new();
    for m in memo_lines(transcript) {
        let id = m["id"].as_str().unwrap_or("").to_string();
        let text = m["text"].as_str().unwrap_or("").trim().to_string();
        out.push(EnhanceSource {
            id,
            kind: "memo".to_string(),
            text,
            at: None,
        });
    }
    let marks: Vec<Value> = load_memos(dir)
        .into_iter()
        .filter(|m| {
            let k = m.get("kind").and_then(Value::as_str);
            k == Some("bookmark")
                || (k == Some("memo")
                    && !m
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .is_empty())
        })
        .collect();
    for (idx, m) in marks.into_iter().enumerate() {
        let is_bookmark = m.get("kind").and_then(Value::as_str) == Some("bookmark");
        let at = m.get("t").and_then(Value::as_f64).unwrap_or(0.0);
        out.push(EnhanceSource {
            id: format!("r{:04}", idx + 1),
            kind: if is_bookmark {
                "bookmark".to_string()
            } else {
                "recording_memo".to_string()
            },
            text: if is_bookmark {
                String::new()
            } else {
                m.get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string()
            },
            at: Some(at),
        });
    }
    out
}

fn enhance_clock(sec: f64) -> String {
    let s = sec as i64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub fn enhance_check(
    note: &Value,
    transcript: &Value,
    srcs: &[EnhanceSource],
) -> Result<(), String> {
    let known: HashSet<&str> = transcript
        .get("segments")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(|s| s.get("id").and_then(Value::as_str)).collect())
        .unwrap_or_default();

    let blocks = note
        .get("blocks")
        .and_then(Value::as_array)
        .ok_or_else(|| "blocks missing".to_string())?;
    let todos = note
        .get("todos")
        .and_then(Value::as_array)
        .ok_or_else(|| "todos missing".to_string())?;

    let mut all_items: Vec<&Value> = Vec::new();
    for b in blocks {
        if let Some(items) = b.get("items").and_then(Value::as_array) {
            all_items.extend(items.iter());
        }
    }
    all_items.extend(todos.iter());

    let mut unknown = Vec::new();
    let mut empty = Vec::new();
    for item in &all_items {
        let ids = item
            .get("segment_ids")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if ids.is_empty() {
            let txt = item.get("text").and_then(Value::as_str).unwrap_or("");
            empty.push(if txt.is_empty() { "(empty)" } else { txt });
        }
        for idv in ids {
            if let Some(id) = idv.as_str() {
                if !known.contains(id) && !unknown.contains(&id) {
                    unknown.push(id);
                }
            }
        }
    }
    if !unknown.is_empty() {
        return Err(format!("unknown segment_ids: {unknown:?}"));
    }
    if !empty.is_empty() {
        return Err(format!("empty segment_ids: {empty:?}"));
    }
    let want: Vec<&str> = srcs.iter().map(|s| s.id.as_str()).collect();
    let want_set: HashSet<&str> = want.iter().copied().collect();
    let mut used: Vec<&str> = Vec::new();
    let mut seen_used: HashSet<&str> = HashSet::new();
    let mut dup: Vec<&str> = Vec::new();
    for b in blocks {
        if let Some(src) = b.get("source").and_then(Value::as_str) {
            if !want_set.contains(src) {
                return Err(format!("unknown memo source: {src}"));
            }
            if !seen_used.insert(src) && !dup.contains(&src) {
                dup.push(src);
            }
            used.push(src);
        }
    }
    if !dup.is_empty() {
        return Err(format!("duplicate memo source: {dup:?}"));
    }
    let missing: Vec<&str> = want
        .iter()
        .copied()
        .filter(|x| !seen_used.contains(x))
        .collect();
    if !missing.is_empty() {
        return Err(format!("missing memo source: {missing:?}"));
    }
    if srcs.is_empty() && all_items.is_empty() {
        return Err("empty blocks and todos".to_string());
    }
    Ok(())
}

pub fn enhance_to_sections(
    note: &Value,
    transcript: &Value,
    srcs: &[EnhanceSource],
    words: &SummaryWords,
) -> Value {
    let blocks = note
        .get("blocks")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let by_source: HashMap<&str, &Value> = blocks
        .iter()
        .filter_map(|b| {
            b.get("source")
                .and_then(Value::as_str)
                .map(|src| (src, b))
        })
        .collect();

    let mut sections = Vec::new();
    for s in srcs {
        let heading = if s.kind == "bookmark" {
            words
                .bookmark_clock
                .replace("{clock}", &enhance_clock(s.at.unwrap_or(0.0)))
        } else {
            s.text.clone()
        };
        let items = by_source
            .get(s.id.as_str())
            .and_then(|b| b.get("items"))
            .cloned()
            .unwrap_or_else(|| json!([]));
        let mut obj = serde_json::Map::new();
        obj.insert("heading".to_string(), json!(heading));
        obj.insert("style".to_string(), json!("bullets"));
        obj.insert("items".to_string(), items);
        obj.insert("part".to_string(), json!("memo"));
        obj.insert("source".to_string(), json!(s.id));
        if let Some(at) = s.at {
            obj.insert("at".to_string(), json!(at));
        }
        sections.push(Value::Object(obj));
    }

    for b in blocks {
        if b.get("source").is_none_or(Value::is_null) {
            let h = b
                .get("heading")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let heading = if h.is_empty() {
                words.extra_heading.clone()
            } else {
                h.to_string()
            };
            let items = b.get("items").cloned().unwrap_or_else(|| json!([]));
            sections.push(json!({
                "heading": heading,
                "style": "bullets",
                "items": items,
                "part": "extra",
                "source": Value::Null,
            }));
        }
    }

    if let Some(todos) = note.get("todos").and_then(Value::as_array) {
        if !todos.is_empty() {
            let norm_todos: Vec<Value> = todos
                .iter()
                .map(|t| {
                    let mut m = t.as_object().cloned().unwrap_or_default();
                    if !m.contains_key("owner") {
                        m.insert("owner".to_string(), Value::Null);
                    }
                    if !m.contains_key("due") {
                        m.insert("due".to_string(), Value::Null);
                    }
                    Value::Object(m)
                })
                .collect();
            sections.push(json!({
                "heading": words.action_items,
                "style": "checklist",
                "items": norm_todos,
                "part": "todos",
                "source": Value::Null,
            }));
        }
    }

    let wrapped = json!({
        "title": note.get("title").cloned().unwrap_or(json!("")),
        "overview": "",
        "sections": sections,
    });
    clean_generic_owners(&wrapped, Some(transcript))["sections"].clone()
}

pub fn enhance_prompt_hash(lang_en: bool) -> String {
    prompt_hash12(&enhance_system_prompt(lang_en))
}

#[allow(clippy::too_many_arguments)]
pub fn write_enhanced(
    dir: &Path,
    transcript: &Value,
    title: &str,
    sections: &Value,
    provider: &str,
    model: &str,
    prompt_hash: &str,
    generated_at: Option<&str>,
    words: &SummaryWords,
) -> Result<String, StoreError> {
    let ts = generated_at
        .map(String::from)
        .unwrap_or_else(|| Local::now().to_rfc3339_opts(SecondsFormat::Secs, false));
    let data = json!({
        "schema_version": SCHEMA_VERSION_V2,
        "meeting_id": transcript.get("meeting_id").cloned().unwrap_or(json!("")),
        "template": ENHANCED_KEY,
        "template_name": words.enhanced_name,
        "kind": ENHANCED_KEY,
        "prompt_hash": prompt_hash,
        "provider": provider,
        "model": model,
        "generated_at": ts,
        "title": title,
        "overview": "",
        "sections": sections,
    });
    let (jp, mp) = summary_paths(dir, ENHANCED_KEY)?;
    if let Some(parent) = jp.parent() {
        fs::create_dir_all(parent)?;
    }
    fs_compat::write_atomic(&mp, &render_generic_md(&data, transcript, words))?;
    fs_compat::write_atomic(&jp, &json_pretty_1(&data))?;
    Ok(ENHANCED_KEY.to_string())
}

// ── 노트 완성 프롬프트·스키마 (enhance) ──────────────────────────────────

pub fn enhance_system_prompt(lang_en: bool) -> String {
    let blocks = load_prompt("enhance");
    ai_prompt(&blocks["system"], &blocks["lang"], lang_en)
}

fn enhance_source_line(s: &EnhanceSource) -> String {
    if s.kind == "memo" {
        return format!("[{}] {}", s.id, s.text);
    }
    let label = if s.kind == "bookmark" {
        "북마크"
    } else {
        "녹음 중 메모"
    };
    let tail = if s.text.is_empty() {
        String::new()
    } else {
        format!(" {}", s.text)
    };
    format!("[{} {} {label}]{tail}", s.id, hms(s.at.unwrap_or(0.0)))
}

pub fn enhance_build_input(transcript: &Value, srcs: &[EnhanceSource]) -> String {
    let mut t_no_memo = transcript.clone();
    if let Some(obj) = t_no_memo.as_object_mut() {
        obj.insert("memo".to_string(), Value::Null);
    }
    let body = build_prompt(&t_no_memo);
    let notes = if srcs.is_empty() {
        "내가 적은 메모: 없음".to_string()
    } else {
        let lines: Vec<String> = srcs.iter().map(enhance_source_line).collect();
        format!("내가 적은 메모 (적은 순서):\n{}", lines.join("\n"))
    };
    format!("{body}\n\n{notes}")
}

pub fn enhance_schema() -> Value {
    json!({
        "$defs": {
            "Block": {
                "additionalProperties": false,
                "properties": {
                    "source": {"anyOf": [{"type": "string"}, {"type": "null"}], "description": "이 블록의 뼈대가 된 메모 줄 ID(m0001, r0001). 메모에 없던 내용이면 null", "title": "Source"},
                    "heading": {"description": "source가 null일 때만 쓰는 짧은 소제목. source가 있으면 빈 문자열", "title": "Heading", "type": "string"},
                    "items": {"items": {"$ref": "#/$defs/Item"}, "title": "Items", "type": "array"}
                },
                "required": ["source", "heading", "items"],
                "title": "Block",
                "type": "object"
            },
            "Item": {
                "additionalProperties": false,
                "properties": {
                    "text": {"description": "항목 내용 (한두 문장)", "title": "Text", "type": "string"},
                    "segment_ids": {"description": "이 항목의 근거가 되는 입력 줄 ID들 (s0012, m0001)", "items": {"type": "string"}, "title": "Segment Ids", "type": "array"},
                    "owner": {"anyOf": [{"type": "string"}, {"type": "null"}], "description": "담당자. 입력에 이름이 나온 경우에만, 아니면 null", "title": "Owner"},
                    "due": {"anyOf": [{"type": "string"}, {"type": "null"}], "description": "기한. 입력에 있는 경우에만, 아니면 null", "title": "Due"}
                },
                "required": ["text", "segment_ids", "owner", "due"],
                "title": "Item",
                "type": "object"
            }
        },
        "additionalProperties": false,
        "properties": {
            "title": {"description": "내용을 나타내는 짧은 제목", "title": "Title", "type": "string"},
            "blocks": {"items": {"$ref": "#/$defs/Block"}, "title": "Blocks", "type": "array"},
            "todos": {"items": {"$ref": "#/$defs/Item"}, "title": "Todos", "type": "array"}
        },
        "required": ["title", "blocks", "todos"],
        "title": "EnhancedNote",
        "type": "object"
    })
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawBlock {
    source: Option<String>,
    heading: String,
    items: Vec<RawItem>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawEnhancedNote {
    title: String,
    blocks: Vec<RawBlock>,
    todos: Vec<RawItem>,
}

pub fn parse_and_check_enhance(
    raw_json: &str,
    transcript: &Value,
    srcs: &[EnhanceSource],
) -> Result<Value, String> {
    let parsed: RawEnhancedNote = serde_json::from_str(raw_json)
        .map_err(|e| format!("Validation error: {e}"))?;
    let val = serde_json::to_value(&parsed).map_err(|e| e.to_string())?;
    enhance_check(&val, transcript, srcs)?;
    Ok(val)
}
