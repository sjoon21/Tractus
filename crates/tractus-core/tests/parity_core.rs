//! Python 골든 픽스처(`itn.json`, `asr_text.json`)와 `tractus_core`의 1:1 동등성 검증.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use tractus_core::{asr, itn, vad};

fn fixture(name: &str) -> Value {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/parity")
        .join(name);
    let raw = fs::read_to_string(&path).unwrap_or_else(|e| panic!("missing {}: {e}", path.display()));
    serde_json::from_str(&raw).expect("valid parity fixture json")
}

#[test]
fn itn_matches_python_golden_fixture() {
    let doc = fixture("itn.json");
    for case in doc["cases"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let want = case["expected"].as_str().unwrap();
        assert_eq!(itn::korean_numbers(input), want, "itn mismatch for {input:?}");
    }
}

#[test]
fn asr_text_and_vad_match_python_golden_fixture() {
    let doc = fixture("asr_text.json");

    for c in doc["prompts"].as_array().unwrap() {
        let n_audio = c["n_audio"].as_u64().unwrap() as usize;
        let lang = c["language"].as_str();
        let hw: Vec<&str> = c["hotwords"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let want = c["expected"].as_str().unwrap();
        assert_eq!(asr::build_prompt(n_audio, lang, &hw), want);
    }

    for c in doc["parse_language"].as_array().unwrap() {
        let input = c["input"].as_str().unwrap();
        let want = c["expected"].as_array().unwrap();
        let (got_lang, got_body) = asr::parse_language(input);
        assert_eq!(got_lang, want[0].as_str().unwrap(), "lang: {input:?}");
        assert_eq!(got_body, want[1].as_str().unwrap(), "body: {input:?}");
    }

    for c in doc["loops"].as_array().unwrap() {
        let input = c["input"].as_str().unwrap();
        assert_eq!(asr::has_loop(input), c["has_loop"].as_bool().unwrap(), "has_loop: {input:?}");
        assert_eq!(
            asr::collapse_repeats(input),
            c["collapsed"].as_str().unwrap(),
            "collapse: {input:?}"
        );
    }

    for c in doc["echoes"].as_array().unwrap() {
        let text = c["text"].as_str().unwrap();
        let hw: Vec<&str> = c["hotwords"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(asr::echoes_hotwords(text, &hw), c["expected"].as_bool().unwrap(), "{text:?}");
    }

    for c in doc["note_terms"].as_array().unwrap() {
        let inputs: Vec<&str> = c["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let want: Vec<String> = c["expected"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        assert_eq!(asr::note_terms(&inputs), want, "{inputs:?}");
    }

    for c in doc["vad"].as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        let probs: Vec<f32> = c["probs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap() as f32)
            .collect();
        let audio_len = c["audio_len"].as_u64().unwrap() as usize;
        let sp = vad::timestamps(&probs, audio_len);
        let merged = vad::merge(&sp, vad::MAX_CHUNK_S);

        let want_sp: Vec<(usize, usize)> = c["timestamps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p[0].as_u64().unwrap() as usize, p[1].as_u64().unwrap() as usize))
            .collect();
        let want_merged: Vec<(usize, usize)> = c["merged"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p[0].as_u64().unwrap() as usize, p[1].as_u64().unwrap() as usize))
            .collect();
        assert_eq!(sp, want_sp, "vad timestamps [{name}]");
        assert_eq!(merged, want_merged, "vad merge [{name}]");
    }
}
