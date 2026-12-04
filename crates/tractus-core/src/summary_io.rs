//! 요약·완성된 노트·회의록의 파일 입출력 및 결정적 Markdown 렌더링 (`summarize.py`·`summaries.py`·`enhance.py`·`minutes.py` 비-LLM 부분).

use crate::fs_compat;
use crate::prompts::{ai_prompt, load as load_prompt, prompt_hash12};
use crate::pytext::{parse_iso_dt, py_strip};
use crate::store::{hms, is_memo, json_pretty_1, load_memos, memo_lines, seg_text, speaker_display, StoreError};
use crate::summary_templates::{builtin_ids, clean_name, clean_prompt, get_template, is_hex8, new_hex8, save_user_template, user_templates, TemplateError, MAX_USER_TEMPLATES};
use chrono::{Local, SecondsFormat};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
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

// ── 회의록 (minutes) ────────────────────────────────────────────────────

pub fn minutes_topic_title(tp: &Value, n: Option<usize>, words: &SummaryWords) -> String {
    let open = tp.get("open").and_then(Value::as_bool) == Some(true);
    let title = tp.get("title").and_then(Value::as_str).unwrap_or("");
    let mark = if open {
        format!("[{}] ", words.needs_discussion)
    } else {
        String::new()
    };
    match n {
        Some(num) => format!("{num}) {mark}{title}"),
        None => format!("{mark}{title}"),
    }
}

pub fn minutes_who(action: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(team) = action.get("team").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        parts.push(team);
    }
    if let Some(owner) = action
        .get("owner")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        parts.push(owner);
    }
    parts.join(" · ")
}

pub fn minutes_when(transcript: &Value, fmt: &str) -> String {
    let Some(raw) = transcript.get("created_at").and_then(Value::as_str) else {
        return String::new();
    };
    parse_iso_dt(raw)
        .map(|dt| dt.format(fmt).to_string())
        .unwrap_or_default()
}

fn minutes_held(transcript: &Value, words: &SummaryWords) -> String {
    let at = minutes_when(transcript, "%Y-%m-%d %H:%M");
    let sec = transcript
        .get("audio")
        .and_then(Value::as_object)
        .and_then(|a| a.get("duration_sec"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let length = if sec > 0.0 {
        let mins = ((sec / 60.0).round_ties_even() as i64).max(1);
        words.duration_min.replace("{n}", &mins.to_string())
    } else {
        String::new()
    };
    [at, length]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

pub fn esc_pipe(s: &str) -> String {
    s.replace('|', "\\|")
}

fn minutes_cell(lines: &[Value]) -> String {
    lines
        .iter()
        .map(|x| {
            let txt = x.get("text").and_then(Value::as_str).unwrap_or("");
            format!("• {}", esc_pipe(txt))
        })
        .collect::<Vec<_>>()
        .join("<br>")
}

pub(crate) fn minutes_para(lines: &[Value]) -> String {
    lines
        .iter()
        .map(|x| x.get("text").and_then(Value::as_str).unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ")
}

fn minutes_body(tp: &Value, words: &SummaryWords) -> Vec<String> {
    let bg = tp
        .get("background")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut out = if bg.is_empty() {
        Vec::new()
    } else {
        vec![minutes_para(bg), String::new()]
    };
    let points = tp
        .get("points")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    for p in points {
        let label = p.get("label").and_then(Value::as_str).unwrap_or("");
        out.push(format!("- **{label}**"));
        if let Some(details) = p.get("details").and_then(Value::as_array) {
            for d in details {
                let dtxt = d.get("text").and_then(Value::as_str).unwrap_or("");
                out.push(format!("    - {dtxt}"));
                if let Some(children) = d.get("children").and_then(Value::as_array) {
                    for c in children {
                        let ctxt = c.get("text").and_then(Value::as_str).unwrap_or("");
                        out.push(format!("        - {ctxt}"));
                    }
                }
            }
        }
    }
    let approach = tp
        .get("approach")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if let Some(first) = approach.first() {
        let txt = first.get("text").and_then(Value::as_str).unwrap_or("");
        out.push(String::new());
        out.push(format!("**{}**: {txt}", words.approach_label));
    }
    if points.is_empty() && approach.is_empty() {
        let discussed = tp
            .get("discussed")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let agreed = tp
            .get("agreed")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        for x in discussed.iter().chain(agreed.iter()) {
            let txt = x.get("text").and_then(Value::as_str).unwrap_or("");
            out.push(format!("- {txt}"));
        }
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

pub fn render_minutes_markdown(data: &Value, transcript: &Value, words: &SummaryWords) -> String {
    let m = &data["minutes"];
    let title = data.get("title").and_then(Value::as_str).unwrap_or("");
    let date = minutes_when(transcript, "%y.%m.%d");
    let heading = if date.is_empty() {
        format!("# {title}")
    } else {
        format!("# [{date}] {title}")
    };
    let mut out = vec![heading, String::new()];

    let mut head = Vec::new();
    let held = minutes_held(transcript, words);
    if !held.is_empty() {
        head.push(format!("{}: {held}", words.when_label));
    }
    if let Some(people) = data.get("attendees").and_then(Value::as_array) {
        let names: Vec<&str> = people.iter().filter_map(Value::as_str).collect();
        if !names.is_empty() {
            head.push(format!("{}: {}", words.attendees_label, names.join(", ")));
        }
    }
    if !head.is_empty() {
        out.push(head.join("  \n"));
        out.push(String::new());
    }
    if let Some(agenda) = m.get("agenda").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        out.push(format!("**{}:** {agenda}", words.agenda_label));
        out.push(String::new());
    }
    if let Some(summary) = m
        .get("summary")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    {
        out.push(format!("## {}", words.overview_heading));
        out.push(String::new());
        out.push(minutes_para(summary));
        out.push(String::new());
    }
    let topics = m
        .get("topics")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if topics.len() >= 2 {
        out.push(format!("## {}", words.discussion_summary_heading));
        out.push(String::new());
        out.push(format!(
            "| {} | {} | {} |",
            words.col_topic, words.col_discussion, words.col_agreed
        ));
        out.push("| --- | --- | --- |".to_string());
        for tp in topics {
            let discussed = tp
                .get("discussed")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let agreed = tp
                .get("agreed")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let open = tp.get("open").and_then(Value::as_bool) == Some(true);
            let agreed_cell = {
                let s = minutes_cell(agreed);
                if !s.is_empty() {
                    s
                } else if open {
                    format!("• {}", words.needs_discussion)
                } else {
                    String::new()
                }
            };
            out.push(format!(
                "| **{}** | {} | {} |",
                esc_pipe(&minutes_topic_title(tp, None, words)),
                minutes_cell(discussed),
                agreed_cell
            ));
        }
        out.push(String::new());
    }
    out.push(format!("## {}", words.details_heading));
    out.push(String::new());
    for (idx, tp) in topics.iter().enumerate() {
        out.push(format!("### {}", minutes_topic_title(tp, Some(idx + 1), words)));
        out.push(String::new());
        out.extend(minutes_body(tp, words));
        out.push(String::new());
    }
    let actions = m
        .get("actions")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if !actions.is_empty() {
        out.push(format!("## {}", words.next_steps_heading));
        out.push(String::new());
        out.push(format!(
            "| {} | {} | {} |",
            words.col_action, words.col_owner, words.col_notes
        ));
        out.push("| --- | --- | --- |".to_string());
        for a in actions {
            let text = a.get("text").and_then(Value::as_str).unwrap_or("");
            let who = minutes_who(a);
            let who_disp = if who.is_empty() {
                words.no_owner.as_str()
            } else {
                who.as_str()
            };
            let mut note_parts = Vec::new();
            if let Some(due) = a.get("due").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                note_parts.push(words.due_fmt.replace("{due}", due));
            }
            if let Some(note) = a.get("note").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                note_parts.push(note.to_string());
            }
            let note_str = note_parts.join(" · ");
            out.push(format!(
                "| {} | {} | {} |",
                esc_pipe(text),
                esc_pipe(who_disp),
                esc_pipe(&note_str)
            ));
        }
        out.push(String::new());
    }
    if let Some(first) = m
        .get("next_meeting")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
    {
        let txt = first.get("text").and_then(Value::as_str).unwrap_or("");
        out.push(format!("**{}:** {txt}", words.next_meeting_label));
        out.push(String::new());
    }
    let joined = out.join("\n");
    format!("{}\n", joined.trim_end_matches('\n'))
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
