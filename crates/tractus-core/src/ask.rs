//! 회의 질의 도메인 규칙 (`src/tractus/ask.py` · `mcp_server.py::_cite` 1:1 이식).
//! 프롬프트 조립, 질문/대화 기록 검증, 모아 묻는 질문 판별, 요약 항목 수집, 인용 검증·정리, 채팅 저장을 담당한다.

use crate::fs_compat;
use crate::prompts::load as load_prompt;
use crate::pytext::{py_collapse_ws, py_strip};
use crate::store::{
    is_memo, json_pretty_1, memo_segments, seg_text, speaker_display, stamp, DocWords,
};
use crate::summary_io::{list_summaries, read_summary_data};
use chrono::Local;
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const MAX_QUESTION: usize = 2000;
pub const HISTORY_MESSAGES: usize = 6;
pub const HISTORY_CHARS: usize = 12_000;
pub const MEETING_CHARS: usize = 100_000;
pub const GLOBAL_HITS: usize = 8;
pub const CONTEXT_QUESTIONS: usize = 2;
pub const CONTEXT_CHARS: usize = 300;
pub const CHAT_FILE: &str = "chat.json";
pub const CHAT_KEEP: usize = 50;
pub const RECAP_NOTES: usize = 12;
pub const RECAP_UNDATED: usize = 8;
pub const RECAP_LINES: usize = 40;
pub const PILE_FROM: usize = 4;
pub const PER_NOTE: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskWords {
    pub no_evidence: String,
    pub empty_question: String,
    pub too_long_question: String,
    pub bad_history: String,
    pub bad_chat_file: String,
}

impl AskWords {
    pub fn korean() -> Self {
        Self {
            no_evidence: "노트 내용에서 답을 찾지 못했습니다.".to_string(),
            empty_question: "질문을 입력하세요.".to_string(),
            too_long_question: "질문이 너무 깁니다 ({n}자, 최대 {max}자)".to_string(),
            bad_history: "history는 [{\"role\": \"user\"|\"assistant\", \"content\": \"…\"}] 형식이어야 합니다".to_string(),
            bad_chat_file: "{path}을(를) 읽을 수 없거나 형식이 달라 덮어쓰지 않았습니다".to_string(),
        }
    }

    pub fn english() -> Self {
        Self {
            no_evidence: "I couldn’t find the answer in your notes.".to_string(),
            empty_question: "Enter a question.".to_string(),
            too_long_question: "The question is too long ({n} characters, up to {max})".to_string(),
            bad_history: "history must be [{\"role\": \"user\"|\"assistant\", \"content\": \"…\"}]".to_string(),
            bad_chat_file: "{path} couldn’t be read or has a different format, so it wasn’t overwritten".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskError {
    EmptyQuestion,
    TooLongQuestion { len: usize, max: usize },
    InvalidJson(String),
    BadHistory,
    BadChatFile(PathBuf),
    Io(String),
}

impl AskError {
    pub fn format_with(&self, words: &AskWords) -> String {
        match self {
            Self::EmptyQuestion => words.empty_question.clone(),
            Self::TooLongQuestion { len, max } => words
                .too_long_question
                .replace("{n}", &len.to_string())
                .replace("{max}", &max.to_string()),
            Self::InvalidJson(msg) => msg.clone(),
            Self::BadHistory => words.bad_history.clone(),
            Self::BadChatFile(path) => words
                .bad_chat_file
                .replace("{path}", &path.display().to_string()),
            Self::Io(msg) => msg.clone(),
        }
    }
}

impl fmt::Display for AskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_with(&AskWords::korean()))
    }
}

impl std::error::Error for AskError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTurn {
    pub role: String,
    pub content: String,
}

pub fn parse_request(raw: &str) -> Result<(String, Vec<ChatTurn>), AskError> {
    let trimmed = py_strip(raw);
    let (question_opt, history_val) = if trimmed.starts_with('{') {
        let req: Value =
            serde_json::from_str(trimmed).map_err(|e| AskError::InvalidJson(e.to_string()))?;
        let obj = req
            .as_object()
            .ok_or_else(|| AskError::InvalidJson("expected JSON object".to_string()))?;
        (
            obj.get("question").and_then(Value::as_str).map(str::to_string),
            obj.get("history").cloned().unwrap_or(Value::Null),
        )
    } else {
        (Some(trimmed.to_string()), Value::Null)
    };

    let Some(question) = question_opt else {
        return Err(AskError::EmptyQuestion);
    };
    if py_strip(&question).is_empty() {
        return Err(AskError::EmptyQuestion);
    }
    let char_len = question.chars().count();
    if char_len > MAX_QUESTION {
        return Err(AskError::TooLongQuestion {
            len: char_len,
            max: MAX_QUESTION,
        });
    }
    Ok((py_strip(&question).to_string(), trim_history(&history_val)?))
}

pub fn trim_history(history: &Value) -> Result<Vec<ChatTurn>, AskError> {
    if history.is_null() {
        return Ok(Vec::new());
    }
    let Some(items) = history.as_array() else {
        return Err(AskError::BadHistory);
    };
    let mut parsed = Vec::with_capacity(items.len());
    for item in items {
        let Some(obj) = item.as_object() else {
            return Err(AskError::BadHistory);
        };
        let Some(role) = obj.get("role").and_then(Value::as_str) else {
            return Err(AskError::BadHistory);
        };
        if !matches!(role, "user" | "assistant") {
            return Err(AskError::BadHistory);
        }
        let Some(content) = obj.get("content").and_then(Value::as_str) else {
            return Err(AskError::BadHistory);
        };
        parsed.push(ChatTurn {
            role: role.to_string(),
            content: content.to_string(),
        });
    }
    let start = parsed.len().saturating_sub(HISTORY_MESSAGES);
    let mut out = Vec::new();
    let mut budget = HISTORY_CHARS;
    for m in parsed[start..].iter().rev() {
        let chars = m.content.chars().count();
        if chars > budget {
            break;
        }
        out.push(m.clone());
        budget -= chars;
    }
    out.reverse();
    Ok(out)
}

fn note_head(t: &Value) -> Value {
    let mid = t.get("meeting_id").and_then(Value::as_str).unwrap_or("");
    let title = t.get("title").and_then(Value::as_str).unwrap_or("");
    let date: String = t
        .get("created_at")
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .take(10)
        .collect();
    json!({
        "meeting_id": mid,
        "title": title,
        "date": date,
    })
}

pub fn transcript_sources(
    t: &Value,
    segments: Option<&[Value]>,
    auto_speaker_tpl: &str,
) -> Vec<Value> {
    let head = note_head(t);
    let memo_note = is_memo(t);
    let owns: Option<&[Value]> = match segments {
        Some(s) => Some(s),
        None => t.get("segments").and_then(Value::as_array).map(Vec::as_slice),
    };
    let mut out = Vec::new();
    if let Some(segs) = owns {
        for s in segs {
            let text = seg_text(s);
            if py_strip(&text).is_empty() {
                continue;
            }
            let speaker = speaker_display(t, s.get("speaker").and_then(Value::as_str), auto_speaker_tpl);
            let mut row = serde_json::Map::new();
            row.insert("meeting_id".into(), head["meeting_id"].clone());
            row.insert("title".into(), head["title"].clone());
            row.insert("date".into(), head["date"].clone());
            row.insert("segment_id".into(), s.get("id").cloned().unwrap_or(Value::Null));
            row.insert("speaker".into(), speaker.map_or(Value::Null, Value::String));
            row.insert(
                "start".into(),
                json!(s.get("start").and_then(Value::as_f64).unwrap_or(0.0)),
            );
            row.insert("text".into(), Value::String(text));
            if memo_note {
                if let Some(line) = s.get("line").and_then(Value::as_i64).filter(|&n| n != 0) {
                    row.insert("line".into(), json!(line));
                }
            }
            out.push(Value::Object(row));
        }
    }
    if segments.is_none() {
        out.extend(memo_sources(t, None));
    }
    out
}

pub fn memo_sources(t: &Value, lines: Option<&[Value]>) -> Vec<Value> {
    let head = note_head(t);
    let owned: Vec<Value>;
    let items: &[Value] = match lines {
        Some(l) => l,
        None => {
            owned = memo_segments(t);
            &owned
        }
    };
    items
        .iter()
        .map(|m| {
            json!({
                "meeting_id": head["meeting_id"],
                "title": head["title"],
                "date": head["date"],
                "segment_id": m.get("id").cloned().unwrap_or(Value::Null),
                "speaker": Value::Null,
                "start": 0.0_f64,
                "text": m.get("text").cloned().unwrap_or_else(|| json!("")),
                "line": m.get("line").cloned().unwrap_or(Value::Null),
                "source": "memo",
            })
        })
        .collect()
}

pub fn with_neighbours(segs: &[Value], wanted_ids: &HashSet<String>) -> Vec<usize> {
    let mut keep = vec![false; segs.len()];
    for (i, s) in segs.iter().enumerate() {
        let Some(sid) = s.get("id").and_then(Value::as_str) else {
            continue;
        };
        if wanted_ids.contains(sid) {
            for j in [i.checked_sub(1), Some(i), (i + 1 < segs.len()).then_some(i + 1)]
                .into_iter()
                .flatten()
            {
                keep[j] = true;
            }
        }
    }
    keep.into_iter()
        .enumerate()
        .filter_map(|(i, k)| k.then_some(i))
        .collect()
}

pub fn too_long(sources: &[Value]) -> bool {
    let total: usize = sources
        .iter()
        .map(|s| s.get("text").and_then(Value::as_str).unwrap_or("").chars().count() + 30)
        .sum();
    total > MEETING_CHARS
}

struct RecapRegexes {
    gather_rest: Regex,
    hal_il: Regex,
    all: Regex,
    mine: Regex,
    decided: Regex,
    recap: Regex,
    period: Regex,
}

fn icase(pattern: &str) -> Regex {
    RegexBuilder::new(pattern)
        .case_insensitive(true)
        .build()
        .expect("valid ask regex")
}

fn recap_regexes() -> &'static RecapRegexes {
    static RE: OnceLock<RecapRegexes> = OnceLock::new();
    RE.get_or_init(|| RecapRegexes {
        gather_rest: icase(
            r"결정\s*(?:사항|된|한|했|내용)|합의\s*(?:사항|된|한|했)|정한\s*(?:것|거|내용|사항)|해야\s*할\s*(?:것|거)|액션\s*아이템|후속\s*(?:조치|작업)|다음\s*단계|\b(?:action items?|to-?dos?|tasks|next steps|follow[- ]?ups?|decisions?|takeaways?)\b",
        ),
        hal_il: Regex::new(r"할\s*일").expect("valid hal_il regex"),
        all: icase(
            r"모든|전체|전부|각\s*(?:노트|회의)|(?:노트|회의)(?:들|마다)|\b(?:all|every|each|across|any|meetings|notes)\b",
        ),
        mine: icase(
            r"(?:내|제|우리)가?\s*(?:해야\s*)?할\s*(?:일|것|거)|\b(?:my|our)\s+(?:open\s+)?(?:action items?|to-?dos?|tasks|next steps|follow[- ]?ups?)\b",
        ),
        decided: icase(
            r"(?:뭘|뭐|무엇을?|무얼)\s*(?:결정|정했|합의)|\bwhat\s+(?:did|have|has)\s+(?:we|they|i|the team)\s+(?:decide|decided|agree|agreed)\b",
        ),
        recap: icase(
            r"요약|정리|돌아보|무슨\s*일|무슨\s*얘기|어떤\s*얘기|뭘\s*했|뭐\s*했|\b(?:summari[sz]e|sum up|recap|overview|catch me up|what happened)\b",
        ),
        period: icase(
            r"(?:지난|이번|저번|다음)\s*(?:주|달)|오늘|어제|최근|\d{1,2}\s*월|\d\s*분기|올해|작년|\b(?:last|this|past)\s+(?:week|month|quarter|year)\b|\b(?:today|yesterday|recently|lately)\b",
        ),
    })
}

fn has_gather(question: &str, re: &RecapRegexes) -> bool {
    if re.gather_rest.is_match(question) {
        return true;
    }
    // Python `_GATHER`의 `할\s*일(?!정|부|단)` negative lookahead 수동 검사
    re.hal_il.find_iter(question).any(|m| {
        let next = question[m.end()..].chars().next();
        !matches!(next, Some('정' | '부' | '단'))
    })
}

pub fn is_recap(question: &str, dated: bool) -> bool {
    let re = recap_regexes();
    let is_dated = dated || re.period.is_match(question);
    if re.mine.is_match(question) || re.decided.is_match(question) {
        return true;
    }
    if has_gather(question, re) {
        return is_dated || re.all.is_match(question);
    }
    re.recap.is_match(question) && (is_dated || re.all.is_match(question))
}

fn json_truthy_str(v: Option<&Value>) -> Option<String> {
    let v = v?;
    match v {
        Value::Null => None,
        Value::Bool(false) => None,
        Value::Bool(true) => Some("True".to_string()),
        Value::Number(n) => {
            if n.as_i64() == Some(0) || n.as_f64() == Some(0.0) {
                None
            } else {
                Some(n.to_string())
            }
        }
        Value::String(s) => (!s.is_empty()).then(|| s.clone()),
        Value::Array(a) => (!a.is_empty()).then(|| v.to_string()),
        Value::Object(m) => (!m.is_empty()).then(|| v.to_string()),
    }
}

fn summary_field_label(key: &str) -> Option<&'static str> {
    match key {
        "decisions" | "agreed" => Some("결정"),
        "action_items" | "actions" => Some("할 일"),
        _ => None,
    }
}

fn canonical_walk_keys<'a>(map: &'a serde_json::Map<String, Value>) -> Vec<&'a String> {
    const ORDER: &[&str] = &[
        "schema_version",
        "kind",
        "title",
        "heading",
        "agenda",
        "summary",
        "overview",
        "topics",
        "approach",
        "discussed",
        "agreed",
        "decisions",
        "actions",
        "action_items",
        "sections",
        "items",
    ];
    let mut keys = Vec::with_capacity(map.len());
    for &k in ORDER {
        if let Some((key_ref, _)) = map.get_key_value(k) {
            keys.push(key_ref);
        }
    }
    for k in map.keys() {
        if !ORDER.contains(&k.as_str()) {
            keys.push(k);
        }
    }
    keys
}

pub fn summary_items(dir: &Path) -> Vec<Value> {
    let mut out: Vec<(bool, Value)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    fn walk(
        x: &Value,
        label: Option<&str>,
        seen: &mut HashSet<String>,
        out: &mut Vec<(bool, Value)>,
    ) {
        match x {
            Value::Array(arr) => {
                for v in arr {
                    walk(v, label, seen, out);
                }
            }
            Value::Object(map) => {
                if let Some(ids_arr) = map.get("segment_ids").and_then(Value::as_array) {
                    if !ids_arr.is_empty() {
                        let raw_text = json_truthy_str(map.get("text"))
                            .or_else(|| json_truthy_str(map.get("task")))
                            .or_else(|| json_truthy_str(map.get("title")))
                            .unwrap_or_default();
                        let text = py_strip(&raw_text);
                        if !text.is_empty() && seen.insert(text.to_string()) {
                            let extra_parts: Vec<String> = ["owner", "team", "due"]
                                .iter()
                                .filter_map(|&k| json_truthy_str(map.get(k)))
                                .collect();
                            let full_text = if extra_parts.is_empty() {
                                text.to_string()
                            } else {
                                format!("{text} ({})", extra_parts.join(", "))
                            };
                            let ids: Vec<Value> = ids_arr
                                .iter()
                                .filter_map(|i| i.as_str().map(|s| Value::String(s.to_string())))
                                .collect();
                            let is_priority = matches!(label, Some("결정" | "할 일"));
                            out.push((
                                is_priority,
                                json!({
                                    "label": label.map_or(Value::Null, |l| Value::String(l.to_string())),
                                    "text": full_text,
                                    "segment_ids": ids,
                                }),
                            ));
                        }
                    }
                }
                for key in canonical_walk_keys(map) {
                    let val = &map[key];
                    let next_label_owned: Option<String> = if let Some(lbl) = summary_field_label(key) {
                        Some(lbl.to_string())
                    } else if key == "items" {
                        map.get("heading").and_then(Value::as_str).map(str::to_string)
                    } else {
                        label.map(str::to_string)
                    };
                    walk(val, next_label_owned.as_deref(), seen, out);
                }
            }
            _ => {}
        }
    }

    for meta in list_summaries(dir, "기본 요약") {
        if let Some(data) = read_summary_data(dir, &meta.key) {
            walk(&data, None, &mut seen, &mut out);
        }
    }

    // 결정·할 일 우선 (Python `sorted(..., key=lambda i: i["label"] not in ("결정", "할 일"))` 안정 정렬)
    out.sort_by_key(|(is_priority, _)| !*is_priority);
    out.into_iter()
        .take(RECAP_LINES)
        .map(|(_, v)| v)
        .collect()
}

pub fn evidence(sources: &[Value]) -> Vec<Value> {
    sources
        .iter()
        .filter(|s| s.get("source").and_then(Value::as_str) != Some("summary"))
        .cloned()
        .collect()
}

fn format_source_line(s: &Value, scope: &str) -> String {
    let mid = s.get("meeting_id").and_then(Value::as_str).unwrap_or("");
    let seg_id = s.get("segment_id").and_then(Value::as_str).unwrap_or("");
    let sid = if scope == "meeting" {
        seg_id.to_string()
    } else {
        format!("{mid}#{seg_id}")
    };
    let who = s
        .get("speaker")
        .and_then(Value::as_str)
        .filter(|sp| !sp.is_empty())
        .map_or(String::new(), |sp| format!(" {sp}"));
    let has_line = s.get("line").and_then(Value::as_i64).is_some_and(|n| n != 0);
    let when = if has_line {
        String::new()
    } else {
        format!(" {}", stamp(s))
    };
    let text = s.get("text").and_then(Value::as_str).unwrap_or("");
    format!("[{sid}{when}{who}] {text}")
}

fn format_summary_line(s: &Value, scope: &str) -> String {
    let mid = s.get("meeting_id").and_then(Value::as_str).unwrap_or("");
    let ids = s
        .get("segment_ids")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|x| {
                    if scope == "meeting" {
                        format!("[{x}]")
                    } else {
                        format!("[{mid}#{x}]")
                    }
                })
                .collect::<String>()
        })
        .unwrap_or_default();
    let label = s
        .get("label")
        .and_then(Value::as_str)
        .filter(|l| !l.is_empty())
        .map_or(String::new(), |l| format!("{l}: "));
    let text = s.get("text").and_then(Value::as_str).unwrap_or("");
    format!("- {label}{text} {ids}")
}

fn prompt_examples(sources: &[Value], scope: &str) -> (String, String) {
    let ev = evidence(sources);
    if scope == "meeting" || ev.is_empty() {
        return ("[s0012]".to_string(), "[s0012][s0015]".to_string());
    }
    let fmt = |s: &Value| {
        format!(
            "[{}#{}]",
            s.get("meeting_id").and_then(Value::as_str).unwrap_or(""),
            s.get("segment_id").and_then(Value::as_str).unwrap_or("")
        )
    };
    let one = fmt(&ev[0]);
    let two = fmt(ev.last().expect("ev non-empty"));
    (one.clone(), format!("{one}{two}"))
}

pub fn build_messages(
    question: &str,
    history: &[ChatTurn],
    sources: &[Value],
    scope: &str,
    today: Option<&str>,
    no_evidence: &str,
) -> Vec<Value> {
    let blocks_map = load_prompt("ask");
    let (ex, ex2) = prompt_examples(sources, scope);
    let today_owned;
    let today_str = match today {
        Some(d) => d,
        None => {
            today_owned = Local::now().format("%Y-%m-%d").to_string();
            &today_owned
        }
    };
    let mut system = blocks_map["system"]
        .replace("{example}", &ex)
        .replace("{example2}", &ex2)
        .replace("{no_evidence}", no_evidence)
        .replace("{today}", today_str);
    if sources
        .iter()
        .any(|s| s.get("source").and_then(Value::as_str) == Some("memo"))
    {
        system.push('\n');
        system.push_str(&blocks_map["memo"]);
    }
    if sources
        .iter()
        .any(|s| s.get("source").and_then(Value::as_str) == Some("summary"))
    {
        system.push('\n');
        system.push_str(&blocks_map["recap"]);
    }

    let mut by_meeting: Vec<(&str, Vec<&Value>)> = Vec::new();
    let mut pos: HashMap<&str, usize> = HashMap::new();
    for s in sources {
        let mid = s.get("meeting_id").and_then(Value::as_str).unwrap_or("");
        if let Some(&idx) = pos.get(mid) {
            by_meeting[idx].1.push(s);
        } else {
            pos.insert(mid, by_meeting.len());
            by_meeting.push((mid, vec![s]));
        }
    }

    let mut lines: Vec<String> = Vec::new();
    for (_, rows) in by_meeting {
        let head = rows[0];
        let title = head.get("title").and_then(Value::as_str).unwrap_or("");
        let date = head.get("date").and_then(Value::as_str).unwrap_or("");
        if scope == "global" {
            lines.push(format!("\n## {title} ({date})"));
        } else {
            lines.push(format!("회의: {title} ({date})"));
        }
        let summ: Vec<&Value> = rows
            .iter()
            .copied()
            .filter(|s| s.get("source").and_then(Value::as_str) == Some("summary"))
            .collect();
        let memo: Vec<&Value> = rows
            .iter()
            .copied()
            .filter(|s| s.get("source").and_then(Value::as_str) == Some("memo"))
            .collect();
        let talk: Vec<&Value> = rows
            .iter()
            .copied()
            .filter(|s| s.get("source").is_none_or(Value::is_null))
            .collect();
        if !summ.is_empty() {
            lines.push("[노트 요약]".to_string());
            for s in &summ {
                lines.push(format_summary_line(s, scope));
            }
            if !memo.is_empty() {
                lines.push(String::new());
            } else if !talk.is_empty() {
                lines.push(String::new());
                lines.push("[대화 기록]".to_string());
            }
        }
        if !memo.is_empty() {
            lines.push("[내가 적은 메모]".to_string());
            for s in &memo {
                lines.push(format_source_line(s, scope));
            }
            if !talk.is_empty() {
                lines.push(String::new());
                lines.push("[대화 기록]".to_string());
            }
        }
        for s in talk {
            lines.push(format_source_line(s, scope));
        }
    }

    let joined = lines.join("\n");
    let body = py_strip(&joined);
    let user = format!("[회의 기록]\n{body}\n\n[질문]\n{question}");

    let mut messages = Vec::with_capacity(2 + history.len());
    messages.push(json!({"role": "system", "content": system}));
    for h in history {
        messages.push(json!({"role": h.role, "content": h.content}));
    }
    messages.push(json!({"role": "user", "content": user}));
    messages
}

struct CiteRegexes {
    token: Regex,
    cite: Regex,
    run: Regex,
}

fn cite_regexes() -> &'static CiteRegexes {
    static RE: OnceLock<CiteRegexes> = OnceLock::new();
    RE.get_or_init(|| {
        let id_pat = r"<?(?:(?:[0-9A-Z]{26}|meeting_id)>?#)?[sm]\d{4}>?";
        let one_pat = format!(r"{id_pat}(?:\s+\d{{1,2}}:\d{{2}}(?::\d{{2}})?)?");
        let cite_pat = format!(
            r"[ \t]*[\[(]\s*({one_pat}(?:\s*[,;]?\s*{one_pat})*)\s*[\])]"
        );
        CiteRegexes {
            token: icase(r"(?:([0-9A-Z]{26})>?#)?([sm]\d{4})"),
            cite: icase(&cite_pat),
            run: Regex::new(r"(?:[ \t]*\[(?:[0-9A-Z]{26}#)?[sm]\d{4}\])+")
                .expect("valid cite run regex"),
        }
    })
}

fn format_cites(keys: &[(String, String)], scope: &str) -> String {
    keys.iter()
        .map(|(mid, sid)| {
            if scope == "meeting" {
                format!("[{sid}]")
            } else {
                format!("[{mid}#{sid}]")
            }
        })
        .collect()
}

pub fn finalize(answer: &str, sources: &[Value], scope: &str) -> (String, Vec<Value>) {
    let re = cite_regexes();
    let ev = evidence(sources);

    let mut start_map: HashMap<(String, String), Value> = HashMap::new();
    let mut by_seg: HashMap<String, Vec<String>> = HashMap::new();
    let mut note_set: HashSet<String> = HashSet::new();

    for s in ev {
        let mid = s
            .get("meeting_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let sid = s
            .get("segment_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        note_set.insert(mid.clone());
        let key = (mid.clone(), sid.clone());
        if !start_map.contains_key(&key) {
            by_seg.entry(sid).or_default().push(mid);
            start_map.insert(key, s);
        }
    }
    let notes = note_set.len();

    let resolve = |mid: &str, sid: &str| -> Option<(String, String)> {
        if !mid.is_empty() {
            let k = (mid.to_string(), sid.to_string());
            return start_map.contains_key(&k).then_some(k);
        }
        let mids = by_seg.get(sid)?;
        (mids.len() == 1).then(|| (mids[0].clone(), sid.to_string()))
    };

    let stage1 = re.cite.replace_all(answer, |caps: &regex::Captures| {
        let whole = caps.get(0).map_or("", |m| m.as_str());
        let inner = caps.get(1).map_or("", |m| m.as_str());
        let mut keys: Vec<(String, String)> = Vec::new();
        let mut seen: HashSet<(String, String)> = HashSet::new();
        for tok in re.token.captures_iter(inner) {
            let mid = tok
                .get(1)
                .map_or("", |m| m.as_str())
                .to_ascii_uppercase();
            let sid = tok
                .get(2)
                .map_or("", |m| m.as_str())
                .to_ascii_lowercase();
            if let Some(k) = resolve(&mid, &sid) {
                if seen.insert(k.clone()) {
                    keys.push(k);
                }
            }
        }
        if keys.is_empty() {
            return String::new();
        }
        let lead_len = whole.len() - whole.trim_start_matches([' ', '\t']).len();
        format!("{}{}", &whole[..lead_len], format_cites(&keys, scope))
    });

    let mut cited_order: Vec<(String, String)> = Vec::new();
    let mut cited_seen: HashSet<(String, String)> = HashSet::new();

    let stage2 = re.run.replace_all(&stage1, |caps: &regex::Captures| {
        let whole = caps.get(0).map_or("", |m| m.as_str());
        let mut keys: Vec<(String, String)> = Vec::new();
        let mut seen_run: HashSet<(String, String)> = HashSet::new();
        let mut per_note: HashMap<String, usize> = HashMap::new();
        for tok in re.token.captures_iter(whole) {
            let mid = tok.get(1).map_or("", |m| m.as_str());
            let sid = tok.get(2).map_or("", |m| m.as_str());
            if let Some(k) = resolve(mid, sid) {
                if seen_run.insert(k.clone()) {
                    let count = per_note.entry(k.0.clone()).or_insert(0);
                    if *count < PER_NOTE {
                        *count += 1;
                        keys.push(k);
                    }
                }
            }
        }
        if keys.is_empty()
            || (scope != "meeting" && notes >= PILE_FROM && per_note.len() * 2 > notes)
        {
            return String::new();
        }
        for k in &keys {
            if cited_seen.insert(k.clone()) {
                cited_order.push(k.clone());
            }
        }
        let lead_len = whole.len() - whole.trim_start_matches([' ', '\t']).len();
        format!("{}{}", &whole[..lead_len], format_cites(&keys, scope))
    });

    let citations = cited_order
        .into_iter()
        .filter_map(|k| {
            let s = start_map.get(&k)?;
            let mut obj = serde_json::Map::new();
            obj.insert("meeting_id".into(), Value::String(k.0));
            obj.insert("segment_id".into(), Value::String(k.1));
            obj.insert(
                "start".into(),
                json!(s.get("start").and_then(Value::as_f64).unwrap_or(0.0)),
            );
            if let Some(line) = s.get("line").and_then(Value::as_i64).filter(|&n| n != 0) {
                obj.insert("line".into(), json!(line));
            }
            if s.get("source").and_then(Value::as_str) == Some("memo") {
                obj.insert("source".into(), json!("memo"));
            }
            Some(Value::Object(obj))
        })
        .collect();

    (py_strip(&stage2).to_string(), citations)
}

pub fn turn_no_evidence(turn: &Value) -> bool {
    if let Some(flag) = turn.get("no_evidence").and_then(Value::as_bool) {
        return flag;
    }
    turn.get("citations")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty)
}

pub fn done_event(
    answer: &str,
    citations: &[Value],
    provider: Option<&str>,
    model: Option<&str>,
) -> Value {
    json!({
        "event": "done",
        "answer": answer,
        "citations": citations,
        "provider": provider,
        "model": model,
        "no_evidence": citations.is_empty(),
    })
}

pub fn save_chat(
    dir: &Path,
    meeting_id: &str,
    turn: &Value,
    created_at: Option<&str>,
) -> Result<(), AskError> {
    let path = dir.join(CHAT_FILE);
    let data_opt: Option<Value> = match fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str(&raw).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Some(json!({"schema_version": 1, "turns": []}))
        }
        Err(e) => return Err(AskError::Io(e.to_string())),
    };
    let Some(data) = data_opt else {
        return Err(AskError::BadChatFile(path));
    };
    let schema_ok = data.get("schema_version").and_then(Value::as_i64) == Some(1);
    let Some(existing_turns) = data.get("turns").and_then(Value::as_array) else {
        return Err(AskError::BadChatFile(path));
    };
    if !schema_ok {
        return Err(AskError::BadChatFile(path));
    }

    let mut new_turn = turn
        .as_object()
        .cloned()
        .ok_or_else(|| AskError::InvalidJson("turn must be a JSON object".to_string()))?;
    let stamp_str = created_at
        .map(str::to_string)
        .unwrap_or_else(|| Local::now().format("%Y-%m-%dT%H:%M:%S%:z").to_string());
    new_turn.insert("created_at".into(), Value::String(stamp_str));

    let mut turns = existing_turns.clone();
    turns.push(Value::Object(new_turn));
    if turns.len() > CHAT_KEEP {
        let drop_n = turns.len() - CHAT_KEEP;
        turns.drain(..drop_n);
    }
    let out = json!({
        "schema_version": 1,
        "meeting_id": meeting_id,
        "turns": turns,
    });
    fs_compat::write_atomic(&path, &json_pretty_1(&out))
        .map_err(|e| AskError::Io(e.to_string()))
}

pub fn cite_label(title: &str, where_str: &str) -> String {
    let raw = if title.is_empty() { "제목 없음" } else { title };
    let clean = py_collapse_ws(raw).replace('[', "(").replace(']', ")");
    format!("[{clean} {where_str}]")
}

pub fn auto_words() -> DocWords {
    DocWords::korean()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp_dir(tag: &str) -> PathBuf {
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let d = std::env::temp_dir().join(format!("tractus_ask_{tag}_{ns}"));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn parse_request_and_trim_history_match_python() {
        assert_eq!(
            parse_request(r#"{"question": " 예산은? ", "history": []}"#).unwrap(),
            ("예산은?".to_string(), vec![])
        );
        assert_eq!(
            parse_request("예산은 얼마야?\n").unwrap(),
            ("예산은 얼마야?".to_string(), vec![])
        );
        for bad in [
            r#"{"question": ""}"#,
            "   ",
            r#"{"question": "q", "history": [{"role": "system", "content": "x"}]}"#,
            "{oops",
        ] {
            assert!(parse_request(bad).is_err(), "{bad}");
        }
        let too_long = format!("{{\"question\": \"{}\"}}", "가".repeat(2001));
        assert!(matches!(
            parse_request(&too_long),
            Err(AskError::TooLongQuestion { len: 2001, max: 2000 })
        ));

        let turns: Vec<Value> = (0..10)
            .map(|i| {
                json!({
                    "role": if i % 2 == 0 { "user" } else { "assistant" },
                    "content": format!("m{i}")
                })
            })
            .collect();
        let trimmed = trim_history(&Value::Array(turns)).unwrap();
        let contents: Vec<&str> = trimmed.iter().map(|t| t.content.as_str()).collect();
        assert_eq!(contents, ["m4", "m5", "m6", "m7", "m8", "m9"]);

        let long_hist = json!([
            {"role": "user", "content": "가".repeat(7000)},
            {"role": "assistant", "content": "나".repeat(7000)},
        ]);
        let trimmed_long = trim_history(&long_hist).unwrap();
        assert_eq!(trimmed_long.len(), 1);
        assert!(trimmed_long[0].content.starts_with('나'));
    }

    #[test]
    fn is_recap_distinguishes_recap_from_search_queries() {
        for q in [
            "지난주 결정사항 정리해 줘",
            "내가 해야 할 일을 모아 줘",
            "이번 달 회의 요약해 줘",
            "모든 노트의 할 일을 담당자별로",
            "우리가 뭘 결정했지?",
            "What did we decide?",
            "list my action items",
            "summarize last week's meetings",
            "decisions across all notes",
        ] {
            assert!(is_recap(q, false), "expected recap: {q}");
        }
        for q in [
            "GPU 서버 구매 결정은 회의마다 어떻게 바뀌었어?",
            "모바일 regression test 담당자는 누구야?",
            "아직 정하지 못한 것은?",
            "회의 할 일정은?",
            "요약해 줘",
            "what did Minho say about the budget?",
        ] {
            assert!(!is_recap(q, false), "expected search: {q}");
        }
        assert!(!is_recap("결정사항은?", false));
        assert!(is_recap("결정사항은?", true));
    }

    #[test]
    fn finalize_handles_meeting_global_pileup_and_memo() {
        let budget = "01KWZKT9M0T5YFCND21XGZFT8G";
        let search = "01M0C67Y40RMV2S860E7CD9PGX";
        let sources = vec![
            json!({"meeting_id": budget, "segment_id": "s0008", "start": 116.2}),
            json!({"meeting_id": budget, "segment_id": "s0012", "start": 176.6}),
            json!({"meeting_id": budget, "segment_id": "m0001", "start": 0.0, "line": 1, "source": "memo"}),
        ];
        let (ans, cites) = finalize(
            "GPU 구매는 보류했다 [s0008]. 예산은 5억 [s0012, s0099]. 메모 [m0001]. 없는 [s0777].",
            &sources,
            "meeting",
        );
        assert_eq!(ans, "GPU 구매는 보류했다 [s0008]. 예산은 5억 [s0012]. 메모 [m0001]. 없는.");
        assert_eq!(cites.len(), 3);
        assert_eq!(cites[2]["source"], "memo");
        assert_eq!(cites[2]["line"], 1);

        // 전역 몰린 인용 제거 (노트 4개 이상, 절반 초과 동시 인용)
        let global_sources = vec![
            json!({"meeting_id": budget, "segment_id": "s0002", "start": 1.0}),
            json!({"meeting_id": search, "segment_id": "s0002", "start": 1.0}),
            json!({"meeting_id": "01M1JFX480KZE86SXAN94C6Y0E", "segment_id": "s0002", "start": 1.0}),
            json!({"meeting_id": "01M2PZ6MR0KZ0R3C1T2RHWN1E4", "segment_id": "s0008", "start": 1.0}),
        ];
        let (g_ans, g_cites) = finalize(
            &format!("모두 밀렸다 [{budget}#s0002][{search}#s0002][01M1JFX480KZE86SXAN94C6Y0E#s0002]. 보류 [01M2PZ6MR0KZ0R3C1T2RHWN1E4#s0008]."),
            &global_sources,
            "global",
        );
        assert_eq!(g_ans, "모두 밀렸다. 보류 [01M2PZ6MR0KZ0R3C1T2RHWN1E4#s0008].");
        assert_eq!(g_cites.len(), 1);
    }

    #[test]
    fn save_chat_appends_caps_at_50_and_protects_corrupt() {
        let dir = tmp_dir("chat");
        for i in 0..55 {
            save_chat(
                &dir,
                "MID",
                &json!({"question": format!("q{i}"), "answer": "a", "citations": [], "provider": "upstage", "model": "m"}),
                Some("2026-12-04T12:00:00+09:00"),
            )
            .unwrap();
        }
        let saved: Value = serde_json::from_str(&fs::read_to_string(dir.join(CHAT_FILE)).unwrap()).unwrap();
        assert_eq!(saved["turns"].as_array().unwrap().len(), 50);
        assert_eq!(saved["turns"][0]["question"], "q5");
        assert_eq!(saved["turns"][49]["created_at"], "2026-12-04T12:00:00+09:00");

        let bad_dir = tmp_dir("chat_bad");
        fs::write(bad_dir.join(CHAT_FILE), r#"{"schema_version":2,"turns":[]}"#).unwrap();
        assert!(matches!(
            save_chat(&bad_dir, "MID", &json!({"question": "q"}), None),
            Err(AskError::BadChatFile(_))
        ));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&bad_dir);
    }

    #[test]
    fn cite_label_matches_mcp_format() {
        assert_eq!(
            cite_label("  주간 [테스트]  회의 ", "00:05:31"),
            "[주간 (테스트) 회의 00:05:31]"
        );
        assert_eq!(cite_label("", "1번째 줄"), "[제목 없음 1번째 줄]");
    }
}
