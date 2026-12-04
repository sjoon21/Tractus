//! 회의록 생성·근거 대조·렌더링·사용자 편집 (`src/tractus/minutes.py` 1:1 순수 Rust 이식).

use crate::fs_compat;
use crate::itn::korean_numbers;
use crate::prompts::{ai_prompt, load as load_prompt, prompt_hash12};
use crate::pytext::{is_py_space, is_unicode_digit, py_collapse_ws, py_strip};
use crate::store::{json_pretty_1, memo_lines, seg_text, StoreError};
use crate::summary_io::{
    build_prompt, check_ids_list, deserialize_segment_ids, is_not_owner, known_ids, minutes_para,
    minutes_topic_title, minutes_when, minutes_who, render_generic_md, suggested_only,
    summary_paths, SummaryWords, MINUTES_KEY, SCHEMA_VERSION_V2,
};
use chrono::{Local, SecondsFormat};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

pub const KEY: &str = MINUTES_KEY;

pub fn system_prompt(lang_en: bool) -> String {
    let blocks = load_prompt("minutes");
    ai_prompt(&blocks["system"], &blocks["lang"], lang_en)
}

pub fn prompt_hash(lang_en: bool) -> String {
    prompt_hash12(&system_prompt(lang_en))
}

fn confirmed_speaker(transcript: &Value, label: Option<&str>) -> Option<String> {
    let label = label.filter(|s| !s.is_empty())?;
    transcript
        .get("speakers")
        .and_then(|sp| sp.get(label))
        .and_then(|info| info.get("name"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn push_unique(out: &mut Vec<String>, seen: &mut HashSet<String>, s: String) {
    if !s.is_empty() && seen.insert(s.clone()) {
        out.push(s);
    }
}

/// `minutes.build_input`: 대화 내용(+ 메모) + 확인된 참석자 이름 + 용어 표기 기준.
pub fn build_input(transcript: &Value, glossary: &[String]) -> String {
    let body = build_prompt(transcript);
    let segs = transcript
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut names = Vec::new();
    let mut seen_names = HashSet::new();
    for s in segs {
        if let Some(n) = confirmed_speaker(transcript, s.get("speaker").and_then(Value::as_str)) {
            push_unique(&mut names, &mut seen_names, n);
        }
    }

    let mut terms = Vec::new();
    let mut seen_terms = HashSet::new();
    if let Some(hotwords) = transcript
        .get("asr")
        .and_then(|a| a.get("hotwords"))
        .and_then(Value::as_array)
    {
        for hw in hotwords {
            if let Some(s) = hw.as_str() {
                push_unique(&mut terms, &mut seen_terms, py_strip(s).to_string());
            }
        }
    }
    for g in glossary {
        push_unique(&mut terms, &mut seen_terms, py_strip(g).to_string());
    }
    terms.truncate(50);

    let mut extra = Vec::new();
    if !names.is_empty() {
        extra.push(format!("참석자 (사용자가 확인한 이름): {}", names.join(", ")));
    }
    if !terms.is_empty() {
        extra.push(format!("용어 표기 기준 (자주 쓰는 단어): {}", terms.join(", ")));
    }
    if extra.is_empty() {
        body
    } else {
        format!("{body}\n\n{}", extra.join("\n"))
    }
}

pub fn minutes_schema() -> Value {
    json!({
        "$defs": {
            "Action": {
                "additionalProperties": false,
                "properties": {
                    "text": {"description": "할 일", "title": "Text", "type": "string"},
                    "segment_ids": {"items": {"type": "string"}, "title": "Segment Ids", "type": "array"},
                    "team": {"anyOf": [{"type": "string"}, {"type": "null"}], "description": "담당 팀. 대화에서 말한 경우에만, 아니면 null", "title": "Team"},
                    "owner": {"anyOf": [{"type": "string"}, {"type": "null"}], "description": "담당자 이름. 이름이 나온 경우에만, 아니면 null", "title": "Owner"},
                    "due": {"anyOf": [{"type": "string"}, {"type": "null"}], "description": "기한. 말한 경우에만, 아니면 null", "title": "Due"},
                    "note": {"anyOf": [{"type": "string"}, {"type": "null"}], "description": "짧은 비고. 없으면 null", "title": "Note"}
                },
                "required": ["text", "segment_ids", "team", "owner", "due", "note"],
                "title": "Action",
                "type": "object"
            },
            "Detail": {
                "additionalProperties": false,
                "properties": {
                    "text": {"title": "Text", "type": "string"},
                    "segment_ids": {"items": {"type": "string"}, "title": "Segment Ids", "type": "array"},
                    "children": {"description": "한 단계 아래 세부. 없으면 빈 목록", "items": {"$ref": "#/$defs/Line"}, "title": "Children", "type": "array"}
                },
                "required": ["text", "segment_ids", "children"],
                "title": "Detail",
                "type": "object"
            },
            "Line": {
                "additionalProperties": false,
                "properties": {
                    "text": {"description": "한 줄 (개조식)", "title": "Text", "type": "string"},
                    "segment_ids": {"description": "근거가 되는 입력 줄 ID들 (s0012, m0001)", "items": {"type": "string"}, "title": "Segment Ids", "type": "array"}
                },
                "required": ["text", "segment_ids"],
                "title": "Line",
                "type": "object"
            },
            "Point": {
                "additionalProperties": false,
                "properties": {
                    "label": {"description": "짧은 이름표 (예: 기술적 이슈)", "title": "Label", "type": "string"},
                    "details": {"items": {"$ref": "#/$defs/Detail"}, "title": "Details", "type": "array"}
                },
                "required": ["label", "details"],
                "title": "Point",
                "type": "object"
            },
            "Topic": {
                "additionalProperties": false,
                "properties": {
                    "title": {"description": "안건 이름", "title": "Title", "type": "string"},
                    "open": {"description": "정하지 못하고 넘어간 안건이면 true", "title": "Open", "type": "boolean"},
                    "background": {"description": "이 안건이 나온 배경·지금 상황. 서술식 1~2문장, 없으면 빈 목록", "items": {"$ref": "#/$defs/Line"}, "title": "Background", "type": "array"},
                    "discussed": {"items": {"$ref": "#/$defs/Line"}, "title": "Discussed", "type": "array"},
                    "agreed": {"items": {"$ref": "#/$defs/Line"}, "title": "Agreed", "type": "array"},
                    "points": {"items": {"$ref": "#/$defs/Point"}, "title": "Points", "type": "array"},
                    "approach": {"description": "결론 방향 한 단락. 0개 또는 1개", "items": {"$ref": "#/$defs/Line"}, "title": "Approach", "type": "array"}
                },
                "required": ["title", "open", "background", "discussed", "agreed", "points", "approach"],
                "title": "Topic",
                "type": "object"
            }
        },
        "additionalProperties": false,
        "properties": {
            "agenda": {"description": "다룬 안건 한 줄", "title": "Agenda", "type": "string"},
            "summary": {"description": "회의 개요. 서술식 2~4문장, 문장 하나가 한 줄", "items": {"$ref": "#/$defs/Line"}, "title": "Summary", "type": "array"},
            "topics": {"items": {"$ref": "#/$defs/Topic"}, "title": "Topics", "type": "array"},
            "actions": {"items": {"$ref": "#/$defs/Action"}, "title": "Actions", "type": "array"},
            "next_meeting": {"description": "다음에 볼 날. 말했을 때만 0개 또는 1개", "items": {"$ref": "#/$defs/Line"}, "title": "Next Meeting", "type": "array"}
        },
        "required": ["agenda", "summary", "topics", "actions", "next_meeting"],
        "title": "Minutes",
        "type": "object"
    })
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawLine {
    text: String,
    #[serde(deserialize_with = "deserialize_segment_ids")]
    segment_ids: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawDetail {
    text: String,
    #[serde(deserialize_with = "deserialize_segment_ids")]
    segment_ids: Vec<String>,
    children: Vec<RawLine>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawPoint {
    label: String,
    details: Vec<RawDetail>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawTopic {
    title: String,
    open: bool,
    background: Vec<RawLine>,
    discussed: Vec<RawLine>,
    agreed: Vec<RawLine>,
    points: Vec<RawPoint>,
    approach: Vec<RawLine>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawAction {
    text: String,
    #[serde(deserialize_with = "deserialize_segment_ids")]
    segment_ids: Vec<String>,
    team: Option<String>,
    owner: Option<String>,
    due: Option<String>,
    note: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawMinutes {
    agenda: String,
    summary: Vec<RawLine>,
    topics: Vec<RawTopic>,
    actions: Vec<RawAction>,
    next_meeting: Vec<RawLine>,
}

fn contains_auto_label(s: &str) -> bool {
    for prefix in ["참석자", "화자"] {
        let mut search = s;
        while let Some(pos) = search.find(prefix) {
            let after = &search[pos + prefix.len()..];
            let trimmed = after.trim_start_matches(is_py_space);
            if trimmed.chars().next().is_some_and(is_unicode_digit) {
                return true;
            }
            search = after;
        }
    }
    false
}

pub fn check(m_val: &Value, transcript: &Value) -> Result<(), String> {
    let m: RawMinutes =
        serde_json::from_value(m_val.clone()).map_err(|e| format!("Invalid Minutes: {e}"))?;
    let known = known_ids(transcript);
    let mut lines: Vec<(&str, &[String])> = Vec::new();
    for x in &m.summary {
        lines.push((x.text.as_str(), &x.segment_ids));
    }
    for tp in &m.topics {
        for x in tp
            .background
            .iter()
            .chain(tp.discussed.iter())
            .chain(tp.agreed.iter())
            .chain(tp.approach.iter())
        {
            lines.push((x.text.as_str(), &x.segment_ids));
        }
        for p in &tp.points {
            for d in &p.details {
                lines.push((d.text.as_str(), &d.segment_ids));
                for c in &d.children {
                    lines.push((c.text.as_str(), &c.segment_ids));
                }
            }
        }
    }
    for a in &m.actions {
        lines.push((a.text.as_str(), &a.segment_ids));
    }
    for n in &m.next_meeting {
        lines.push((n.text.as_str(), &n.segment_ids));
    }
    check_ids_list(&known, lines.iter().copied())?;
    if m.topics.is_empty() {
        return Err("안건(topics)이 비어 있습니다".to_string());
    }
    let auto: Vec<&str> = lines
        .iter()
        .filter(|(txt, _)| contains_auto_label(txt))
        .map(|(txt, _)| *txt)
        .take(5)
        .collect();
    if !auto.is_empty() {
        return Err(format!("자동 이름(참석자 N)을 쓴 줄 (주어 없이 쓴다): {auto:?}"));
    }
    Ok(())
}

pub fn parse_and_check(raw_json: &str, transcript: &Value) -> Result<Value, String> {
    let parsed: RawMinutes =
        serde_json::from_str(raw_json).map_err(|e| format!("Validation error: {e}"))?;
    let val = serde_json::to_value(&parsed).map_err(|e| e.to_string())?;
    check(&val, transcript)?;
    Ok(val)
}

// ── 근거 대조 (결정적) ─────────────────────────────────────────────────

fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if is_py_space(c) || c == ',' {
            continue;
        }
        for lc in c.to_lowercase() {
            out.push(lc);
        }
    }
    out
}

fn flat(s: &str) -> String {
    py_collapse_ws(s)
}

fn flat_opt(s: Option<&str>) -> Option<String> {
    let f = flat(s.unwrap_or(""));
    (!f.is_empty()).then_some(f)
}

fn split_name_team(owner: &str) -> Option<(String, String)> {
    let without_end = owner.strip_suffix(')')?;
    let (before, inside) = without_end.rsplit_once('(')?;
    if inside.is_empty() || inside.contains('(') || inside.contains(')') {
        return None;
    }
    let name = before.trim_end_matches(is_py_space);
    if name.is_empty() {
        return None;
    }
    Some((py_strip(name).to_string(), py_strip(inside).to_string()))
}

fn texts_for(transcript: &Value, ids: &[String]) -> String {
    let segs = transcript
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut seg_map = std::collections::HashMap::with_capacity(segs.len());
    for s in segs {
        if let Some(id) = s.get("id").and_then(Value::as_str) {
            seg_map.insert(id, seg_text(s));
        }
    }
    let memos = memo_lines(transcript);
    let mut memo_map = std::collections::HashMap::with_capacity(memos.len());
    for m in &memos {
        if let Some(id) = m.get("id").and_then(Value::as_str) {
            let txt = m.get("text").and_then(Value::as_str).unwrap_or("");
            memo_map.insert(id, txt);
        }
    }
    ids.iter()
        .map(|id| {
            if let Some(s) = seg_map.get(id.as_str()) {
                s.as_str()
            } else {
                memo_map.get(id.as_str()).copied().unwrap_or("")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn speakers_for(transcript: &Value, ids: &[String]) -> Vec<String> {
    let segs = transcript
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut seg_map = std::collections::HashMap::with_capacity(segs.len());
    for s in segs {
        if let Some(id) = s.get("id").and_then(Value::as_str) {
            seg_map.insert(id, s.get("speaker").and_then(Value::as_str));
        }
    }
    ids.iter()
        .filter_map(|id| {
            seg_map
                .get(id.as_str())
                .and_then(|sp| confirmed_speaker(transcript, *sp))
        })
        .collect()
}

pub fn evidence(transcript: &Value, ids: &[String]) -> String {
    let mut parts = vec![texts_for(transcript, ids)];
    parts.extend(speakers_for(transcript, ids));
    parts.join(" ")
}

pub fn name_said(name: &str, transcript: &Value, ids: &[String]) -> bool {
    let w = norm(name);
    if w.is_empty() {
        return false;
    }
    let e = norm(&evidence(transcript, ids));
    if e.contains(&w) {
        return true;
    }
    let chars: Vec<char> = w.chars().collect();
    if chars.len() == 3 && chars.iter().all(|&c| ('\u{ac00}'..='\u{d7a3}').contains(&c)) {
        let given: String = chars[1..].iter().collect();
        if e.contains(&format!("{given}님")) || e.contains(&format!("{given}씨")) {
            let segs = transcript
                .get("segments")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let mut all = Vec::new();
            for s in segs {
                all.push(seg_text(s));
            }
            for s in segs {
                if let Some(n) =
                    confirmed_speaker(transcript, s.get("speaker").and_then(Value::as_str))
                {
                    all.push(n);
                }
            }
            return norm(&all.join(" ")).contains(&w);
        }
    }
    false
}

pub fn team_said(team: &str, transcript: &Value, ids: &[String]) -> bool {
    let w = norm(team);
    if w.is_empty() {
        return false;
    }
    if speakers_for(transcript, ids)
        .iter()
        .any(|n| norm(n).contains(&w))
    {
        return true;
    }
    let base = if w.ends_with('팀') && w.chars().count() >= 3 {
        w.strip_suffix('팀').unwrap_or(&w)
    } else {
        w.as_str()
    };
    let e = norm(&texts_for(transcript, ids));
    let mut candidates = Vec::with_capacity(3);
    candidates.push(w.clone());
    let cand_jjok = format!("{base}쪽");
    if !candidates.contains(&cand_jjok) {
        candidates.push(cand_jjok);
    }
    let cand_tim = format!("{base}팀");
    if !candidates.contains(&cand_tim) {
        candidates.push(cand_tim);
    }
    for prefix in ["저희", "우리"] {
        for x in &candidates {
            if e.contains(&format!("{prefix}{x}")) {
                return true;
            }
        }
    }
    false
}

pub fn due_said(due: &str, transcript: &Value, ids: &[String]) -> bool {
    let full = norm(due);
    let w = full.strip_suffix("까지").unwrap_or(&full);
    !w.is_empty() && norm(&texts_for(transcript, ids)).contains(w)
}

fn find_num_tokens(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if is_unicode_digit(chars[i]) {
            let mut tok = String::new();
            tok.push(chars[i]);
            i += 1;
            while i < chars.len() {
                if is_unicode_digit(chars[i]) {
                    tok.push(chars[i]);
                    i += 1;
                } else if (chars[i] == '.' || chars[i] == ':')
                    && i + 1 < chars.len()
                    && is_unicode_digit(chars[i + 1])
                {
                    tok.push(chars[i]);
                    tok.push(chars[i + 1]);
                    i += 2;
                } else {
                    break;
                }
            }
            out.push(tok);
        } else {
            i += 1;
        }
    }
    out
}

pub fn unverified_numbers(text: &str, ev: &str) -> Vec<String> {
    let itn_ev = norm(&korean_numbers(ev));
    let known: HashSet<String> = find_num_tokens(&itn_ev).into_iter().collect();
    let clean = text.replace(',', "");
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for n in find_num_tokens(&clean) {
        if !known.contains(&n) && seen.insert(n.clone()) {
            out.push(n);
        }
    }
    out
}

fn line_obj(text: &str, ids: &[String], transcript: &Value, also: &str) -> Value {
    let text = flat(text);
    let check_src = if also.is_empty() {
        text.clone()
    } else {
        format!("{text} {also}")
    };
    let nums = unverified_numbers(&check_src, &evidence(transcript, ids));
    let mut obj = serde_json::Map::new();
    obj.insert("text".to_string(), json!(text));
    obj.insert("segment_ids".to_string(), json!(ids));
    if !nums.is_empty() {
        obj.insert("unverified".to_string(), json!(nums));
    }
    Value::Object(obj)
}

pub fn clean_action(a_val: &Value, transcript: &Value) -> Value {
    let text = a_val.get("text").and_then(Value::as_str).unwrap_or("");
    let ids: Vec<String> = a_val
        .get("segment_ids")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(crate::summary_io::canon_id)
                .collect()
        })
        .unwrap_or_default();

    let mut owner = flat_opt(a_val.get("owner").and_then(Value::as_str));
    let mut from_name: Option<String> = None;
    if let Some(ref o) = owner {
        if let Some((n, tm)) = split_name_team(o) {
            owner = Some(n);
            from_name = Some(tm);
        }
    }
    let bad_suggested = suggested_only(Some(transcript));
    if let Some(ref o) = owner {
        if is_not_owner(o, &bad_suggested) || !name_said(o, transcript, &ids) {
            owner = None;
        }
    }
    let empty_set = HashSet::new();
    let team_raw = flat_opt(a_val.get("team").and_then(Value::as_str));
    let team = [team_raw, from_name].into_iter().flatten().find(|x| {
        !is_not_owner(x, &empty_set) && team_said(x, transcript, &ids)
    });
    if let (Some(ref o), Some(ref tm)) = (&owner, &team) {
        if norm(o) == norm(tm) {
            owner = None;
        }
    }
    let due = flat_opt(a_val.get("due").and_then(Value::as_str))
        .filter(|d| due_said(d, transcript, &ids));
    let note = flat_opt(a_val.get("note").and_then(Value::as_str));
    let mut out = line_obj(text, &ids, transcript, note.as_deref().unwrap_or(""));
    if let Some(obj) = out.as_object_mut() {
        obj.insert("team".to_string(), json!(team));
        obj.insert("owner".to_string(), json!(owner));
        obj.insert("due".to_string(), json!(due));
        obj.insert("note".to_string(), json!(note));
    }
    out
}

pub fn clean(m_val: &Value, transcript: &Value) -> Value {
    let m: RawMinutes = serde_json::from_value(m_val.clone()).unwrap_or(RawMinutes {
        agenda: String::new(),
        summary: Vec::new(),
        topics: Vec::new(),
        actions: Vec::new(),
        next_meeting: Vec::new(),
    });
    let summary: Vec<Value> = m
        .summary
        .iter()
        .take(4)
        .map(|x| line_obj(&x.text, &x.segment_ids, transcript, ""))
        .collect();
    let topics: Vec<Value> = m
        .topics
        .iter()
        .map(|tp| {
            let bg: Vec<Value> = tp
                .background
                .iter()
                .take(2)
                .map(|x| line_obj(&x.text, &x.segment_ids, transcript, ""))
                .collect();
            let discussed: Vec<Value> = tp
                .discussed
                .iter()
                .map(|x| line_obj(&x.text, &x.segment_ids, transcript, ""))
                .collect();
            let agreed: Vec<Value> = if tp.open && tp.agreed.is_empty() {
                Vec::new()
            } else {
                tp.agreed
                    .iter()
                    .map(|x| line_obj(&x.text, &x.segment_ids, transcript, ""))
                    .collect()
            };
            let points: Vec<Value> = tp
                .points
                .iter()
                .filter(|p| !p.details.is_empty())
                .map(|p| {
                    let details: Vec<Value> = p
                        .details
                        .iter()
                        .map(|d| {
                            let mut obj = line_obj(&d.text, &d.segment_ids, transcript, "");
                            let children: Vec<Value> = d
                                .children
                                .iter()
                                .map(|c| line_obj(&c.text, &c.segment_ids, transcript, ""))
                                .collect();
                            if let Some(map) = obj.as_object_mut() {
                                map.insert("children".to_string(), json!(children));
                            }
                            obj
                        })
                        .collect();
                    json!({
                        "label": flat(&p.label),
                        "details": details,
                    })
                })
                .collect();
            let approach: Vec<Value> = tp
                .approach
                .iter()
                .take(1)
                .map(|x| line_obj(&x.text, &x.segment_ids, transcript, ""))
                .collect();
            json!({
                "title": flat(&tp.title),
                "open": tp.open,
                "background": bg,
                "discussed": discussed,
                "agreed": agreed,
                "points": points,
                "approach": approach,
            })
        })
        .collect();

    let raw_actions = m_val
        .get("actions")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let actions: Vec<Value> = raw_actions
        .iter()
        .map(|a| clean_action(a, transcript))
        .collect();

    let next_meeting: Vec<Value> = m
        .next_meeting
        .iter()
        .take(1)
        .filter(|x| due_said(&x.text, transcript, &x.segment_ids))
        .map(|x| line_obj(&x.text, &x.segment_ids, transcript, ""))
        .collect();

    json!({
        "agenda": flat(&m.agenda),
        "summary": summary,
        "topics": topics,
        "actions": actions,
        "next_meeting": next_meeting,
    })
}

pub fn attendees(transcript: &Value, event: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    if let Some(arr) = event
        .and_then(|e| e.get("attendees"))
        .and_then(Value::as_array)
    {
        for a in arr {
            if let Some(s) = a.as_str() {
                push_unique(&mut out, &mut seen, s.to_string());
            }
        }
    }
    if let Some(segs) = transcript.get("segments").and_then(Value::as_array) {
        for s in segs {
            if let Some(n) =
                confirmed_speaker(transcript, s.get("speaker").and_then(Value::as_str))
            {
                push_unique(&mut out, &mut seen, n);
            }
        }
    }
    out
}

pub fn to_sections(minutes: &Value, words: &SummaryWords) -> Vec<Value> {
    fn item(x: &Value, owner: Option<&str>, due: Option<&str>) -> Value {
        json!({
            "text": x.get("text").and_then(Value::as_str).unwrap_or(""),
            "segment_ids": x.get("segment_ids").cloned().unwrap_or_else(|| json!([])),
            "owner": owner,
            "due": due,
        })
    }
    let mut secs = Vec::new();
    if let Some(topics) = minutes.get("topics").and_then(Value::as_array) {
        for tp in topics {
            let agreed = tp
                .get("agreed")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let discussed = tp
                .get("discussed")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let items: Vec<Value> = agreed
                .iter()
                .chain(discussed.iter())
                .map(|x| item(x, None, None))
                .collect();
            secs.push(json!({
                "heading": minutes_topic_title(tp, None, words),
                "style": "bullets",
                "items": items,
            }));
        }
    }
    let actions = minutes
        .get("actions")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if !actions.is_empty() {
        let items: Vec<Value> = actions
            .iter()
            .map(|a| {
                let owner = a
                    .get("owner")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        a.get("team")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                    });
                let due = a.get("due").and_then(Value::as_str).filter(|s| !s.is_empty());
                item(a, owner, due)
            })
            .collect();
        secs.push(json!({
            "heading": words.action_items,
            "style": "checklist",
            "items": items,
        }));
    }
    secs
}

pub fn short(data: &Value, transcript: &Value, words: &SummaryWords) -> String {
    let m = &data["minutes"];
    let title = data.get("title").and_then(Value::as_str).unwrap_or("");
    let when = minutes_when(transcript, "%m.%d");
    let head_title = if when.is_empty() {
        format!("[{}] {title}", words.minutes_name)
    } else {
        format!("[{}] {title} ({when})", words.minutes_name)
    };
    let mut out = vec![head_title, words.short_intro.clone(), String::new()];
    if let Some(people) = data.get("attendees").and_then(Value::as_array) {
        let names: Vec<&str> = people.iter().filter_map(Value::as_str).collect();
        if !names.is_empty() {
            out.push(format!("{}: {}", words.attendees_label, names.join(", ")));
            out.push(String::new());
        }
    }
    let mut agreed = Vec::new();
    if let Some(topics) = m.get("topics").and_then(Value::as_array) {
        for tp in topics {
            if let Some(arr) = tp.get("agreed").and_then(Value::as_array) {
                for x in arr {
                    if let Some(t) = x.get("text").and_then(Value::as_str) {
                        agreed.push(t);
                    }
                }
            }
        }
    }
    if !agreed.is_empty() {
        out.push(words.decided_heading.clone());
        for x in agreed {
            out.push(format!("- {x}"));
        }
        out.push(String::new());
    }
    let actions = m
        .get("actions")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if !actions.is_empty() {
        out.push(words.action_items.clone());
        for a in actions {
            let txt = a.get("text").and_then(Value::as_str).unwrap_or("");
            let who = minutes_who(a);
            let who_disp = if who.is_empty() {
                words.no_owner.as_str()
            } else {
                who.as_str()
            };
            let due_disp = a
                .get("due")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(words.due_unset.as_str());
            out.push(format!("- {txt} — {who_disp}, {due_disp}"));
        }
        out.push(String::new());
    }
    let mut pending = Vec::new();
    if let Some(topics) = m.get("topics").and_then(Value::as_array) {
        for tp in topics {
            if tp.get("open").and_then(Value::as_bool) == Some(true) {
                if let Some(t) = tp.get("title").and_then(Value::as_str) {
                    pending.push(t);
                }
            }
        }
    }
    if !pending.is_empty() {
        out.push(words.pending_heading.clone());
        for x in pending {
            out.push(format!("- {x}"));
        }
        out.push(String::new());
    }
    if let Some(first) = m
        .get("next_meeting")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
    {
        let txt = first.get("text").and_then(Value::as_str).unwrap_or("");
        out.push(format!("{}: {txt}", words.next_meeting_label));
    }
    let joined = out.join("\n");
    format!("{}\n", joined.trim_end_matches('\n'))
}

pub fn show(data: Option<&Value>, transcript: &Value, words: &SummaryWords) -> Value {
    let Some(data) = data else {
        return json!({"minutes": Value::Null});
    };
    if data.get("kind").and_then(Value::as_str) != Some(KEY) {
        return json!({"minutes": Value::Null});
    }
    json!({
        "minutes": data["minutes"],
        "attendees": data.get("attendees").and_then(Value::as_array).cloned().unwrap_or_default(),
        "title": data["title"],
        "generated_at": data.get("generated_at").cloned().unwrap_or(Value::Null),
        "edited_at": data.get("edited_at").cloned().unwrap_or(Value::Null),
        "markdown": crate::summary_io::render_minutes_markdown(data, transcript, words),
        "short": short(data, transcript, words),
    })
}

fn save_minutes_files(
    dir: &Path,
    data: &Value,
    transcript: &Value,
    words: &SummaryWords,
) -> Result<(), StoreError> {
    let (jp, mp) = summary_paths(dir, KEY)?;
    if let Some(parent) = jp.parent() {
        fs::create_dir_all(parent)?;
    }
    fs_compat::write_atomic(&mp, &render_generic_md(data, transcript, words))?;
    fs_compat::write_atomic(&jp, &json_pretty_1(data))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn write(
    dir: &Path,
    transcript: &Value,
    minutes: &Value,
    people: &[String],
    provider: &str,
    model: &str,
    generated_at: Option<&str>,
    words: &SummaryWords,
    lang_en: bool,
) -> Result<String, StoreError> {
    let ts = generated_at
        .map(String::from)
        .unwrap_or_else(|| Local::now().to_rfc3339_opts(SecondsFormat::Secs, false));
    let summary_arr = minutes
        .get("summary")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let para = minutes_para(summary_arr);
    let overview = if para.is_empty() {
        minutes
            .get("agenda")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    } else {
        para
    };
    let data = json!({
        "schema_version": SCHEMA_VERSION_V2,
        "meeting_id": transcript.get("meeting_id").cloned().unwrap_or(json!("")),
        "template": KEY,
        "template_name": words.minutes_name,
        "kind": KEY,
        "prompt_hash": prompt_hash(lang_en),
        "provider": provider,
        "model": model,
        "generated_at": ts,
        "title": transcript.get("title").and_then(Value::as_str).unwrap_or(""),
        "overview": overview,
        "minutes": minutes,
        "attendees": people,
        "edited_at": Value::Null,
        "sections": to_sections(minutes, words),
    });
    save_minutes_files(dir, &data, transcript, words)?;
    Ok(KEY.to_string())
}

// ── 회의록 칸 고치기 ─────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MinutesEditError {
    NoMinutes,
    BadEdit,
    Io(String),
}

impl From<StoreError> for MinutesEditError {
    fn from(e: StoreError) -> Self {
        Self::Io(e.to_string())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SLine {
    text: String,
    segment_ids: Vec<String>,
    #[serde(default)]
    #[allow(dead_code)]
    unverified: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SDetail {
    text: String,
    segment_ids: Vec<String>,
    #[serde(default)]
    #[allow(dead_code)]
    unverified: Vec<String>,
    #[serde(default)]
    children: Vec<SLine>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SPoint {
    label: String,
    details: Vec<SDetail>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct STopic {
    title: String,
    open: bool,
    #[serde(default)]
    background: Vec<SLine>,
    discussed: Vec<SLine>,
    agreed: Vec<SLine>,
    points: Vec<SPoint>,
    approach: Vec<SLine>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SAction {
    text: String,
    segment_ids: Vec<String>,
    #[serde(default)]
    #[allow(dead_code)]
    unverified: Vec<String>,
    #[serde(default)]
    team: Option<String>,
    #[serde(default)]
    owner: Option<String>,
    #[serde(default)]
    due: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SMinutes {
    agenda: String,
    #[serde(default)]
    summary: Vec<SLine>,
    topics: Vec<STopic>,
    actions: Vec<SAction>,
    #[serde(default)]
    next_meeting: Vec<SLine>,
}

fn edit_line(
    text: &str,
    ids: &[String],
    known: &HashSet<String>,
    transcript: &Value,
) -> Result<Option<Value>, MinutesEditError> {
    let text = flat(text);
    if text.is_empty() {
        return Ok(None);
    }
    if ids.iter().any(|id| !known.contains(id)) {
        return Err(MinutesEditError::BadEdit);
    }
    let nums = unverified_numbers(&text, &evidence(transcript, ids));
    let mut obj = serde_json::Map::new();
    obj.insert("text".to_string(), json!(text));
    obj.insert("segment_ids".to_string(), json!(ids));
    if !nums.is_empty() {
        obj.insert("unverified".to_string(), json!(nums));
    }
    Ok(Some(Value::Object(obj)))
}

fn keep_lines(
    lines: &[SLine],
    known: &HashSet<String>,
    transcript: &Value,
) -> Result<Vec<Value>, MinutesEditError> {
    let mut out = Vec::new();
    for x in lines {
        if let Some(v) = edit_line(&x.text, &x.segment_ids, known, transcript)? {
            out.push(v);
        }
    }
    Ok(out)
}

pub fn edited(raw: &Value, transcript: &Value) -> Result<Value, MinutesEditError> {
    let m: SMinutes =
        serde_json::from_value(raw.clone()).map_err(|_| MinutesEditError::BadEdit)?;
    let known = known_ids(transcript);
    let summary: Vec<Value> = keep_lines(&m.summary, &known, transcript)?
        .into_iter()
        .take(4)
        .collect();
    let mut topics = Vec::new();
    for tp in &m.topics {
        let mut points = Vec::new();
        for p in &tp.points {
            let mut details = Vec::new();
            for d in &p.details {
                if let Some(mut y) = edit_line(&d.text, &d.segment_ids, &known, transcript)? {
                    let ch = keep_lines(&d.children, &known, transcript)?;
                    if let Some(obj) = y.as_object_mut() {
                        obj.insert("children".to_string(), json!(ch));
                    }
                    details.push(y);
                }
            }
            if !details.is_empty() {
                points.push(json!({
                    "label": flat(&p.label),
                    "details": details,
                }));
            }
        }
        let title = flat(&tp.title);
        if !title.is_empty() {
            let bg: Vec<Value> = keep_lines(&tp.background, &known, transcript)?
                .into_iter()
                .take(2)
                .collect();
            let approach: Vec<Value> = keep_lines(&tp.approach, &known, transcript)?
                .into_iter()
                .take(1)
                .collect();
            topics.push(json!({
                "title": title,
                "open": tp.open,
                "background": bg,
                "discussed": keep_lines(&tp.discussed, &known, transcript)?,
                "agreed": keep_lines(&tp.agreed, &known, transcript)?,
                "points": points,
                "approach": approach,
            }));
        }
    }
    let mut actions = Vec::new();
    for a in &m.actions {
        if let Some(mut y) = edit_line(&a.text, &a.segment_ids, &known, transcript)? {
            if let Some(obj) = y.as_object_mut() {
                obj.insert("team".to_string(), json!(flat_opt(a.team.as_deref())));
                obj.insert("owner".to_string(), json!(flat_opt(a.owner.as_deref())));
                obj.insert("due".to_string(), json!(flat_opt(a.due.as_deref())));
                obj.insert("note".to_string(), json!(flat_opt(a.note.as_deref())));
            }
            actions.push(y);
        }
    }
    let next_meeting: Vec<Value> = keep_lines(&m.next_meeting, &known, transcript)?
        .into_iter()
        .take(1)
        .collect();
    Ok(json!({
        "agenda": flat(&m.agenda),
        "summary": summary,
        "topics": topics,
        "actions": actions,
        "next_meeting": next_meeting,
    }))
}

pub fn save_edit(
    dir: &Path,
    transcript: &Value,
    raw: &Value,
    edited_at: Option<&str>,
    words: &SummaryWords,
) -> Result<Value, MinutesEditError> {
    let old = crate::summary_io::read_summary_data(dir, KEY).ok_or(MinutesEditError::NoMinutes)?;
    if old.get("kind").and_then(Value::as_str) != Some(KEY) {
        return Err(MinutesEditError::NoMinutes);
    }
    let m = edited(raw, transcript)?;
    let ts = edited_at
        .map(String::from)
        .unwrap_or_else(|| Local::now().to_rfc3339_opts(SecondsFormat::Secs, false));
    let summary_arr = m
        .get("summary")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let para = minutes_para(summary_arr);
    let overview = if para.is_empty() {
        m.get("agenda").and_then(Value::as_str).unwrap_or("").to_string()
    } else {
        para
    };
    let mut updated = old.as_object().cloned().unwrap_or_default();
    updated.insert("minutes".to_string(), m.clone());
    updated.insert("overview".to_string(), json!(overview));
    updated.insert("sections".to_string(), json!(to_sections(&m, words)));
    updated.insert("edited_at".to_string(), json!(ts));
    let val = Value::Object(updated);
    save_minutes_files(dir, &val, transcript, words)?;
    Ok(show(Some(&val), transcript, words))
}
