//! `tractus search` 및 `tractus llm` 서브커맨드.

use super::{fail_llm, llm_words, parse_iso_date, resolve_env_provider};
use crate::cli_edit::take_opt_val;
use crate::mcp::open_embedder;
use crate::{emit_json_line, fail_cli, msg, ResolvedEnv};
use serde_json::{json, Value};
use std::fs;
use tractus_core::organize::matching_ids;
use tractus_core::store::{seg_text, stamp};
use tractus_index::{Embedder, Index, SearchFilter};
use tractus_llm::client::LlmClient;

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

