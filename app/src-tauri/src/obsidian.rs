//! Obsidian으로 보내기 (docs/design/obsidian-export.md, docs/desktop.md §2.18).
//! 설정 `obsidian_vault`(비면 아직 안 고름)·`obsidian_audio`와, 노트 하나를 볼트에 쓰는 `obsidian_send`(`tractus-core` 직접 호출).

use crate::edits::map_store_err;
use crate::i18n::{obsidian_words, t, tv};
use crate::{blocking, expand, is_meeting_id, summaries, AppState, BusyGuard};
use serde_json::{json, Value};
use std::path::Path;
use tauri::State;
use tractus_core::obsidian as core_obsidian;
use tractus_core::obsidian::ObsidianError;
use tractus_core::store::{find_meeting_dir, read_transcript};
use tractus_core::summary_io::read_summary_data;

/// 설정 파일의 두 키만 바꾼다 (다른 키·환경변수에서 온 기본값은 그대로). 볼트는 비우거나 있는 폴더의 절대 경로
pub fn merge_obsidian(raw: Option<&str>, vault: &str, audio: bool) -> Result<String, String> {
    if !vault.is_empty() && !(Path::new(vault).is_absolute() && Path::new(vault).is_dir()) {
        return Err(tv("볼트 폴더를 찾지 못했습니다: {vault}", &[("vault", vault.to_string())]));
    }
    let mut v: Value = raw.and_then(|r| serde_json::from_str(r).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    v["obsidian_vault"] = json!(vault);
    v["obsidian_audio"] = json!(audio);
    serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_obsidian(state: State<'_, AppState>, vault: String, audio: bool) -> Result<(), String> {
    crate::patch_settings(&state.config_path, |raw| merge_obsidian(raw, &vault, audio))?;
    let mut s = state.settings.lock().unwrap();
    s.obsidian_vault = vault;
    s.obsidian_audio = audio;
    Ok(())
}

fn validate_send(id: &str, vault: &Path, summary: Option<&str>) -> Result<(), String> {
    if !is_meeting_id(id) || !vault.is_absolute() || summary.is_some_and(|k| !summaries::is_summary_key(k)) {
        return Err(tv("잘못된 보내기: {id} {path}", &[("id", id.to_string()), ("path", vault.display().to_string())]));
    }
    Ok(())
}

fn obsidian_send_in(home: &Path, id: &str, vault: &Path, summary: Option<&str>, audio: bool, force: bool) -> Result<Value, String> {
    validate_send(id, vault, summary)?;
    let fail = t("Obsidian으로 보내지 못했습니다");
    let dir = find_meeting_dir(&home.join("meetings"), id).map_err(|e| map_store_err(e, &fail))?;
    if let Some(k) = summary {
        if read_summary_data(&dir, k).is_none() {
            return Err(t("요약을 찾을 수 없습니다."));
        }
    }
    let note = read_transcript(&dir).map_err(|e| map_store_err(e, &fail))?;
    let res = core_obsidian::send(&dir, &note, home, vault, summary, audio, force, &obsidian_words()).map_err(|e| match e {
        ObsidianError::NoVault => t("볼트 폴더를 찾지 못했습니다. 설정에서 다시 고르세요."),
        ObsidianError::InsideHome => t("데이터 폴더 안에는 보낼 수 없습니다. 다른 볼트를 고르세요."),
        ObsidianError::TooManySameName => t("같은 이름의 파일이 너무 많습니다"),
        ObsidianError::Store(s) => map_store_err(s, &fail),
        ObsidianError::Io(msg) => tv("볼트에 쓰지 못했습니다 ({error})", &[("error", msg)]),
    })?;
    serde_json::to_value(res).map_err(|e| e.to_string())
}

/// 노트를 설정의 볼트로 보낸다 → `{status: created|updated|unchanged|edited, path, audio}`. edited면 아무것도 쓰지 않았다 (화면이 묻고 force로 다시 부른다)
#[tauri::command]
pub async fn obsidian_send(state: State<'_, AppState>, id: String, summary: Option<String>, force: bool) -> Result<Value, String> {
    let s = state.settings();
    if s.obsidian_vault.is_empty() {
        return Err(t("Obsidian 볼트를 먼저 고르세요"));
    }
    let vault = expand(&s.obsidian_vault);
    validate_send(&id, &vault, summary.as_deref())?;
    let home = s.home();
    let audio = s.obsidian_audio;
    let guard = BusyGuard::new(&state.busy, &id);
    blocking(move || {
        let _guard = guard;
        obsidian_send_in(&home, &id, &vault, summary.as_deref(), audio, force)
    })
    .await
}

/// `obsidian://open?path=…`의 경로 부분: 안전한 글자 말고는 모두 %XX
fn percent(path: &str) -> String {
    path.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// 보낸 파일을 Obsidian에서 연다. 설정한 볼트의 Tractus 폴더 안에 있는 .md만 받는다
#[tauri::command]
pub fn obsidian_open(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let root = expand(&state.settings().obsidian_vault).join("Tractus").canonicalize().map_err(|_| t("볼트를 찾지 못했습니다"))?;
    let p = Path::new(&path).canonicalize().map_err(|_| t("보낸 파일을 찾지 못했습니다"))?;
    if !p.starts_with(&root) || p.extension().is_none_or(|e| e != "md") {
        return Err(tv("열 수 없는 파일입니다: {path}", &[("path", path.to_string())]));
    }
    tauri_plugin_opener::open_url(format!("obsidian://open?path={}", percent(&p.to_string_lossy())), None::<&str>).map_err(|e| tv("Obsidian을 열지 못했습니다\n{e}", &[("e", e.to_string())]))
}

#[cfg(test)]
mod tests {
    #[test]
    fn obsidian_url_path_is_percent_encoded() {
        assert_eq!(super::percent("/Users/me/볼트/a b&c.md"), "/Users/me/%EB%B3%BC%ED%8A%B8/a%20b%26c.md");
    }

    use super::*;

    #[cfg(unix)] // 예시 경로가 유닉스 절대 경로다
    #[test]
    fn send_validation_and_in_process_send() {
        assert!(validate_send("01ABC", Path::new("/v"), None).is_ok());
        assert!(validate_send("01ABC", Path::new("/-v"), Some("brief")).is_ok());
        assert!(validate_send("../x", Path::new("/v"), None).is_err());
        assert!(validate_send("01ABC", Path::new("v"), None).is_err());
        assert!(validate_send("01ABC", Path::new("/v"), Some("../x")).is_err());

        let base = std::env::temp_dir().join(format!("tractus-obs-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let home = base.join("home");
        let mdir = home.join("meetings/2026-10-02_테스트_01OBS");
        let vault = base.join("vault");
        std::fs::create_dir_all(&mdir).unwrap();
        std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
        std::fs::write(
            mdir.join("transcript.json"),
            r#"{"schema_version":2,"meeting_id":"01OBS","title":"테스트","created_at":"2026-10-02T14:00:00+09:00","kind":"memo","segments":[{"id":"s0001","text":"내용","start":0.0,"end":0.0}]}"#,
        )
        .unwrap();
        let res = obsidian_send_in(&home, "01OBS", &vault, None, false, false).unwrap();
        assert_eq!(res["status"], "created");
        assert!(Path::new(res["path"].as_str().unwrap()).is_file());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn obsidian_settings_save_only_their_keys() {
        let dir = std::env::temp_dir();
        let v: Value = serde_json::from_str(&merge_obsidian(Some(r#"{"home":"/x"}"#), dir.to_str().unwrap(), true).unwrap()).unwrap();
        assert_eq!(v, json!({"home": "/x", "obsidian_vault": dir.to_str().unwrap(), "obsidian_audio": true}));
        assert_eq!(serde_json::from_str::<Value>(&merge_obsidian(None, "", false).unwrap()).unwrap(), json!({"obsidian_vault": "", "obsidian_audio": false}));
        assert!(merge_obsidian(None, "relative", false).is_err() && merge_obsidian(None, "/no/such/vault/xyz", false).is_err());
        let s: crate::Settings = serde_json::from_str(r#"{"home":"/x"}"#).unwrap();
        assert!(s.obsidian_vault.is_empty() && !s.obsidian_audio); // 예전 설정 파일: 볼트를 안 고른 상태
    }
}
