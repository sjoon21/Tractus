//! 캘린더 일정 정리·저장 (`src/tractus/calendar_event.py` 1:1 이식).

use crate::fs_compat;
use crate::store::{json_pretty_1, one_line};
use chrono::{DateTime, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io;
use std::path::Path;

pub const EVENT_FILE: &str = "event.json";
pub const MAX_TITLE: usize = 200;
pub const MAX_NAME: usize = 80;
pub const MAX_ATTENDEES: usize = 50;
pub const MAX_ID: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub title: String,
    pub start: String,
    pub end: String,
    pub calendar: String,
    pub attendees: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

fn parse_iso(raw: &Value) -> Option<String> {
    let s = raw.as_str()?;
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.to_rfc3339());
    }
    if let Ok(dt) = DateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%:z") {
        return Some(dt.to_rfc3339());
    }
    if let Ok(ndt) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S"))
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f"))
    {
        return Some(ndt.format("%Y-%m-%dT%H:%M:%S").to_string());
    }
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Some(format!("{d}T00:00:00"));
    }
    None
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

pub fn clean_event(raw: &Value) -> Option<CalendarEvent> {
    let obj = raw.as_object()?;
    let title_raw = obj.get("title").and_then(Value::as_str).unwrap_or("");
    let title = truncate_chars(&one_line(title_raw), MAX_TITLE);
    let start = obj.get("start").and_then(parse_iso)?;
    let end = obj.get("end").and_then(parse_iso)?;
    if title.is_empty() {
        return None;
    }

    let mut names: Vec<String> = Vec::new();
    if let Some(arr) = obj.get("attendees").and_then(Value::as_array) {
        for x in arr {
            let n = x.as_str().map(one_line).unwrap_or_default();
            if !n.is_empty()
                && n.chars().count() <= MAX_NAME
                && !n.contains('@')
                && !names.contains(&n)
            {
                names.push(n);
                if names.len() >= MAX_ATTENDEES {
                    break;
                }
            }
        }
    }

    let calendar = obj
        .get("calendar")
        .and_then(Value::as_str)
        .map(|s| truncate_chars(&one_line(s), MAX_TITLE))
        .unwrap_or_default();

    let id = obj.get("id").and_then(Value::as_str).and_then(|eid| {
        let len = eid.chars().count();
        (len > 0 && len <= MAX_ID && eid == one_line(eid)).then(|| eid.to_string())
    });

    Some(CalendarEvent {
        title,
        start,
        end,
        calendar,
        attendees: names,
        id,
    })
}

pub fn load_event(dir: &Path) -> Option<CalendarEvent> {
    let raw = fs::read_to_string(dir.join(EVENT_FILE)).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    clean_event(&val)
}

pub fn save_event(dir: &Path, ev: &CalendarEvent) -> io::Result<()> {
    let target = dir.join(EVENT_FILE);
    if target.is_file() {
        return Ok(());
    }
    let val = serde_json::to_value(ev)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    fs_compat::write_atomic(&target, &json_pretty_1(&val))
}
