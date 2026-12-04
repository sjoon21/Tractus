//! 요약·회의록·노트 완성·스마트 교정 고수준 워크플로 (`tractus-core` 규칙 + `LlmClient` 조립).

use crate::client::LlmClient;
use crate::provider::{LlmError, LlmWords, Provider};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use tractus_core::minutes;
use tractus_core::polish::{
    self, build_window_input, clean_edits, parse_and_check as parse_polish, polish_schema, windows,
    PARALLEL, WINDOW_CHARS,
};
use tractus_core::summary_io::{
    build_prompt, enhance_build_input, enhance_schema, enhance_sources, enhance_system_prompt,
    enhance_to_sections, generic_summary_schema, generic_system_prompt, meeting_summary_schema,
    parse_and_check_enhance, parse_and_check_generic, parse_and_check_summary,
    summarize_system_prompt, SummarySpec, SummaryWords,
};

pub fn summarize_default(
    client: &LlmClient,
    provider: &Provider,
    model: &str,
    api_key: &str,
    transcript: &Value,
    lang_en: bool,
    words: &LlmWords,
) -> Result<Value, LlmError> {
    let sys = summarize_system_prompt(transcript, lang_en);
    let user = build_prompt(transcript);
    let schema = meeting_summary_schema();
    client.complete_json(
        provider,
        model,
        api_key,
        &sys,
        &user,
        "MeetingSummary",
        &schema,
        |raw| parse_and_check_summary(raw, transcript),
        words,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn summarize_generic(
    client: &LlmClient,
    provider: &Provider,
    model: &str,
    api_key: &str,
    transcript: &Value,
    spec: &SummarySpec,
    lang_en: bool,
    words: &LlmWords,
) -> Result<Value, LlmError> {
    let sys = generic_system_prompt(transcript, &spec.guidance, lang_en);
    let user = build_prompt(transcript);
    let schema = generic_summary_schema();
    client.complete_json(
        provider,
        model,
        api_key,
        &sys,
        &user,
        "GenericSummary",
        &schema,
        |raw| parse_and_check_generic(raw, transcript),
        words,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn enhance_note(
    client: &LlmClient,
    provider: &Provider,
    model: &str,
    api_key: &str,
    transcript: &Value,
    dir: &Path,
    lang_en: bool,
    summary_words: &SummaryWords,
    words: &LlmWords,
) -> Result<Value, LlmError> {
    let srcs = enhance_sources(transcript, dir);
    let sys = enhance_system_prompt(lang_en);
    let user = enhance_build_input(transcript, &srcs);
    let schema = enhance_schema();
    let note = client.complete_json(
        provider,
        model,
        api_key,
        &sys,
        &user,
        "EnhancedNote",
        &schema,
        |raw| parse_and_check_enhance(raw, transcript, &srcs),
        words,
    )?;
    Ok(json!({
        "title": note.get("title").and_then(Value::as_str).unwrap_or(""),
        "sections": enhance_to_sections(&note, transcript, &srcs, summary_words),
    }))
}

#[allow(clippy::too_many_arguments)]
pub fn make_minutes(
    client: &LlmClient,
    provider: &Provider,
    model: &str,
    api_key: &str,
    transcript: &Value,
    glossary: &[String],
    lang_en: bool,
    words: &LlmWords,
) -> Result<Value, LlmError> {
    let sys = minutes::system_prompt(lang_en);
    let user = minutes::build_input(transcript, glossary);
    let schema = minutes::minutes_schema();
    let m = client.complete_json(
        provider,
        model,
        api_key,
        &sys,
        &user,
        "Minutes",
        &schema,
        |raw| minutes::parse_and_check(raw, transcript),
        words,
    )?;
    Ok(minutes::clean(&m, transcript))
}

#[allow(clippy::too_many_arguments)]
pub fn polish_suggest<F>(
    client: &LlmClient,
    provider: &Provider,
    model: &str,
    api_key: &str,
    transcript: &Value,
    glossary: &[String],
    mut dropped: Option<&mut BTreeMap<String, usize>>,
    mut on_window: F,
    words: &LlmWords,
) -> Result<Vec<Value>, LlmError>
where
    F: FnMut(usize, usize, &[Value], (&str, &str)),
{
    let segs = transcript
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    struct Job {
        user: String,
        editable: std::collections::HashSet<String>,
        first_id: String,
        last_id: String,
    }
    let mut jobs = Vec::new();
    for (lo, hi) in windows(segs, WINDOW_CHARS) {
        if lo >= hi {
            continue;
        }
        let (user, editable) = build_window_input(transcript, lo, hi, glossary);
        if editable.is_empty() {
            continue;
        }
        let first_id = segs[lo]
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let last_id = segs[hi - 1]
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        jobs.push(Job {
            user,
            editable,
            first_id,
            last_id,
        });
    }

    let total = jobs.len();
    if total == 0 {
        return Ok(Vec::new());
    }

    let sys = polish::system_prompt();
    let schema = polish_schema();
    let mut all_out = Vec::new();
    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let (tx, rx) = std::sync::mpsc::channel::<Result<(usize, Vec<polish::PolishEdit>), LlmError>>();
    let workers = PARALLEL.min(total);

    std::thread::scope(|scope| {
        for _ in 0..workers {
            let tx = tx.clone();
            let jobs_ref = &jobs;
            let next_ref = &next_idx;
            let sys_ref = &sys;
            let schema_ref = &schema;
            scope.spawn(move || {
                loop {
                    let idx = next_ref.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if idx >= jobs_ref.len() {
                        break;
                    }
                    let job = &jobs_ref[idx];
                    let res = client.complete_json(
                        provider,
                        model,
                        api_key,
                        sys_ref,
                        &job.user,
                        "Polish",
                        schema_ref,
                        |raw| parse_polish(raw, &job.editable),
                        words,
                    );
                    let is_err = res.is_err();
                    let _ = tx.send(res.map(|edits| (idx, edits)));
                    if is_err {
                        break;
                    }
                }
            });
        }
        drop(tx);

        let mut done = 0usize;
        for msg in rx {
            match msg {
                Ok((idx, edits)) => {
                    done += 1;
                    let got = clean_edits(transcript, &edits, dropped.as_deref_mut());
                    let job = &jobs[idx];
                    on_window(done, total, &got, (&job.first_id, &job.last_id));
                    all_out.extend(got);
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    })?;

    let order: HashMap<&str, usize> = segs
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.get("id").and_then(Value::as_str).map(|id| (id, i)))
        .collect();
    all_out.sort_by_key(|x| {
        x.get("id")
            .and_then(Value::as_str)
            .and_then(|id| order.get(id).copied())
            .unwrap_or(usize::MAX)
    });
    Ok(all_out)
}
