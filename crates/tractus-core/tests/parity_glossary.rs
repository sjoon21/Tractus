//! Python 골든 픽스처(`tests/fixtures/parity/glossary.json`)와 `tractus_core::glossary`의 1:1 동등성 검증.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tractus_core::glossary::{self, RenameError};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "tractus-parity-{}-{nanos}-{seq}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/parity/glossary.json")
}

#[test]
fn glossary_matches_python_golden_fixture() {
    let raw = fs::read_to_string(fixture_path()).expect("glossary.json fixture must exist");
    let doc: Value = serde_json::from_str(&raw).expect("valid JSON");

    assert_eq!(doc["term_max"].as_u64().unwrap() as usize, glossary::TERM_MAX);
    assert_eq!(doc["max"].as_u64().unwrap() as usize, glossary::MAX);
    assert_eq!(
        doc["hotwords_max"].as_u64().unwrap() as usize,
        glossary::HOTWORDS_MAX
    );
    let header = doc["header"].as_str().expect("header string");

    let cases = doc["cases"].as_array().expect("cases array");
    assert!(cases.len() >= 22, "expected at least 22 parity cases");

    for case in cases {
        let name = case["name"].as_str().unwrap();
        let dir = temp_dir();
        let path = dir.join(glossary::FILE);

        if let Some(initial) = case["initial"].as_str() {
            fs::write(&path, initial.as_bytes()).unwrap();
        }

        let op = case["op"].as_str().unwrap();
        let args = &case["args"];
        let want_result = &case["result"];

        let got_result = match op {
            "load" => {
                let terms = glossary::load(&path).unwrap_or_else(|e| panic!("[{name}] load err: {e}"));
                serde_json::json!({ "terms": terms })
            }
            "add" => {
                let terms: Vec<String> = args
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap().to_string())
                    .collect();
                let outcome = glossary::add(&path, &terms, header)
                    .unwrap_or_else(|e| panic!("[{name}] add err: {e}"));
                serde_json::json!({
                    "added": outcome.added,
                    "skipped": outcome.skipped,
                })
            }
            "remove" => {
                let terms: Vec<String> = args
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap().to_string())
                    .collect();
                let removed = glossary::remove(&path, &terms)
                    .unwrap_or_else(|e| panic!("[{name}] remove err: {e}"));
                serde_json::json!({ "removed": removed })
            }
            "rename" => {
                let old = args["old"].as_str().unwrap();
                let new = args["new"].as_str().unwrap();
                match glossary::rename(&path, old, new) {
                    Ok(changed) => serde_json::json!({ "changed": changed }),
                    Err(RenameError::InvalidTerm) => serde_json::json!({ "error": "invalid_term" }),
                    Err(RenameError::Io(e)) => panic!("[{name}] rename io err: {e}"),
                }
            }
            other => panic!("[{name}] unknown op: {other}"),
        };

        assert_eq!(got_result, *want_result, "[{name}] result mismatch");

        match &case["expected"] {
            Value::Null => {
                assert!(!path.exists(), "[{name}] expected no file, but glossary.md exists");
            }
            Value::String(want_text) => {
                let got_bytes = fs::read(&path)
                    .unwrap_or_else(|e| panic!("[{name}] failed to read output file: {e}"));
                assert_eq!(
                    got_bytes,
                    want_text.as_bytes(),
                    "[{name}] file bytes mismatch\ngot:  {:?}\nwant: {:?}",
                    String::from_utf8_lossy(&got_bytes),
                    want_text
                );
            }
            other => panic!("[{name}] unexpected expected value: {other}"),
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
