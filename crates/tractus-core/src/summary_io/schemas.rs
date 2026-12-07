//! 요약(기본·유형별·직접) LLM 입력·JSON 스키마·근거 ID 검증 및 파일 저장.

use super::{
    canon_id, clean_generic_owners, clean_summary_v1_owners, render_generic_md, summary_paths,
    SummaryWords, DEFAULT_KEY, GUIDE_CLOSE, GUIDE_OPEN, SCHEMA_VERSION_V2,
};
use crate::fs_compat;
use crate::prompts::{ai_prompt, load as load_prompt, prompt_hash12};
use crate::pytext::py_strip;
use crate::store::{hms, is_memo, json_pretty_1, memo_lines, seg_text, speaker_display, StoreError};
use crate::summary_templates::{
    builtin_ids, clean_name, clean_prompt, get_template, is_hex8, new_hex8, save_user_template,
    user_templates, TemplateError, MAX_USER_TEMPLATES,
};
use chrono::{Local, SecondsFormat};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

// ── LLM 입력·스키마·검증 공통 도우미 ─────────────────────────────────────

pub(crate) fn deserialize_segment_ids<'de, D>(d: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Vec::<String>::deserialize(d)?;
    Ok(raw.into_iter().map(|s| canon_id(&s)).collect())
}

pub(crate) fn known_ids(transcript: &Value) -> HashSet<String> {
    let mut set = HashSet::new();
    if let Some(segs) = transcript.get("segments").and_then(Value::as_array) {
        for s in segs {
            if let Some(id) = s.get("id").and_then(Value::as_str) {
                set.insert(id.to_string());
            }
        }
    }
    for m in memo_lines(transcript) {
        if let Some(id) = m.get("id").and_then(Value::as_str) {
            set.insert(id.to_string());
        }
    }
    set
}

pub(crate) fn check_ids_list<'a>(
    known: &HashSet<String>,
    items: impl IntoIterator<Item = (&'a str, &'a [String])>,
) -> Result<(), String> {
    let mut unknown = Vec::new();
    let mut empty = Vec::new();
    for (label, ids) in items {
        if ids.is_empty() && empty.len() < 10 {
            empty.push(if label.is_empty() { "(빈 항목)" } else { label }.to_string());
        }
        for id in ids {
            if !known.contains(id) && !unknown.contains(id) {
                unknown.push(id.clone());
            }
        }
    }
    if !unknown.is_empty() {
        unknown.sort();
        unknown.truncate(20);
        return Err(format!("입력에 없는 segment_ids: {unknown:?}"));
    }
    if !empty.is_empty() {
        return Err(format!("근거 segment_ids가 빈 항목: {empty:?}"));
    }
    Ok(())
}

/// `summarize.build_prompt`: 메모 노트 / 녹음 노트(+ 사용자 메모) 입력 텍스트.
pub fn build_prompt(transcript: &Value) -> String {
    let title = transcript.get("title").and_then(Value::as_str).unwrap_or("");
    let segs = transcript
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if is_memo(transcript) {
        let lines: Vec<String> = segs
            .iter()
            .map(|s| {
                let id = s.get("id").and_then(Value::as_str).unwrap_or("");
                format!("[{id}] {}", seg_text(s))
            })
            .collect();
        return format!("메모 제목: {title}\n\n메모:\n{}", lines.join("\n"));
    }
    let lines: Vec<String> = segs
        .iter()
        .map(|s| {
            let id = s.get("id").and_then(Value::as_str).unwrap_or("");
            let start = s.get("start").and_then(Value::as_f64).unwrap_or(0.0);
            let who = match speaker_display(
                transcript,
                s.get("speaker").and_then(Value::as_str),
                "참석자 {n}",
            ) {
                Some(name) if !name.is_empty() => format!(" {name}"),
                _ => String::new(),
            };
            format!("[{id} {}{who}] {}", hms(start), seg_text(s))
        })
        .collect();
    let mut prompt = format!("회의 제목(파일 기준): {title}\n\n전사:\n{}", lines.join("\n"));
    let memos = memo_lines(transcript);
    if !memos.is_empty() {
        let mlines: Vec<String> = memos
            .iter()
            .map(|m| {
                let id = m.get("id").and_then(Value::as_str).unwrap_or("");
                let txt = m.get("text").and_then(Value::as_str).unwrap_or("");
                format!("[{id}] {txt}")
            })
            .collect();
        prompt.push_str("\n\n사용자가 적은 메모:\n");
        prompt.push_str(&mlines.join("\n"));
    }
    prompt
}

// ── 기본 요약 (summarize) ───────────────────────────────────────────────

pub fn summarize_system_prompt(transcript: &Value, lang_en: bool) -> String {
    let p = load_prompt("summarize");
    let sys = ai_prompt(&p["system"], &p["lang"], lang_en);
    if is_memo(transcript) {
        format!("{sys}\n{}", p["memo"])
    } else if !memo_lines(transcript).is_empty() {
        format!("{sys}\n{}", p["recording_memo"])
    } else {
        sys
    }
}

pub fn meeting_summary_schema() -> Value {
    json!({
        "$defs": {
            "ActionItem": {
                "additionalProperties": false,
                "properties": {
                    "task": {"description": "할 일", "title": "Task", "type": "string"},
                    "owner": {"anyOf": [{"type": "string"}, {"type": "null"}], "description": "담당자. 전사에 없으면 null", "title": "Owner"},
                    "due": {"anyOf": [{"type": "string"}, {"type": "null"}], "description": "기한. 전사에 없으면 null", "title": "Due"},
                    "segment_ids": {"items": {"type": "string"}, "title": "Segment Ids", "type": "array"}
                },
                "required": ["task", "owner", "due", "segment_ids"],
                "title": "ActionItem",
                "type": "object"
            },
            "Decision": {
                "additionalProperties": false,
                "properties": {
                    "text": {"description": "결정 내용", "title": "Text", "type": "string"},
                    "segment_ids": {"items": {"type": "string"}, "title": "Segment Ids", "type": "array"}
                },
                "required": ["text", "segment_ids"],
                "title": "Decision",
                "type": "object"
            },
            "Topic": {
                "additionalProperties": false,
                "properties": {
                    "title": {"description": "주제 이름", "title": "Title", "type": "string"},
                    "segment_ids": {"description": "이 주제를 다룬 세그먼트 ID들", "items": {"type": "string"}, "title": "Segment Ids", "type": "array"}
                },
                "required": ["title", "segment_ids"],
                "title": "Topic",
                "type": "object"
            }
        },
        "additionalProperties": false,
        "properties": {
            "title": {"description": "회의 내용을 나타내는 짧은 제목", "title": "Title", "type": "string"},
            "summary": {"description": "3–6문장 요약", "title": "Summary", "type": "string"},
            "topics": {"items": {"$ref": "#/$defs/Topic"}, "title": "Topics", "type": "array"},
            "decisions": {"items": {"$ref": "#/$defs/Decision"}, "title": "Decisions", "type": "array"},
            "action_items": {"items": {"$ref": "#/$defs/ActionItem"}, "title": "Action Items", "type": "array"}
        },
        "required": ["title", "summary", "topics", "decisions", "action_items"],
        "title": "MeetingSummary",
        "type": "object"
    })
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawTopic {
    title: String,
    #[serde(deserialize_with = "deserialize_segment_ids")]
    segment_ids: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawDecision {
    text: String,
    #[serde(deserialize_with = "deserialize_segment_ids")]
    segment_ids: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawActionItem {
    task: String,
    owner: Option<String>,
    due: Option<String>,
    #[serde(deserialize_with = "deserialize_segment_ids")]
    segment_ids: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawMeetingSummary {
    title: String,
    summary: String,
    topics: Vec<RawTopic>,
    decisions: Vec<RawDecision>,
    action_items: Vec<RawActionItem>,
}

pub fn check_summary_segment_ids(summary: &Value, transcript: &Value) -> Result<(), String> {
    let parsed: RawMeetingSummary = serde_json::from_value(summary.clone())
        .map_err(|e| format!("Invalid MeetingSummary: {e}"))?;
    let known = known_ids(transcript);
    let mut entries: Vec<(&str, &[String])> = Vec::new();
    for tp in &parsed.topics {
        entries.push((tp.title.as_str(), &tp.segment_ids));
    }
    for d in &parsed.decisions {
        entries.push((d.text.as_str(), &d.segment_ids));
    }
    for a in &parsed.action_items {
        entries.push((a.task.as_str(), &a.segment_ids));
    }
    check_ids_list(&known, entries)
}

pub fn parse_and_check_summary(raw_json: &str, transcript: &Value) -> Result<Value, String> {
    let parsed: RawMeetingSummary = serde_json::from_str(raw_json)
        .map_err(|e| format!("Validation error: {e}"))?;
    let val = serde_json::to_value(&parsed).map_err(|e| e.to_string())?;
    check_summary_segment_ids(&val, transcript)?;
    Ok(clean_summary_v1_owners(&val, Some(transcript)))
}

// ── 유형별·직접 요약 (summaries) ────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummarySpec {
    pub template: String,
    pub name: String,
    pub guidance: String,
    pub key: Option<String>,
    pub save_as: Option<String>,
}

impl SummarySpec {
    pub fn is_default(&self) -> bool {
        self.key.as_deref() == Some(DEFAULT_KEY)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecError {
    ConflictTemplateAndCustom,
    BadInput,
    Template(TemplateError),
}

impl From<TemplateError> for SpecError {
    fn from(e: TemplateError) -> Self {
        Self::Template(e)
    }
}

pub fn is_custom_key(key: &str) -> bool {
    key.strip_prefix("c-").is_some_and(is_hex8)
}

pub fn new_custom_key() -> String {
    format!("c-{}", new_hex8())
}

pub fn resolve_spec(
    home: &Path,
    template: Option<&str>,
    custom_raw: Option<&str>,
    lang_en: bool,
    custom_name: &str,
) -> Result<SummarySpec, SpecError> {
    let Some(raw) = custom_raw else {
        let tpl = get_template(home, template.unwrap_or(DEFAULT_KEY), lang_en)?;
        return Ok(SummarySpec {
            template: tpl.id.clone(),
            name: tpl.name,
            guidance: tpl.prompt,
            key: Some(tpl.id),
            save_as: None,
        });
    };
    if template.is_some() {
        return Err(SpecError::ConflictTemplateAndCustom);
    }
    let req: Value = serde_json::from_str(raw).map_err(|_| SpecError::BadInput)?;
    let Some(obj) = req.as_object() else {
        return Err(SpecError::BadInput);
    };
    let Some(prompt_raw) = obj.get("prompt").and_then(Value::as_str) else {
        return Err(SpecError::BadInput);
    };
    for k in ["save_as", "key"] {
        if let Some(v) = obj.get(k) {
            if !v.is_null() && !v.is_string() {
                return Err(SpecError::BadInput);
            }
        }
    }
    let guidance = clean_prompt(prompt_raw)?;
    if let Some(save_as_raw) = obj.get("save_as").and_then(Value::as_str) {
        if !py_strip(save_as_raw).is_empty() {
            let name = clean_name(save_as_raw)?;
            if user_templates(home).len() >= MAX_USER_TEMPLATES {
                return Err(SpecError::Template(TemplateError::TooManyUserTemplates));
            }
            return Ok(SummarySpec {
                template: "custom".to_string(),
                name: name.clone(),
                guidance,
                key: None,
                save_as: Some(name),
            });
        }
    }
    let key = match obj.get("key").and_then(Value::as_str) {
        Some(k) => {
            if !is_custom_key(k) {
                return Err(SpecError::BadInput);
            }
            k.to_string()
        }
        None => new_custom_key(),
    };
    Ok(SummarySpec {
        template: "custom".to_string(),
        name: custom_name.to_string(),
        guidance,
        key: Some(key),
        save_as: None,
    })
}

pub fn generic_system_prompt(transcript: &Value, guidance: &str, lang_en: bool) -> String {
    let mut guide = guidance.to_string();
    while guide.contains(GUIDE_OPEN) || guide.contains(GUIDE_CLOSE) {
        guide = guide.replace(GUIDE_OPEN, "").replace(GUIDE_CLOSE, "");
    }
    let p = load_prompt("summaries");
    let sys = ai_prompt(&p["system"], &p["lang"], lang_en);
    let extra = if is_memo(transcript) {
        format!("\n{}", p["memo"])
    } else if !memo_lines(transcript).is_empty() {
        format!("\n{}", p["recording_memo"])
    } else {
        String::new()
    };
    format!("{sys}{extra}\n\n{GUIDE_OPEN}\n{guide}\n{GUIDE_CLOSE}")
}

pub fn generic_summary_schema() -> Value {
    json!({
        "$defs": {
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
            },
            "Section": {
                "additionalProperties": false,
                "properties": {
                    "heading": {"description": "섹션 제목", "title": "Heading", "type": "string"},
                    "style": {"enum": ["bullets", "checklist", "numbered"], "title": "Style", "type": "string"},
                    "items": {"items": {"$ref": "#/$defs/Item"}, "title": "Items", "type": "array"}
                },
                "required": ["heading", "style", "items"],
                "title": "Section",
                "type": "object"
            }
        },
        "additionalProperties": false,
        "properties": {
            "title": {"description": "내용을 나타내는 짧은 제목", "title": "Title", "type": "string"},
            "overview": {"description": "전체를 한눈에 보게 하는 짧은 글", "title": "Overview", "type": "string"},
            "sections": {"items": {"$ref": "#/$defs/Section"}, "title": "Sections", "type": "array"}
        },
        "required": ["title", "overview", "sections"],
        "title": "GenericSummary",
        "type": "object"
    })
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum SectionStyle {
    Bullets,
    Checklist,
    Numbered,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawItem {
    pub text: String,
    #[serde(deserialize_with = "deserialize_segment_ids")]
    pub segment_ids: Vec<String>,
    pub owner: Option<String>,
    pub due: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawSection {
    heading: String,
    style: SectionStyle,
    items: Vec<RawItem>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawGenericSummary {
    title: String,
    overview: String,
    sections: Vec<RawSection>,
}

pub fn check_generic_items(summary: &Value, transcript: &Value) -> Result<(), String> {
    let parsed: RawGenericSummary = serde_json::from_value(summary.clone())
        .map_err(|e| format!("Invalid GenericSummary: {e}"))?;
    let known = known_ids(transcript);
    let mut entries: Vec<(&str, &[String])> = Vec::new();
    for sec in &parsed.sections {
        for it in &sec.items {
            entries.push((it.text.as_str(), &it.segment_ids));
        }
    }
    let has_items = !entries.is_empty();
    check_ids_list(&known, entries)?;
    if py_strip(&parsed.overview).is_empty() && !has_items {
        return Err("overview도 items도 비어 있습니다".to_string());
    }
    Ok(())
}

pub fn parse_and_check_generic(raw_json: &str, transcript: &Value) -> Result<Value, String> {
    let parsed: RawGenericSummary = serde_json::from_str(raw_json)
        .map_err(|e| format!("Validation error: {e}"))?;
    let val = serde_json::to_value(&parsed).map_err(|e| e.to_string())?;
    check_generic_items(&val, transcript)?;
    Ok(clean_generic_owners(&val, Some(transcript)))
}

#[allow(clippy::too_many_arguments)]
pub fn write_generic(
    home: &Path,
    dir: &Path,
    spec: &SummarySpec,
    generic: &Value,
    transcript: &Value,
    provider: &str,
    model: &str,
    generated_at: Option<&str>,
    words: &SummaryWords,
) -> Result<String, TemplateError> {
    let (key, template) = match &spec.key {
        Some(k) => (k.clone(), spec.template.clone()),
        None => {
            let saved = save_user_template(home, &spec.name, &spec.guidance, "", None)?;
            (saved.id.clone(), saved.id)
        }
    };
    let cleaned = clean_generic_owners(generic, Some(transcript));
    let ts = generated_at
        .map(String::from)
        .unwrap_or_else(|| Local::now().to_rfc3339_opts(SecondsFormat::Secs, false));
    let mut data = serde_json::Map::new();
    data.insert("schema_version".to_string(), json!(SCHEMA_VERSION_V2));
    data.insert(
        "meeting_id".to_string(),
        transcript.get("meeting_id").cloned().unwrap_or(json!("")),
    );
    data.insert("template".to_string(), json!(template));
    data.insert("template_name".to_string(), json!(spec.name));
    data.insert("prompt_hash".to_string(), json!(prompt_hash12(&spec.guidance)));
    if !builtin_ids().contains(&template) {
        data.insert("prompt".to_string(), json!(spec.guidance));
    }
    data.insert("provider".to_string(), json!(provider));
    data.insert("model".to_string(), json!(model));
    data.insert("generated_at".to_string(), json!(ts));
    if let Some(obj) = cleaned.as_object() {
        for (k, v) in obj {
            data.insert(k.clone(), v.clone());
        }
    }
    let val = Value::Object(data);
    let (jp, mp) = summary_paths(dir, &key).map_err(|_| TemplateError::NotFound)?;
    if let Some(parent) = jp.parent() {
        fs::create_dir_all(parent)?;
    }
    fs_compat::write_atomic(&mp, &render_generic_md(&val, transcript, words))
        .map_err(|e| TemplateError::Io(e.to_string()))?;
    fs_compat::write_atomic(&jp, &json_pretty_1(&val))
        .map_err(|e| TemplateError::Io(e.to_string()))?;
    Ok(key)
}

pub fn delete_summary(dir: &Path, key: &str) -> Result<(), StoreError> {
    let (jp, mp) = summary_paths(dir, key)?;
    if !jp.is_file() {
        return Err(StoreError::NotFound(key.to_string()));
    }
    fs::remove_file(&jp)?;
    if let Err(e) = fs::remove_file(&mp) {
        if e.kind() != std::io::ErrorKind::NotFound {
            return Err(StoreError::Io(e.to_string()));
        }
    }
    Ok(())
}

