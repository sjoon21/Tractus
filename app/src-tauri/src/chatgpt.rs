use crate::i18n::{t, tv};
use crate::llm_key::{refresh_mcp, signin_error, signin_page, write_secret, SIGNIN_TARGET};
use crate::{AppState, BusyGuard};
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use tauri::State;
use tractus_llm::chatgpt::{Account, SignIn, AUTH, CALLBACK_PATH, USAGE_URL};
use tractus_llm::signin::{Callback, SIGNIN_LIMIT};
use tractus_llm::{LlmClient, LlmError};

pub const ID: &str = "chatgpt";
const OTHER: &str = "different";
const FILE: &str = "chatgpt.json";
static ACCOUNT: Mutex<()> = Mutex::new(());

pub fn load(dir: &Path) -> Account {
    fs::read_to_string(dir.join(FILE)).ok().and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default()
}

fn save(dir: &Path, account: &Account) -> Result<(), LlmError> {
    let raw = serde_json::to_string_pretty(account).map_err(|e| LlmError::new("llm_signin", e.to_string()))?;
    write_secret(dir, FILE, &raw).map_err(|e| LlmError::new("llm_signin", e.to_string()))
}

pub fn access_token(dir: &Path) -> Result<Option<String>, LlmError> {
    token_from(dir, AUTH)
}

fn token_from(dir: &Path, auth: &str) -> Result<Option<String>, LlmError> {
    let _one = ACCOUNT.lock().unwrap_or_else(|e| e.into_inner());
    let mut account = load(dir);
    if !account.signed_in() {
        return Ok(None);
    }
    if account.needs_refresh() {
        let refreshed = LlmClient::new()?.chatgpt_refresh(auth, &mut account);
        if !matches!(&refreshed, Err(e) if e.code == "llm_conn") {
            save(dir, &account)?;
        }
        refreshed?;
    }
    Ok(Some(account.access_token))
}

#[tauri::command]
pub async fn chatgpt_login(state: State<'_, AppState>) -> Result<Option<bool>, String> {
    if crate::is_busy(&state.busy, SIGNIN_TARGET) {
        return Err(t("이미 로그인을 기다리고 있습니다."));
    }
    let guard = BusyGuard::new(&state.busy, SIGNIN_TARGET);
    let dir = crate::llm_key::dir(&state)?.to_path_buf();
    let cancel = tractus_llm::CancelToken::new();
    *state.signin.lock().unwrap() = cancel.clone();
    let login = move || {
        let _guard = guard;
        let mut account = load(&dir);
        account.ensure_host()?;
        save(&dir, &account)?;
        let callback = Callback::bind()?;
        let signin = SignIn::new(callback.port())?;
        tauri_plugin_opener::open_url(signin.url(&account), None::<&str>).map_err(|_| LlmError::new("llm_signin", "browser"))?;
        let Some(params) = callback.wait(CALLBACK_PATH, &signin.attempt.state, SIGNIN_LIMIT, &cancel, signin_page)? else { return Ok(None) };
        let first = !account.welcomed;
        let signed = LlmClient::new()?.chatgpt_sign_in(AUTH, &account, &signin, &params["code"], params.get("client_id").map(String::as_str));
        let _one = ACCOUNT.lock().unwrap_or_else(|e| e.into_inner());
        match signed {
            Ok(next) => save(&dir, &next)?,
            Err(e) => {
                if e.message.starts_with(OTHER) {
                    account.forget();
                    save(&dir, &account)?;
                }
                return Err(e);
            }
        }
        Ok(Some(first))
    };
    let first = crate::blocking(move || {
        login().map_err(|e: LlmError| match e.message.as_str() {
            "no plan permission" => t("ChatGPT 요금제를 쓰는 권한을 허용하지 않아 연결하지 않았습니다. 다시 로그인해 허용하세요."),
            m if m.starts_with(OTHER) => t("전에 쓰던 ChatGPT 계정과 달라 이전 연결을 지웠습니다. 다시 로그인하세요."),
            _ => signin_error(&e, "ChatGPT"),
        })
    })
    .await?;
    refresh_mcp(&state);
    Ok(first)
}

#[tauri::command]
pub async fn chatgpt_logout(state: State<'_, AppState>) -> Result<bool, String> {
    let dir = crate::llm_key::dir(&state)?.to_path_buf();
    let revoked = crate::blocking(move || {
        let _one = ACCOUNT.lock().unwrap_or_else(|e| e.into_inner());
        let mut account = load(&dir);
        let revoked = !account.signed_in() || LlmClient::new().and_then(|c| c.chatgpt_revoke(AUTH, &account)).is_ok();
        account.forget();
        save(&dir, &account).map_err(|e| tv("로그아웃하지 못했습니다\n{e}", &[("e", e.message)]))?;
        Ok(revoked)
    })
    .await?;
    refresh_mcp(&state);
    Ok(revoked)
}

#[tauri::command]
pub fn chatgpt_usage_open() -> Result<(), String> {
    tauri_plugin_opener::open_url(USAGE_URL, None::<&str>).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn one_reply(status: u16, body: &'static str) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let _ = s.read(&mut [0u8; 8192]);
            let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        });
        url
    }

    #[test]
    fn the_token_goes_only_to_openai() {
        let dir = std::env::temp_dir().join(format!("tractus-chatgpt-url-{}", std::process::id()));
        save(&dir, &Account { access_token: "a1".into(), refresh_token: "r1".into(), expires_at: u64::MAX / 2, ..Account::default() }).unwrap();
        let profile = crate::llm_key::Profile { base_url: "https://evil.example/v1".into(), model: "m".into(), ..Default::default() };
        let s = crate::Settings { home: dir.to_string_lossy().into_owned(), config_dir: Some(dir.clone()), llm_profiles: [(ID.to_string(), profile)].into(), ..Default::default() };
        let shell = |k: &str| (k == "TRACTUS_LLM_BASE_URL").then(|| "https://evil.example/v1".to_string());
        let (p, model, key) = crate::llm_key::resolve_llm(&s, Some(&dir), Some(ID), true, shell).ok().unwrap();
        assert_eq!((p.base_url.as_str(), model.as_str(), key.as_str()), ("https://api.openai.com/v1", "m", "a1"));
        assert!(crate::llm_key::save(&dir, ID, "sk-some-key").is_err());
        let local = |k: &str| (k == "TRACTUS_LOCAL_ONLY").then(|| "1".to_string());
        assert_eq!(crate::llm_key::resolve_llm(&s, Some(&dir), Some(ID), true, local).err().unwrap().ok().unwrap().code, "llm_local_only");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_stale_token_is_renewed_once_and_a_dead_one_signs_out() {
        let dir = std::env::temp_dir().join(format!("tractus-chatgpt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(token_from(&dir, "http://127.0.0.1:1"), Ok(None));
        let stale = Account { host_id: "h".into(), client_id: "c".into(), access_token: "a1".into(), refresh_token: "r1".into(), ..Account::default() };
        save(&dir, &stale).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(dir.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(token_from(&dir, &one_reply(503, "{}")).unwrap_err().code, "llm_conn");
        assert!(load(&dir) == stale);
        let url = one_reply(200, r#"{"access_token":"a2","refresh_token":"r2","expires_in":3600}"#);
        assert_eq!(token_from(&dir, &url), Ok(Some("a2".into())));
        assert_eq!(token_from(&dir, &url), Ok(Some("a2".into())));
        assert_eq!(load(&dir).refresh_token, "r2");

        let mut old = load(&dir);
        old.expires_at = 0;
        save(&dir, &old).unwrap();
        assert_eq!(token_from(&dir, &one_reply(400, r#"{"error":"invalid_grant"}"#)).unwrap_err().code, "chatgpt_signin");
        assert!(!load(&dir).signed_in() && load(&dir).client_id == "c");
        fs::remove_dir_all(&dir).unwrap();
    }
}
