use crate::client::{select_cancel, shared_runtime, CancelToken, LlmClient};
use crate::provider::LlmError;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

const MAX_REQUEST: usize = 16 * 1024;
const READ_LIMIT: Duration = Duration::from_secs(2);
const EXCHANGE_LIMIT: Duration = Duration::from_secs(30);
pub const SIGNIN_LIMIT: Duration = Duration::from_secs(300);

const OPENROUTER_AUTH: &str = "https://openrouter.ai/auth";

pub(crate) fn failed(what: &str) -> LlmError {
    LlmError::new("llm_signin", what)
}

pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N], LlmError> {
    let mut bytes = [0u8; N];
    SystemRandom::new().fill(&mut bytes).map_err(|_| failed("no randomness"))?;
    Ok(bytes)
}

pub fn random_token() -> Result<String, LlmError> {
    Ok(URL_SAFE_NO_PAD.encode(random_bytes::<32>()?))
}

pub type Answer = Result<Option<HashMap<String, String>>, LlmError>;

pub struct Attempt {
    pub verifier: String,
    pub state: String,
}

impl Attempt {
    pub fn new() -> Result<Self, LlmError> {
        Ok(Self { verifier: random_token()?, state: random_token()? })
    }

    pub fn challenge(&self) -> String {
        URL_SAFE_NO_PAD.encode(ring::digest::digest(&ring::digest::SHA256, self.verifier.as_bytes()))
    }
}

pub struct Callback {
    listener: TcpListener,
    port: u16,
}

impl Callback {
    pub fn bind() -> Result<Self, LlmError> {
        let listener = shared_runtime()?.block_on(TcpListener::bind(("127.0.0.1", 0))).map_err(|e| failed(&e.to_string()))?;
        let port = listener.local_addr().map_err(|e| failed(&e.to_string()))?.port();
        Ok(Self { listener, port })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn wait(
        self,
        path: &str,
        state: &str,
        limit: Duration,
        cancel: &CancelToken,
        page: impl Fn(bool) -> String,
    ) -> Answer {
        let accept = async {
            loop {
                let Ok((mut socket, _)) = self.listener.accept().await else { continue };
                let Some(url) = read_target(&mut socket).await else { continue };
                if url.path() != path {
                    reply(&mut socket, "404 Not Found", "").await;
                    continue;
                }
                let params: HashMap<String, String> = url.query_pairs().into_owned().collect();
                let ours = params.get("state").is_some_and(|s| s == state);
                if params.contains_key("code") && ours {
                    reply(&mut socket, "200 OK", &page(true)).await;
                    return Ok(Some(params));
                }
                if params.contains_key("code") || (params.contains_key("state") && !ours) {
                    reply(&mut socket, "400 Bad Request", &page(false)).await;
                    continue;
                }
                reply(&mut socket, "200 OK", &page(false)).await;
                return match params.get("error").map(String::as_str) {
                    None | Some("access_denied") => Ok(None),
                    Some(e) => Err(failed(&e.chars().filter(|c| c.is_ascii_graphic()).take(60).collect::<String>())),
                };
            }
        };
        match shared_runtime()?.block_on(select_cancel(Some(cancel), async { tokio::time::timeout(limit, accept).await })) {
            Err(()) => Ok(None),
            Ok(Err(_)) => Err(failed("timeout")),
            Ok(Ok(answer)) => answer,
        }
    }
}

async fn read_target(socket: &mut TcpStream) -> Option<Url> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = tokio::time::timeout(READ_LIMIT, socket.read(&mut chunk)).await.ok()?.ok()?;
        if n == 0 || buf.len() + n > MAX_REQUEST {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let head = String::from_utf8_lossy(&buf);
    let target = head.lines().next()?.strip_prefix("GET ")?.split(' ').next()?;
    Url::parse("http://localhost").ok()?.join(target).ok()
}

async fn reply(socket: &mut TcpStream, status: &str, text: &str) {
    let html = format!(
        "<!doctype html><meta charset=utf-8><title>Tractus</title><body style=\"font:16px system-ui;margin:20vh auto;max-width:28rem;text-align:center\">{text}"
    );
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n", html.len());
    let _ = socket.write_all(head.as_bytes()).await;
    let _ = socket.write_all(html.as_bytes()).await;
    let _ = socket.shutdown().await;
}

pub fn openrouter_url(attempt: &Attempt, port: u16) -> String {
    let callback = format!("http://localhost:{port}/callback");
    Url::parse_with_params(
        OPENROUTER_AUTH,
        [
            ("callback_url", callback.as_str()),
            ("code_challenge", &attempt.challenge()),
            ("code_challenge_method", "S256"),
            ("state", &attempt.state),
            ("key_label", "Tractus"),
        ],
    )
    .expect("valid sign-in address")
    .into()
}

impl LlmClient {
    pub(crate) fn exchange(&self, req: reqwest::RequestBuilder) -> Result<Value, LlmError> {
        self.rt.block_on(async {
            let resp = req.timeout(EXCHANGE_LIMIT).send().await.map_err(|_| LlmError::new("llm_conn", "connect"))?;
            let status = resp.status().as_u16();
            let body = resp.json::<Value>().await.unwrap_or(Value::Null);
            if (200..300).contains(&status) {
                return Ok(body);
            }
            let error = &body["error"];
            let code = error.as_str().or_else(|| error["code"].as_str()).filter(|c| c.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')).unwrap_or("");
            Err(failed(format!("HTTP {status} {code}").trim_end()))
        })
    }

    pub fn openrouter_key(&self, base_url: &str, code: &str, attempt: &Attempt) -> Result<String, LlmError> {
        let body = json!({"code": code, "code_verifier": attempt.verifier, "code_challenge_method": "S256"});
        let v = self.exchange(self.http.post(format!("{base_url}/auth/keys")).json(&body))?;
        v["key"].as_str().map(String::from).ok_or_else(|| failed("no key"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::Arc;

    fn get(port: u16, target: &str) -> String {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    fn visit(targets: &'static [&'static str]) -> (Answer, Vec<String>) {
        let cb = Callback::bind().unwrap();
        let port = cb.port();
        let seen = std::thread::spawn(move || targets.iter().map(|t| get(port, t)).collect());
        let got = cb.wait("/callback", "good", Duration::from_secs(5), &CancelToken::default(), |ok| format!("done={ok}"));
        (got, seen.join().unwrap())
    }

    #[test]
    fn only_our_own_attempt_is_accepted() {
        let (got, seen) = visit(&["/favicon.ico", "/callback?code=stolen&state=bad", "/callback?code=stolen", "/callback?code=a%2Bb&state=good"]);
        assert_eq!(got.unwrap().unwrap()["code"], "a+b");
        assert!(seen[0].starts_with("HTTP/1.1 404") && seen[1].starts_with("HTTP/1.1 400") && seen[2].starts_with("HTTP/1.1 400"));
        assert!(seen[3].contains("done=true"));
    }

    #[test]
    fn a_refusal_is_not_an_error_but_a_server_error_is() {
        assert_eq!(visit(&["/callback"]).0, Ok(None));
        assert_eq!(visit(&["/callback?error=access_denied&state=good"]).0, Ok(None));
        assert_eq!(visit(&["/callback?error=server_error&state=good"]).0.unwrap_err().message, "server_error");
    }

    #[test]
    fn cancel_and_timeout_stop_the_wait() {
        let cancel = CancelToken::new();
        let later = Arc::clone(&cancel);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            later.cancel();
        });
        let wait = |limit, cancel: &CancelToken| Callback::bind().unwrap().wait("/callback", "s", limit, cancel, |_| String::new());
        assert_eq!(wait(Duration::from_secs(20), &cancel), Ok(None));
        assert_eq!(wait(Duration::from_millis(50), &CancelToken::default()).unwrap_err().message, "timeout");
    }

    #[test]
    fn challenge_matches_the_rfc_7636_example() {
        let a = Attempt { verifier: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into(), state: "s t".into() };
        assert_eq!(a.challenge(), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let url = openrouter_url(&a, 4000);
        assert!(url.contains("callback_url=http%3A%2F%2Flocalhost%3A4000%2Fcallback") && url.contains("state=s+t") && !url.contains(&a.verifier), "{url}");
        assert_ne!(random_token().unwrap(), random_token().unwrap());
    }
}
