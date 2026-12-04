//! `tractus notes list` 및 `tractus note <new|sample|save|title>` CLI 구현.

use crate::{
    doc_words, emit_json_line, fail_cli, msg, summary_words, sync_keywords_quietly, ResolvedEnv,
};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, IsTerminal, Read};
use std::path::PathBuf;
use tractus_core::calendar_event::{clean_event, CalendarEvent};
use tractus_core::notes::{
    apply_body, apply_title, clean_body, clean_title, create_memo, retitle_summary,
};
use tractus_core::organize::list_notes;
use tractus_core::sample_note;
use tractus_core::store::{
    edit_transcript, find_meeting_dir, is_memo, memo_lines, note_lock, read_transcript, StoreError,
};

fn canon_dir(p: PathBuf) -> String {
    fs::canonicalize(&p)
        .unwrap_or(p)
        .to_string_lossy()
        .into_owned()
}

pub fn run_notes(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus notes list [--json] [--favorite] [--tag 태그] [--folder 폴더] [--sort created|updated|title|duration] [--order asc|desc]");
        return 0;
    }
    if args[0] != "list" {
        eprintln!("알 수 없는 하위 명령: {}", args[0]);
        return 2;
    }
    let mut as_json = false;
    let mut favorite = false;
    let mut tags: Vec<String> = Vec::new();
    let mut folder: Option<String> = None;
    let mut sort = "updated".to_string();
    let mut order = "desc".to_string();

    let mut i = 0usize;
    let rest = &args[1..];
    while i < rest.len() {
        match rest[i].as_str() {
            "--json" => as_json = true,
            "--favorite" => favorite = true,
            "--tag" => {
                i += 1;
                let Some(v) = rest.get(i) else {
                    eprintln!("--tag 뒤에 값이 필요합니다");
                    return 2;
                };
                tags.push(v.clone());
            }
            "--folder" => {
                i += 1;
                let Some(v) = rest.get(i) else {
                    eprintln!("--folder 뒤에 값이 필요합니다");
                    return 2;
                };
                folder = Some(v.clone());
            }
            "--sort" => {
                i += 1;
                let Some(v) = rest.get(i) else {
                    eprintln!("--sort 뒤에 값이 필요합니다");
                    return 2;
                };
                sort = v.clone();
            }
            "--order" => {
                i += 1;
                let Some(v) = rest.get(i) else {
                    eprintln!("--order 뒤에 값이 필요합니다");
                    return 2;
                };
                order = v.clone();
            }
            "-h" | "--help" => {
                println!("사용법: tractus notes list [--json] [--favorite] [--tag 태그] [--folder 폴더] [--sort created|updated|title|duration] [--order asc|desc]");
                return 0;
            }
            other => {
                eprintln!("알 수 없는 옵션: {other}");
                return 2;
            }
        }
        i += 1;
    }

    let rows = match list_notes(
        &env.home,
        favorite,
        &tags,
        folder.as_deref(),
        &sort,
        &order,
    ) {
        Ok(r) => r,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };
    if as_json {
        emit_json_line(&json!({ "notes": rows }));
        return 0;
    }
    for r in rows {
        let star = if r.favorite { "★" } else { "-" };
        let upd: String = r.updated_at.chars().take(16).collect();
        let tags_str = r
            .tags
            .iter()
            .map(|t| format!("#{t}"))
            .collect::<Vec<_>>()
            .join(" ");
        let folder_str = r.folder.as_deref().unwrap_or("-");
        println!("{star}\t{upd}\t{}\t{}\t{tags_str}\t{folder_str}", r.kind, r.title);
    }
    0
}

pub fn run_note(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus note <new|sample|save|title>");
        return 0;
    }
    match args[0].as_str() {
        "new" => run_note_new(env, &args[1..]),
        "sample" => run_note_sample(env, &args[1..]),
        "save" => run_note_save(env, &args[1..]),
        "title" => run_note_title(env, &args[1..]),
        other => {
            eprintln!("알 수 없는 하위 명령: {other}");
            2
        }
    }
}

fn read_stdin_json_obj(shape: &str) -> Result<Value, String> {
    let mut raw = String::new();
    io::stdin()
        .read_to_string(&mut raw)
        .map_err(|e| e.to_string())?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("입력은 {shape} 형식이어야 합니다"));
    }
    let val: Value =
        serde_json::from_str(trimmed).map_err(|_| format!("입력은 {shape} 형식이어야 합니다"))?;
    if !val.is_object() {
        return Err(format!("입력은 {shape} 형식이어야 합니다"));
    }
    Ok(val)
}

fn run_note_new(env: &ResolvedEnv, args: &[String]) -> i32 {
    let mut cli_title: Option<String> = None;
    let mut cli_body: Option<String> = None;
    let mut _as_json = false;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--title" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("--title 뒤에 제목이 필요합니다");
                    return 2;
                };
                cli_title = Some(v.clone());
            }
            "--body" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("--body 뒤에 본문이 필요합니다");
                    return 2;
                };
                cli_body = Some(v.clone());
            }
            "--json" => _as_json = true,
            "-h" | "--help" => {
                println!("사용법: tractus note new [--title 제목] [--body 본문] [--json]");
                return 0;
            }
            other => {
                eprintln!("알 수 없는 옵션: {other}");
                return 2;
            }
        }
        i += 1;
    }

    let mut stdin_title: Option<String> = None;
    let mut stdin_body: Option<String> = None;
    let mut event: Option<CalendarEvent> = None;

    if cli_body.is_none() && !io::stdin().is_terminal() {
        let mut raw = String::new();
        if io::stdin().read_to_string(&mut raw).is_err() {
            return fail_cli(false, "stdin 읽기 실패", None, None, None, 2);
        }
        if !raw.trim().is_empty() {
            let val: Value = match serde_json::from_str::<Value>(raw.trim()) {
                Ok(v) if v.is_object() => v,
                _ => {
                    return fail_cli(
                        false,
                        msg(
                            env.lang_en,
                            r#"입력은 {"title": "…", "body": "…"} 형식이어야 합니다"#,
                            r#"Input must be {"title": "…", "body": "…"}"#,
                        ),
                        None,
                        None,
                        None,
                        2,
                    );
                }
            };
            if let Some(v) = val.get("title") {
                if !v.is_null() && !v.is_string() {
                    return fail_cli(
                        false,
                        msg(
                            env.lang_en,
                            r#"입력은 {"title": "…", "body": "…"} 형식이어야 합니다"#,
                            r#"Input must be {"title": "…", "body": "…"}"#,
                        ),
                        None,
                        None,
                        None,
                        2,
                    );
                }
                stdin_title = v.as_str().map(String::from);
            }
            if let Some(v) = val.get("body") {
                if !v.is_null() && !v.is_string() {
                    return fail_cli(
                        false,
                        msg(
                            env.lang_en,
                            r#"입력은 {"title": "…", "body": "…"} 형식이어야 합니다"#,
                            r#"Input must be {"title": "…", "body": "…"}"#,
                        ),
                        None,
                        None,
                        None,
                        2,
                    );
                }
                stdin_body = v.as_str().map(String::from);
            }
            if let Some(ev_raw) = val.get("event") {
                if !ev_raw.is_null() {
                    event = clean_event(ev_raw);
                    if event.is_none() {
                        return fail_cli(
                            false,
                            msg(
                                env.lang_en,
                                "일정 정보가 올바르지 않습니다",
                                "Invalid calendar event payload.",
                            ),
                            None,
                            None,
                            None,
                            2,
                        );
                    }
                }
            }
        }
    }

    let final_title = cli_title.or(stdin_title);
    let final_body = cli_body.or(stdin_body).unwrap_or_default();
    let tpl = msg(env.lang_en, "메모 {time}", "Memo {time}");
    let dw = doc_words(env.lang_en);
    let (dir, note) = match create_memo(
        &env.home.join("meetings"),
        final_title.as_deref(),
        &final_body,
        event.as_ref(),
        tpl,
        &dw,
    ) {
        Ok(res) => res,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };
    sync_keywords_quietly(&env.home);
    emit_json_line(&json!({
        "meeting_id": note["meeting_id"],
        "meeting_dir": canon_dir(dir),
    }));
    0
}

fn run_note_sample(env: &ResolvedEnv, args: &[String]) -> i32 {
    for a in args {
        match a.as_str() {
            "--json" => {}
            "-h" | "--help" => {
                println!("사용법: tractus note sample [--json]");
                return 0;
            }
            other => {
                eprintln!("알 수 없는 옵션: {other}");
                return 2;
            }
        }
    }
    let dw = doc_words(env.lang_en);
    let sw = summary_words(env.lang_en);
    let maker = msg(env.lang_en, "자동 정리", "Auto summary");
    let (dir, mid, created) = match sample_note::create(&env.home, env.lang_en, maker, &dw, &sw) {
        Ok(res) => res,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 1),
    };
    emit_json_line(&json!({
        "meeting_id": mid,
        "meeting_dir": canon_dir(dir),
        "created": created,
    }));
    0
}

fn run_note_save(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.len() != 1 || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus note save <노트>");
        return if args.len() == 1 { 0 } else { 2 };
    }
    let dir = match find_meeting_dir(&env.home.join("meetings"), &args[0]) {
        Ok(d) => d,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };
    let req = match read_stdin_json_obj(r#"{"body": "…"}"#) {
        Ok(v) => v,
        Err(e) => return fail_cli(false, &e, None, None, None, 2),
    };
    let Some(raw_body) = req.get("body").and_then(Value::as_str) else {
        return fail_cli(false, r#"입력은 {"body": "…"} 형식이어야 합니다"#, None, None, None, 2);
    };
    let body = match clean_body(raw_body) {
        Ok(b) => b,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };
    let dw = doc_words(env.lang_en);
    let (changed, count, kind) = match edit_transcript(&dir, &dw, |t| {
        let (new, changed) = apply_body(&t, &body)?;
        let count = if is_memo(&new) {
            new.get("segments")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        } else {
            memo_lines(&new).len()
        };
        let kind = if is_memo(&new) { "memo" } else { "recording" };
        Ok((new, (changed, count, kind)))
    }) {
        Ok(res) => res,
        Err(StoreError::Io(e) | StoreError::Json(e)) => {
            return fail_cli(false, &e, None, None, None, 1);
        }
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };
    if changed {
        sync_keywords_quietly(&env.home);
    }
    emit_json_line(&json!({
        "saved": true,
        "segments": count,
        "changed": changed,
        "kind": kind,
    }));
    0
}

fn run_note_title(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.len() != 1 || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus note title <노트>");
        return if args.len() == 1 { 0 } else { 2 };
    }
    let dir = match find_meeting_dir(&env.home.join("meetings"), &args[0]) {
        Ok(d) => d,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };
    let req = match read_stdin_json_obj(r#"{"title": "…"}"#) {
        Ok(v) => v,
        Err(e) => return fail_cli(false, &e, None, None, None, 2),
    };
    let Some(raw_title) = req.get("title").and_then(Value::as_str) else {
        return fail_cli(false, r#"입력은 {"title": "…"} 형식이어야 합니다"#, None, None, None, 2);
    };
    let title = match clean_title(raw_title) {
        Ok(t) => t,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };
    let dw = doc_words(env.lang_en);
    if let Err(e) = note_lock(&dir, || {
        edit_transcript(&dir, &dw, |t| Ok((apply_title(&t, &title)?, ())))?;
        retitle_summary(&dir, &title);
        Ok(())
    }) {
        return fail_cli(false, &e.to_string(), None, None, None, 2);
    }
    if let Ok(tr) = read_transcript(&dir) {
        let _ = tr;
    }
    sync_keywords_quietly(&env.home);
    emit_json_line(&json!({ "title": title }));
    0
}
