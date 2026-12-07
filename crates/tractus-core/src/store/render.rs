//! 시각 포맷(`hms`, `stamp`, `vtt_time`) 및 VTT / Markdown 렌더링.

use super::{is_memo, is_recorded, memo_lines, seg_text, speaker_display, DocWords};
use crate::pytext::py_collapse_ws;
use serde_json::Value;

pub fn hms(sec: f64) -> String {
    let total = (sec as i64).max(0) as u64;
    format!(
        "{:02}:{:02}:{:02}",
        total / 3600,
        (total % 3600) / 60,
        total % 60
    )
}

/// 세그먼트(또는 근거·인용)의 위치 표기: 메모 줄 `메모 n번째 줄` / `n번째 줄`, 일반 세그먼트 `HH:MM:SS` (`store.py::stamp`).
pub fn stamp(s: &Value) -> String {
    let line = s.get("line").and_then(Value::as_i64).filter(|&n| n != 0);
    if s.get("source").and_then(Value::as_str) == Some("memo") {
        if let Some(n) = line {
            return format!("메모 {n}번째 줄"); // i18n-ok: 앱이 검색 결과·MCP 출력에서 읽는다
        }
    }
    if let Some(n) = line {
        return format!("{n}번째 줄"); // i18n-ok: 앱이 검색 결과·MCP 출력에서 읽는다
    }
    let start = s.get("start").and_then(Value::as_f64).unwrap_or(0.0);
    hms(start)
}


pub fn vtt_time(sec: f64) -> String {
    let ms = (sec * 1000.0).round_ties_even().max(0.0) as u64;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        (ms / 60_000) % 60,
        (ms / 1000) % 60,
        ms % 1000
    )
}

pub fn render_vtt(t: &Value, words: &DocWords) -> String {
    let segs = t
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut cues = Vec::new();
    for s in segs {
        let txt = seg_text(s);
        if txt.is_empty() {
            continue;
        }
        let id = s.get("id").and_then(Value::as_str).unwrap_or("");
        let start = s.get("start").and_then(Value::as_f64).unwrap_or(0.0);
        let end = s.get("end").and_then(Value::as_f64).unwrap_or(0.0);
        let voice = match speaker_display(t, s.get("speaker").and_then(Value::as_str), &words.speaker)
        {
            Some(name) => {
                let stripped: String = name
                    .chars()
                    .filter(|&c| !matches!(c, '<' | '>' | '&'))
                    .collect();
                format!("<v {}>", py_collapse_ws(&stripped))
            }
            None => String::new(),
        };
        let body = txt.replace("-->", "→");
        cues.push(format!("{id}\n{} --> {}\n{voice}{body}", vtt_time(start), vtt_time(end)));
    }
    if cues.is_empty() {
        "WEBVTT\n\n\n".to_string()
    } else {
        format!("WEBVTT\n\n{}\n", cues.join("\n\n"))
    }
}

fn is_yaml_bool_word(s: &str) -> bool {
    matches!(
        s.to_ascii_lowercase().as_str(),
        "y" | "n" | "yes" | "no" | "true" | "false" | "on" | "off" | "null" | "~" | "=" | "<<"
    )
}

fn is_yaml_num_or_date(s: &str) -> bool {
    // 0[xob][0-9a-f_]+
    let lower = s.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix("0x")
        .or_else(|| lower.strip_prefix("0o"))
        .or_else(|| lower.strip_prefix("0b"))
    {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_hexdigit() || c == '_') {
            return true;
        }
    }
    // \d{4}-\d\d?-\d\d?
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() == 3
        && parts[0].len() == 4
        && parts[0].chars().all(|c| c.is_ascii_digit())
        && (1..=2).contains(&parts[1].len())
        && parts[1].chars().all(|c| c.is_ascii_digit())
        && (1..=2).contains(&parts[2].len())
        && parts[2].chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    // [-+]?[\d_]*\.?[\d_]*(?:e[-+]?\d+)?
    let mut b = lower.as_str();
    if let Some(r) = b.strip_prefix('+').or_else(|| b.strip_prefix('-')) {
        b = r;
    }
    let (mantissa, exp_part) = match b.split_once('e') {
        Some((m, e)) => (m, Some(e)),
        None => (b, None),
    };
    let dot_parts: Vec<&str> = mantissa.split('.').collect();
    if dot_parts.len() <= 2
        && dot_parts
            .iter()
            .all(|p| p.chars().all(|c| c.is_ascii_digit() || c == '_'))
    {
        let exp_ok = match exp_part {
            None => true,
            Some(e) => {
                let digits = e
                    .strip_prefix('+')
                    .or_else(|| e.strip_prefix('-'))
                    .unwrap_or(e);
                !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
            }
        };
        if exp_ok {
            return true;
        }
    }
    false
}

pub fn yaml_scalar(s: &str) -> String {
    let has_special = s.chars().any(|c| {
        matches!(
            c,
            ':' | '#'
                | '['
                | ']'
                | '{'
                | '}'
                | ','
                | '&'
                | '*'
                | '!'
                | '|'
                | '>'
                | '\''
                | '"'
                | '%'
                | '@'
                | '`'
        )
    });
    let starts_ws = s.chars().next().is_some_and(crate::pytext::is_py_space);
    let ends_ws = s.chars().next_back().is_some_and(crate::pytext::is_py_space);
    let starts_dash_q = s.starts_with('-') || s.starts_with('?');
    let risky = s.is_empty()
        || has_special
        || starts_ws
        || ends_ws
        || starts_dash_q
        || is_yaml_bool_word(s)
        || is_yaml_num_or_date(s);
    if risky {
        serde_json::to_string(s).unwrap_or_else(|_| format!("\"{s}\""))
    } else {
        s.to_string()
    }
}

pub fn meta_lines(t: &Value, folder: Option<&str>) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(arr) = t.get("tags").and_then(Value::as_array) {
        let tags: Vec<String> = arr
            .iter()
            .filter_map(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(yaml_scalar)
            .collect();
        if !tags.is_empty() {
            lines.push(format!("tags: [{}]", tags.join(", ")));
        }
    }
    if t.get("favorite").and_then(Value::as_bool) == Some(true) {
        lines.push("favorite: true".to_string());
    }
    if let Some(f) = folder {
        if !f.is_empty() {
            lines.push(format!("folder: {}", yaml_scalar(f)));
        }
    }
    lines
}

pub fn markdown_head(t: &Value, folder: Option<&str>, words: &DocWords) -> Vec<String> {
    let mid = t.get("meeting_id").and_then(Value::as_str).unwrap_or("");
    let title = t.get("title").and_then(Value::as_str).unwrap_or("");
    let created = t.get("created_at").and_then(Value::as_str).unwrap_or("");

    let mut out = vec![
        "---".to_string(),
        format!("meeting_id: {mid}"),
        format!("title: {}", yaml_scalar(title)),
        format!("created_at: {created}"),
    ];
    if is_memo(t) {
        out.push("kind: memo".to_string());
        out.extend(meta_lines(t, folder));
        out.push("---".to_string());
        out.push(String::new());
        out.push(format!("# {title}"));
        out.push(String::new());
        return out;
    }

    let dur = t
        .get("audio")
        .and_then(|a| a.get("duration_sec"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    out.push(format!("duration: {}", hms(dur)));
    if let Some(asr_model) = t
        .get("asr")
        .and_then(Value::as_object)
        .and_then(|a| a.get("model"))
        .and_then(Value::as_str)
    {
        out.push(format!("asr_model: {asr_model}"));
    }
    if is_recorded(t) {
        out.push("state: recorded".to_string());
    }
    out.extend(meta_lines(t, folder));
    out.push("---".to_string());
    out.push(String::new());
    out.push(format!("# {title}"));
    out.push(String::new());
    if is_recorded(t) {
        out.push(words.not_converted.clone());
        out.push(String::new());
    }
    out
}

pub fn mark_text(m: &Value, words: &DocWords) -> String {
    let label = if m.get("kind").and_then(Value::as_str) == Some("bookmark") {
        &words.bookmark
    } else {
        &words.memo
    };
    match m.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        Some(txt) => format!("({label}) {txt}"),
        None => format!("({label})"),
    }
}

pub fn mark_line(m: &Value, words: &DocWords) -> String {
    let t = m.get("t").and_then(Value::as_f64).unwrap_or(0.0);
    format!("[{}] {}", hms(t), mark_text(m, words))
}

pub fn markdown_body(t: &Value, memos: &[Value], words: &DocWords) -> Vec<String> {
    let segs = t
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if is_memo(t) {
        let mut out = Vec::new();
        for s in segs {
            let txt = seg_text(s);
            if !txt.is_empty() {
                if !out.is_empty() {
                    out.push(String::new());
                }
                out.push(txt);
            }
        }
        return out;
    }

    let mut rows: Vec<(f64, u8, String)> = Vec::new();
    for s in segs {
        let txt = seg_text(s);
        if txt.is_empty() {
            continue;
        }
        let start = s.get("start").and_then(Value::as_f64).unwrap_or(0.0);
        let who = match speaker_display(t, s.get("speaker").and_then(Value::as_str), &words.speaker)
        {
            Some(name) => format!("**{name}**: "),
            None => String::new(),
        };
        rows.push((start, 0, format!("[{}] {who}{txt}", hms(start))));
    }
    for m in memos {
        let ts = m.get("t").and_then(Value::as_f64).unwrap_or(0.0);
        rows.push((ts, 1, mark_line(m, words)));
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    rows.into_iter().map(|r| r.2).collect()
}

pub fn markdown_memo(t: &Value, words: &DocWords) -> Vec<String> {
    let lines = memo_lines(t);
    if lines.is_empty() {
        return Vec::new();
    }
    let mut out = vec![String::new(), format!("## {}", words.memo), String::new()];
    for (i, m) in lines.iter().enumerate() {
        if i > 0 {
            out.push(String::new());
        }
        out.push(
            m.get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        );
    }
    out
}

pub fn render_markdown(
    t: &Value,
    memos: &[Value],
    folder: Option<&str>,
    words: &DocWords,
) -> String {
    let mut lines = markdown_head(t, folder, words);
    if is_memo(t) {
        lines.extend(markdown_body(t, &[], words));
    } else {
        lines.extend(markdown_body(t, memos, words));
        lines.extend(markdown_memo(t, words));
    }
    format!("{}\n", lines.join("\n"))
}
