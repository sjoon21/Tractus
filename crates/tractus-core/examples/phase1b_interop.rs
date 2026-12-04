//! Python 상호운용(python-docx · ffmpeg) 검증용 소형 CLI (`verify_1b_interop.py`가 호출).

use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::PathBuf;
use tractus_core::deferred::finish_recording;
use tractus_core::export::{render_export, write_bytes_atomic, ExportWords};
use tractus_core::notes::clean_title;
use tractus_core::store::DocWords;

fn main() {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("export-docx") => {
            let dir = PathBuf::from(&args[2]);
            let out = PathBuf::from(&args[3]);
            let keys = vec![
                "enhanced".to_string(),
                "brief".to_string(),
                "minutes".to_string(),
            ];
            let parts = HashSet::from([
                "transcript".to_string(),
                "memo".to_string(),
                "marks".to_string(),
            ]);
            let bytes = render_export(
                &dir,
                "docx",
                None,
                Some(&keys),
                Some(&parts),
                &ExportWords::korean(),
            )
            .expect("render docx");
            write_bytes_atomic(&out, &bytes).expect("write docx");
            println!("ok:{}", out.display());
        }
        Some("finish-recording") => {
            let rec = PathBuf::from(&args[2]);
            let meetings = PathBuf::from(&args[3]);
            let title_clean = args
                .get(4)
                .filter(|t| !t.trim().is_empty())
                .map(|t| clean_title(t).expect("clean_title"));
            fs::create_dir_all(&meetings).expect("mkdir meetings");
            let mut stages = Vec::new();
            let (dir, mid) = finish_recording(
                &rec,
                &meetings,
                title_clean.as_deref(),
                "녹음 {time}",
                None,
                &DocWords::korean(),
                |st| stages.push(st.to_string()),
            )
            .expect("finish_recording");
            println!(
                "{}",
                serde_json::json!({
                    "meeting_id": mid,
                    "meeting_dir": dir,
                    "stages": stages,
                })
            );
        }
        _ => {
            eprintln!("usage: phase1b_interop <export-docx DIR OUT | finish-recording REC MEETINGS [TITLE]>");
            std::process::exit(2);
        }
    }
}
