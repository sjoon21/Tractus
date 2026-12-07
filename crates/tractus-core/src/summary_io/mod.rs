//! 요약·완성된 노트·회의록의 파일 입출력 및 결정적 Markdown 렌더링.

mod enhance;
mod minutes_md;
mod schemas;

pub use enhance::{
    enhance_build_input, enhance_check, enhance_prompt_hash, enhance_schema, enhance_sources,
    enhance_system_prompt, enhance_to_sections, parse_and_check_enhance, write_enhanced,
    EnhanceSource,
};
pub use minutes_md::{
    esc_pipe, minutes_topic_title, minutes_when, minutes_who, render_minutes_markdown,
};
pub(crate) use minutes_md::minutes_para;
pub use schemas::{
    build_prompt, check_generic_items, check_summary_segment_ids, delete_summary,
    generic_summary_schema, generic_system_prompt, is_custom_key, meeting_summary_schema,
    new_custom_key, parse_and_check_generic, parse_and_check_summary, resolve_spec,
    summarize_system_prompt, write_generic, SpecError, SummarySpec,
};
pub(crate) use schemas::{check_ids_list, deserialize_segment_ids, known_ids, RawItem};

use crate::fs_compat;
use crate::store::{hms, is_memo, json_pretty_1, memo_lines, StoreError};
use crate::summary_templates::is_hex8;
use chrono::{Local, SecondsFormat};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub const SCHEMA_VERSION_V2: i64 = 2;
pub const SCHEMA_VERSION_V1: i64 = 1;
pub const DEFAULT_KEY: &str = "meeting";
pub const SUMMARIES_DIR: &str = "summaries";
pub const ENHANCED_KEY: &str = "enhanced";
pub const MINUTES_KEY: &str = "minutes";
pub const GUIDE_OPEN: &str = "<요약 지침>";
pub const GUIDE_CLOSE: &str = "</요약 지침>";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryWords {
    pub topics: String,
    pub decisions: String,
    pub action_items: String,
    pub none: String,
    pub memo_line: String,
    pub memo_range: String,
    pub no_detail: String,
    pub enhanced_name: String,
    pub minutes_name: String,
    pub bookmark_clock: String,
    pub extra_heading: String,
    pub when_label: String,
    pub duration_min: String,
    pub attendees_label: String,
    pub agenda_label: String,
    pub overview_heading: String,
    pub discussion_summary_heading: String,
    pub col_topic: String,
    pub col_discussion: String,
    pub col_agreed: String,
    pub needs_discussion: String,
    pub details_heading: String,
    pub approach_label: String,
    pub next_steps_heading: String,
    pub col_action: String,
    pub col_owner: String,
    pub col_notes: String,
    pub no_owner: String,
    pub due_fmt: String,
    pub next_meeting_label: String,
    pub short_intro: String,
    pub decided_heading: String,
    pub pending_heading: String,
    pub due_unset: String,
    pub custom_name: String,
}

impl SummaryWords {
    pub fn korean() -> Self {
        Self {
            topics: "주제".to_string(),
            decisions: "결정 사항".to_string(),
            action_items: "할 일".to_string(),
            none: "없음".to_string(),
            memo_line: "메모 {n}번째 줄".to_string(),
            memo_range: "메모 {a}–{b}번째 줄".to_string(),
            no_detail: "대화에서 관련 내용을 찾지 못했습니다".to_string(),
            enhanced_name: "노트 완성".to_string(),
            minutes_name: "회의록".to_string(),
            bookmark_clock: "북마크 {clock}".to_string(),
            extra_heading: "메모에 없던 내용".to_string(),
            when_label: "일시".to_string(),
            duration_min: "{n}분".to_string(),
            attendees_label: "참석".to_string(),
            agenda_label: "주요 안건".to_string(),
            overview_heading: "회의 개요".to_string(),
            discussion_summary_heading: "논의 사항 요약".to_string(),
            col_topic: "구분".to_string(),
            col_discussion: "논의 내용".to_string(),
            col_agreed: "조율 사항".to_string(),
            needs_discussion: "추가 논의 필요".to_string(),
            details_heading: "회의 내용".to_string(),
            approach_label: "접근 방식 정리".to_string(),
            next_steps_heading: "향후 예정 작업".to_string(),
            col_action: "할 일".to_string(),
            col_owner: "담당".to_string(),
            col_notes: "비고".to_string(),
            no_owner: "담당 미정".to_string(),
            due_fmt: "기한 {due}".to_string(),
            next_meeting_label: "다음에 볼 날".to_string(),
            short_intro: "짧게 정리했습니다. 틀린 부분은 알려 주세요.".to_string(),
            decided_heading: "정한 것".to_string(),
            pending_heading: "아직 안 정한 것".to_string(),
            due_unset: "기한 미정".to_string(),
            custom_name: "직접 요약".to_string(),
        }
    }

    pub fn english() -> Self {
        Self {
            topics: "Topics".to_string(),
            decisions: "Decisions".to_string(),
            action_items: "To-dos".to_string(),
            none: "None".to_string(),
            memo_line: "Memo line {n}".to_string(),
            memo_range: "Memo lines {a}–{b}".to_string(),
            no_detail: "Nothing related was found in the transcript".to_string(),
            enhanced_name: "Enhanced note".to_string(),
            minutes_name: "Minutes".to_string(),
            bookmark_clock: "Bookmark {clock}".to_string(),
            extra_heading: "Not in your memo".to_string(),
            when_label: "When".to_string(),
            duration_min: "{n} min".to_string(),
            attendees_label: "Attendees".to_string(),
            agenda_label: "Agenda".to_string(),
            overview_heading: "Overview".to_string(),
            discussion_summary_heading: "Discussion summary".to_string(),
            col_topic: "Topic".to_string(),
            col_discussion: "Discussion".to_string(),
            col_agreed: "Agreed".to_string(),
            needs_discussion: "Needs more discussion".to_string(),
            details_heading: "Details".to_string(),
            approach_label: "Approach".to_string(),
            next_steps_heading: "Next steps".to_string(),
            col_action: "To-dos".to_string(),
            col_owner: "Owner".to_string(),
            col_notes: "Notes".to_string(),
            no_owner: "No owner yet".to_string(),
            due_fmt: "due {due}".to_string(),
            next_meeting_label: "Next meeting".to_string(),
            short_intro: "Quick summary. Let me know if anything is wrong.".to_string(),
            decided_heading: "Decided".to_string(),
            pending_heading: "Not decided yet".to_string(),
            due_unset: "no due date".to_string(),
            custom_name: "Custom summary".to_string(),
        }
    }
}

pub fn is_summary_key(key: &str) -> bool {
    ((3..=12).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_lowercase()))
        || key.strip_prefix("u-").is_some_and(is_hex8)
        || key.strip_prefix("c-").is_some_and(is_hex8)
}

pub fn summary_paths(dir: &Path, key: &str) -> Result<(PathBuf, PathBuf), StoreError> {
    if !is_summary_key(key) {
        return Err(StoreError::NotFound(key.to_string()));
    }
    if key == DEFAULT_KEY {
        return Ok((dir.join("summary.json"), dir.join("summary.md")));
    }
    let sdir = dir.join(SUMMARIES_DIR);
    Ok((sdir.join(format!("{key}.json")), sdir.join(format!("{key}.md"))))
}

fn read_json_object(path: &Path) -> Option<Value> {
    let raw = fs::read_to_string(path).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    val.is_object().then_some(val)
}

pub fn read_summary_data(dir: &Path, key: &str) -> Option<Value> {
    let (jp, _) = summary_paths(dir, key).ok()?;
    read_json_object(&jp)
}

pub fn read_summary_markdown(dir: &Path, key: &str) -> Option<String> {
    let (_, mp) = summary_paths(dir, key).ok()?;
    fs::read_to_string(mp).ok()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryMeta {
    pub key: String,
    pub template: String,
    pub name: String,
    pub title: String,
    pub generated_at: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub custom: bool,
}

fn builtin_order(key: &str) -> usize {
    match key {
        "meeting" => 1,
        "brief" => 2,
        "todo" => 3,
        "lecture" => 4,
        "interview" => 5,
        "ideas" => 6,
        _ => 100,
    }
}

pub fn list_summaries(dir: &Path, default_name: &str) -> Vec<SummaryMeta> {
    let mut found: Vec<(String, Value)> = Vec::new();
    if let Some(v) = read_json_object(&dir.join("summary.json")) {
        found.push((DEFAULT_KEY.to_string(), v));
    }
    if let Ok(rd) = fs::read_dir(dir.join(SUMMARIES_DIR)) {
        let mut paths: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("json"))
            .collect();
        paths.sort();
        for p in paths {
            let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if is_summary_key(stem) && stem != DEFAULT_KEY {
                if let Some(v) = read_json_object(&p) {
                    found.push((stem.to_string(), v));
                }
            }
        }
    }
    found.sort_by(|(ka, va), (kb, vb)| {
        let oa = if ka == DEFAULT_KEY { 0 } else { builtin_order(ka) };
        let ob = if kb == DEFAULT_KEY { 0 } else { builtin_order(kb) };
        let ga = va.get("generated_at").and_then(Value::as_str).unwrap_or("");
        let gb = vb.get("generated_at").and_then(Value::as_str).unwrap_or("");
        (oa, ga).cmp(&(ob, gb))
    });
    found
        .into_iter()
        .map(|(k, v)| {
            let tpl = v
                .get("template")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(DEFAULT_KEY)
                .to_string();
            let fallback_name = if k == DEFAULT_KEY {
                default_name
            } else {
                k.as_str()
            };
            let name = v
                .get("template_name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(fallback_name)
                .to_string();
            SummaryMeta {
                custom: k.starts_with("c-"),
                key: k,
                template: tpl,
                name,
                title: v
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                generated_at: v
                    .get("generated_at")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                provider: v.get("provider").and_then(Value::as_str).map(String::from),
                model: v.get("model").and_then(Value::as_str).map(String::from),
            }
        })
        .collect()
}

pub fn pick_summary(dir: &Path, key: Option<&str>, default_name: &str) -> Option<String> {
    if let Some(k) = key.filter(|k| !k.is_empty()) {
        return Some(k.to_string());
    }
    let have: Vec<String> = list_summaries(dir, default_name)
        .into_iter()
        .map(|x| x.key)
        .collect();
    if have.iter().any(|k| k == DEFAULT_KEY) {
        Some(DEFAULT_KEY.to_string())
    } else {
        have.into_iter().next()
    }
}

/// 문서 맨 앞 YAML frontmatter(`---\n...\n---\n+`)만 제거한다.
pub fn strip_frontmatter(md: &str) -> &str {
    let Some(rest) = md.strip_prefix("---\n") else {
        return md;
    };
    let mut offset = 0;
    while let Some(pos) = rest[offset..].find("\n---") {
        let abs_pos = offset + pos;
        let after = &rest[abs_pos + 4..];
        if after.starts_with('\n') {
            return after.trim_start_matches('\n');
        }
        offset = abs_pos + 4;
    }
    md
}

/// 맨 앞 `# 제목` 줄까지 제거한다 (`obsidian._body_of`).
pub fn strip_frontmatter_and_h1(md: &str) -> &str {
    let s = strip_frontmatter(md);
    if let Some(after_hash) = s.strip_prefix("# ") {
        if let Some(nl) = after_hash.find('\n') {
            return after_hash[nl + 1..].trim_start_matches('\n');
        }
        return "";
    }
    s
}

/// `obsidian._body_of`처럼 저장된 요약 md에서 frontmatter·`# 제목`을 빼고 제목 단계(`#` 1~5개)를 하나 내린다.
pub fn demote_summary_body(md: &str) -> Vec<String> {
    let stripped = strip_frontmatter_and_h1(md);
    if stripped.is_empty() {
        return Vec::new();
    }
    stripped
        .trim_end_matches('\n')
        .split('\n')
        .map(|line| {
            let hashes = line.bytes().take_while(|&b| b == b'#').count();
            if (1..=5).contains(&hashes) && line.as_bytes().get(hashes) == Some(&b' ') {
                format!("#{line}")
            } else {
                line.to_string()
            }
        })
        .collect()
}

pub fn suggested_only(transcript: Option<&Value>) -> HashSet<String> {
    let Some(speakers) = transcript
        .and_then(|t| t.get("speakers"))
        .and_then(Value::as_object)
    else {
        return HashSet::new();
    };
    let mut confirmed = HashSet::new();
    let mut suggested = HashSet::new();
    for v in speakers.values() {
        let Some(obj) = v.as_object() else { continue };
        if let Some(name) = obj.get("name").and_then(Value::as_str) {
            confirmed.insert(name.to_string());
        }
        if let Some(sug_name) = obj
            .get("suggested")
            .and_then(Value::as_object)
            .and_then(|s| s.get("name"))
            .and_then(Value::as_str)
        {
            suggested.insert(sug_name.to_string());
        }
    }
    suggested.difference(&confirmed).cloned().collect()
}

fn is_word_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn contains_seg_id_token(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i + 5 <= bytes.len() {
        if matches!(bytes[i], b's' | b'S')
            && bytes[i + 1..i + 5].iter().all(u8::is_ascii_digit)
        {
            let left_ok = i == 0 || !is_word_char(bytes[i - 1]);
            let right_ok = i + 5 == bytes.len() || !is_word_char(bytes[i + 5]);
            if left_ok && right_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// `summarize._NOT_OWNER`: 자동 화자 라벨(`S1`·`참석자 1`·`speaker 1`·`화자`·`발언자`)·세그먼트 ID(`s0001`) 여부.
pub fn is_not_owner(owner: &str, suggested_only_set: &HashSet<String>) -> bool {
    let t = crate::pytext::py_strip(owner);
    if suggested_only_set.contains(t) || contains_seg_id_token(owner) {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix('s') {
        if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
            return true;
        }
    }
    if let Some(rest) = lower.strip_prefix("speaker") {
        let trimmed = rest.trim_start_matches(|c: char| crate::pytext::is_py_space(c) || c == '_');
        if trimmed.bytes().all(|b| b.is_ascii_digit()) {
            return true;
        }
    }
    for prefix in ["참석자", "화자", "발언자"] {
        if let Some(rest) = t.strip_prefix(prefix) {
            let trimmed = rest.trim_start_matches(crate::pytext::is_py_space);
            if prefix == "참석자" {
                if !trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit()) {
                    return true;
                }
            } else if trimmed.bytes().all(|b| b.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

pub fn canon_id(id: &str) -> String {
    let trimmed = crate::pytext::py_strip(id);
    if let Some(first) = trimmed.chars().next() {
        let lower_first = first.to_ascii_lowercase();
        if matches!(lower_first, 's' | 'm') {
            let rest = &trimmed[first.len_utf8()..];
            if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(num) = rest.parse::<u64>() {
                    return format!("{lower_first}{num:04}");
                }
            }
        }
    }
    id.to_string()
}

pub fn where_tag(ids: &[String], transcript: &Value, rng: bool, words: &SummaryWords) -> String {
    if is_memo(transcript) {
        return String::new();
    }
    let id_set: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let segs = transcript
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut starts = Vec::new();
    let mut ends = Vec::new();
    for s in segs {
        let Some(sid) = s.get("id").and_then(Value::as_str) else {
            continue;
        };
        if id_set.contains(sid) {
            starts.push(s.get("start").and_then(Value::as_f64).unwrap_or(0.0));
            ends.push(s.get("end").and_then(Value::as_f64).unwrap_or(0.0));
        }
    }
    let mut parts = Vec::new();
    if !starts.is_empty() {
        let lo = starts.into_iter().fold(f64::INFINITY, f64::min);
        let hi = ends.into_iter().fold(f64::NEG_INFINITY, f64::max);
        if rng {
            parts.push(format!("{}–{}", hms(lo), hms(hi)));
        } else {
            parts.push(hms(lo));
        }
    }
    let mut mlines: Vec<i64> = memo_lines(transcript)
        .into_iter()
        .filter(|m| {
            m.get("id")
                .and_then(Value::as_str)
                .is_some_and(|mid| id_set.contains(mid))
        })
        .filter_map(|m| m.get("line").and_then(Value::as_i64))
        .collect();
    mlines.sort_unstable();
    if let (Some(&first), Some(&last)) = (mlines.first(), mlines.last()) {
        if first == last {
            parts.push(words.memo_line.replace("{n}", &first.to_string()));
        } else {
            parts.push(
                words
                    .memo_range
                    .replace("{a}", &first.to_string())
                    .replace("{b}", &last.to_string()),
            );
        }
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" [{}]", parts.join(", "))
    }
}

fn str_ids(val: &Value) -> Vec<String> {
    val.get("segment_ids")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

/// `summarize.clean_owners`: 자동 이름·제안 이름을 `null`로 정리한다.
pub fn clean_summary_v1_owners(summary: &Value, transcript: Option<&Value>) -> Value {
    let bad = suggested_only(transcript);
    let mut out = summary.clone();
    if let Some(items) = out.get_mut("action_items").and_then(Value::as_array_mut) {
        for item in items {
            if let Some(obj) = item.as_object_mut() {
                if let Some(owner) = obj.get("owner").and_then(Value::as_str) {
                    if !owner.is_empty() && is_not_owner(owner, &bad) {
                        obj.insert("owner".to_string(), Value::Null);
                    }
                }
            }
        }
    }
    out
}

pub fn render_summary_md(
    summary: &Value,
    transcript: &Value,
    provider: &str,
    model: &str,
    generated_at: &str,
    words: &SummaryWords,
) -> String {
    let mid = transcript
        .get("meeting_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let title = summary.get("title").and_then(Value::as_str).unwrap_or("");
    let body = summary
        .get("summary")
        .and_then(Value::as_str)
        .unwrap_or("");

    let mut out = vec![
        "---".to_string(),
        format!("meeting_id: {mid}"),
        format!("provider: {provider}"),
        format!("model: {model}"),
        format!("generated_at: {generated_at}"),
        "---".to_string(),
        String::new(),
        format!("# {title}"),
        String::new(),
        body.to_string(),
        String::new(),
        format!("## {}", words.topics),
        String::new(),
    ];

    if let Some(topics) = summary.get("topics").and_then(Value::as_array) {
        for tp in topics {
            let ttitle = tp.get("title").and_then(Value::as_str).unwrap_or("");
            let ids = str_ids(tp);
            out.push(format!("### {ttitle}{}", where_tag(&ids, transcript, true, words)));
            out.push(String::new());
        }
    }

    out.push(format!("## {}", words.decisions));
    out.push(String::new());
    let decisions = summary
        .get("decisions")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if decisions.is_empty() {
        out.push(format!("- {}", words.none));
    } else {
        for d in decisions {
            let text = d.get("text").and_then(Value::as_str).unwrap_or("");
            let ids = str_ids(d);
            out.push(format!("- {text}{}", where_tag(&ids, transcript, false, words)));
        }
    }

    out.push(String::new());
    out.push(format!("## {}", words.action_items));
    out.push(String::new());
    let actions = summary
        .get("action_items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if actions.is_empty() {
        out.push(format!("- {}", words.none));
    } else {
        for a in actions {
            let task = a.get("task").and_then(Value::as_str).unwrap_or("");
            let mut who_parts = Vec::new();
            if let Some(owner) = a.get("owner").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                who_parts.push(owner);
            }
            if let Some(due) = a.get("due").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                who_parts.push(due);
            }
            let who = who_parts.join(", ");
            let who_part = if who.is_empty() {
                String::new()
            } else {
                format!(" — {who}")
            };
            let ids = str_ids(a);
            out.push(format!(
                "- [ ] {task}{who_part}{}",
                where_tag(&ids, transcript, false, words)
            ));
        }
    }
    format!("{}\n", out.join("\n"))
}

pub fn write_summary(
    dir: &Path,
    summary: &Value,
    transcript: &Value,
    provider: &str,
    model: &str,
    generated_at: Option<&str>,
    words: &SummaryWords,
) -> Result<(), StoreError> {
    let cleaned = clean_summary_v1_owners(summary, Some(transcript));
    let ts = generated_at
        .map(String::from)
        .unwrap_or_else(|| Local::now().to_rfc3339_opts(SecondsFormat::Secs, false));
    let mut data = serde_json::Map::new();
    data.insert("schema_version".to_string(), json!(SCHEMA_VERSION_V1));
    data.insert(
        "meeting_id".to_string(),
        transcript.get("meeting_id").cloned().unwrap_or(json!("")),
    );
    data.insert("provider".to_string(), json!(provider));
    data.insert("model".to_string(), json!(model));
    data.insert("generated_at".to_string(), json!(ts));
    if let Some(obj) = cleaned.as_object() {
        for (k, v) in obj {
            data.insert(k.clone(), v.clone());
        }
    }
    let val = Value::Object(data);
    fs_compat::write_atomic(
        &dir.join("summary.md"),
        &render_summary_md(&cleaned, transcript, provider, model, &ts, words),
    )?;
    fs_compat::write_atomic(&dir.join("summary.json"), &json_pretty_1(&val))?;
    Ok(())
}

/// `summaries.render_md`: 스키마 v2 요약 dict → Markdown (`summaries/<key>.md`).
pub fn render_generic_md(data: &Value, transcript: &Value, words: &SummaryWords) -> String {
    let mid = data.get("meeting_id").and_then(Value::as_str).unwrap_or("");
    let template = data.get("template").and_then(Value::as_str).unwrap_or("");
    let provider = data.get("provider").and_then(Value::as_str).unwrap_or("");
    let model = data.get("model").and_then(Value::as_str).unwrap_or("");
    let generated_at = data
        .get("generated_at")
        .and_then(Value::as_str)
        .unwrap_or("");

    let mut out = vec![
        "---".to_string(),
        format!("meeting_id: {mid}"),
        format!("template: {template}"),
        format!("provider: {provider}"),
        format!("model: {model}"),
        format!("generated_at: {generated_at}"),
        "---".to_string(),
        String::new(),
    ];
    if data.get("kind").and_then(Value::as_str) == Some(MINUTES_KEY) {
        return format!("{}{}", out.join("\n"), render_minutes_markdown(data, transcript, words));
    }

    let title = data.get("title").and_then(Value::as_str).unwrap_or("");
    let overview = data.get("overview").and_then(Value::as_str).unwrap_or("");
    out.push(format!("# {title}"));
    out.push(String::new());
    if !overview.trim().is_empty() {
        out.push(overview.to_string());
        out.push(String::new());
    }
    if let Some(sections) = data.get("sections").and_then(Value::as_array) {
        for sec in sections {
            let heading = sec.get("heading").and_then(Value::as_str).unwrap_or("");
            let style = sec.get("style").and_then(Value::as_str).unwrap_or("bullets");
            let items = sec
                .get("items")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            if items.is_empty() {
                if sec.get("part").and_then(Value::as_str) == Some("memo") {
                    out.push(format!("## {heading}"));
                    out.push(String::new());
                    out.push(format!("- {}", words.no_detail));
                    out.push(String::new());
                }
                continue;
            }
            out.push(format!("## {heading}"));
            out.push(String::new());
            for (n, it) in items.iter().enumerate() {
                let text = it.get("text").and_then(Value::as_str).unwrap_or("");
                let mut who_parts = Vec::new();
                if let Some(owner) = it.get("owner").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    who_parts.push(owner);
                }
                if let Some(due) = it.get("due").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    who_parts.push(due);
                }
                let who = who_parts.join(", ");
                let who_part = if who.is_empty() {
                    String::new()
                } else {
                    format!(" — {who}")
                };
                let mark = if style == "checklist" {
                    "- [ ] ".to_string()
                } else if style == "numbered" {
                    format!("{}. ", n + 1)
                } else {
                    "- ".to_string()
                };
                let ids = str_ids(it);
                out.push(format!(
                    "{mark}{text}{who_part}{}",
                    where_tag(&ids, transcript, false, words)
                ));
            }
            out.push(String::new());
        }
    }
    let joined = out.join("\n");
    format!("{}\n", joined.trim_end_matches('\n'))
}

/// Generic summary(v2) 항목의 owner 정리.
pub fn clean_generic_owners(summary: &Value, transcript: Option<&Value>) -> Value {
    let bad = suggested_only(transcript);
    let mut out = summary.clone();
    if let Some(sections) = out.get_mut("sections").and_then(Value::as_array_mut) {
        for sec in sections {
            if let Some(items) = sec.get_mut("items").and_then(Value::as_array_mut) {
                for item in items {
                    if let Some(obj) = item.as_object_mut() {
                        if let Some(owner) = obj.get("owner").and_then(Value::as_str) {
                            if !owner.is_empty() && is_not_owner(owner, &bad) {
                                obj.insert("owner".to_string(), Value::Null);
                            }
                        }
                    }
                }
            }
        }
    }
    out
}
