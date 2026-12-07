//! `tractus ask` 서브커맨드 (노트 질의·전체 검색 질의·스트리밍 답변).

use super::{
    ask_words, fail_llm, llm_words, parse_iso_date, read_stdin_string, resolve_env_provider,
};
use crate::cli_edit::take_opt_val;
use crate::mcp::open_embedder;
use crate::{doc_words, emit_event, fail_cli, msg, ResolvedEnv};
use serde_json::{json, Value};
use tractus_core::ask::{
    build_messages, done_event, evidence, finalize, parse_request, save_chat, too_long,
    transcript_sources, ChatTurn,
};
use tractus_core::organize::{load_folders, matching_ids, resolve_folder};
use tractus_core::store::{find_meeting_dir, is_recorded, read_transcript, stamp};
use tractus_index::ask_search::{global_sources, search_sources};
use tractus_index::{Index, SearchFilter};
use tractus_llm::client::{ChatMessage, LlmClient};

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

