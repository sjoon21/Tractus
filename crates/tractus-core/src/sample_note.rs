//! 예시 노트(온보딩): 녹음·모델·AI 키 없이 바로 열어 보는 가상 회의 하나 (`src/tractus/sample_note.py` 1:1 이식).

use crate::fs_compat;
use crate::notes::derive_lines;
use crate::organize::iter_notes;
use crate::store::{
    is_sample, json_pretty_1, meeting_dir_name, new_ulid, save_transcript, DocWords, StoreError,
    MEMOS_FILE, SCHEMA_VERSION,
};
use crate::summary_io::{
    enhance_check, enhance_prompt_hash, enhance_sources, enhance_to_sections, write_enhanced,
    write_summary, SummaryWords,
};
use chrono::{DateTime, Local, SecondsFormat};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub const SAMPLE_KEY: &str = "sample";
pub const LOCK: &str = ".sample.lock";

const SAMPLE_KO_JSON: &str = include_str!("../../../src/tractus/sample_note.json");
const SAMPLE_EN_JSON: &str = include_str!("../../../src/tractus/sample_note_en.json");

pub fn find(home: &Path) -> Option<PathBuf> {
    iter_notes(home, |raw| raw.contains("\"sample\""))
        .into_iter()
        .find(|(_, t)| is_sample(t))
        .map(|(d, _)| d)
}

pub fn build(data: &Value, meeting_id: &str, created_at: &str) -> Result<Value, StoreError> {
    let memo_body = data.get("memo").and_then(Value::as_str).unwrap_or("");
    let (lines, seq) = derive_lines(memo_body, &[], 0, "m")?;
    let lang = data.get("lang").and_then(Value::as_str).unwrap_or("ko");

    let raw_segs = data
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut segments = Vec::with_capacity(raw_segs.len());
    for (idx, row) in raw_segs.iter().enumerate() {
        let Some(arr) = row.as_array() else { continue };
        let spk = arr.first().cloned().unwrap_or(Value::Null);
        let start = arr.get(1).cloned().unwrap_or(json!(0.0));
        let end = arr.get(2).cloned().unwrap_or(json!(0.0));
        let text = arr.get(3).cloned().unwrap_or(json!(""));
        segments.push(json!({
            "id": format!("s{:04}", idx + 1),
            "start": start,
            "end": end,
            "text": text,
            "lang": lang,
            "speaker": spk,
            "corrected_text": Value::Null,
            "words": Value::Null,
        }));
    }

    let mut speakers = serde_json::Map::new();
    if let Some(sp) = data.get("speakers").and_then(Value::as_object) {
        for (k, v) in sp {
            speakers.insert(k.clone(), json!({ "name": v }));
        }
    }

    Ok(json!({
        "schema_version": SCHEMA_VERSION,
        "meeting_id": meeting_id,
        "title": data.get("title").cloned().unwrap_or(json!("")),
        "created_at": created_at,
        SAMPLE_KEY: true,
        "audio": {
            "file": "audio.ogg",
            "duration_sec": data.get("duration_sec").cloned().unwrap_or(json!(0.0)),
            "source": "sample",
            "sha256": "sample",
        },
        "asr": {
            "model": "sample",
            "track": "standard",
            "runtime": "none",
            "language": "auto",
            "hotwords": [],
        },
        "speakers": Value::Object(speakers),
        "diarization": Value::Null,
        "segments": segments,
        "memo": {
            "body": memo_body,
            "lines": lines,
            "seq": seq,
        },
    }))
}

pub fn create(
    home: &Path,
    lang_en: bool,
    maker: &str,
    doc_words: &DocWords,
    summary_words: &SummaryWords,
) -> Result<(PathBuf, String, bool), StoreError> {
    let meetings = home.join("meetings");
    fs::create_dir_all(&meetings)?;
    let _guard = fs_compat::lock_exclusive(&meetings.join(LOCK))?;
    if let Some(found) = find(home) {
        let tr = crate::store::read_transcript(&found)?;
        let mid = tr["meeting_id"].as_str().unwrap_or("").to_string();
        return Ok((found, mid, false));
    }

    let raw_json = if lang_en { SAMPLE_EN_JSON } else { SAMPLE_KO_JSON };
    let data: Value = serde_json::from_str(raw_json)?;
    let now: DateTime<Local> = Local::now();
    let mid = new_ulid();
    let note_t = build(&data, &mid, &now.to_rfc3339_opts(SecondsFormat::Secs, false))?;
    let title = note_t["title"].as_str().unwrap_or("");
    let date_str = now.date_naive().format("%Y-%m-%d").to_string();
    let d = meetings.join(meeting_dir_name(&date_str, title, &mid));
    fs::create_dir(&d)?;

    let res = (|| -> Result<(), StoreError> {
        fs_compat::write_atomic(&d.join(MEMOS_FILE), &json_pretty_1(&data["marks"]))?;
        write_summary(
            &d,
            &data["summary"],
            &note_t,
            maker,
            maker,
            None,
            summary_words,
        )?;
        let enh = &data["enhanced"];
        let srcs = enhance_sources(&note_t, &d);
        enhance_check(enh, &note_t, &srcs).map_err(StoreError::InvalidInput)?;
        let sections = enhance_to_sections(enh, &note_t, &srcs, summary_words);
        let enh_title = enh.get("title").and_then(Value::as_str).unwrap_or("");
        let prompt_hash = enhance_prompt_hash(lang_en);
        write_enhanced(
            &d,
            &note_t,
            enh_title,
            &sections,
            maker,
            maker,
            &prompt_hash,
            None,
            summary_words,
        )?;
        save_transcript(&d, &note_t, doc_words)?;
        Ok(())
    })();

    if let Err(err) = res {
        let _ = fs::remove_dir_all(&d);
        return Err(err);
    }
    Ok((d, mid, true))
}
