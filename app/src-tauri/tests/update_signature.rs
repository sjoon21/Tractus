use base64::Engine;
use minisign_verify::{PublicKey, Signature};

fn unwrap_base64(s: &str) -> String {
    let bytes = base64::engine::general_purpose::STANDARD.decode(s.trim()).expect("base64 가 아니다");
    String::from_utf8(bytes).expect("utf-8 이 아니다")
}

#[test]
fn release_artifact_is_signed_with_the_pubkey_in_tauri_conf() {
    let (Ok(artifact), Ok(sig)) = (std::env::var("TRACTUS_UPDATE_ARTIFACT"), std::env::var("TRACTUS_UPDATE_SIG")) else {
        return;
    };
    let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let pubkey = conf["plugins"]["updater"]["pubkey"].as_str().expect("tauri.conf.json 에 plugins.updater.pubkey 가 없다");
    let version = conf["version"].as_str().expect("tauri.conf.json 에 version 이 없다");

    let public_key = PublicKey::decode(&unwrap_base64(pubkey)).expect("공개 키를 읽지 못했다");
    let signature = Signature::decode(&unwrap_base64(&std::fs::read_to_string(&sig).unwrap())).expect("서명 파일을 읽지 못했다");
    let data = std::fs::read(&artifact).unwrap();
    public_key.verify(&data, &signature, true).expect("서명이 공개 키와 맞지 않는다");

    let signed = signature.trusted_comment().split('\t').find_map(|f| f.strip_prefix("version:"));
    assert_eq!(signed, Some(version), "서명에 적힌 버전이 tauri.conf.json 과 다르다 (trusted comment: {})", signature.trusted_comment());
}
