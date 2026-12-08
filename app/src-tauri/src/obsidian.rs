//! Obsidian으로 보내기 (docs/design/obsidian-export.md, docs/desktop.md §2.18).
//! 설정 `obsidian_vault`(비면 아직 안 고름)·`obsidian_audio`·`obsidian_auto`와, 노트 하나를 볼트에 쓰는 `obsidian_send`(`tractus-core` 직접 호출).
//! `obsidian_auto`가 켜져 있으면 `start_auto` 스레드가 바뀐 노트를 같은 코어 함수로 다시 보낸다.

use crate::applog::log_eprintln;
use crate::edits::map_store_err;
use crate::i18n::{obsidian_words, t, tv};
use crate::{blocking, expand, is_meeting_id, summaries, AppState, Busy, BusyGuard};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Manager, State};
use tractus_core::obsidian as core_obsidian;
use tractus_core::obsidian::ObsidianError;
use tractus_core::organize::FOLDERS_FILE;
use tractus_core::store::{find_meeting_dir, read_transcript};
use tractus_core::summary_io::read_summary_data;

/// 설정 파일의 세 키만 바꾼다 (다른 키·환경변수에서 온 기본값은 그대로). 볼트는 비우거나 있는 폴더의 절대 경로
pub fn merge_obsidian(raw: Option<&str>, vault: &str, audio: bool, auto: bool) -> Result<String, String> {
    if !vault.is_empty() && !(Path::new(vault).is_absolute() && Path::new(vault).is_dir()) {
        return Err(tv("볼트 폴더를 찾지 못했습니다: {vault}", &[("vault", vault.to_string())]));
    }
    let mut v: Value = raw.and_then(|r| serde_json::from_str(r).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    v["obsidian_vault"] = json!(vault);
    v["obsidian_audio"] = json!(audio);
    v["obsidian_auto"] = json!(auto);
    serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
}

/// 자동 보내기를 켜면 다음 확인(몇 초 안)에 모든 노트를 한 번 보낸다 (`start_auto`)
#[tauri::command]
pub fn set_obsidian(state: State<'_, AppState>, vault: String, audio: bool, auto: bool) -> Result<(), String> {
    crate::patch_settings(&state.config_path, |raw| merge_obsidian(raw, &vault, audio, auto))?;
    let mut s = state.settings.lock().unwrap();
    s.obsidian_vault = vault;
    s.obsidian_audio = audio;
    s.obsidian_auto = auto;
    Ok(())
}

/// 볼트 쓰기는 한 번에 하나: 직접 보내기와 자동 보내기가 `.tractus.json`을 함께 고쳐 기록 하나를 잃지 않게
static SEND_LOCK: Mutex<()> = Mutex::new(());

fn send_locked(dir: &Path, note: &Value, home: &Path, vault: &Path, summary: Option<&str>, audio: bool, force: bool) -> Result<core_obsidian::SendResult, ObsidianError> {
    let _g = SEND_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    core_obsidian::send(dir, note, home, vault, summary, audio, force, &obsidian_words())
}

/// 자동 보내기 확인 간격
const AUTO_POLL: Duration = Duration::from_secs(3);
/// 노트 파일이 마지막으로 바뀐 뒤 이만큼 조용해야 보낸다: 저장이 몰려도 한 번만 쓴다
const AUTO_QUIET: Duration = Duration::from_secs(3);

/// 노트가 마지막으로 바뀐 시각: 노트 폴더와 그 안(요약 폴더까지)의 가장 늦은 수정 시각.
/// 제목·폴더·태그·문장·메모(transcript.json), 요약·완성된 노트(summaries/), 일정 연결이 모두 여기 잡힌다. transcript.json이 없으면 아직 노트가 아니다
fn note_stamp(dir: &Path) -> Option<SystemTime> {
    let mut t = std::fs::metadata(dir.join("transcript.json")).and_then(|m| m.modified()).ok()?;
    for d in [dir.to_path_buf(), dir.join("summaries")] {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let own = std::fs::metadata(&d).and_then(|m| m.modified()).ok();
        for m in rd.flatten().filter_map(|e| e.metadata().and_then(|m| m.modified()).ok()).chain(own) {
            t = t.max(m);
        }
    }
    Some(t)
}

/// 자동 보내기 한 바퀴: 지난번 뒤로 바뀌었고 조용해진 노트만 보낸다. `seen`(노트 폴더 → 보낸 때의 시각)이 비어 있으면 모든 노트를 한 번 보낸다.
/// 볼트에서 본문을 고친 파일은 쓰지 않고 로그만 남긴다(노트 ID만, 문장·제목은 남기지 않는다). 휴지통으로 옮긴 노트는 목록에서 사라질 뿐 볼트 파일은 그대로 둔다
fn auto_pass(home: &Path, vault: &Path, audio: bool, busy: &Busy, seen: &mut HashMap<PathBuf, SystemTime>, now: SystemTime) {
    let Ok(rd) = std::fs::read_dir(home.join("meetings")) else { return };
    // 폴더 이름을 바꾸면 그 폴더 노트의 볼트 위치가 바뀐다
    let folders = std::fs::metadata(home.join(FOLDERS_FILE)).and_then(|m| m.modified()).ok();
    let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    seen.retain(|d, _| dirs.contains(d));
    for dir in dirs {
        let Some(stamp) = note_stamp(&dir).map(|t| folders.map_or(t, |f| t.max(f))) else { continue };
        if seen.get(&dir) == Some(&stamp) || now.duration_since(stamp).unwrap_or(AUTO_QUIET) < AUTO_QUIET {
            continue;
        }
        let Ok(note) = read_transcript(&dir) else { continue };
        let id = note.get("meeting_id").and_then(Value::as_str).unwrap_or("").to_string();
        // 변환·녹음·편집 중인 노트는 끝난 뒤에 보낸다 (그때 다시 바뀐다)
        if !is_meeting_id(&id) || crate::is_busy(busy, &id) || crate::is_busy(busy, &dir.to_string_lossy()) {
            continue;
        }
        let res = {
            let _guard = BusyGuard::new(busy, &id);
            send_locked(&dir, &note, home, vault, None, audio, false)
        };
        match res {
            Ok(r) if r.status == "edited" => log_eprintln!("obsidian auto: skipped {id}, edited in the vault"),
            Ok(_) => {}
            Err(e) => log_eprintln!("obsidian auto: could not send {id}: {e}"),
        }
        seen.insert(dir, stamp); // 실패도 기록한다: 같은 오류를 3초마다 되풀이하지 않고 다음에 바뀔 때 다시 해 본다
    }
}

/// 자동 보내기 스레드 (앱 시작 때 한 번). 꺼져 있으면 설정만 본다. 켜거나 볼트·오디오 설정을 바꾸면 모든 노트를 한 번 다시 본다
pub fn start_auto(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut seen = HashMap::new();
        let mut last: Option<(String, bool)> = None;
        loop {
            std::thread::sleep(AUTO_POLL);
            let state = app.state::<AppState>();
            let s = state.settings();
            let cfg = (s.obsidian_auto && !s.obsidian_vault.is_empty()).then(|| (s.obsidian_vault.clone(), s.obsidian_audio));
            if cfg != last {
                seen.clear();
                last = cfg.clone();
            }
            let vault = expand(&s.obsidian_vault);
            // 볼트가 지금 없으면(외장 디스크 등) 돌아올 때까지 기다린다
            if cfg.is_some() && vault.is_dir() {
                auto_pass(&s.home(), &vault, s.obsidian_audio, &state.busy, &mut seen, SystemTime::now());
            }
        }
    });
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
    let res = send_locked(&dir, &note, home, vault, summary, audio, force).map_err(|e| match e {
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
        let v: Value = serde_json::from_str(&merge_obsidian(Some(r#"{"home":"/x"}"#), dir.to_str().unwrap(), true, true).unwrap()).unwrap();
        assert_eq!(v, json!({"home": "/x", "obsidian_vault": dir.to_str().unwrap(), "obsidian_audio": true, "obsidian_auto": true}));
        assert_eq!(serde_json::from_str::<Value>(&merge_obsidian(None, "", false, false).unwrap()).unwrap(), json!({"obsidian_vault": "", "obsidian_audio": false, "obsidian_auto": false}));
        assert!(merge_obsidian(None, "relative", false, false).is_err() && merge_obsidian(None, "/no/such/vault/xyz", false, false).is_err());
        let s: crate::Settings = serde_json::from_str(r#"{"home":"/x"}"#).unwrap();
        assert!(s.obsidian_vault.is_empty() && !s.obsidian_audio && !s.obsidian_auto); // 예전 설정 파일: 볼트를 안 고른 상태, 자동 보내기 꺼짐
    }

    #[test]
    fn auto_pass_sends_changed_quiet_notes_once_and_skips_busy_ones() {
        let base = std::env::temp_dir().join(format!("tractus-obs-auto-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let home = base.join("home");
        let vault = base.join("vault");
        let note = |dir: &str, id: &str, title: &str| {
            let d = home.join("meetings").join(dir);
            std::fs::create_dir_all(&d).unwrap();
            let t = json!({"meeting_id": id, "title": title, "created_at": "2026-12-08T09:00:00+09:00", "kind": "memo", "segments": [{"id": "m0001", "text": "내용", "start": 0.0, "end": 0.0}]});
            std::fs::write(d.join("transcript.json"), t.to_string()).unwrap();
        };
        note("a", "01AAA", "가");
        note("b", "01BBB", "나");
        std::fs::create_dir_all(home.join("meetings/recording-only")).unwrap(); // transcript.json이 없다
        std::fs::create_dir_all(&vault).unwrap();
        let root = vault.canonicalize().unwrap().join("Tractus");
        let busy: Busy = Default::default();
        let mut seen = HashMap::new();
        let later = SystemTime::now() + Duration::from_secs(60);

        // 방금 바뀐 노트는 조용해질 때까지 기다린다
        auto_pass(&home, &vault, false, &busy, &mut seen, SystemTime::now());
        assert!(!root.exists() && seen.is_empty());
        // 쓰는 중인 노트는 건너뛰고 나머지는 한 번 보낸다
        let key = crate::hold(&busy, "01BBB");
        auto_pass(&home, &vault, false, &busy, &mut seen, later);
        assert!(root.join("2026-12-08 가.md").is_file() && !root.join("2026-12-08 나.md").exists());
        crate::release(&busy, &key);
        auto_pass(&home, &vault, false, &busy, &mut seen, later);
        assert!(root.join("2026-12-08 나.md").is_file() && seen.len() == 2);
        assert!(busy.lock().unwrap().is_empty()); // 보내는 동안의 표시는 풀렸다

        // 제목이 바뀌면 옮긴다. 바뀌지 않은 노트는 다시 쓰지 않는다 (시각이 같다)
        std::thread::sleep(Duration::from_millis(20));
        note("a", "01AAA", "가 새 제목");
        auto_pass(&home, &vault, false, &busy, &mut seen, later);
        assert!(root.join("2026-12-08 가 새 제목.md").is_file() && !root.join("2026-12-08 가.md").exists());

        // 볼트에서 본문을 고친 파일은 덮어쓰지 않는다
        let edited = root.join("2026-12-08 나.md");
        let body = format!("{}고친 줄\n", std::fs::read_to_string(&edited).unwrap());
        std::fs::write(&edited, &body).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        note("b", "01BBB", "나");
        auto_pass(&home, &vault, false, &busy, &mut seen, later);
        assert_eq!(std::fs::read_to_string(&edited).unwrap(), body);

        // 휴지통으로 옮긴 노트: 볼트 파일은 그대로 두고 기록에서만 잊는다
        std::fs::remove_dir_all(home.join("meetings/a")).unwrap();
        auto_pass(&home, &vault, false, &busy, &mut seen, later);
        assert!(root.join("2026-12-08 가 새 제목.md").is_file() && seen.len() == 1);
        let _ = std::fs::remove_dir_all(&base);
    }
}
