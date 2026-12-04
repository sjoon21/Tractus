//! 용어집·화자·다시 그리기·세그먼트 수정·내보내기·Obsidian 서브커맨드.

use crate::cli_notes::read_stdin_json_obj;
use crate::{doc_words, emit_json_line, fail_cli, msg, sync_keywords_quietly, ResolvedEnv};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use tractus_core::export::{
    render_export, write_bytes_atomic, ExportError, ExportWords, FORMATS, PARTS,
};
use tractus_core::glossary::{self, RenameError};
use tractus_core::obsidian::{self, ObsidianError, ObsidianWords};
use tractus_core::store::{
    apply_speaker_edit, apply_text_edits, edit_transcript, find_meeting_dir, hms, is_memo,
    is_recorded, note_lock, read_transcript, render_files, speaker_name, SpeakerEdit, StoreError,
    TextEdit,
};
use tractus_core::summary_io::read_summary_data;

const GLOSSARY_HEADER_KO: &str = "# 자주 쓰는 단어\n\n녹음을 텍스트로 변환할 때 이 단어들을 더 정확하게 인식합니다. 한 줄에 하나씩 `- 단어` 형식으로 적습니다.\n\n";
const GLOSSARY_HEADER_EN: &str = "# Custom vocabulary\n\nThese words are recognized more accurately when recordings are transcribed. Write one per line as `- word`.\n\n";

fn export_words(lang_en: bool) -> ExportWords {
    if lang_en {
        ExportWords::english()
    } else {
        ExportWords::korean()
    }
}

fn obsidian_words(lang_en: bool) -> ObsidianWords {
    if lang_en {
        ObsidianWords::english()
    } else {
        ObsidianWords::korean()
    }
}

fn expand_tilde(raw: &Path) -> PathBuf {
    let s = raw.to_string_lossy();
    if let Some(rest) = s
        .strip_prefix("~/")
        .or_else(|| (s == "~").then_some(""))
    {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            return if rest.is_empty() {
                PathBuf::from(home)
            } else {
                PathBuf::from(home).join(rest)
            };
        }
    }
    raw.to_path_buf()
}

pub(crate) fn take_opt_val(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    if let Some(rest) = args[*i].strip_prefix(&format!("{flag}=")) {
        return Ok(rest.to_string());
    }
    *i += 1;
    if *i >= args.len() {
        return Err(format!("{flag} 값이 필요합니다"));
    }
    Ok(args[*i].clone())
}

fn split_double_dash(args: &[String]) -> (&[String], &[String]) {
    if let Some(pos) = args.iter().position(|a| a == "--") {
        (&args[..pos], &args[pos + 1..])
    } else {
        (args, &[])
    }
}

pub fn run_glossary(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus glossary <list|add|remove|rename>");
        return 0;
    }
    let path = env.home.join(glossary::FILE);
    match args[0].as_str() {
        "list" => {
            let mut as_json = false;
            for arg in &args[1..] {
                match arg.as_str() {
                    "--json" => as_json = true,
                    "-h" | "--help" => {
                        println!("사용법: tractus glossary list [--json]");
                        return 0;
                    }
                    other => {
                        return fail_cli(false, &format!("알 수 없는 옵션: {other}"), None, None, None, 2);
                    }
                }
            }
            let mut terms = match glossary::load(&path) {
                Ok(t) => t,
                Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 1),
            };
            terms.reverse();
            if as_json {
                emit_json_line(&json!({ "terms": terms, "max": glossary::HOTWORDS_MAX }));
            } else {
                println!("{}", terms.join("\n"));
            }
            0
        }
        "add" => {
            let (before_dd, after_dd) = split_double_dash(&args[1..]);
            let mut terms = Vec::new();
            for a in before_dd {
                if a == "-h" || a == "--help" {
                    println!("사용법: tractus glossary add [--] <용어...>");
                    return 0;
                } else if a.starts_with('-') {
                    return fail_cli(false, &format!("알 수 없는 옵션: {a}"), None, None, None, 2);
                } else {
                    terms.push(a.clone());
                }
            }
            terms.extend(after_dd.iter().cloned());
            if terms.is_empty() {
                return fail_cli(false, "추가할 용어를 하나 이상 입력하세요", None, None, None, 2);
            }
            let header = msg(env.lang_en, GLOSSARY_HEADER_KO, GLOSSARY_HEADER_EN);
            match glossary::add(&path, &terms, header) {
                Ok(out) => {
                    emit_json_line(&json!({ "added": out.added.len(), "skipped": out.skipped.len() }));
                    0
                }
                Err(e) => fail_cli(false, &e.to_string(), None, None, None, 1),
            }
        }
        "remove" => {
            let (before_dd, after_dd) = split_double_dash(&args[1..]);
            let mut terms = Vec::new();
            for a in before_dd {
                if a == "-h" || a == "--help" {
                    println!("사용법: tractus glossary remove [--] <용어...>");
                    return 0;
                } else if a.starts_with('-') {
                    return fail_cli(false, &format!("알 수 없는 옵션: {a}"), None, None, None, 2);
                } else {
                    terms.push(a.clone());
                }
            }
            terms.extend(after_dd.iter().cloned());
            if terms.is_empty() {
                return fail_cli(false, "지울 용어를 하나 이상 입력하세요", None, None, None, 2);
            }
            match glossary::remove(&path, &terms) {
                Ok(removed) => {
                    emit_json_line(&json!({ "removed": removed }));
                    0
                }
                Err(e) => fail_cli(false, &e.to_string(), None, None, None, 1),
            }
        }
        "rename" => {
            let (before_dd, after_dd) = split_double_dash(&args[1..]);
            let mut pos = Vec::new();
            for a in before_dd {
                if a == "-h" || a == "--help" {
                    println!("사용법: tractus glossary rename [--] <옛 용어> <새 용어>");
                    return 0;
                } else if a.starts_with('-') {
                    return fail_cli(false, &format!("알 수 없는 옵션: {a}"), None, None, None, 2);
                } else {
                    pos.push(a.clone());
                }
            }
            pos.extend(after_dd.iter().cloned());
            if pos.len() != 2 {
                return fail_cli(false, "사용법: tractus glossary rename <옛 용어> <새 용어>", None, None, None, 2);
            }
            match glossary::rename(&path, &pos[0], &pos[1]) {
                Ok(changed) => {
                    emit_json_line(&json!({ "changed": changed }));
                    0
                }
                Err(RenameError::InvalidTerm) => fail_cli(
                    false,
                    &format!("사전 단어는 1~{}자로 적어 주세요.", glossary::TERM_MAX),
                    None,
                    None,
                    None,
                    2,
                ),
                Err(RenameError::Io(e)) => fail_cli(false, &e.to_string(), None, None, None, 1),
            }
        }
        other => {
            eprintln!("알 수 없는 하위 명령: {other}");
            2
        }
    }
}

pub fn run_speakers(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus speakers <노트> <list|rename|set|merge|dismiss>");
        return 0;
    }
    if args.len() == 1 {
        return fail_cli(false, "하위 명령이 필요합니다: list|rename|set|merge|dismiss", None, None, None, 2);
    }
    if matches!(args[1].as_str(), "-h" | "--help") {
        println!("사용법: tractus speakers <노트> <list|rename|set|merge|dismiss>");
        return 0;
    }
    let dir = match find_meeting_dir(&env.home.join("meetings"), &args[0]) {
        Ok(d) => d,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };
    let sub = args[1].as_str();
    let rest = &args[2..];
    match sub {
        "list" => run_speakers_list(&dir, env.lang_en, rest),
        "rename" => {
            if rest.len() == 1 && matches!(rest[0].as_str(), "-h" | "--help") {
                println!("사용법: tractus speakers <노트> rename <라벨> <이름>");
                return 0;
            }
            if rest.len() != 2 {
                return fail_cli(false, "사용법: tractus speakers <노트> rename <라벨> <이름>", None, None, None, 2);
            }
            edit_speakers(env, &dir, SpeakerEdit::Rename { label: &rest[0], name: &rest[1] })
        }
        "set" => {
            if rest.len() == 1 && matches!(rest[0].as_str(), "-h" | "--help") {
                println!("사용법: tractus speakers <노트> set <세그먼트 ID> <라벨|new>");
                return 0;
            }
            if rest.len() != 2 {
                return fail_cli(false, "사용법: tractus speakers <노트> set <세그먼트 ID> <라벨|new>", None, None, None, 2);
            }
            edit_speakers(env, &dir, SpeakerEdit::Set { segment: &rest[0], label: &rest[1] })
        }
        "merge" => {
            if rest.len() == 1 && matches!(rest[0].as_str(), "-h" | "--help") {
                println!("사용법: tractus speakers <노트> merge <SRC> <DST>");
                return 0;
            }
            if rest.len() != 2 {
                return fail_cli(false, "사용법: tractus speakers <노트> merge <SRC> <DST>", None, None, None, 2);
            }
            edit_speakers(env, &dir, SpeakerEdit::Merge { src: &rest[0], dst: &rest[1] })
        }
        "dismiss" => {
            if rest.len() == 1 && matches!(rest[0].as_str(), "-h" | "--help") {
                println!("사용법: tractus speakers <노트> dismiss <라벨>");
                return 0;
            }
            if rest.len() != 1 {
                return fail_cli(false, "사용법: tractus speakers <노트> dismiss <라벨>", None, None, None, 2);
            }
            edit_speakers(env, &dir, SpeakerEdit::Dismiss { label: &rest[0] })
        }
        other => {
            eprintln!("알 수 없는 하위 명령: {other}");
            2
        }
    }
}

fn run_speakers_list(dir: &Path, lang_en: bool, args: &[String]) -> i32 {
    let mut as_json = false;
    for arg in args {
        match arg.as_str() {
            "--json" => as_json = true,
            "-h" | "--help" => {
                println!("사용법: tractus speakers <노트> list [--json]");
                return 0;
            }
            other => {
                return fail_cli(false, &format!("알 수 없는 옵션: {other}"), None, None, None, 2);
            }
        }
    }
    let note = match read_transcript(dir) {
        Ok(n) => n,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 1),
    };
    let segs = note
        .get("segments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut rows = Vec::new();
    if let Some(spks) = note.get("speakers").and_then(Value::as_object) {
        for (label, info) in spks {
            let mut count = 0usize;
            let mut talk = 0.0f64;
            for s in segs {
                if s.get("speaker").and_then(Value::as_str) == Some(label.as_str()) {
                    count += 1;
                    let start = s.get("start").and_then(Value::as_f64).unwrap_or(0.0);
                    let end = s.get("end").and_then(Value::as_f64).unwrap_or(0.0);
                    talk += (end - start).max(0.0);
                }
            }
            let talk_sec = (talk * 100.0).round() / 100.0;
            let name = info.get("name").cloned().unwrap_or(Value::Null);
            let suggested = info.get("suggested").cloned().unwrap_or(Value::Null);
            let display = speaker_name(&note, Some(label));
            rows.push(json!({
                "label": label,
                "name": name,
                "display": display,
                "suggested": suggested,
                "segments": count,
                "talk_sec": talk_sec,
            }));
        }
    }
    if as_json {
        emit_json_line(&json!({
            "meeting_id": note.get("meeting_id").cloned().unwrap_or(Value::Null),
            "speakers": rows,
            "diarization": note.get("diarization").cloned().unwrap_or(Value::Null),
        }));
        return 0;
    }
    if rows.is_empty() {
        println!(
            "{}",
            msg(
                lang_en,
                "화자 정보가 없습니다 (화자 분리 없이 전사됨). `tractus speakers <노트> set <세그먼트> new`로 직접 붙일 수 있습니다",
                "No speaker info (transcribed without diarization). Add one with `tractus speakers <note> set <segment> new`",
            )
        );
        return 0;
    }
    for r in &rows {
        let label = r["label"].as_str().unwrap_or("");
        let name = r["name"].as_str().unwrap_or("-");
        let count = r["segments"].as_u64().unwrap_or(0);
        let talk = r["talk_sec"].as_f64().unwrap_or(0.0);
        let hint = if let Some(sug) = r.get("suggested").and_then(Value::as_object) {
            let sname = sug.get("name").and_then(Value::as_str).unwrap_or("");
            let score = sug.get("score").and_then(Value::as_f64).unwrap_or(0.0);
            format!("\t{sname}? (자동 인식 {:.0}%)", score * 100.0)
        } else {
            String::new()
        };
        println!("{label}\t{name}\t세그먼트 {count}개\t{}{hint}", hms(talk));
    }
    0
}

fn edit_speakers(env: &ResolvedEnv, dir: &Path, edit: SpeakerEdit<'_>) -> i32 {
    let note = match read_transcript(dir) {
        Ok(n) => n,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 1),
    };
    let dw = doc_words(env.lang_en);
    if is_memo(&note) {
        return fail_cli(
            false,
            msg(env.lang_en, "메모에는 참석자를 지정할 수 없습니다.", "Cannot assign speakers on a memo."),
            None,
            None,
            None,
            2,
        );
    }
    if is_recorded(&note) {
        return fail_cli(false, &dw.not_converted, Some("not_converted"), None, None, 2);
    }
    if let Err(e) = edit_transcript(dir, &dw, |n| Ok((apply_speaker_edit(&n, edit)?, ()))) {
        return fail_cli(false, &e.to_string(), None, None, None, 1);
    }
    sync_keywords_quietly(&env.home);
    eprintln!("저장했습니다: {}", dir.join("transcript.json").display());
    0
}

pub fn run_render(env: &ResolvedEnv, args: &[String]) -> i32 {
    let mut meeting: Option<String> = None;
    let mut all_notes = false;
    for arg in args {
        match arg.as_str() {
            "--all" => all_notes = true,
            "-h" | "--help" => {
                println!("사용법: tractus render [<노트> | --all]");
                return 0;
            }
            other if other.starts_with('-') => {
                return fail_cli(false, &format!("알 수 없는 옵션: {other}"), None, None, None, 2);
            }
            other if meeting.is_none() => meeting = Some(other.to_string()),
            other => {
                return fail_cli(false, &format!("인수가 너무 많습니다: {other}"), None, None, None, 2);
            }
        }
    }
    if meeting.is_none() == !all_notes {
        return fail_cli(false, "노트 하나 또는 --all 중 하나만 지정하세요", None, None, None, 2);
    }
    let dirs: Vec<PathBuf> = if all_notes {
        let mut list = Vec::new();
        if let Ok(rd) = fs::read_dir(env.home.join("meetings")) {
            for ent in rd.flatten() {
                let d = ent.path();
                if d.join("transcript.json").is_file() {
                    list.push(d);
                }
            }
        }
        list.sort();
        list
    } else {
        let d = match find_meeting_dir(&env.home.join("meetings"), meeting.as_deref().unwrap()) {
            Ok(d) => d,
            Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
        };
        vec![d]
    };

    let dw = doc_words(env.lang_en);
    let mut rendered = 0usize;
    for d in dirs {
        let res = note_lock(&d, || {
            let tr = read_transcript(&d)?;
            render_files(&d, &tr, &dw)
        });
        match res {
            Ok(()) => rendered += 1,
            Err(e) => {
                if !all_notes {
                    return fail_cli(false, &format!("문서를 다시 만들지 못했습니다: {e}"), None, None, None, 1);
                }
                eprintln!(
                    "건너뜀: {}: {e}",
                    d.file_name().and_then(|n| n.to_str()).unwrap_or("")
                );
            }
        }
    }
    emit_json_line(&json!({ "rendered": rendered }));
    0
}

pub fn run_segments(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("사용법: tractus segments <노트> edit");
        return 0;
    }
    if args.len() == 2 && matches!(args[1].as_str(), "-h" | "--help") {
        println!("사용법: tractus segments <노트> edit");
        return 0;
    }
    if args.len() != 2 || args[1] != "edit" {
        return fail_cli(false, "사용법: tractus segments <노트> edit", None, None, None, 2);
    }
    let dir = match find_meeting_dir(&env.home.join("meetings"), &args[0]) {
        Ok(d) => d,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };
    let note = match read_transcript(&dir) {
        Ok(n) => n,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 1),
    };
    let dw = doc_words(env.lang_en);
    if is_memo(&note) {
        return fail_cli(
            false,
            msg(env.lang_en, "메모의 내용은 메모 화면에서 직접 고칩니다.", "Memo text is edited directly in the memo view."),
            None,
            None,
            None,
            2,
        );
    }
    if is_recorded(&note) {
        return fail_cli(false, &dw.not_converted, Some("not_converted"), None, None, 2);
    }
    let req = match read_stdin_json_obj(r#"{"edits": [{"id": "s0012", "text": "…"}]}"#) {
        Ok(v) => v,
        Err(e) => return fail_cli(false, &e, None, None, None, 1),
    };
    let Some(edits_val) = req.get("edits").filter(|v| v.is_array()) else {
        return fail_cli(
            false,
            r#"입력은 {"edits": [{"id": "s0012", "text": "…"}]} 형식이어야 합니다"#,
            None,
            None,
            None,
            1,
        );
    };
    let edits: Vec<TextEdit> = match serde_json::from_value(edits_val.clone()) {
        Ok(v) => v,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 1),
    };
    let changed = match edit_transcript(&dir, &dw, |n| apply_text_edits(&n, &edits)) {
        Ok(c) => c,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 1),
    };
    if changed > 0 {
        sync_keywords_quietly(&env.home);
    }
    emit_json_line(&json!({ "changed": changed }));
    0
}

pub fn run_export(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() {
        println!("사용법: tractus export <노트> --format <형식> --out <경로> [--force] [--summary KEY]... [--parts PARTS]");
        return 2;
    }
    let mut meeting: Option<String> = None;
    let mut fmt: Option<String> = None;
    let mut out_raw: Option<PathBuf> = None;
    let mut force = false;
    let mut summary_args: Vec<String> = Vec::new();
    let mut parts_raw: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "-h" || a == "--help" {
            println!("사용법: tractus export <노트> --format <txt|md|srt|vtt|csv|docx|bundle> --out <경로> [--force] [--summary KEY]... [--parts transcript,memo,marks]");
            return 0;
        } else if a == "--format" || a.starts_with("--format=") {
            match take_opt_val(args, &mut i, "--format") {
                Ok(v) => fmt = Some(v),
                Err(e) => return fail_cli(false, &e, None, None, None, 2),
            }
        } else if a == "--out" || a.starts_with("--out=") {
            match take_opt_val(args, &mut i, "--out") {
                Ok(v) => out_raw = Some(PathBuf::from(v)),
                Err(e) => return fail_cli(false, &e, None, None, None, 2),
            }
        } else if a == "--force" {
            force = true;
        } else if a == "--summary" || a.starts_with("--summary=") {
            match take_opt_val(args, &mut i, "--summary") {
                Ok(v) => summary_args.push(v),
                Err(e) => return fail_cli(false, &e, None, None, None, 2),
            }
        } else if a == "--parts" || a.starts_with("--parts=") {
            match take_opt_val(args, &mut i, "--parts") {
                Ok(v) => parts_raw = Some(v),
                Err(e) => return fail_cli(false, &e, None, None, None, 2),
            }
        } else if a.starts_with('-') {
            return fail_cli(false, &format!("알 수 없는 옵션: {a}"), None, None, None, 2);
        } else if meeting.is_none() {
            meeting = Some(a.to_string());
        } else {
            return fail_cli(false, &format!("인수가 너무 많습니다: {a}"), None, None, None, 2);
        }
        i += 1;
    }

    let (Some(meeting), Some(fmt), Some(out)) = (meeting, fmt, out_raw) else {
        return fail_cli(
            false,
            "사용법: tractus export <노트> --format <형식> --out <경로>",
            None,
            None,
            None,
            2,
        );
    };
    if !FORMATS.contains(&fmt.as_str()) {
        return fail_cli(
            false,
            &format!("지원하지 않는 내보내기 형식: {fmt}"),
            None,
            None,
            None,
            2,
        );
    }
    let dir = match find_meeting_dir(&env.home.join("meetings"), &meeting) {
        Ok(d) => d,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };

    let mut keys: Vec<String> = Vec::new();
    for k in summary_args {
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    let picked: Option<HashSet<String>> = parts_raw.map(|raw| {
        raw.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    });
    if let Some(ref set) = picked {
        let mut bad: Vec<&str> = set
            .iter()
            .map(String::as_str)
            .filter(|p| !PARTS.contains(p))
            .collect();
        if !bad.is_empty() {
            bad.sort();
            return fail_cli(
                false,
                &format!("넣을 내용은 {} 중에서 고릅니다: {}", PARTS.join(", "), bad.join(", ")),
                None,
                None,
                None,
                2,
            );
        }
    } else if keys.len() > 1 {
        return fail_cli(false, "요약을 여러 개 넣으려면 --parts도 줍니다.", None, None, None, 2);
    }
    if keys.iter().any(|k| read_summary_data(&dir, k).is_none()) {
        return fail_cli(
            false,
            msg(env.lang_en, "요약을 찾을 수 없습니다.", "Summary not found."),
            None,
            None,
            None,
            2,
        );
    }
    if out.exists() && !force {
        return fail_cli(
            false,
            &format!("이미 있는 파일입니다 (덮어쓰려면 --force): {}", out.display()),
            None,
            None,
            None,
            1,
        );
    }

    let ew = export_words(env.lang_en);
    let data = if let Some(ref set) = picked {
        render_export(&dir, &fmt, None, Some(&keys), Some(set), &ew)
    } else {
        render_export(&dir, &fmt, keys.first().map(String::as_str), None, None, &ew)
    };
    let bytes = match data {
        Ok(b) => b,
        Err(
            e @ (ExportError::UnsupportedFormat(_)
            | ExportError::NoSubtitlesMemo
            | ExportError::NoSubtitlesRecorded
            | ExportError::NoSelectOutsideMdDocx),
        ) => return fail_cli(false, &e.to_string(), None, None, None, 2),
        Err(ExportError::InvalidXmlChar(c)) => {
            eprintln!("Invalid XML character: {c:?}");
            return fail_cli(
                false,
                msg(env.lang_en, "제목이나 대화 내용에 쓸 수 없는 글자가 있습니다.", "Title or transcript contains unsupported characters."),
                None,
                None,
                None,
                1,
            );
        }
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 1),
    };
    if let Err(e) = write_bytes_atomic(&out, &bytes) {
        return fail_cli(
            false,
            &format!("{}에 저장할 수 없습니다 ({e})", out.display()),
            None,
            None,
            None,
            1,
        );
    }
    let abs = fs::canonicalize(&out).unwrap_or_else(|_| {
        if out.is_absolute() {
            out
        } else {
            env.cwd.join(out)
        }
    });
    emit_json_line(&json!({ "path": abs.to_string_lossy() }));
    0
}

pub fn run_obsidian(env: &ResolvedEnv, args: &[String]) -> i32 {
    if args.is_empty() {
        println!("사용법: tractus obsidian <노트> --vault <폴더> [--summary KEY] [--audio] [--force]");
        return 2;
    }
    let mut meeting: Option<String> = None;
    let mut vault: Option<PathBuf> = None;
    let mut summary: Option<String> = None;
    let mut with_audio = false;
    let mut force = false;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "-h" || a == "--help" {
            println!("사용법: tractus obsidian <노트> --vault <폴더> [--summary KEY] [--audio] [--force]");
            return 0;
        } else if a == "--vault" || a.starts_with("--vault=") {
            match take_opt_val(args, &mut i, "--vault") {
                Ok(v) => vault = Some(PathBuf::from(v)),
                Err(e) => return fail_cli(false, &e, None, None, None, 2),
            }
        } else if a == "--summary" || a.starts_with("--summary=") {
            match take_opt_val(args, &mut i, "--summary") {
                Ok(v) => summary = Some(v),
                Err(e) => return fail_cli(false, &e, None, None, None, 2),
            }
        } else if a == "--audio" {
            with_audio = true;
        } else if a == "--force" {
            force = true;
        } else if a.starts_with('-') {
            return fail_cli(false, &format!("알 수 없는 옵션: {a}"), None, None, None, 2);
        } else if meeting.is_none() {
            meeting = Some(a.to_string());
        } else {
            return fail_cli(false, &format!("인수가 너무 많습니다: {a}"), None, None, None, 2);
        }
        i += 1;
    }

    let (Some(meeting), Some(vault)) = (meeting, vault) else {
        return fail_cli(
            false,
            "사용법: tractus obsidian <노트> --vault <폴더>",
            None,
            None,
            None,
            2,
        );
    };
    let dir = match find_meeting_dir(&env.home.join("meetings"), &meeting) {
        Ok(d) => d,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 2),
    };
    if summary
        .as_deref()
        .is_some_and(|k| read_summary_data(&dir, k).is_none())
    {
        return fail_cli(
            false,
            msg(env.lang_en, "요약을 찾을 수 없습니다.", "Summary not found."),
            None,
            None,
            None,
            2,
        );
    }
    let note = match read_transcript(&dir) {
        Ok(n) => n,
        Err(e) => return fail_cli(false, &e.to_string(), None, None, None, 1),
    };
    let vault_path = expand_tilde(&vault);
    let ow = obsidian_words(env.lang_en);
    match obsidian::send(
        &dir,
        &note,
        &env.home,
        &vault_path,
        summary.as_deref(),
        with_audio,
        force,
        &ow,
    ) {
        Ok(res) => {
            emit_json_line(&json!({
                "status": res.status,
                "path": res.path,
                "audio": res.audio,
            }));
            0
        }
        Err(e @ (ObsidianError::NoVault | ObsidianError::InsideHome | ObsidianError::TooManySameName)) => {
            fail_cli(false, &e.to_string(), Some("obsidian_vault"), None, None, 2)
        }
        Err(ObsidianError::Store(StoreError::Io(e)) | ObsidianError::Io(e)) => {
            fail_cli(false, &format!("볼트에 쓰지 못했습니다 ({e})"), Some("obsidian_write"), None, None, 1)
        }
        Err(ObsidianError::Store(e)) => {
            fail_cli(false, &e.to_string(), Some("obsidian_write"), None, None, 1)
        }
    }
}
