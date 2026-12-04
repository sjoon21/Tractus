//! Python ↔ Rust SQLite 호환성 검증 및 마이크로벤치마크용 예제 CLI.

use std::env;
use std::path::PathBuf;
use std::process;
use std::time::Instant;
use tractus_core::notes::{apply_body, clean_body};
use tractus_core::store::{
    apply_speaker_edit, apply_text_edits, edit_transcript, find_meeting_dir, DocWords, SpeakerEdit,
    TextEdit,
};
use tractus_index::Index;

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.len() < 2 {
        return Err(
            "usage: index_sync <home> <sync|rename-speaker|edit-segment|note-save> [args...]".to_string(),
        );
    }
    let home = PathBuf::from(&args[0]);
    let cmd = args[1].as_str();
    let t0 = Instant::now();

    match cmd {
        "sync" => {
            let mut idx = Index::open(&home).map_err(|e| e.to_string())?;
            let rep = idx.sync_keywords().map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string(&rep).unwrap());
        }
        "rename-speaker" => {
            if args.len() < 5 {
                return Err("need <meeting_id> <label> <name>".to_string());
            }
            let dir = find_meeting_dir(&home.join("meetings"), &args[2]).map_err(|e| e.to_string())?;
            edit_transcript(&dir, &DocWords::korean(), |tr| {
                let next = apply_speaker_edit(
                    &tr,
                    SpeakerEdit::Rename {
                        label: &args[3],
                        name: &args[4],
                    },
                )?;
                Ok((next, ()))
            })
            .map_err(|e| e.to_string())?;
            let mut idx = Index::open(&home).map_err(|e| e.to_string())?;
            let rep = idx.sync_keywords().map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string(&rep).unwrap());
        }
        "edit-segment" => {
            if args.len() < 5 {
                return Err("need <meeting_id> <seg_id> <text>".to_string());
            }
            let dir = find_meeting_dir(&home.join("meetings"), &args[2]).map_err(|e| e.to_string())?;
            let edits = vec![TextEdit {
                id: args[3].clone(),
                text: args[4].clone(),
                by: None,
            }];
            edit_transcript(&dir, &DocWords::korean(), |tr| {
                let (next, changed) = apply_text_edits(&tr, &edits)?;
                Ok((next, changed))
            })
            .map_err(|e| e.to_string())?;
            let mut idx = Index::open(&home).map_err(|e| e.to_string())?;
            let rep = idx.sync_keywords().map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string(&rep).unwrap());
        }
        "note-save" => {
            if args.len() < 4 {
                return Err("need <meeting_id> <body>".to_string());
            }
            let dir = find_meeting_dir(&home.join("meetings"), &args[2]).map_err(|e| e.to_string())?;
            let body = clean_body(&args[3]).map_err(|e| e.to_string())?;
            let changed = edit_transcript(&dir, &DocWords::korean(), |tr| apply_body(&tr, &body))
                .map_err(|e| e.to_string())?;
            if changed {
                let mut idx = Index::open(&home).map_err(|e| e.to_string())?;
                idx.sync_keywords().map_err(|e| e.to_string())?;
            }
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            println!("{{\"changed\":{changed},\"elapsed_ms\":{elapsed_ms:.3}}}");
        }
        other => return Err(format!("unknown command: {other}")),
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("index_sync: {e}");
        process::exit(1);
    }
}
