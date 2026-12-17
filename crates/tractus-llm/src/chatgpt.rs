use crate::client::LlmClient;
use crate::provider::LlmError;
use crate::signin::{failed, random_bytes, random_token, Attempt};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use reqwest::header::CONTENT_TYPE;
use ring::signature::{RsaPublicKeyComponents, RSA_PKCS1_2048_8192_SHA256};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

pub const AUTH: &str = "https://auth.openai.com";
pub const CALLBACK_PATH: &str = "/auth/callback";
pub const USAGE_URL: &str = "https://chatgpt.com/settings/usage";
const REGISTER: &str = "dynamic_agent_client";
const APP_NAME: &str = "Tractus";
const RESOURCE: &str = "https://api.openai.com/v1";
const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
const SCOPES: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const REFRESH_EARLY: u64 = 600;
const CLOCK_SKEW: u64 = 60;
const DEAD_TOKEN: [&str; 6] = ["invalid_grant", "invalid_refresh_token", "token_expired", "refresh_token_expired", "refresh_token_invalidated", "refresh_token_reused"];

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub host_id: String,
    pub welcomed: bool,
    pub client_id: String,
    pub subject: String,
    pub email: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: u64,
}

pub struct SignIn {
    pub attempt: Attempt,
    nonce: String,
    redirect: String,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn new_host_id() -> Result<String, LlmError> {
    let mut b = random_bytes::<16>()?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!("urn:uuid:{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
}

impl Account {
    pub fn ensure_host(&mut self) -> Result<(), LlmError> {
        if self.host_id.is_empty() {
            self.host_id = new_host_id()?;
        }
        Ok(())
    }

    pub fn signed_in(&self) -> bool {
        !self.refresh_token.is_empty()
    }

    pub fn needs_refresh(&self) -> bool {
        self.expires_at < now() + REFRESH_EARLY
    }

    pub fn expire(&mut self) {
        self.access_token.clear();
        self.refresh_token.clear();
        self.expires_at = 0;
    }

    pub fn forget(&mut self) {
        *self = Account { host_id: std::mem::take(&mut self.host_id), welcomed: self.welcomed, ..Account::default() };
    }

    fn take_tokens(&mut self, v: &Value) -> Result<(), LlmError> {
        let text = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(String::from);
        self.access_token = text("access_token").ok_or_else(|| failed("no access token"))?;
        self.refresh_token = text("refresh_token").or_else(|| Some(std::mem::take(&mut self.refresh_token)).filter(|t| !t.is_empty())).ok_or_else(|| failed("no refresh token"))?;
        self.expires_at = now() + v["expires_in"].as_u64().unwrap_or(3600);
        Ok(())
    }
}

impl SignIn {
    pub fn new(port: u16) -> Result<Self, LlmError> {
        Ok(Self { attempt: Attempt::new()?, nonce: random_token()?, redirect: format!("http://127.0.0.1:{port}{CALLBACK_PATH}") })
    }

    pub fn url(&self, account: &Account) -> String {
        let challenge = self.attempt.challenge();
        let mut url = Url::parse(&format!("{AUTH}/api/accounts/authorize")).expect("valid sign-in address");
        let mut q = url.query_pairs_mut();
        if account.client_id.is_empty() {
            q.append_pair("client_id", REGISTER).append_pair("agent_name_hint", APP_NAME);
        } else {
            q.append_pair("client_id", &account.client_id);
            if !account.email.is_empty() {
                q.append_pair("login_hint", &account.email);
            }
        }
        q.extend_pairs([
            ("ext_agent_host_id", account.host_id.as_str()),
            ("response_type", "code"),
            ("redirect_uri", &self.redirect),
            ("scope", SCOPES),
            ("resource", RESOURCE),
            ("state", &self.attempt.state),
            ("nonce", &self.nonce),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ]);
        drop(q);
        url.into()
    }
}

struct Identity {
    subject: String,
    email: String,
}

fn check_id_token(token: &str, keys: &Value, client_id: &str, nonce: &str) -> Option<Identity> {
    let decode = |s: &str| URL_SAFE_NO_PAD.decode(s).ok();
    let (signed, signature) = token.rsplit_once('.')?;
    let (header, claims) = signed.split_once('.')?;
    let header: Value = serde_json::from_slice(&decode(header)?).ok()?;
    if header["alg"] != "RS256" {
        return None;
    }
    let key = keys["keys"].as_array()?.iter().find(|k| k["kty"] == "RSA" && k["kid"] == header["kid"])?;
    let (n, e) = (decode(key["n"].as_str()?)?, decode(key["e"].as_str()?)?);
    RsaPublicKeyComponents { n, e }.verify(&RSA_PKCS1_2048_8192_SHA256, signed.as_bytes(), &decode(signature)?).ok()?;
    let c: Value = serde_json::from_slice(&decode(claims)?).ok()?;
    let for_us = c["aud"] == client_id || c["aud"].as_array().is_some_and(|a| a.iter().any(|x| x == client_id));
    let subject = c["sub"].as_str().filter(|s| !s.is_empty())?.to_string();
    let valid = c["iss"] == AUTH && for_us && c["nonce"] == nonce && c["exp"].as_u64()? + CLOCK_SKEW > now();
    valid.then(|| Identity { subject, email: c["email"].as_str().unwrap_or_default().into() })
}

impl LlmClient {
    fn post_form(&self, auth: &str, path: &str, form: &[(&str, &str)]) -> Result<Value, LlmError> {
        let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(form).finish();
        let req = self.http.post(format!("{auth}/api/accounts/oauth/{path}")).header(CONTENT_TYPE, "application/x-www-form-urlencoded");
        self.exchange(req.body(body))
    }

    pub fn chatgpt_sign_in(&self, auth: &str, account: &Account, signin: &SignIn, code: &str, issued: Option<&str>) -> Result<Account, LlmError> {
        let saved = Some(account.client_id.as_str()).filter(|c| !c.is_empty());
        let client_id = match (saved, issued.filter(|c| !c.is_empty() && *c != REGISTER)) {
            (Some(a), Some(b)) if a != b => return Err(failed("different client")),
            (a, b) => a.or(b).ok_or_else(|| failed("no client id"))?,
        };
        let form = [
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("code", code),
            ("code_verifier", &signin.attempt.verifier),
            ("redirect_uri", &signin.redirect),
            ("resource", RESOURCE),
        ];
        let v = self.post_form(auth, "token", &form)?;
        let keys = self.exchange(self.http.get(format!("{auth}/.well-known/jwks.json")))?;
        let who = check_id_token(v["id_token"].as_str().unwrap_or_default(), &keys, client_id, &signin.nonce).ok_or_else(|| failed("invalid id token"))?;
        if !account.subject.is_empty() && account.subject != who.subject {
            return Err(failed("different account"));
        }
        if !v["scope"].as_str().unwrap_or_default().split(' ').any(|s| s == PLAN_SCOPE) {
            return Err(failed("no plan permission"));
        }
        let mut next = Account { client_id: client_id.into(), subject: who.subject, email: who.email, welcomed: true, ..account.clone() };
        next.take_tokens(&v)?;
        Ok(next)
    }

    pub fn chatgpt_refresh(&self, auth: &str, account: &mut Account) -> Result<(), LlmError> {
        let form = [("grant_type", "refresh_token"), ("client_id", account.client_id.as_str()), ("refresh_token", &account.refresh_token), ("resource", RESOURCE)];
        match self.post_form(auth, "token", &form) {
            Ok(v) => account.take_tokens(&v),
            Err(e) if e.message.rsplit(' ').next().is_some_and(|c| DEAD_TOKEN.contains(&c)) => {
                account.expire();
                Err(LlmError::new("chatgpt_signin", e.message))
            }
            Err(e) => Err(LlmError::new("llm_conn", e.message)),
        }
    }

    pub fn chatgpt_revoke(&self, auth: &str, account: &Account) -> Result<(), LlmError> {
        let form = [("token", account.refresh_token.as_str()), ("token_type_hint", "refresh_token"), ("client_id", &account.client_id)];
        self.post_form(auth, "revoke", &form).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::JoinHandle;

    fn server(replies: Vec<(u16, Value)>) -> (String, JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = std::thread::spawn(move || {
            replies
                .into_iter()
                .map(|(status, body)| {
                    let (mut s, _) = listener.accept().unwrap();
                    let mut got = String::new();
                    let mut buf = [0u8; 4096];
                    loop {
                        let n = s.read(&mut buf).unwrap();
                        got.push_str(&String::from_utf8_lossy(&buf[..n]));
                        let Some((head, sent)) = got.split_once("\r\n\r\n") else { continue };
                        let want = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ")?.parse().ok()).unwrap_or(0);
                        if sent.len() >= want {
                            break;
                        }
                    }
                    let body = body.to_string();
                    write!(s, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                    got
                })
                .collect()
        });
        (url, seen)
    }

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../tests/fixtures/chatgpt_id_token.json")).unwrap()
    }

    fn tokens(scope: &str) -> Value {
        json!({"access_token": "at", "refresh_token": "rt", "expires_in": 3600, "scope": scope, "id_token": fixture()["id_token"]})
    }

    fn signin() -> SignIn {
        SignIn { nonce: "test-nonce".into(), ..SignIn::new(1).unwrap() }
    }

    #[test]
    fn an_id_token_must_be_signed_for_us_and_for_this_attempt() {
        let f = fixture();
        let (token, keys) = (f["id_token"].as_str().unwrap(), &f["keys"]);
        assert_eq!(check_id_token(token, keys, "oaiapp_test", "test-nonce").unwrap().email, "a@example.com");
        assert!(check_id_token(token, keys, "oaiapp_other", "test-nonce").is_none());
        assert!(check_id_token(token, keys, "oaiapp_test", "other").is_none());
        assert!(check_id_token(token, &json!({"keys": []}), "oaiapp_test", "test-nonce").is_none());
        let (signed, sig) = token.rsplit_once('.').unwrap();
        let (head, _) = signed.split_once('.').unwrap();
        let claims = URL_SAFE_NO_PAD.encode(json!({"iss": AUTH, "aud": "oaiapp_test", "sub": "evil", "nonce": "test-nonce", "exp": 4102444800u64}).to_string());
        assert!(check_id_token(&format!("{head}.{claims}.{sig}"), keys, "oaiapp_test", "test-nonce").is_none());
        let none = URL_SAFE_NO_PAD.encode(r#"{"alg":"none","kid":"test"}"#);
        assert!(check_id_token(&format!("{none}.{claims}."), keys, "oaiapp_test", "test-nonce").is_none());
    }

    #[test]
    fn sign_in_saves_the_issued_client_and_refuses_a_swap() {
        let client = LlmClient::new().unwrap();
        let keys = fixture()["keys"].clone();
        let (url, seen) = server(vec![(200, tokens("openid chatgpt.tokens.use.direct")), (200, keys.clone())]);
        let host = Account { host_id: "h".into(), ..Account::default() };
        let a = client.chatgpt_sign_in(&url, &host, &signin(), "c+d", Some("oaiapp_test")).unwrap();
        assert!(a.signed_in() && !a.needs_refresh() && a.welcomed);
        assert_eq!((a.host_id.as_str(), a.client_id.as_str(), a.subject.as_str(), a.access_token.as_str()), ("h", "oaiapp_test", "user-1", "at"));
        assert!(seen.join().unwrap()[0].contains("grant_type=authorization_code&client_id=oaiapp_test&code=c%2Bd&code_verifier="));

        let fail = |account: &Account, issued, replies| client.chatgpt_sign_in(&server(replies).0, account, &signin(), "c", issued).err().unwrap().message;
        assert_eq!(fail(&host, None, vec![]), "no client id");
        assert_eq!(fail(&host, Some(REGISTER), vec![]), "no client id");
        assert_eq!(fail(&a, Some("oaiapp_x"), vec![]), "different client");
        assert_eq!(fail(&host, Some("oaiapp_test"), vec![(200, tokens("openid")), (200, keys.clone())]), "no plan permission");
        let other = Account { subject: "user-2".into(), ..a.clone() };
        assert_eq!(fail(&other, None, vec![(200, tokens(PLAN_SCOPE)), (200, keys)]), "different account");
    }

    #[test]
    fn refresh_rotates_and_only_a_dead_token_signs_out() {
        let client = LlmClient::new().unwrap();
        let mut a = Account { client_id: "c".into(), refresh_token: "r1".into(), access_token: "a1".into(), ..Account::default() };
        assert!(a.needs_refresh());
        let (url, _seen) = server(vec![(503, json!({})), (200, json!({"access_token": "a2", "refresh_token": "r2", "expires_in": 3600})), (400, json!({"error": {"code": "refresh_token_reused"}}))]);
        assert_eq!(client.chatgpt_refresh(&url, &mut a).unwrap_err().code, "llm_conn");
        assert_eq!(a.refresh_token, "r1");
        client.chatgpt_refresh(&url, &mut a).unwrap();
        assert_eq!((a.access_token.as_str(), a.refresh_token.as_str(), a.needs_refresh()), ("a2", "r2", false));
        assert_eq!(client.chatgpt_refresh(&url, &mut a).unwrap_err().code, "chatgpt_signin");
        assert!(!a.signed_in() && a.client_id == "c");
    }

    #[test]
    fn a_first_sign_in_registers_and_a_return_reuses_the_client() {
        let mut a = Account::default();
        a.ensure_host().unwrap();
        let host = a.host_id.clone();
        a.ensure_host().unwrap();
        assert_eq!(a.host_id, host);
        assert!(host.starts_with("urn:uuid:") && host.len() == 45 && host.as_bytes()[23] == b'4', "{host}");

        let s = SignIn::new(4321).unwrap();
        let first = s.url(&a);
        assert!(first.contains("client_id=dynamic_agent_client&agent_name_hint=Tractus") && !first.contains("login_hint"), "{first}");
        assert!(first.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A4321%2Fauth%2Fcallback") && !first.contains(&s.attempt.verifier));
        a.client_id = "oaiapp_1".into();
        a.email = "a@example.com".into();
        let back = s.url(&a);
        assert!(back.contains("client_id=oaiapp_1&login_hint=a%40example.com") && !back.contains("agent_name_hint"), "{back}");
    }

    #[test]
    fn signing_out_keeps_only_the_host() {
        let mut a = Account { host_id: "h".into(), welcomed: true, client_id: "c".into(), subject: "s".into(), email: "e".into(), access_token: "a".into(), refresh_token: "r".into(), expires_at: 9 };
        let mut expired = a.clone();
        expired.expire();
        assert!(!expired.signed_in() && expired.client_id == "c" && expired.email == "e");
        a.forget();
        assert!(a == Account { host_id: "h".into(), welcomed: true, ..Account::default() });
    }
}
