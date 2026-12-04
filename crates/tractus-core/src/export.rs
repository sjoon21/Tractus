//! 회의 내보내기: txt, md, srt, vtt, csv, docx, bundle(zip) (`src/tractus/export.py` 1:1 이식).

use crate::docx::{DocxBuilder, DocxError, Run};
use crate::pytext::parse_iso_dt;
use crate::store::{
    hms, is_memo, is_recorded, json_pretty_1, load_memos, mark_line, mark_text, markdown_body,
    markdown_head, markdown_memo, memo_lines, one_line, read_transcript, render_markdown,
    render_vtt, seg_text, speaker_display, vtt_time, DocWords, StoreError,
};
use crate::summary_io::{
    minutes_topic_title, minutes_who, pick_summary, read_summary_data, read_summary_markdown,
    strip_frontmatter, SummaryWords,
};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub const FORMATS: &[&str] = &["txt", "md", "srt", "vtt", "csv", "docx", "bundle"];
pub const BUNDLE_FILES: &[&str] = &[
    "audio.ogg",
    "audio.opus",
    "transcript.json",
    "transcript.md",
    "transcript.vtt",
    "summary.md",
    "summary.json",
    "memos.json",
    "event.json",
];
pub const MEMO_FORMATS: &[&str] = &["txt", "md", "csv", "docx", "bundle"];
pub const PARTS: &[&str] = &["transcript", "memo", "marks"];
pub const SELECT_FORMATS: &[&str] = &["md", "docx"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportWords {
    pub doc: DocWords,
    pub summary: SummaryWords,
    pub speaker_fmt: String,
    pub memo_heading: String,
    pub memo_body_heading: String,
    pub transcript_heading: String,
    pub marks_heading: String,
    pub csv_line: String,
    pub csv_text: String,
    pub csv_start: String,
    pub csv_end: String,
    pub csv_speaker: String,
    pub csv_memo_line: String,
    pub when_fmt: String,
    pub duration_fmt: String,
    pub speakers_count_singular: String,
    pub speakers_count_plural: String,
    pub summary_heading: String,
    pub summary_with_name: String,
}

impl ExportWords {
    pub fn korean() -> Self {
        Self {
            doc: DocWords::korean(),
            summary: SummaryWords::korean(),
            speaker_fmt: "참석자 {n}".to_string(),
            memo_heading: "메모".to_string(),
            memo_body_heading: "메모 내용".to_string(),
            transcript_heading: "대화 내용".to_string(),
            marks_heading: "녹음 중 메모".to_string(),
            csv_line: "줄".to_string(),
            csv_text: "내용".to_string(),
            csv_start: "시작".to_string(),
            csv_end: "끝".to_string(),
            csv_speaker: "참석자".to_string(),
            csv_memo_line: "메모 {line}번째 줄".to_string(),
            when_fmt: "일시 {when}".to_string(),
            duration_fmt: " · 길이 {duration}".to_string(),
            speakers_count_singular: "참석자 {n}명 ({names})".to_string(),
            speakers_count_plural: "참석자 {n}명 ({names})".to_string(),
            summary_heading: "요약".to_string(),
            summary_with_name: "요약 · {name}".to_string(),
        }
    }

    pub fn english() -> Self {
        Self {
            doc: DocWords {
                not_converted: "Not transcribed yet.".to_string(),
                memo: "Memo".to_string(),
                bookmark: "Bookmark".to_string(),
                speaker: "Speaker {n}".to_string(),
            },
            summary: SummaryWords::english(),
            speaker_fmt: "Speaker {n}".to_string(),
            memo_heading: "Memo".to_string(),
            memo_body_heading: "Memo text".to_string(),
            transcript_heading: "Transcript".to_string(),
            marks_heading: "Memos during recording".to_string(),
            csv_line: "Line".to_string(),
            csv_text: "Text".to_string(),
            csv_start: "Start".to_string(),
            csv_end: "End".to_string(),
            csv_speaker: "Speaker".to_string(),
            csv_memo_line: "Memo line {line}".to_string(),
            when_fmt: "Date {when}".to_string(),
            duration_fmt: " · Length {duration}".to_string(),
            speakers_count_singular: "{n} speaker ({names})".to_string(),
            speakers_count_plural: "{n} speakers ({names})".to_string(),
            summary_heading: "Summary".to_string(),
            summary_with_name: "Summary · {name}".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportError {
    UnsupportedFormat(String),
    NoSubtitlesMemo,
    NoSubtitlesRecorded,
    NoSelectOutsideMdDocx,
    InvalidXmlChar(char),
    Store(StoreError),
    Zip(String),
    Io(String),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat(fmt_name) => write!(f, "unsupported export format: {fmt_name}"),
            Self::NoSubtitlesMemo => write!(f, "memos cannot be exported as subtitles"),
            Self::NoSubtitlesRecorded => {
                write!(f, "recorded note is not transcribed yet")
            }
            Self::NoSelectOutsideMdDocx => {
                write!(f, "summary/parts selection is only supported for md and docx")
            }
            Self::InvalidXmlChar(c) => DocxError::InvalidXmlChar(*c).fmt(f),
            Self::Store(e) => e.fmt(f),
            Self::Zip(msg) => write!(f, "zip error: {msg}"),
            Self::Io(msg) => write!(f, "export I/O error: {msg}"),
        }
    }
}

impl std::error::Error for ExportError {}

impl From<StoreError> for ExportError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

impl From<std::io::Error> for ExportError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

impl From<DocxError> for ExportError {
    fn from(e: DocxError) -> Self {
        match e {
            DocxError::InvalidXmlChar(c) => Self::InvalidXmlChar(c),
            DocxError::Zip(m) => Self::Zip(m),
        }
    }
}

impl From<zip::result::ZipError> for ExportError {
    fn from(e: zip::result::ZipError) -> Self {
        Self::Zip(e.to_string())
    }
}

pub fn format_when(note: &Value) -> String {
    let raw = note.get("created_at").and_then(Value::as_str).unwrap_or("");
    if let Some(dt) = parse_iso_dt(raw) {
        return dt.format("%Y-%m-%d %H:%M").to_string();
    }
    raw.chars().take(16).collect()
}

pub fn export_rows<'a>(note: &'a Value, speaker_fmt: &str) -> Vec<(&'a Value, Option<String>, String)> {
    let segs = note
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut out = Vec::new();
    for s in segs {
        let text = one_line(&seg_text(s));
        if text.is_empty() {
            continue;
        }
        let who = speaker_display(note, s.get("speaker").and_then(Value::as_str), speaker_fmt);
        out.push((s, who, text));
    }
    out
}

pub fn export_memo_rows(note: &Value) -> Vec<(i64, String)> {
    memo_lines(note)
        .into_iter()
        .filter_map(|m| {
            let line = m.get("line").and_then(Value::as_i64)?;
            let text = one_line(m.get("text").and_then(Value::as_str).unwrap_or(""));
            (!text.is_empty()).then_some((line, text))
        })
        .collect()
}

fn render_txt(note: &Value, words: &ExportWords) -> String {
    let title = note.get("title").and_then(Value::as_str).unwrap_or("");
    let rows = export_rows(note, &words.speaker_fmt);
    if is_memo(note) {
        let body = if let Some(b) = note.get("body").and_then(Value::as_str) {
            b.trim_matches('\n').to_string()
        } else {
            rows.iter()
                .map(|(_, _, t)| t.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        };
        return format!("{}\n", [title, &format_when(note), "", &body].join("\n"));
    }
    let dur = note
        .get("audio")
        .and_then(Value::as_object)
        .and_then(|a| a.get("duration_sec"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let mut lines = vec![
        title.to_string(),
        format!("{} · {}", format_when(note), hms(dur)),
        String::new(),
    ];
    for (s, who, text) in rows {
        let start = s.get("start").and_then(Value::as_f64).unwrap_or(0.0);
        let prefix = match who {
            Some(w) => format!("{w}: "),
            None => String::new(),
        };
        lines.push(format!("[{}] {prefix}{text}", hms(start)));
    }
    let memos = export_memo_rows(note);
    if !memos.is_empty() {
        lines.push(String::new());
        lines.push(words.memo_heading.clone());
        lines.push(String::new());
        for (_, text) in memos {
            lines.push(text);
        }
    }
    format!("{}\n", lines.join("\n"))
}

fn render_srt(note: &Value, words: &ExportWords) -> String {
    let mut cues = Vec::new();
    for (idx, (s, who, text)) in export_rows(note, &words.speaker_fmt).into_iter().enumerate() {
        let start = vtt_time(s.get("start").and_then(Value::as_f64).unwrap_or(0.0)).replace('.', ",");
        let end = vtt_time(s.get("end").and_then(Value::as_f64).unwrap_or(0.0)).replace('.', ",");
        let prefix = match who {
            Some(w) => format!("{w}: "),
            None => String::new(),
        };
        let body = text.replace("-->", "→");
        cues.push(format!("{}\n{start} --> {end}\n{prefix}{body}\n", idx + 1));
    }
    cues.join("\n")
}

fn neutral_csv_cell(v: &str) -> String {
    if v.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{v}")
    } else {
        v.to_string()
    }
}

fn write_csv_row(out: &mut String, cols: &[&str]) {
    for (i, col) in cols.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let needs_quote = col.contains([',', '"', '\n', '\r']);
        if needs_quote {
            out.push('"');
            for c in col.chars() {
                if c == '"' {
                    out.push_str("\"\"");
                } else {
                    out.push(c);
                }
            }
            out.push('"');
        } else {
            out.push_str(col);
        }
    }
    out.push_str("\r\n");
}

fn render_csv(note: &Value, words: &ExportWords) -> Vec<u8> {
    let mut csv = String::new();
    let rows = export_rows(note, &words.speaker_fmt);
    if is_memo(note) {
        write_csv_row(&mut csv, &[&words.csv_line, &words.csv_text]);
        for (s, _, text) in rows {
            let line = s
                .get("line")
                .map(|v| match v {
                    Value::Number(n) => n.to_string(),
                    Value::String(st) => st.clone(),
                    Value::Null => String::new(),
                    other => other.to_string(),
                })
                .unwrap_or_default();
            let cell = neutral_csv_cell(&text);
            write_csv_row(&mut csv, &[&line, &cell]);
        }
    } else {
        write_csv_row(
            &mut csv,
            &[
                &words.csv_start,
                &words.csv_end,
                &words.csv_speaker,
                &words.csv_text,
            ],
        );
        for (s, who, text) in rows {
            let start = hms(s.get("start").and_then(Value::as_f64).unwrap_or(0.0));
            let end = hms(s.get("end").and_then(Value::as_f64).unwrap_or(0.0));
            let who_cell = neutral_csv_cell(who.as_deref().unwrap_or(""));
            let txt_cell = neutral_csv_cell(&text);
            write_csv_row(&mut csv, &[&start, &end, &who_cell, &txt_cell]);
        }
        for (line, text) in export_memo_rows(note) {
            let label = words.csv_memo_line.replace("{line}", &line.to_string());
            let txt_cell = neutral_csv_cell(&text);
            write_csv_row(&mut csv, &[&label, "", "", &txt_cell]);
        }
    }
    let mut bytes = Vec::with_capacity(3 + csv.len());
    bytes.extend_from_slice(b"\xEF\xBB\xBF");
    bytes.extend_from_slice(csv.as_bytes());
    bytes
}

fn summary_md_no_fm(dir: &Path, key: &str) -> Option<String> {
    read_summary_markdown(dir, key).map(|s| strip_frontmatter(&s).to_string())
}

fn render_md_legacy(dir: &Path, note: &Value, key: Option<&str>, words: &ExportWords) -> String {
    let memos = load_memos(dir);
    let md = render_markdown(note, &memos, None, &words.doc);
    match key.and_then(|k| summary_md_no_fm(dir, k)) {
        Some(body) => format!("{md}\n---\n\n{body}"),
        None => md,
    }
}

fn render_md_select(
    dir: &Path,
    note: &Value,
    keys: &[String],
    parts: &HashSet<String>,
    words: &ExportWords,
) -> String {
    let head_lines = markdown_head(note, None, &words.doc);
    let mut blocks = vec![head_lines.join("\n").trim_end_matches('\n').to_string()];
    for k in keys {
        if let Some(body) = summary_md_no_fm(dir, k) {
            blocks.push(body.trim_end_matches('\n').to_string());
        }
    }
    if parts.contains("transcript") {
        let lines = markdown_body(note, &[], &words.doc);
        if !lines.is_empty() {
            let heading = if is_memo(note) {
                &words.memo_body_heading
            } else {
                &words.transcript_heading
            };
            let mut sec = vec![format!("## {heading}"), String::new()];
            sec.extend(lines);
            blocks.push(sec.join("\n"));
        }
    }
    if parts.contains("memo") {
        let memo = markdown_memo(note, &words.doc);
        if !memo.is_empty() {
            blocks.push(memo.join("\n").trim_start_matches('\n').to_string());
        }
    }
    if parts.contains("marks") {
        let marks = load_memos(dir);
        if !marks.is_empty() {
            let mut sec = vec![format!("## {}", words.marks_heading), String::new()];
            for m in &marks {
                sec.push(mark_line(m, &words.doc));
            }
            blocks.push(sec.join("\n"));
        }
    }
    format!("{}\n", blocks.join("\n\n---\n\n"))
}

fn docx_minutes(doc: &mut DocxBuilder, s: &Value, key: &str, words: &ExportWords) {
    let m = &s["minutes"];
    let name = s
        .get("template_name")
        .and_then(Value::as_str)
        .filter(|x| !x.is_empty())
        .unwrap_or(key);
    doc.add_heading(&words.summary_with_name.replace("{name}", name), 1);
    if let Some(people) = s.get("attendees").and_then(Value::as_array) {
        let names: Vec<&str> = people.iter().filter_map(Value::as_str).collect();
        if !names.is_empty() {
            doc.add_paragraph(
                &format!("{}: {}", words.summary.attendees_label, names.join(", ")),
                None,
            );
        }
    }
    if let Some(agenda) = m.get("agenda").and_then(Value::as_str).filter(|x| !x.is_empty()) {
        doc.add_paragraph(
            &format!("{}: {agenda}", words.summary.agenda_label),
            None,
        );
    }
    if let Some(topics) = m.get("topics").and_then(Value::as_array) {
        for (idx, tp) in topics.iter().enumerate() {
            doc.add_heading(&minutes_topic_title(tp, Some(idx + 1), &words.summary), 1);
            let points = tp
                .get("points")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            for p in points {
                let label = p.get("label").and_then(Value::as_str).unwrap_or("");
                doc.add_rich_paragraph(Some("ListBullet"), vec![Run::bold(label)]);
                if let Some(details) = p.get("details").and_then(Value::as_array) {
                    for d in details {
                        let dtxt = d.get("text").and_then(Value::as_str).unwrap_or("");
                        doc.add_paragraph(dtxt, Some("ListBullet2"));
                        if let Some(children) = d.get("children").and_then(Value::as_array) {
                            for c in children {
                                let ctxt = c.get("text").and_then(Value::as_str).unwrap_or("");
                                doc.add_paragraph(ctxt, Some("ListBullet3"));
                            }
                        }
                    }
                }
            }
            if let Some(approach) = tp
                .get("approach")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
            {
                let txt = approach.get("text").and_then(Value::as_str).unwrap_or("");
                doc.add_paragraph(
                    &format!("{}: {txt}", words.summary.approach_label),
                    None,
                );
            }
            if points.is_empty() {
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
                    doc.add_paragraph(txt, Some("ListBullet"));
                }
            }
        }
    }
    if let Some(actions) = m.get("actions").and_then(Value::as_array) {
        if !actions.is_empty() {
            doc.add_heading(&words.summary.next_steps_heading, 1);
            for a in actions {
                let text = a.get("text").and_then(Value::as_str).unwrap_or("");
                let who = minutes_who(a);
                let mut meta_parts = Vec::new();
                meta_parts.push(if who.is_empty() {
                    words.summary.no_owner.clone()
                } else {
                    who
                });
                if let Some(due) = a.get("due").and_then(Value::as_str).filter(|x| !x.is_empty()) {
                    meta_parts.push(words.summary.due_fmt.replace("{due}", due));
                }
                if let Some(note) = a.get("note").and_then(Value::as_str).filter(|x| !x.is_empty()) {
                    meta_parts.push(note.to_string());
                }
                doc.add_paragraph(
                    &format!("☐ {text} — {}", meta_parts.join(" · ")),
                    Some("ListBullet"),
                );
            }
        }
    }
    if let Some(nxt) = m
        .get("next_meeting")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
    {
        let txt = nxt.get("text").and_then(Value::as_str).unwrap_or("");
        doc.add_paragraph(
            &format!("{}: {txt}", words.summary.next_meeting_label),
            None,
        );
    }
}

fn docx_summary(doc: &mut DocxBuilder, s: &Value, key: &str, words: &ExportWords) {
    if s.get("kind").and_then(Value::as_str) == Some("minutes") && s.get("minutes").is_some_and(Value::is_object) {
        docx_minutes(doc, s, key, words);
        return;
    }
    if s.get("sections").is_none() {
        doc.add_heading(&words.summary_heading, 1);
        doc.add_paragraph(s.get("summary").and_then(Value::as_str).unwrap_or(""), None);
        doc.add_heading(&words.summary.decisions, 1);
        let decisions = s
            .get("decisions")
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty());
        if let Some(arr) = decisions {
            for d in arr {
                doc.add_paragraph(
                    d.get("text").and_then(Value::as_str).unwrap_or(""),
                    Some("ListBullet"),
                );
            }
        } else {
            doc.add_paragraph(&words.summary.none, Some("ListBullet"));
        }
        doc.add_heading(&words.summary.action_items, 1);
        let actions = s
            .get("action_items")
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty());
        if let Some(arr) = actions {
            for a in arr {
                let task = a.get("task").and_then(Value::as_str).unwrap_or("");
                let mut who = Vec::new();
                if let Some(owner) = a.get("owner").and_then(Value::as_str).filter(|x| !x.is_empty()) {
                    who.push(owner);
                }
                if let Some(due) = a.get("due").and_then(Value::as_str).filter(|x| !x.is_empty()) {
                    who.push(due);
                }
                let suffix = if who.is_empty() {
                    String::new()
                } else {
                    format!(" — {}", who.join(", "))
                };
                doc.add_paragraph(&format!("{task}{suffix}"), Some("ListBullet"));
            }
        } else {
            doc.add_paragraph(&words.summary.none, Some("ListBullet"));
        }
        return;
    }

    let name = s
        .get("template_name")
        .and_then(Value::as_str)
        .filter(|x| !x.is_empty())
        .unwrap_or(key);
    doc.add_heading(&words.summary_with_name.replace("{name}", name), 1);
    if let Some(ov) = s.get("overview").and_then(Value::as_str).filter(|x| !x.trim().is_empty()) {
        doc.add_paragraph(ov, None);
    }
    if let Some(sections) = s.get("sections").and_then(Value::as_array) {
        for sec in sections {
            let heading = sec.get("heading").and_then(Value::as_str).unwrap_or("");
            let items: Vec<&Value> = sec
                .get("items")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter(|x| x.is_object()).collect())
                .unwrap_or_default();
            if items.is_empty() {
                if sec.get("part").and_then(Value::as_str) == Some("memo") {
                    doc.add_heading(heading, 1);
                    doc.add_paragraph(&words.summary.no_detail, Some("ListBullet"));
                }
                continue;
            }
            doc.add_heading(heading, 1);
            let sec_style = sec.get("style").and_then(Value::as_str).unwrap_or("bullets");
            let style = if sec_style == "numbered" {
                "ListNumber"
            } else {
                "ListBullet"
            };
            let mark = if sec_style == "checklist" { "☐ " } else { "" };
            for it in items {
                let text = it.get("text").and_then(Value::as_str).unwrap_or("");
                let mut who = Vec::new();
                if let Some(owner) = it.get("owner").and_then(Value::as_str).filter(|x| !x.is_empty()) {
                    who.push(owner);
                }
                if let Some(due) = it.get("due").and_then(Value::as_str).filter(|x| !x.is_empty()) {
                    who.push(due);
                }
                let suffix = if who.is_empty() {
                    String::new()
                } else {
                    format!(" — {}", who.join(", "))
                };
                doc.add_paragraph(&format!("{mark}{text}{suffix}"), Some(style));
            }
        }
    }
}

fn render_docx(
    dir: &Path,
    note: &Value,
    key: Option<&str>,
    keys: &[String],
    parts: Option<&HashSet<String>>,
    words: &ExportWords,
) -> Result<Vec<u8>, ExportError> {
    let mut doc = DocxBuilder::new();
    let title = note.get("title").and_then(Value::as_str).unwrap_or("");
    doc.add_heading(title, 0);

    let memo = is_memo(note);
    let mut meta_line = words.when_fmt.replace("{when}", &format_when(note));
    if !memo {
        let dur = note
            .get("audio")
            .and_then(Value::as_object)
            .and_then(|a| a.get("duration_sec"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        meta_line.push_str(&words.duration_fmt.replace("{duration}", &hms(dur)));
    }
    doc.add_paragraph(&meta_line, None);

    if let Some(speakers) = note.get("speakers").and_then(Value::as_object) {
        let names: Vec<String> = speakers
            .keys()
            .filter_map(|label| speaker_display(note, Some(label), &words.speaker_fmt))
            .collect();
        if !names.is_empty() {
            let tpl = if names.len() == 1 {
                &words.speakers_count_singular
            } else {
                &words.speakers_count_plural
            };
            let line = tpl
                .replace("{n}", &names.len().to_string())
                .replace("{names}", &names.join(", "));
            doc.add_paragraph(&line, None);
        }
    }

    let legacy = parts.is_none();
    let default_keys;
    let use_keys: &[String] = if legacy {
        default_keys = key.into_iter().map(String::from).collect::<Vec<_>>();
        &default_keys
    } else {
        keys
    };
    for k in use_keys {
        if let Some(s) = read_summary_data(dir, k) {
            docx_summary(&mut doc, &s, k, words);
        }
    }

    let want_transcript = legacy || parts.is_some_and(|p| p.contains("transcript"));
    let rows = if want_transcript {
        export_rows(note, &words.speaker_fmt)
    } else {
        Vec::new()
    };
    if !rows.is_empty() || legacy {
        doc.add_heading(
            if memo {
                &words.memo_body_heading
            } else {
                &words.transcript_heading
            },
            1,
        );
    }
    for (seg, who, text) in rows {
        if memo {
            doc.add_paragraph(&text, None);
            continue;
        }
        let start = hms(seg.get("start").and_then(Value::as_f64).unwrap_or(0.0));
        let mut runs = vec![Run::colored(format!("{start}  "), "808080")];
        if let Some(w) = who {
            runs.push(Run::bold(w));
            runs.push(Run::plain("  "));
        }
        runs.push(Run::plain(text));
        doc.add_rich_paragraph(None, runs);
    }

    if legacy || parts.is_some_and(|p| p.contains("memo")) {
        let mrows = export_memo_rows(note);
        if !mrows.is_empty() {
            doc.add_heading(&words.memo_heading, 1);
            for (_, text) in mrows {
                doc.add_paragraph(&text, None);
            }
        }
    }
    if parts.is_some_and(|p| p.contains("marks")) {
        let marks = load_memos(dir);
        if !marks.is_empty() {
            doc.add_heading(&words.marks_heading, 1);
            for m in marks {
                let t_str = hms(m.get("t").and_then(Value::as_f64).unwrap_or(0.0));
                doc.add_rich_paragraph(
                    None,
                    vec![
                        Run::colored(format!("{t_str}  "), "808080"),
                        Run::plain(mark_text(&m, &words.doc)),
                    ],
                );
            }
        }
    }
    Ok(doc.finish()?)
}

fn render_bundle(dir: &Path) -> Result<Vec<u8>, ExportError> {
    let dir_name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| ExportError::Io("invalid meeting dir name".to_string()))?;
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for &name in BUNDLE_FILES {
            let src = dir.join(name);
            if name == "transcript.json" {
                let mut note = read_transcript(dir)?;
                if let Some(obj) = note.as_object_mut() {
                    let clean_speakers: serde_json::Map<String, Value> = obj
                        .get("speakers")
                        .and_then(Value::as_object)
                        .map(|sp| {
                            sp.iter()
                                .map(|(k, v)| {
                                    let name_val = v
                                        .as_object()
                                        .and_then(|m| m.get("name"))
                                        .cloned()
                                        .unwrap_or(Value::Null);
                                    (k.clone(), json!({ "name": name_val }))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    obj.insert("speakers".to_string(), Value::Object(clean_speakers));
                }
                zip.start_file(format!("{dir_name}/{name}"), opts)?;
                zip.write_all(json_pretty_1(&note).as_bytes())?;
            } else if src.is_file() {
                zip.start_file(format!("{dir_name}/{name}"), opts)?;
                zip.write_all(&fs::read(&src)?)?;
            }
        }
        let sdir = dir.join("summaries");
        if let Ok(rd) = fs::read_dir(&sdir) {
            let mut paths: Vec<_> = rd.flatten().map(|e| e.path()).collect();
            paths.sort();
            for p in paths {
                let ext = p.extension().and_then(|e| e.to_str());
                if matches!(ext, Some("json") | Some("md")) && p.is_file() {
                    if let Some(fname) = p.file_name().and_then(|n| n.to_str()) {
                        zip.start_file(format!("{dir_name}/summaries/{fname}"), opts)?;
                        zip.write_all(&fs::read(&p)?)?;
                    }
                }
            }
        }
        zip.finish()?;
    }
    Ok(cursor.into_inner())
}

pub fn render_export(
    dir: &Path,
    fmt: &str,
    summary: Option<&str>,
    keys: Option<&[String]>,
    parts: Option<&HashSet<String>>,
    words: &ExportWords,
) -> Result<Vec<u8>, ExportError> {
    if !FORMATS.contains(&fmt) {
        return Err(ExportError::UnsupportedFormat(fmt.to_string()));
    }
    let note = read_transcript(dir)?;
    if is_memo(&note) && !MEMO_FORMATS.contains(&fmt) {
        return Err(ExportError::NoSubtitlesMemo);
    }
    if is_recorded(&note) && matches!(fmt, "srt" | "vtt") {
        return Err(ExportError::NoSubtitlesRecorded);
    }
    if parts.is_some() && !SELECT_FORMATS.contains(&fmt) {
        return Err(ExportError::NoSelectOutsideMdDocx);
    }
    let picked_key = if parts.is_none() {
        pick_summary(dir, summary, &words.summary.minutes_name)
    } else {
        None
    };
    let picked_keys = keys.unwrap_or(&[]);

    match fmt {
        "txt" => Ok(render_txt(&note, words).into_bytes()),
        "md" => {
            let body = match parts {
                None => render_md_legacy(dir, &note, picked_key.as_deref(), words),
                Some(p) => render_md_select(dir, &note, picked_keys, p, words),
            };
            Ok(body.into_bytes())
        }
        "srt" => Ok(render_srt(&note, words).into_bytes()),
        "vtt" => Ok(render_vtt(&note, &words.doc).into_bytes()),
        "csv" => Ok(render_csv(&note, words)),
        "docx" => render_docx(dir, &note, picked_key.as_deref(), picked_keys, parts, words),
        "bundle" => render_bundle(dir),
        _ => Err(ExportError::UnsupportedFormat(fmt.to_string())),
    }
}

pub fn write_bytes_atomic(path: &Path, data: &[u8]) -> Result<(), std::io::Error> {
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing file name"))?;
    let mut tmp_name = name.to_os_string();
    tmp_name.push(".tmp");
    let tmp = path.with_file_name(tmp_name);
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)
}
