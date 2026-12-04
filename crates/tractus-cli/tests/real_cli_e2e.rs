//! 실제 macOS MLX 모델로 `tractus transcribe`, `recording finish -> --into`, `align`, `live` 종단 검증.
//! 모델이 설치된 macOS 환경에서 `cargo test --locked -p tractus-cli --test real_cli_e2e -- --ignored --nocapture`로 실행한다.

#![cfg(target_os = "macos")]

use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};
use tractus_core::models_registry::{
    find_model, pick_asr, resolve_models_dir, usable, user_home_dir, ModelWords, Platform,
};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_tractus")
}

fn tmp(tag: &str) -> PathBuf {
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("tractus_cli_e2e_{tag}_{ns}"));
    fs::create_dir_all(&d).unwrap();
    d
}

fn find_models_dir() -> PathBuf {
    let uh = user_home_dir();
    let home = std::env::var("TRACTUS_HOME")
        .ok()
        .map(PathBuf::from)
        .unwrap_or_else(|| uh.clone().unwrap().join("Tractus"));
    let env_dir = std::env::var("TRACTUS_MODELS_DIR").ok();
    resolve_models_dir(None, env_dir.as_deref(), &home, Platform::Mac)
}

fn make_speech_wav(path: &Path, sample_rate: u32) -> bool {
    let text = "안녕하세요 오늘 회의 안건은 배포 일정 확인입니다";
    Command::new("/usr/bin/say")
        .args([
            "-o",
            path.to_str().unwrap(),
            &format!("--data-format=LEI16@{sample_rate}"),
            text,
        ])
        .output()
        .is_ok_and(|o| o.status.success() && path.is_file())
}

#[test]
#[ignore]
fn real_mac_transcribe_align_into_and_live_e2e() {
    let models = find_models_dir();
    let mw = ModelWords::korean();
    let vad_ok = find_model("vad", &models, Platform::Mac, &mw)
        .is_some_and(|m| usable(&m, &models, None));
    let asr_picked = pick_asr(
        &models,
        Platform::Mac,
        tractus_core::fs_compat::physical_memory(),
        None,
        &mw,
    );
    if !vad_ok || asr_picked.is_none() {
        eprintln!(
            "필수 모델(silero-vad-v6 / ASR)이 없어 건너뜁니다: {}",
            models.display()
        );
        return;
    }
    let asr_id = asr_picked.unwrap();
    eprintln!("real_cli_e2e 사용 모델: asr={asr_id}, models={}", models.display());
    if tractus_core::audio::find_ffmpeg(None).is_none() {
        eprintln!("ffmpeg가 없어 건너뜁니다.");
        return;
    }

    let d = tmp("mac_e2e");
    let home = d.join("home");
    fs::create_dir_all(&home).unwrap();
    let wav16 = d.join("speech16.wav");
    if !make_speech_wav(&wav16, 16000) {
        eprintln!("macOS say 음성 생성이 불가능해 건너뜁니다.");
        let _ = fs::remove_dir_all(&d);
        return;
    }

    // 1. tractus transcribe --engine <picked> --language ko --progress-json (VAD + Nemotron/NoDiar + ASR + Align)
    let tr_out = Command::new(bin())
        .args([
            "transcribe",
            wav16.to_str().unwrap(),
            "--engine",
            &asr_id,
            "--language",
            "ko",
            "--progress-json",
        ])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .output()
        .unwrap();
    assert!(
        tr_out.status.success(),
        "transcribe failed: {}",
        String::from_utf8_lossy(&tr_out.stderr)
    );
    let tr_events: Vec<Value> = String::from_utf8_lossy(&tr_out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let stages: Vec<&str> = tr_events
        .iter()
        .filter(|e| e["event"] == "stage")
        .filter_map(|e| e["stage"].as_str())
        .collect();
    assert!(stages.contains(&"decode"), "{stages:?}");
    assert!(stages.contains(&"vad"), "{stages:?}");
    assert!(stages.contains(&"asr"), "{stages:?}");
    let done = tr_events.last().unwrap();
    assert_eq!(done["event"], "done");
    let mid = done["meeting_id"].as_str().unwrap().to_string();
    let note_dir = PathBuf::from(done["meeting_dir"].as_str().unwrap());
    assert!(note_dir.join("transcript.json").is_file());
    assert!(note_dir.join("transcript.md").is_file());
    assert!(note_dir.join("transcript.vtt").is_file());
    assert!(note_dir.join("audio.ogg").is_file());
    let tr_doc: Value =
        serde_json::from_str(&fs::read_to_string(note_dir.join("transcript.json")).unwrap())
            .unwrap();
    let segs = tr_doc["segments"].as_array().unwrap();
    assert!(!segs.is_empty(), "segments empty: {tr_doc}");
    eprintln!("real_cli_e2e transcribe 완료: segs={}, 첫 줄={:?}", segs.len(), segs[0]["text"]);

    // 2. aligner 모델이 설치돼 있으면 tractus align --progress-json
    let aligner_ok = find_model("aligner", &models, Platform::Mac, &mw)
        .is_some_and(|m| usable(&m, &models, None));
    if aligner_ok {
        let al_out = Command::new(bin())
            .args(["align", &mid, "--progress-json"])
            .env("TRACTUS_HOME", &home)
            .env("TRACTUS_MODELS_DIR", &models)
            .output()
            .unwrap();
        assert!(
            al_out.status.success(),
            "align failed: {}",
            String::from_utf8_lossy(&al_out.stderr)
        );
        let al_last: Value = serde_json::from_str(
            String::from_utf8_lossy(&al_out.stdout).lines().last().unwrap(),
        )
        .unwrap();
        assert_eq!(al_last["event"], "done");
        let after_align: Value = serde_json::from_str(
            &fs::read_to_string(note_dir.join("transcript.json")).unwrap(),
        )
        .unwrap();
        assert!(after_align["segments"][0]["words"].as_array().is_some());
    }

    // 3. recording finish -> transcribe --into
    let rec = home.join("recordings").join("01REC_E2E");
    fs::create_dir_all(&rec).unwrap();
    let wav48 = rec.join("mic.wav");
    assert!(make_speech_wav(&wav48, 48000));
    fs::write(
        rec.join("recording.json"),
        json!({
            "schema_version": 1,
            "started_at": "2026-10-07T10:00:00+09:00",
            "duration": 2.0,
            "tracks": { "mic": "mic.wav" },
            "marks": []
        })
        .to_string(),
    )
    .unwrap();

    // 3a. live --recording (0.6B 또는 1.7B 모델이 있으면 실행, 없으면 건너뜀)
    let live_engine = if find_model("asr-lite", &models, Platform::Mac, &mw)
        .is_some_and(|m| usable(&m, &models, None))
    {
        Some("lite")
    } else if find_model("asr-std", &models, Platform::Mac, &mw)
        .is_some_and(|m| usable(&m, &models, None))
    {
        Some("std")
    } else {
        None
    };
    if let Some(le) = live_engine {
        let mut live_child = Command::new(bin())
            .args([
                "live",
                "--recording",
                rec.to_str().unwrap(),
                "--engine",
                le,
                "--force",
                "--progress-json",
            ])
            .env("TRACTUS_HOME", &home)
            .env("TRACTUS_MODELS_DIR", &models)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        live_child.stdin.take().unwrap().write_all(b"stop\n").unwrap();
        let live_out = live_child.wait_with_output().unwrap();
        assert!(
            live_out.status.success(),
            "live failed: {}",
            String::from_utf8_lossy(&live_out.stderr)
        );
        let live_events: Vec<Value> = String::from_utf8_lossy(&live_out.stdout)
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(live_events[0]["stage"], "live_load");
        assert_eq!(live_events[1]["stage"], "live");
        assert_eq!(live_events.last().unwrap()["event"], "done");
    } else {
        eprintln!("real_cli_e2e live 건너뜀: asr-lite/asr-std 미설치");
    }

    // 3b. recording finish -> transcribe --into
    let fin_out = Command::new(bin())
        .args(["recording", "finish", rec.to_str().unwrap(), "--progress-json"])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .output()
        .unwrap();
    assert!(fin_out.status.success());
    let fin_done: Value = serde_json::from_str(
        String::from_utf8_lossy(&fin_out.stdout).lines().last().unwrap(),
    )
    .unwrap();
    let rec_mid = fin_done["meeting_id"].as_str().unwrap().to_string();
    let rec_note_dir = PathBuf::from(fin_done["meeting_dir"].as_str().unwrap());

    let into_out = Command::new(bin())
        .args([
            "transcribe",
            "--into",
            &rec_mid,
            "--engine",
            &asr_id,
            "--language",
            "ko",
            "--no-diarize",
            "--no-align",
            "--progress-json",
        ])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .output()
        .unwrap();
    assert!(
        into_out.status.success(),
        "transcribe --into failed: {}",
        String::from_utf8_lossy(&into_out.stderr)
    );
    let conv_tr: Value = serde_json::from_str(
        &fs::read_to_string(rec_note_dir.join("transcript.json")).unwrap(),
    )
    .unwrap();
    assert!(conv_tr.get("state").is_none());
    assert!(!rec_note_dir.join("tracks").exists());

    let _ = fs::remove_dir_all(&d);
}
