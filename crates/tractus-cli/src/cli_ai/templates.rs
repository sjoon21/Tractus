//! `tractus templates`, `summaries`, `minutes` 서브커맨드.

use super::{
    minutes_edit_err_msg, read_stdin_string, template_err_msg,
};
use crate::cli_edit::take_opt_val;
use crate::cli_notes::read_stdin_json_obj;
use crate::{emit_json_line, fail_cli, msg, summary_words, ResolvedEnv};
use serde_json::{json, Value};
use tractus_core::minutes;
use tractus_core::store::{find_meeting_dir, read_transcript};
use tractus_core::summary_io::{delete_summary, list_summaries, read_summary_data};
use tractus_core::summary_templates::{all_templates, delete_user_template, save_user_template, Template};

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

