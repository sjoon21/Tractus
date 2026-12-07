//! `tractus summarize` 서브커맨드 (기본 요약·유형별 요약·회의록·노트 완성).

use super::{
    canon_dir_str, fail_llm, llm_words, read_stdin_string, resolve_env_provider, spec_err_msg,
    template_err_msg,
};
use crate::cli_edit::take_opt_val;
use crate::{
    doc_words, emit_event, fail_cli, msg, summary_words, sync_keywords_quietly, ResolvedEnv,
};
use serde_json::{json, Value};
use tractus_core::calendar_event::load_event;
use tractus_core::glossary;
use tractus_core::minutes;
use tractus_core::store::{find_meeting_dir, is_memo, is_recorded, read_transcript};
use tractus_core::summary_io::{
    enhance_prompt_hash, resolve_spec, summary_paths, write_enhanced, write_generic, write_summary,
    DEFAULT_KEY, ENHANCED_KEY,
};
use tractus_llm::client::LlmClient;
use tractus_llm::workflows;

pub fn run_summarize(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() {
        println!("사용법: tractus summarize <노트> [--provider P] [--model M] [--template T | --custom] [--progress-json]");
        return 2;
    }
    let mut meeting: Option<String> = None;
    let mut provider: Option<String> = None;
    let mut model: Option<String> = None;
    let mut template: Option<String> = None;
    let mut custom = false;
    let mut events = false;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "-h" || a == "--help" {
            println!("사용법: tractus summarize <노트> [--provider P] [--model M] [--template T | --custom] [--progress-json]");
            return 0;
        } else if a == "--provider" || a.starts_with("--provider=") {
            match take_opt_val(args, &mut i, "--provider") {
                Ok(v) => provider = Some(v),
                Err(e) => return fail_cli(events, &e, Some("bad_input"), None, None, 2),
            }
        } else if a == "--model" || a.starts_with("--model=") {
            match take_opt_val(args, &mut i, "--model") {
                Ok(v) => model = Some(v),
                Err(e) => return fail_cli(events, &e, Some("bad_input"), None, None, 2),
            }
        } else if a == "--template" || a.starts_with("--template=") {
            match take_opt_val(args, &mut i, "--template") {
                Ok(v) => template = Some(v),
                Err(e) => return fail_cli(events, &e, Some("bad_input"), None, None, 2),
            }
        } else if a == "--custom" {
            custom = true;
        } else if a == "--progress-json" {
            events = true;
        } else if a.starts_with('-') {
            return fail_cli(events, &format!("알 수 없는 옵션: {a}"), Some("bad_input"), None, None, 2);
        } else if meeting.is_none() {
            meeting = Some(a.to_string());
        } else {
            return fail_cli(events, &format!("인수가 너무 많습니다: {a}"), Some("bad_input"), None, None, 2);
        }
        i += 1;
    }

    let Some(meeting) = meeting else {
        return fail_cli(
            events,
            "사용법: tractus summarize <노트> [옵션]",
            Some("bad_input"),
            None,
            None,
            2,
        );
    };
    let dir = match find_meeting_dir(&env.home.join("meetings"), &meeting) {
        Ok(d) => d,
        Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 2),
    };
    if custom && template.is_some() {
        return fail_cli(
            events,
            msg(
                env.lang_en,
                "요약 유형과 직접 입력은 함께 쓸 수 없습니다.",
                "Cannot combine --template and --custom.",
            ),
            Some("bad_input"),
            None,
            None,
            2,
        );
    }

    let dw = doc_words(env.lang_en);
    let sw = summary_words(env.lang_en);
    let lw = llm_words(env.lang_en);

    let custom_raw = if custom {
        match read_stdin_string() {
            Ok(s) => Some(s),
            Err(e) => return fail_cli(events, &e, Some("bad_input"), None, None, 2),
        }
    } else {
        None
    };

    let tr = match read_transcript(&dir) {
        Ok(t) => t,
        Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
    };
    let mid = tr
        .get("meeting_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let empty_segs = tr
        .get("segments")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty);

    if template.as_deref() == Some(ENHANCED_KEY) {
        if is_memo(&tr) {
            return fail_cli(
                events,
                msg(env.lang_en, "녹음이 없는 노트는 노트를 완성할 수 없습니다", "Cannot enhance a note without recording"),
                Some("no_recording"),
                None,
                None,
                2,
            );
        }
        if is_recorded(&tr) {
            return fail_cli(events, &dw.not_converted, Some("not_converted"), None, None, 2);
        }
        if empty_segs {
            return fail_cli(
                events,
                msg(env.lang_en, "인식된 대화가 없어 노트를 완성할 수 없습니다", "No speech segments to enhance"),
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
        emit_event(events, json!({ "event": "stage", "stage": "summarize" }));
        let res = match workflows::enhance_note(
            &client,
            &p,
            &m,
            &api_key,
            &tr,
            &dir,
            env.lang_en,
            &sw,
            &lw,
        ) {
            Ok(r) => r,
            Err(e) => return fail_llm(events, &e),
        };
        let title = res.get("title").and_then(Value::as_str).unwrap_or("");
        let sections = res.get("sections").unwrap_or(&Value::Null);
        let key = match write_enhanced(
            &dir,
            &tr,
            title,
            sections,
            p.name,
            &m,
            &enhance_prompt_hash(env.lang_en),
            None,
            &sw,
        ) {
            Ok(k) => k,
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
        };
        emit_event(
            events,
            json!({
                "event": "done",
                "meeting_id": mid,
                "meeting_dir": canon_dir_str(&dir),
                "summary_key": key,
            }),
        );
        return 0;
    }

    if template.as_deref() == Some(minutes::KEY) {
        if is_memo(&tr) {
            return fail_cli(
                events,
                msg(env.lang_en, "녹음이 없는 노트는 회의록을 만들 수 없습니다", "Cannot build minutes without recording"),
                Some("no_recording"),
                None,
                None,
                2,
            );
        }
        if is_recorded(&tr) {
            return fail_cli(events, &dw.not_converted, Some("not_converted"), None, None, 2);
        }
        if empty_segs {
            return fail_cli(
                events,
                msg(env.lang_en, "인식된 대화가 없어 회의록을 만들 수 없습니다", "No speech segments for minutes"),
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
        emit_event(events, json!({ "event": "stage", "stage": "summarize" }));
        let res = match workflows::make_minutes(
            &client,
            &p,
            &m,
            &api_key,
            &tr,
            &terms,
            env.lang_en,
            &lw,
        ) {
            Ok(r) => r,
            Err(e) => return fail_llm(events, &e),
        };
        let ev_val = load_event(&dir).and_then(|ev| serde_json::to_value(ev).ok());
        let people = minutes::attendees(&tr, ev_val.as_ref());
        let key = match minutes::write(&dir, &tr, &res, &people, p.name, &m, None, &sw, env.lang_en)
        {
            Ok(k) => k,
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
        };
        emit_event(
            events,
            json!({
                "event": "done",
                "meeting_id": mid,
                "meeting_dir": canon_dir_str(&dir),
                "summary_key": key,
            }),
        );
        return 0;
    }

    let spec = match resolve_spec(
        &env.home,
        template.as_deref(),
        custom_raw.as_deref(),
        env.lang_en,
        &sw.custom_name,
    ) {
        Ok(s) => s,
        Err(e) => return fail_cli(events, &spec_err_msg(&e), Some("bad_input"), None, None, 2),
    };
    if is_recorded(&tr) {
        return fail_cli(events, &dw.not_converted, Some("not_converted"), None, None, 2);
    }
    if empty_segs {
        let msg_txt = if is_memo(&tr) {
            msg(env.lang_en, "메모가 비어 있어 요약할 수 없습니다", "Memo is empty")
        } else {
            msg(env.lang_en, "인식된 대화가 없어 요약할 수 없습니다", "No speech segments to summarize")
        };
        return fail_cli(events, msg_txt, Some("no_segments"), None, None, 1);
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
    emit_event(events, json!({ "event": "stage", "stage": "summarize" }));

    let key = if spec.is_default() {
        let res =
            match workflows::summarize_default(&client, &p, &m, &api_key, &tr, env.lang_en, &lw) {
                Ok(r) => r,
                Err(e) => return fail_llm(events, &e),
            };
        if let Err(e) = write_summary(&dir, &res, &tr, p.name, &m, None, &sw) {
            return fail_cli(events, &e.to_string(), Some("bad_input"), None, None, 2);
        }
        emit_event(events, json!({ "event": "stage", "stage": "index" }));
        sync_keywords_quietly(&env.home);
        DEFAULT_KEY.to_string()
    } else {
        let res = match workflows::summarize_generic(
            &client,
            &p,
            &m,
            &api_key,
            &tr,
            &spec,
            env.lang_en,
            &lw,
        ) {
            Ok(r) => r,
            Err(e) => return fail_llm(events, &e),
        };
        match write_generic(&env.home, &dir, &spec, &res, &tr, p.name, &m, None, &sw) {
            Ok(k) => k,
            Err(e) => return fail_cli(events, &template_err_msg(&e), Some("bad_input"), None, None, 2),
        }
    };
    emit_event(
        events,
        json!({
            "event": "done",
            "meeting_id": mid,
            "meeting_dir": canon_dir_str(&dir),
            "summary_key": key,
        }),
    );
    if !events {
        if let Ok((_, md_path)) = summary_paths(&dir, &key) {
            eprintln!("완료: {}", md_path.display());
        }
    }
    0
}

