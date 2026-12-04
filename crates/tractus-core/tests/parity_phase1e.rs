//! Python `models_registry` · `models_install` · `mcp_server` 결과(`phase1e.json`)와 Rust 구현을 대조한다.

use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tractus_core::ask::cite_label;
use tractus_core::models_ops::{custom_id, missing_files, unregistered, write_marker};
use tractus_core::models_registry::{
    builtin_models, capability_status, find_model, inspect, onnx_repos, pick_asr, preset_ids,
    usable, ModelWords, Platform, MARKER,
};

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("tests/fixtures/parity/phase1e.json")
}

fn load_fixture() -> Value {
    let raw = fs::read_to_string(fixture_path()).expect("read phase1e.json");
    serde_json::from_str(&raw).expect("parse phase1e.json")
}

fn serialize_model(m: &tractus_core::models_registry::ModelSpec) -> Value {
    json!({
        "id": m.id,
        "name": m.name,
        "purpose": m.purpose,
        "level": m.level,
        "group": m.group,
        "kind": m.kind,
        "local_dir": m.local_dir,
        "size_bytes": m.size_bytes,
        "repo": m.repo,
        "revision": m.revision,
        "files": m.files,
        "url": m.url,
        "sha256": m.sha256,
        "model_name": m.model_name,
        "publisher": m.publisher,
        "license": m.license,
        "converted_by": m.converted_by,
        "languages": m.languages,
        "params": m.params,
        "level_note": m.level_note,
        "engine": m.engine,
        "source": m.source(),
    })
}

fn tmp(tag: &str) -> PathBuf {
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("tractus_p1e_{tag}_{ns}"));
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn phase1e_catalogs_presets_custom_and_cite_match_python() {
    let f = load_fixture();
    let w = ModelWords::korean();

    let mac_actual: Vec<Value> = builtin_models(Platform::Mac, &w)
        .iter()
        .map(serialize_model)
        .collect();
    assert_eq!(Value::Array(mac_actual), f["mac_models"]);

    let win_actual: Vec<Value> = builtin_models(Platform::Windows, &w)
        .iter()
        .map(serialize_model)
        .collect();
    assert_eq!(Value::Array(win_actual), f["windows_models"]);

    let mut onnx = onnx_repos(&w);
    onnx.sort();
    assert_eq!(json!(onnx), f["onnx_repos"]);

    for case in f["presets"].as_array().unwrap() {
        let plat = if case["platform"] == "windows" {
            Platform::Windows
        } else {
            Platform::Mac
        };
        let mem = case["memory"].as_u64().unwrap();
        let helper = case["helper"].as_bool().unwrap();
        let preset = case["preset"].as_str().unwrap();
        match preset_ids(preset, plat, mem, helper, &w) {
            Ok(ids) => assert_eq!(json!(ids), case["ids"], "{case}"),
            Err(err) => assert_eq!(json!(err), case["error"], "{case}"),
        }
    }

    for case in f["custom_ids"].as_array().unwrap() {
        let repo = case["repo"].as_str().unwrap();
        let taken: HashSet<String> = case["taken"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        assert_eq!(custom_id(repo, &taken), case["expected"].as_str().unwrap());
    }

    for case in f["missing_files"].as_array().unwrap() {
        let eng = case["engine"].as_str().unwrap();
        let files: BTreeMap<String, u64> = case["files"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_u64().unwrap()))
            .collect();
        assert_eq!(json!(missing_files(eng, &files)), case["expected"]);
    }

    for case in f["mcp_cite"].as_array().unwrap() {
        let title = case["title"].as_str().unwrap();
        let where_s = case["where"].as_str().unwrap();
        assert_eq!(cite_label(title, where_s), case["expected"].as_str().unwrap());
    }
}

#[test]
fn phase1e_inspect_usable_pick_asr_unregistered_and_capabilities_match_python() {
    let f = load_fixture();
    let w = ModelWords::korean();
    let d = tmp("parity");
    let root = d.join("models");
    let home = d.join("home");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&home).unwrap();

    assert_eq!(
        json!(unregistered(&root, &home, Platform::Mac, &w)),
        f["unregistered"]["empty"]
    );

    let vad = find_model("vad", &root, Platform::Mac, &w).unwrap();
    let vad_dir = root.join(&vad.local_dir);
    fs::create_dir_all(&vad_dir).unwrap();
    fs::write(vad_dir.join("config.json"), vec![b'a'; vad.files["config.json"] as usize]).unwrap();
    fs::write(
        vad_dir.join("model.safetensors"),
        vec![b'b'; vad.files["model.safetensors"] as usize],
    )
    .unwrap();
    write_marker(&vad, &vad_dir).unwrap();

    let st = inspect(&vad, &root, None);
    assert_eq!(
        json!({"state": st.state.as_str(), "installed_bytes": st.installed_bytes, "has_incomplete": st.has_incomplete}),
        f["inspect"]["vad_installed"]
    );

    fs::write(vad_dir.join(MARKER), r#"{"revision":"old-rev"}"#).unwrap();
    let st_stale = inspect(&vad, &root, None);
    assert_eq!(
        json!({"state": st_stale.state.as_str(), "installed_bytes": st_stale.installed_bytes, "has_incomplete": st_stale.has_incomplete}),
        f["inspect"]["vad_stale"]
    );
    write_marker(&vad, &vad_dir).unwrap();

    let asr_std = find_model("asr-std", &root, Platform::Mac, &w).unwrap();
    let std_dir = root.join(&asr_std.local_dir);
    fs::create_dir_all(&std_dir).unwrap();
    fs::write(std_dir.join("config.json"), "{}").unwrap();
    let std_st = inspect(&asr_std, &root, None);
    assert_eq!(
        json!({"state": std_st.state.as_str(), "usable": usable(&asr_std, &root, None)}),
        f["inspect"]["std_cfg_only"]
    );

    let asr_lite = find_model("asr-lite", &root, Platform::Mac, &w).unwrap();
    let lite_dir = root.join(&asr_lite.local_dir);
    fs::create_dir_all(&lite_dir).unwrap();
    fs::write(lite_dir.join("model.safetensors.part"), b"12345").unwrap();
    let lite_st = inspect(&asr_lite, &root, None);
    assert_eq!(
        json!({
            "state": lite_st.state.as_str(),
            "installed_bytes": lite_st.installed_bytes,
            "has_incomplete": lite_st.has_incomplete,
            "usable": usable(&asr_lite, &root, None),
        }),
        f["inspect"]["lite_part"]
    );

    let voices_m = find_model("voices", &root, Platform::Mac, &w).unwrap();
    let voices_dir = root.join(&voices_m.local_dir);
    fs::create_dir_all(&voices_dir).unwrap();
    fs::write(voices_dir.join(voices_m.files.keys().next().unwrap()), b"bad").unwrap();
    let v_st = inspect(&voices_m, &root, None);
    assert_eq!(
        json!({"state": v_st.state.as_str(), "installed_bytes": v_st.installed_bytes}),
        f["inspect"]["voices_corrupt"]
    );

    let old = root.join("old-v1-model");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("config.json"), "{}").unwrap();
    fs::write(old.join("weights.bin"), b"1234567").unwrap();
    fs::create_dir_all(root.join("photos")).unwrap();
    fs::create_dir_all(root.join(".hidden-dir")).unwrap();
    assert_eq!(
        json!(unregistered(&root, &home, Platform::Mac, &w)),
        f["unregistered"]["populated"]
    );

    let home_like = d.join("home-like");
    fs::create_dir_all(home_like.join(&vad.local_dir)).unwrap();
    fs::create_dir_all(home_like.join("old-v2")).unwrap();
    fs::write(home_like.join("old-v2/config.json"), "{}").unwrap();
    fs::create_dir_all(home_like.join("meetings")).unwrap();
    assert_eq!(
        json!(unregistered(&home_like, &home, Platform::Mac, &w)),
        f["unregistered"]["notes_home"]
    );

    assert_eq!(
        json!(pick_asr(&root, Platform::Mac, 16 * 1024 * 1024 * 1024, None, &w)),
        f["pick_asr"]["16g_only_std"]
    );
    fs::remove_file(lite_dir.join("model.safetensors.part")).unwrap();
    fs::write(lite_dir.join("config.json"), "{}").unwrap();
    assert_eq!(
        json!(pick_asr(&root, Platform::Mac, 8 * 1024 * 1024 * 1024, None, &w)),
        f["pick_asr"]["8g_both"]
    );
    assert_eq!(
        json!(pick_asr(&root, Platform::Mac, 16 * 1024 * 1024 * 1024, None, &w)),
        f["pick_asr"]["16g_both"]
    );

    let win_only_root = d.join("win-models");
    let win_asr = find_model("asr-std", &win_only_root, Platform::Windows, &w).unwrap();
    fs::create_dir_all(win_only_root.join(&win_asr.local_dir)).unwrap();
    fs::write(win_only_root.join(&win_asr.local_dir).join("config.json"), "{}").unwrap();
    assert_eq!(
        json!(usable(&win_asr, &win_only_root, None)),
        f["inspect"]["win_cfg_only_usable"]
    );

    let mac_states = HashMap::from([
        ("vad".to_string(), "installed".to_string()),
        ("custom-test".to_string(), "installed".to_string()),
    ]);
    let mac_tools = HashMap::from([
        ("ffmpeg".to_string(), true),
        ("recorder".to_string(), true),
    ]);
    let mac_caps = capability_status(
        &mac_states,
        &mac_tools,
        Platform::Mac,
        8 * 1024 * 1024 * 1024,
        None,
        &w,
    );
    assert_eq!(serde_json::to_value(mac_caps).unwrap(), f["capabilities"]["mac_8g"]);

    let win_states = HashMap::from([
        ("vad".to_string(), "installed".to_string()),
        ("asr-std".to_string(), "installed".to_string()),
    ]);
    let win_tools = HashMap::from([
        ("ffmpeg".to_string(), false),
        ("recorder".to_string(), true),
    ]);
    let win_caps = capability_status(
        &win_states,
        &win_tools,
        Platform::Windows,
        16 * 1024 * 1024 * 1024,
        None,
        &w,
    );
    assert_eq!(serde_json::to_value(win_caps).unwrap(), f["capabilities"]["win_16g"]);

    let _ = fs::remove_dir_all(&d);
}
