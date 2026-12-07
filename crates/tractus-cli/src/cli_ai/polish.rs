//! `tractus polish` 서브커맨드 (AI 스마트 교정 제안·수락·거절).

use super::{canon_dir_str, fail_llm, llm_words, resolve_env_provider};
use crate::cli_edit::take_opt_val;
use crate::cli_notes::read_stdin_json_obj;
use crate::{doc_words, emit_event, emit_json_line, fail_cli, msg, sync_keywords_quietly, ResolvedEnv};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use tractus_core::glossary;
use tractus_core::polish;
use tractus_core::store::{
    apply_text_edits, edit_transcript, find_meeting_dir, is_memo, is_recorded, note_lock,
    read_transcript, seg_text, TextEdit,
};
use tractus_llm::client::LlmClient;
use tractus_llm::workflows;

pub fn run_polish(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus polish <노트> <run|show|accept|reject>");
        return 0;
    }
    if args.len() == 1 {
        return fail_cli(false, "하위 명령이 필요합니다: run|show|accept|reject", None, None, None, 2);
    }
    if matches!(args[1].as_str(), "-h" | "--help") {
        println!("사용법: tractus polish <노트> <run|show|accept|reject>");
        return 0;
    }
    let dir = match find_meeting_dir(&env.home.join("meetings"), &args[0]) {
        Ok(d) => d,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };
    let dw = doc_words(env.lang_en);
    let lw = llm_words(env.lang_en);

    let check_polish_note = |d: &Path, events: bool| -> Result<Value, i32> {
        let note = read_transcript(d)
            .map_err(|e| fail_cli(events, &e.to_string(), None, None, None, 1))?;
        if is_memo(&note) {
            return Err(fail_cli(
                events,
                msg(
                    env.lang_en,
                    "녹음이 없는 노트는 스마트 교정을 쓸 수 없습니다",
                    "Cannot polish a note without recording",
                ),
                Some("no_recording"),
                None,
                None,
                2,
            ));
        }
        if is_recorded(&note) {
            return Err(fail_cli(
                events,
                &dw.not_converted,
                Some("not_converted"),
                None,
                None,
                2,
            ));
        }
        Ok(note)
    };

    let read_ids = || -> Result<std::collections::HashSet<String>, i32> {
        let req = read_stdin_json_obj(r#"{"ids": ["s0012"]}"#)
            .map_err(|e| fail_cli(false, &e, Some("bad_input"), None, None, 2))?;
        let Some(arr) = req.get("ids").and_then(Value::as_array) else {
            return Err(fail_cli(
                false,
                r#"입력은 {"ids": ["s0012"]} 형식이어야 합니다"#,
                Some("bad_input"),
                None,
                None,
                2,
            ));
        };
        let mut set = std::collections::HashSet::new();
        for item in arr {
            let Some(id) = item.as_str() else {
                return Err(fail_cli(
                    false,
                    r#"입력은 {"ids": ["s0012"]} 형식이어야 합니다"#,
                    Some("bad_input"),
                    None,
                    None,
                    2,
                ));
            };
            set.insert(id.to_string());
        }
        Ok(set)
    };

    match args[1].as_str() {
        "show" => {
            if args.len() > 2 && matches!(args[2].as_str(), "-h" | "--help") {
                println!("사용법: tractus polish <노트> show");
                return 0;
            }
            if args.len() != 2 {
                return fail_cli(false, "사용법: tractus polish <노트> show", None, None, None, 2);
            }
            let note = match read_transcript(&dir) {
                Ok(n) => n,
                Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 1),
            };
            emit_json_line(&json!({ "suggestions": polish::pending(&dir, &note) }));
            0
        }
        "run" => {
            let mut provider: Option<String> = None;
            let mut model: Option<String> = None;
            let mut events = false;
            let mut i = 2;
            while i < args.len() {
                let a = args[i].as_str();
                if a == "-h" || a == "--help" {
                    println!("사용법: tractus polish <노트> run [--provider P] [--model M] [--progress-json]");
                    return 0;
                } else if a == "--provider" || a.starts_with("--provider=") {
                    match take_opt_val(args, &mut i, "--provider") {
                        Ok(v) => provider = Some(v),
                        Err(e) => return fail_cli(events, &e, None, None, None, 2),
                    }
                } else if a == "--model" || a.starts_with("--model=") {
                    match take_opt_val(args, &mut i, "--model") {
                        Ok(v) => model = Some(v),
                        Err(e) => return fail_cli(events, &e, None, None, None, 2),
                    }
                } else if a == "--progress-json" {
                    events = true;
                } else {
                    return fail_cli(events, &format!("알 수 없는 옵션: {a}"), None, None, None, 2);
                }
                i += 1;
            }
            let note = match check_polish_note(&dir, events) {
                Ok(n) => n,
                Err(rc) => return rc,
            };
            if note
                .get("segments")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty)
            {
                return fail_cli(
                    events,
                    msg(env.lang_en, "인식된 대화가 없어 교정할 수 없습니다", "No speech segments to polish"),
                    Some("no_segments"),
                    None,
                    None,
                    1,
                );
            }
            let (p, m, api_key) =
                match resolve_env_provider(env, provider.as_deref(), model.as_deref(), true) {
                    Ok(res) => res,
                    Err(e) => return fail_llm(events, &e),
                };
            let client = match LlmClient::new() {
                Ok(c) => c,
                Err(e) => return fail_llm(events, &e),
            };
            let terms = glossary::load(&env.home.join(glossary::FILE)).unwrap_or_default();
            emit_event(events, json!({ "event": "stage", "stage": "polish" }));
            let found = match workflows::polish_suggest(
                &client,
                &p,
                &m,
                &api_key,
                &note,
                &terms,
                None,
                |done, total, got, (a, b)| {
                    emit_event(
                        events,
                        json!({
                            "event": "progress",
                            "done": done,
                            "total": total,
                            "suggestions": got,
                            "range": [a, b],
                        }),
                    );
                },
                &lw,
            ) {
                Ok(f) => f,
                Err(e) => return fail_llm(events, &e),
            };
            let (mid, kept_count) = match note_lock(&dir, || {
                let latest = read_transcript(&dir)?;
                let mut now = BTreeMap::new();
                if let Some(segs) = latest.get("segments").and_then(Value::as_array) {
                    for s in segs {
                        if let Some(id) = s.get("id").and_then(Value::as_str) {
                            now.insert(id.to_string(), seg_text(s));
                        }
                    }
                }
                let kept: Vec<Value> = found
                    .into_iter()
                    .filter(|x| {
                        let id = x.get("id").and_then(Value::as_str).unwrap_or("");
                        let before = x.get("before").and_then(Value::as_str).unwrap_or("");
                        now.get(id).is_some_and(|cur| cur == before)
                    })
                    .collect();
                let count = kept.len();
                polish::write(&dir, &latest, &kept, p.name, &m, None)?;
                let mid = latest
                    .get("meeting_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                Ok((mid, count))
            }) {
                Ok(res) => res,
                Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
            };
            emit_event(
                events,
                json!({
                    "event": "done",
                    "meeting_id": mid,
                    "meeting_dir": canon_dir_str(&dir),
                    "suggestions": kept_count,
                }),
            );
            0
        }
        "accept" => {
            if args.len() != 2 {
                return fail_cli(false, "사용법: tractus polish <노트> accept", None, None, None, 2);
            }
            let note = match check_polish_note(&dir, false) {
                Ok(n) => n,
                Err(rc) => return rc,
            };
            let ids = match read_ids() {
                Ok(s) => s,
                Err(rc) => return rc,
            };
            let edits: Vec<TextEdit> = polish::pending(&dir, &note)
                .into_iter()
                .filter_map(|x| {
                    let id = x.get("id").and_then(Value::as_str)?.to_string();
                    if !ids.contains(&id) {
                        return None;
                    }
                    let text = x.get("text").and_then(Value::as_str)?.to_string();
                    Some(TextEdit {
                        id,
                        text,
                        by: Some("ai".to_string()),
                    })
                })
                .collect();
            let changed = if edits.is_empty() {
                0
            } else {
                match edit_transcript(&dir, &dw, |n| apply_text_edits(&n, &edits)) {
                    Ok(c) => c,
                    Err(e) => return fail_cli(false, &e.to_string(), Some("bad_input"), None, None, 1),
                }
            };
            let remaining = match note_lock(&dir, || {
                let latest = read_transcript(&dir)?;
                polish::resolve(&dir, &latest, &ids)
            }) {
                Ok(r) => r,
                Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 1),
            };
            if changed > 0 {
                sync_keywords_quietly(&env.home);
            }
            emit_json_line(&json!({ "changed": changed, "remaining": remaining }));
            0
        }
        "reject" => {
            if args.len() != 2 {
                return fail_cli(false, "사용법: tractus polish <노트> reject", None, None, None, 2);
            }
            if let Err(rc) = check_polish_note(&dir, false) {
                return rc;
            }
            let ids = match read_ids() {
                Ok(s) => s,
                Err(rc) => return rc,
            };
            let remaining = match note_lock(&dir, || {
                let latest = read_transcript(&dir)?;
                polish::resolve(&dir, &latest, &ids)
            }) {
                Ok(r) => r,
                Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 1),
            };
            emit_json_line(&json!({ "remaining": remaining }));
            0
        }
        other => {
            eprintln!("알 수 없는 하위 명령: {other}");
            2
        }
    }
}
