//! 검색·AI 공급자·요약 유형·요약·회의록·질의·스마트 교정 서브커맨드.

use crate::cli_edit::take_opt_val;
use crate::cli_notes::read_stdin_json_obj;
use crate::mcp::open_embedder;
use crate::{
    doc_words, emit_event, emit_json_line, fail_cli, msg, summary_words, sync_keywords_quietly,
    ResolvedEnv,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use tractus_core::ask::{
    build_messages, done_event, evidence, finalize, parse_request, save_chat, too_long,
    transcript_sources, AskWords, ChatTurn,
};
use tractus_core::calendar_event::load_event;
use tractus_core::glossary;
use tractus_core::minutes::{self, MinutesEditError};
use tractus_core::organize::{load_folders, matching_ids, resolve_folder};
use tractus_core::polish;
use tractus_core::store::{
    apply_text_edits, edit_transcript, find_meeting_dir, is_memo, is_recorded, note_lock,
    read_transcript, seg_text, stamp, TextEdit,
};
use tractus_core::summary_io::{
    delete_summary, enhance_prompt_hash, list_summaries, read_summary_data, resolve_spec,
    summary_paths, write_enhanced, write_generic, write_summary, SpecError, DEFAULT_KEY,
    ENHANCED_KEY,
};
use tractus_core::summary_templates::{
    all_templates, delete_user_template, save_user_template, Template, TemplateError,
};
use tractus_index::ask_search::{global_sources, search_sources};
use tractus_index::{Embedder, Index, SearchFilter};
use tractus_llm::client::{ChatMessage, LlmClient};
use tractus_llm::provider::{resolve_all_env, resolve_provider, LlmError, LlmWords, Provider};
use tractus_llm::workflows;

fn llm_words(lang_en: bool) -> LlmWords {
    if lang_en {
        LlmWords::english()
    } else {
        LlmWords::korean()
    }
}

fn ask_words(lang_en: bool) -> AskWords {
    if lang_en {
        AskWords::english()
    } else {
        AskWords::korean()
    }
}

fn read_stdin_string() -> Result<String, String> {
    let mut raw = String::new();
    io::stdin()
        .read_to_string(&mut raw)
        .map_err(|e| format!("stdin 읽기 실패: {e}"))?;
    Ok(raw)
}

fn canon_dir_str(dir: &Path) -> String {
    fs::canonicalize(dir)
        .unwrap_or_else(|_| dir.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn parse_iso_date(raw: &str, flag: &str) -> Result<String, String> {
    let bytes = raw.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return Err(format!("{flag} 값은 YYYY-MM-DD 형식이어야 합니다: {raw}"));
    }
    let y: u32 = raw[0..4]
        .parse()
        .map_err(|_| format!("{flag} 값은 YYYY-MM-DD 형식이어야 합니다: {raw}"))?;
    let m: u32 = raw[5..7]
        .parse()
        .map_err(|_| format!("{flag} 값은 YYYY-MM-DD 형식이어야 합니다: {raw}"))?;
    let d: u32 = raw[8..10]
        .parse()
        .map_err(|_| format!("{flag} 값은 YYYY-MM-DD 형식이어야 합니다: {raw}"))?;
    let leap = (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400);
    let max_d = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Err(format!("{flag} 값은 올바른 날짜가 아닙니다: {raw}")),
    };
    if d == 0 || d > max_d {
        return Err(format!("{flag} 값은 올바른 날짜가 아닙니다: {raw}"));
    }
    Ok(raw.to_string())
}

fn resolve_env_provider(
    env: &ResolvedEnv,
    provider: Option<&str>,
    model: Option<&str>,
    need_model: bool,
) -> Result<(Provider, String, String), LlmError> {
    let env_map = resolve_all_env(&[&env.cwd, &env.home]);
    resolve_provider(
        provider,
        model,
        need_model,
        |k| env_map.get(k).cloned(),
        &llm_words(env.lang_en),
    )
}

fn fail_llm(events: bool, err: &LlmError) -> i32 {
    if err.code == "llm_invalid" {
        eprintln!("{}", err.message);
    }
    fail_cli(events, &err.message, Some(err.code), None, None, 1)
}

fn template_err_msg(err: &TemplateError) -> String {
    match err {
        TemplateError::NameEmpty => "이름을 입력하세요.".to_string(),
        TemplateError::NameTooLong => "이름은 40자까지입니다.".to_string(),
        TemplateError::DescTooLong => "설명은 100자까지입니다.".to_string(),
        TemplateError::PromptEmpty => "요약 방법을 입력하세요.".to_string(),
        TemplateError::PromptTooLong => "요약 방법은 4000자까지입니다.".to_string(),
        TemplateError::TooManyUserTemplates => "내 요약 유형은 50개까지 만들 수 있습니다.".to_string(),
        TemplateError::BuiltinFixed => "기본 요약 유형은 바꾸거나 지울 수 없습니다.".to_string(),
        TemplateError::NotFound => "요약 유형을 찾을 수 없습니다.".to_string(),
        TemplateError::Io(s) => s.clone(),
    }
}

fn spec_err_msg(err: &SpecError) -> String {
    match err {
        SpecError::ConflictTemplateAndCustom => "요약 유형과 직접 입력은 함께 쓸 수 없습니다.".to_string(),
        SpecError::BadInput => r#"입력은 {"prompt": "…"} 형식이어야 합니다"#.to_string(),
        SpecError::Template(t) => template_err_msg(t),
    }
}

fn minutes_edit_err_msg(err: &MinutesEditError) -> String {
    match err {
        MinutesEditError::NoMinutes => "회의록을 찾을 수 없습니다.".to_string(),
        MinutesEditError::BadEdit => "고친 회의록 형식이 맞지 않습니다.".to_string(),
        MinutesEditError::Io(s) => s.clone(),
    }
}

pub fn run_search(env: &ResolvedEnv, args: &[String]) -> i32 {
    let mut query: Option<String> = None;
    let mut limit: usize = 10;
    let mut date_from: Option<String> = None;
    let mut date_to: Option<String> = None;
    let mut tags: Vec<String> = Vec::new();
    let mut folder: Option<String> = None;
    let mut favorite = false;
    let mut as_json = false;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "-h" || a == "--help" {
            println!("사용법: tractus search <검색어> [--limit|-n N] [--from YYYY-MM-DD] [--to YYYY-MM-DD] [--tag 태그]... [--folder 폴더] [--favorite] [--json]");
            return 0;
        } else if a == "--limit" || a.starts_with("--limit=") || a == "-n" {
            let flag = if a == "-n" { "-n" } else { "--limit" };
            match take_opt_val(args, &mut i, flag) {
                Ok(v) => match v.parse::<usize>() {
                    Ok(n) => limit = n,
                    Err(_) => {
                        return fail_cli(false, &format!("{flag}는 0 이상 정수여야 합니다: {v}"), None, None, None, 2);
                    }
                },
                Err(e) => return fail_cli(false, &e, None, None, None, 2),
            }
        } else if a == "--from" || a.starts_with("--from=") {
            match take_opt_val(args, &mut i, "--from").and_then(|v| parse_iso_date(&v, "--from")) {
                Ok(d) => date_from = Some(d),
                Err(e) => return fail_cli(false, &e, None, None, None, 2),
            }
        } else if a == "--to" || a.starts_with("--to=") {
            match take_opt_val(args, &mut i, "--to").and_then(|v| parse_iso_date(&v, "--to")) {
                Ok(d) => date_to = Some(d),
                Err(e) => return fail_cli(false, &e, None, None, None, 2),
            }
        } else if a == "--tag" || a.starts_with("--tag=") {
            match take_opt_val(args, &mut i, "--tag") {
                Ok(v) => tags.push(v),
                Err(e) => return fail_cli(false, &e, None, None, None, 2),
            }
        } else if a == "--folder" || a.starts_with("--folder=") {
            match take_opt_val(args, &mut i, "--folder") {
                Ok(v) => folder = Some(v),
                Err(e) => return fail_cli(false, &e, None, None, None, 2),
            }
        } else if a == "--favorite" {
            favorite = true;
        } else if a == "--json" {
            as_json = true;
        } else if a.starts_with('-') {
            return fail_cli(false, &format!("알 수 없는 옵션: {a}"), None, None, None, 2);
        } else if query.is_none() {
            query = Some(a.to_string());
        } else {
            return fail_cli(false, &format!("인수가 너무 많습니다: {a}"), None, None, None, 2);
        }
        i += 1;
    }

    let Some(query) = query else {
        return fail_cli(false, "사용법: tractus search <검색어> [옵션]", None, None, None, 2);
    };
    let only = match matching_ids(&env.home, favorite, &tags, folder.as_deref()) {
        Ok(ids) => ids,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };
    let _ = fs::create_dir_all(&env.home);
    let mut idx = match Index::open(&env.home) {
        Ok(ix) => ix,
        Err(e) => return fail_cli(false, &format!("색인 열기 오류: {e}"), None, None, None, 1),
    };
    let (mut embedder, _) = open_embedder(&env.home, &env.cwd, &env.models_dir);
    {
        let emb_opt = embedder.as_mut().map(|e| e.as_mut() as &mut dyn Embedder);
        let _ = idx.sync(emb_opt);
    }
    let filter = SearchFilter {
        date_from: date_from.as_deref(),
        date_to: date_to.as_deref(),
        meeting_id: None,
        meeting_ids: only.as_ref(),
    };
    let res = {
        let emb_opt = embedder.as_mut().map(|e| e.as_mut() as &mut dyn Embedder);
        idx.search_with_embedder(&query, limit, &filter, emb_opt)
    };
    let res = match res {
        Ok(r) => r,
        Err(e) => return fail_cli(false, &format!("검색 오류: {e}"), None, None, None, 1),
    };
    if as_json {
        emit_json_line(&json!(res));
        return 0;
    }
    if res.hits.is_empty() {
        eprintln!("{}", msg(env.lang_en, "결과 없음", "No results"));
        return 0;
    }
    for h in &res.hits {
        println!("{} {} ({})", h.date, h.title, h.matched.join("+"));
        let tail = &h.meeting_id[h.meeting_id.len().saturating_sub(6)..];
        for s in &h.segments {
            let sid = s.get("id").and_then(Value::as_str).unwrap_or("");
            let who = s
                .get("speaker")
                .and_then(Value::as_str)
                .map(|sp| format!(" {sp}"))
                .unwrap_or_default();
            let txt: String = seg_text(s).chars().take(120).collect();
            println!("  [{tail}#{sid} {}{who}] {txt}", stamp(s));
        }
    }
    0
}

pub fn run_llm(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus llm <test [--provider P] [--model M] | models [--provider P]>");
        return 0;
    }
    let lw = llm_words(env.lang_en);
    match args[0].as_str() {
        "test" => {
            let mut provider: Option<String> = None;
            let mut model: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                let a = args[i].as_str();
                if a == "-h" || a == "--help" {
                    println!("사용법: tractus llm test [--provider P] [--model M] [--json]");
                    return 0;
                } else if a == "--provider" || a.starts_with("--provider=") {
                    match take_opt_val(args, &mut i, "--provider") {
                        Ok(v) => provider = Some(v),
                        Err(e) => return fail_cli(true, &e, Some("bad_argument"), None, None, 2),
                    }
                } else if a == "--model" || a.starts_with("--model=") {
                    match take_opt_val(args, &mut i, "--model") {
                        Ok(v) => model = Some(v),
                        Err(e) => return fail_cli(true, &e, Some("bad_argument"), None, None, 2),
                    }
                } else if a == "--json" {
                    // stdout은 항상 JSON 라인
                } else {
                    return fail_cli(
                        true,
                        &format!("알 수 없는 옵션: {a}"),
                        Some("bad_argument"),
                        None,
                        None,
                        2,
                    );
                }
                i += 1;
            }
            let (p, m, api_key) =
                match resolve_env_provider(env, provider.as_deref(), model.as_deref(), true) {
                    Ok(res) => res,
                    Err(e) => return fail_llm(true, &e),
                };
            let client = match LlmClient::new() {
                Ok(c) => c,
                Err(e) => return fail_llm(true, &e),
            };
            match client.check_connection(&p, &m, &api_key, &lw) {
                Ok(check) => {
                    emit_json_line(&json!({
                        "ok": check.ok,
                        "provider": check.provider,
                        "model": check.model,
                        "host": check.host,
                        "latency_ms": check.latency_ms,
                    }));
                    0
                }
                Err(e) => fail_llm(true, &e),
            }
        }
        "models" => {
            let mut provider: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                let a = args[i].as_str();
                if a == "-h" || a == "--help" {
                    println!("사용법: tractus llm models [--provider P] [--json]");
                    return 0;
                } else if a == "--provider" || a.starts_with("--provider=") {
                    match take_opt_val(args, &mut i, "--provider") {
                        Ok(v) => provider = Some(v),
                        Err(e) => return fail_cli(true, &e, Some("bad_argument"), None, None, 2),
                    }
                } else if a == "--json" {
                    // stdout은 항상 JSON 라인
                } else {
                    return fail_cli(
                        true,
                        &format!("알 수 없는 옵션: {a}"),
                        Some("bad_argument"),
                        None,
                        None,
                        2,
                    );
                }
                i += 1;
            }
            let (p, _, api_key) = match resolve_env_provider(env, provider.as_deref(), None, false) {
                Ok(res) => res,
                Err(e) => return fail_llm(true, &e),
            };
            let client = match LlmClient::new() {
                Ok(c) => c,
                Err(e) => return fail_llm(true, &e),
            };
            match client.list_models(&p, &api_key, &lw) {
                Ok(models) => {
                    emit_json_line(&json!({ "models": models }));
                    0
                }
                Err(e) => fail_llm(true, &e),
            }
        }
        other => {
            eprintln!("알 수 없는 하위 명령: {other}");
            2
        }
    }
}

pub fn run_templates(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus templates <list [--json] | save --name N [--description D] [--id ID] | delete ID>");
        return 0;
    }
    match args[0].as_str() {
        "list" => {
            let mut as_json = false;
            for a in &args[1..] {
                match a.as_str() {
                    "--json" => as_json = true,
                    "-h" | "--help" => {
                        println!("사용법: tractus templates list [--json]");
                        return 0;
                    }
                    other => {
                        return fail_cli(false, &format!("알 수 없는 옵션: {other}"), None, None, None, 2);
                    }
                }
            }
            let items = all_templates(&env.home, env.lang_en);
            if as_json {
                let pub_items: Vec<Value> = items.iter().map(Template::public_json).collect();
                emit_json_line(&json!({ "templates": pub_items }));
            } else {
                for t in &items {
                    println!("{}\t{}\t{}", t.id, t.name, t.description);
                }
            }
            0
        }
        "save" => {
            let mut name: Option<String> = None;
            let mut description = String::new();
            let mut tid: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                let a = args[i].as_str();
                if a == "-h" || a == "--help" {
                    println!("사용법: tractus templates save --name <이름> [--description <설명>] [--id <ID>]");
                    return 0;
                } else if a == "--name" || a.starts_with("--name=") {
                    match take_opt_val(args, &mut i, "--name") {
                        Ok(v) => name = Some(v),
                        Err(e) => return fail_cli(false, &e, Some("bad_input"), None, None, 2),
                    }
                } else if a == "--description" || a.starts_with("--description=") {
                    match take_opt_val(args, &mut i, "--description") {
                        Ok(v) => description = v,
                        Err(e) => return fail_cli(false, &e, Some("bad_input"), None, None, 2),
                    }
                } else if a == "--id" || a.starts_with("--id=") {
                    match take_opt_val(args, &mut i, "--id") {
                        Ok(v) => tid = Some(v),
                        Err(e) => return fail_cli(false, &e, Some("bad_input"), None, None, 2),
                    }
                } else {
                    return fail_cli(
                        false,
                        &format!("알 수 없는 인수: {a}"),
                        Some("bad_input"),
                        None,
                        None,
                        2,
                    );
                }
                i += 1;
            }
            let Some(name) = name else {
                return fail_cli(false, "--name 값이 필요합니다", Some("bad_input"), None, None, 2);
            };
            let req = match read_stdin_json_obj(r#"{"prompt": "…"}"#) {
                Ok(v) => v,
                Err(e) => return fail_cli(false, &e, Some("bad_input"), None, None, 2),
            };
            let Some(prompt) = req.get("prompt").and_then(Value::as_str) else {
                return fail_cli(
                    false,
                    r#"입력은 {"prompt": "…"} 형식이어야 합니다"#,
                    Some("bad_input"),
                    None,
                    None,
                    2,
                );
            };
            match save_user_template(&env.home, &name, prompt, &description, tid.as_deref()) {
                Ok(saved) => {
                    emit_json_line(&saved.public_json());
                    0
                }
                Err(e) => fail_cli(false, &template_err_msg(&e), Some("bad_input"), None, None, 2),
            }
        }
        "delete" => {
            if args.len() == 2 && matches!(args[1].as_str(), "-h" | "--help") {
                println!("사용법: tractus templates delete <ID>");
                return 0;
            }
            if args.len() != 2 {
                return fail_cli(
                    false,
                    "사용법: tractus templates delete <ID>",
                    Some("bad_input"),
                    None,
                    None,
                    2,
                );
            }
            let tid = &args[1];
            match delete_user_template(&env.home, tid) {
                Ok(()) => {
                    emit_json_line(&json!({ "deleted": tid }));
                    0
                }
                Err(e) => fail_cli(false, &template_err_msg(&e), Some("bad_input"), None, None, 2),
            }
        }
        other => {
            eprintln!("알 수 없는 하위 명령: {other}");
            2
        }
    }
}

pub fn run_summaries(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus summaries <노트> <list [--json] | delete KEY>");
        return 0;
    }
    if args.len() == 1 {
        return fail_cli(false, "하위 명령이 필요합니다: list|delete", None, None, None, 2);
    }
    if matches!(args[1].as_str(), "-h" | "--help") {
        println!("사용법: tractus summaries <노트> <list [--json] | delete KEY>");
        return 0;
    }
    let dir = match find_meeting_dir(&env.home.join("meetings"), &args[0]) {
        Ok(d) => d,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };
    match args[1].as_str() {
        "list" => {
            let mut as_json = false;
            for a in &args[2..] {
                match a.as_str() {
                    "--json" => as_json = true,
                    "-h" | "--help" => {
                        println!("사용법: tractus summaries <노트> list [--json]");
                        return 0;
                    }
                    other => {
                        return fail_cli(false, &format!("알 수 없는 옵션: {other}"), None, None, None, 2);
                    }
                }
            }
            let items = list_summaries(&dir, msg(env.lang_en, "기본 요약", "Default summary"));
            if as_json {
                emit_json_line(&json!({ "summaries": items }));
            } else {
                for x in &items {
                    println!("{}\t{}\t{}", x.key, x.name, x.title);
                }
            }
            0
        }
        "delete" => {
            if args.len() == 3 && matches!(args[2].as_str(), "-h" | "--help") {
                println!("사용법: tractus summaries <노트> delete <KEY>");
                return 0;
            }
            if args.len() != 3 {
                return fail_cli(
                    false,
                    "사용법: tractus summaries <노트> delete <KEY>",
                    Some("bad_input"),
                    None,
                    None,
                    2,
                );
            }
            let key = &args[2];
            match delete_summary(&dir, key) {
                Ok(()) => {
                    emit_json_line(&json!({ "deleted": key }));
                    0
                }
                Err(e) => fail_cli(false, &e.to_string(), Some("bad_input"), None, None, 2),
            }
        }
        other => {
            eprintln!("알 수 없는 하위 명령: {other}");
            2
        }
    }
}

pub fn run_minutes(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus minutes <노트> <show | save>");
        return 0;
    }
    if args.len() == 2 && matches!(args[1].as_str(), "-h" | "--help") {
        println!("사용법: tractus minutes <노트> <show | save>");
        return 0;
    }
    if args.len() != 2 {
        return fail_cli(false, "사용법: tractus minutes <노트> <show | save>", None, None, None, 2);
    }
    let dir = match find_meeting_dir(&env.home.join("meetings"), &args[0]) {
        Ok(d) => d,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };
    let tr = match read_transcript(&dir) {
        Ok(t) => t,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 1),
    };
    let sw = summary_words(env.lang_en);
    match args[1].as_str() {
        "show" => {
            let data = read_summary_data(&dir, minutes::KEY);
            emit_json_line(&minutes::show(data.as_ref(), &tr, &sw));
            0
        }
        "save" => {
            let raw_str = match read_stdin_string() {
                Ok(s) => s,
                Err(e) => return fail_cli(false, &e, Some("bad_input"), None, None, 2),
            };
            let req: Value = if raw_str.trim().is_empty() {
                json!({})
            } else {
                match serde_json::from_str(&raw_str) {
                    Ok(v) => v,
                    Err(e) => {
                        return fail_cli(false, &e.to_string(), Some("bad_input"), None, None, 2);
                    }
                }
            };
            let raw_min = req.get("minutes").unwrap_or(&Value::Null);
            match minutes::save_edit(&dir, &tr, raw_min, None, &sw) {
                Ok(out) => {
                    emit_json_line(&out);
                    0
                }
                Err(e) => fail_cli(
                    false,
                    &minutes_edit_err_msg(&e),
                    Some("bad_input"),
                    None,
                    None,
                    2,
                ),
            }
        }
        other => {
            eprintln!("알 수 없는 하위 명령: {other}");
            2
        }
    }
}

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

pub fn run_ask(env: &ResolvedEnv, args: &[String]) -> i32 {
    let mut question_pos: Option<String> = None;
    let mut meeting: Option<String> = None;
    let mut date_from: Option<String> = None;
    let mut date_to: Option<String> = None;
    let mut folder: Option<String> = None;
    let mut tags: Vec<String> = Vec::new();
    let mut provider: Option<String> = None;
    let mut model: Option<String> = None;
    let mut save = false;
    let mut events = false;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "-h" || a == "--help" {
            println!("사용법: tractus ask [질문] [--meeting M] [--from YYYY-MM-DD] [--to YYYY-MM-DD] [--folder F] [--tag T]... [--provider P] [--model M] [--save] [--progress-json]");
            return 0;
        } else if a == "--meeting" || a.starts_with("--meeting=") {
            match take_opt_val(args, &mut i, "--meeting") {
                Ok(v) => meeting = Some(v),
                Err(e) => return fail_cli(events, &e, None, None, None, 2),
            }
        } else if a == "--from" || a.starts_with("--from=") {
            match take_opt_val(args, &mut i, "--from").and_then(|v| parse_iso_date(&v, "--from")) {
                Ok(v) => date_from = Some(v),
                Err(e) => return fail_cli(events, &e, None, None, None, 2),
            }
        } else if a == "--to" || a.starts_with("--to=") {
            match take_opt_val(args, &mut i, "--to").and_then(|v| parse_iso_date(&v, "--to")) {
                Ok(v) => date_to = Some(v),
                Err(e) => return fail_cli(events, &e, None, None, None, 2),
            }
        } else if a == "--folder" || a.starts_with("--folder=") {
            match take_opt_val(args, &mut i, "--folder") {
                Ok(v) => folder = Some(v),
                Err(e) => return fail_cli(events, &e, None, None, None, 2),
            }
        } else if a == "--tag" || a.starts_with("--tag=") {
            match take_opt_val(args, &mut i, "--tag") {
                Ok(v) => tags.push(v),
                Err(e) => return fail_cli(events, &e, None, None, None, 2),
            }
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
        } else if a == "--save" {
            save = true;
        } else if a == "--progress-json" {
            events = true;
        } else if a.starts_with('-') {
            return fail_cli(events, &format!("알 수 없는 옵션: {a}"), None, None, None, 2);
        } else if question_pos.is_none() {
            question_pos = Some(a.to_string());
        } else {
            return fail_cli(events, &format!("인수가 너무 많습니다: {a}"), None, None, None, 2);
        }
        i += 1;
    }

    let raw_req = match question_pos {
        Some(q) => q,
        None => match read_stdin_string() {
            Ok(s) => s,
            Err(e) => return fail_cli(events, &e, None, None, None, 1),
        },
    };
    let (question, history): (String, Vec<ChatTurn>) = match parse_request(&raw_req) {
        Ok(res) => res,
        Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
    };
    if save && meeting.is_none() {
        return fail_cli(
            events,
            "--save는 --meeting과 함께만 쓸 수 있습니다 (노트 폴더의 chat.json에 저장)",
            None,
            None,
            None,
            1,
        );
    }

    let dir = match meeting.as_deref() {
        Some(m) => match find_meeting_dir(&env.home.join("meetings"), m) {
            Ok(d) => Some(d),
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
        },
        None => None,
    };

    let mut only = None;
    let mut scope_obj = serde_json::Map::new();
    if dir.is_none() {
        only = match matching_ids(&env.home, false, &tags, folder.as_deref()) {
            Ok(ids) => ids,
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
        };
        let fid = match folder.as_deref() {
            Some(f) => match resolve_folder(&env.home, f) {
                Ok(id) => id,
                Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
            },
            None => None,
        };
        let folder_name = fid.as_deref().and_then(|id| {
            load_folders(&env.home)
                .into_iter()
                .find(|f| f.id == id)
                .map(|f| f.name)
        });
        if let Some(ref f) = date_from {
            scope_obj.insert("from".into(), json!(f));
        }
        if let Some(ref t) = date_to {
            scope_obj.insert("to".into(), json!(t));
        }
        if let Some(id) = fid {
            scope_obj.insert("folder".into(), json!(id));
        } else if folder.is_some() {
            scope_obj.insert("folder".into(), json!("none"));
        }
        if let Some(fname) = folder_name {
            scope_obj.insert("folder_name".into(), json!(fname));
        }
        if !tags.is_empty() {
            scope_obj.insert("tag".into(), json!(tags));
        }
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

    let dw = doc_words(env.lang_en);
    let aw = ask_words(env.lang_en);
    let lw = llm_words(env.lang_en);
    let scope_name = if dir.is_none() { "global" } else { "meeting" };

    emit_event(events, json!({ "event": "stage", "stage": "retrieve" }));

    let mut note_mid = String::new();
    let sources: Vec<Value> = if let Some(ref d) = dir {
        let tr = match read_transcript(d) {
            Ok(t) => t,
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
        };
        note_mid = tr
            .get("meeting_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let src = transcript_sources(&tr, None, &dw.speaker);
        if is_recorded(&tr) && src.is_empty() {
            emit_event(
                events,
                json!({
                    "event": "warning",
                    "code": "not_converted",
                    "message": dw.not_converted,
                }),
            );
            eprintln!("{}", dw.not_converted);
        }
        if too_long(&src) {
            let mut idx = match Index::open(&env.home) {
                Ok(ix) => ix,
                Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
            };
            let _ = idx.sync_keywords();
            let (mut emb, _) = open_embedder(&env.home, &env.cwd, &env.models_dir);
            let filter = SearchFilter {
                meeting_id: Some(note_mid.as_str()),
                ..Default::default()
            };
            match search_sources(&mut idx, emb.as_deref_mut(), &question, &history, &filter, &dw.speaker) {
                Ok(v) => v,
                Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
            }
        } else {
            src
        }
    } else {
        let mut idx = match Index::open(&env.home) {
            Ok(ix) => ix,
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
        };
        let _ = idx.sync_keywords();
        let (mut emb, _) = open_embedder(&env.home, &env.cwd, &env.models_dir);
        let filter = SearchFilter {
            date_from: date_from.as_deref(),
            date_to: date_to.as_deref(),
            meeting_id: None,
            meeting_ids: only.as_ref(),
        };
        match global_sources(
            &mut idx,
            emb.as_deref_mut(),
            &question,
            &history,
            &filter,
            None,
            &dw.speaker,
        ) {
            Ok(v) => v,
            Err(e) => return fail_cli(events, &e.to_string(), None, None, None, 1),
        }
    };

    emit_event(events, json!({ "event": "sources", "sources": evidence(&sources) }));

    let attach_scope = |ev: &mut Value| {
        if !scope_obj.is_empty() {
            if let Some(obj) = ev.as_object_mut() {
                obj.insert("scope".into(), Value::Object(scope_obj.clone()));
            }
        }
    };

    if sources.is_empty() {
        let mut done = done_event(&aw.no_evidence, &[], None, None);
        attach_scope(&mut done);
        if save {
            if let Some(ref d) = dir {
                let turn = json!({
                    "question": question,
                    "answer": done["answer"],
                    "citations": done["citations"],
                    "provider": done["provider"],
                    "model": done["model"],
                    "no_evidence": done["no_evidence"],
                });
                if let Err(e) = save_chat(d, &note_mid, &turn, None) {
                    emit_event(events, json!({"event":"warning","code":"chat_save_failed","message":e.to_string()}));
                    eprintln!("질문 기록을 저장하지 못했습니다: {e}");
                }
            }
        }
        emit_event(events, done.clone());
        if !events {
            println!("{}", aw.no_evidence);
        }
        return 0;
    }

    emit_event(events, json!({ "event": "stage", "stage": "answer" }));
    let msgs_val = build_messages(
        &question,
        &history,
        &sources,
        scope_name,
        None,
        &aw.no_evidence,
    );
    let msgs: Vec<ChatMessage> = msgs_val
        .into_iter()
        .map(|v| ChatMessage {
            role: v["role"].as_str().unwrap_or("user").to_string(),
            content: v["content"].as_str().unwrap_or("").to_string(),
        })
        .collect();

    let mut raw_answer = String::new();
    if let Err(e) = client.stream_chat(
        &p,
        &m,
        &api_key,
        &msgs,
        |delta| {
            raw_answer.push_str(delta);
            emit_event(events, json!({ "event": "delta", "text": delta }));
        },
        &lw,
    ) {
        return fail_llm(events, &e);
    }
    if raw_answer.trim().is_empty() {
        return fail_cli(
            events,
            msg(
                env.lang_en,
                "AI가 빈 답변을 보냈습니다. 다시 질문해 주세요.",
                "The AI returned an empty response. Please ask again.",
            ),
            Some("llm_invalid"),
            None,
            None,
            1,
        );
    }
    let (answer, citations) = finalize(&raw_answer, &sources, scope_name);
    let mut done = done_event(&answer, &citations, Some(p.name), Some(&m));
    attach_scope(&mut done);

    if save {
        if let Some(ref d) = dir {
            let turn = json!({
                "question": question,
                "answer": done["answer"],
                "citations": done["citations"],
                "provider": done["provider"],
                "model": done["model"],
                "no_evidence": done["no_evidence"],
            });
            if let Err(e) = save_chat(d, &note_mid, &turn, None) {
                emit_event(
                    events,
                    json!({
                        "event": "warning",
                        "code": "chat_save_failed",
                        "message": e.to_string(),
                    }),
                );
                eprintln!("질문 기록을 저장하지 못했습니다: {e}");
            }
        }
    }
    emit_event(events, done);
    if !events {
        println!("{answer}");
        if !citations.is_empty() {
            println!("\n{}", msg(env.lang_en, "근거:", "Sources:"));
        }
        for c in &citations {
            let sid = c["segment_id"].as_str().unwrap_or("");
            let label = if dir.is_some() {
                sid.to_string()
            } else {
                let cmid = c["meeting_id"].as_str().unwrap_or("");
                format!("{cmid}#{sid}")
            };
            println!("  [{label} {}]", stamp(c));
        }
    }
    0
}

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
