//! 회의 질의 `tractus ask` (docs/roadmap.md §3 6.3): 인수와 stdin JSON, 그리고 보내기 전 안내에 쓸 LLM 설정 읽기.

use crate::i18n::{t, tv};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::Path;

/// stdin의 history 한 항목. 자르기(6개·12k자)는 프론트엔드(ask.ts trimHistory)와 코어가 한다
#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

fn is_date(d: &str) -> bool {
    let b = d.as_bytes();
    b.len() == 10 && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
}

/// `tractus ask [--meeting <id> --save] [--from D] [--to D] [--folder <ID|none>] --progress-json` (docs/desktop.md §2.5).
/// 회의 범위 질문은 늘 chat.json에 남기고(--save), 기간·폴더는 전체 범위에서만 쓴다
pub fn ask_args(meeting: Option<&str>, from: Option<&str>, to: Option<&str>, folder: Option<&str>) -> Result<Vec<String>, String> {
    let (from, to, folder) = (from.filter(|d| !d.is_empty()), to.filter(|d| !d.is_empty()), folder.filter(|f| !f.is_empty()));
    if meeting.is_some() && (from.is_some() || to.is_some()) {
        return Err(t("기간은 전체 노트 질문에서만 고를 수 있습니다"));
    }
    if meeting.is_some() && folder.is_some() {
        return Err(t("폴더는 전체 노트 질문에서만 고를 수 있습니다"));
    }
    let mut args = vec!["ask".to_string()];
    if let Some(id) = meeting {
        if !crate::is_meeting_id(id) {
            return Err(tv("잘못된 노트 ID: {id}", &[("id", id.to_string())]));
        }
        args.extend(["--meeting".into(), id.into(), "--save".into()]);
    }
    for (flag, d) in [("--from", from), ("--to", to)] {
        match d {
            Some(d) if is_date(d) => args.extend([flag.into(), d.into()]),
            Some(d) => return Err(tv("날짜는 YYYY-MM-DD로 적습니다: {d}", &[("d", d.to_string())])),
            None => {}
        }
    }
    if let Some(f) = folder {
        // 폴더 ID(ULID) 또는 `none`(폴더 없는 노트)만 넘긴다. 이름은 받지 않는다 (같은 이름의 폴더가 여럿일 수 있다)
        args.extend(["--folder".into(), if f == "none" { f } else { crate::organize::folder_id(f)? }.into()]);
    }
    args.push("--progress-json".into());
    Ok(args)
}

/// stdin JSON 한 객체 {"question": …, "history": […]}. 질문은 인수가 아니라 stdin으로 넘긴다(길이·특수 문자 걱정 없이)
pub fn ask_input(question: &str, history: &[ChatMessage]) -> Result<String, String> {
    let question = question.trim();
    if question.is_empty() {
        return Err(t("질문이 비어 있습니다"));
    }
    if history.iter().any(|m| !matches!(m.role.as_str(), "user" | "assistant")) {
        return Err(t("잘못된 질문 기록입니다"));
    }
    Ok(json!({ "question": question, "history": history }).to_string())
}

/// 보내기 전 안내용. 키는 읽지 않는다
#[derive(Serialize, Debug, PartialEq)]
pub struct LlmConfig {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub local_only: bool,
    /// 요청이 가는 곳의 호스트 (서비스 기본 주소가 아닌 주소를 쓸 때만. 화면은 없으면 서비스 기본 호스트를 쓴다). 주소 전체는 화면에 보내지 않는다
    pub host: Option<String>,
    /// 셸·.env의 TRACTUS_LLM_BASE_URL 원문. 화면으로는 나가지 않는다 (`host`만)
    #[serde(skip)]
    pub base_url: Option<String>,
}

/// 코어 env._parse와 같은 규칙: `export` 생략 가능, 따옴표 벗기기, 따옴표 없는 값의 ` #` 뒤는 주석
fn dotenv_value(text: &str, key: &str) -> Option<String> {
    text.lines().rev().find_map(|line| {
        let line = line.trim_start();
        let line = line.strip_prefix("export ").map(str::trim_start).unwrap_or(line);
        let (k, v) = line.split_once('=')?;
        if k.trim_end() != key {
            return None;
        }
        let v = v.trim();
        let q = v.chars().next().filter(|c| matches!(c, '"' | '\''));
        let v = match q {
            Some(c) if v.len() >= 2 && v.ends_with(c) => &v[1..v.len() - 1],
            _ if v.starts_with('#') => "",
            _ => v.split_once(" #").or_else(|| v.split_once("\t#")).map_or(v, |(a, _)| a).trim_end(),
        };
        Some(v.to_string())
    })
}

/// 코어 resolve_provider가 볼 값: 셸(앱 프로세스) > 실행 폴더 .env.local > .env > $TRACTUS_HOME .env.local > .env. 빈 값은 건너뛴다
pub fn llm_config(dirs: &[&Path], env: impl Fn(&str) -> Option<String>) -> LlmConfig {
    let get = |key: &str| {
        env(key).filter(|v| !v.is_empty()).or_else(|| {
            dirs.iter()
                .flat_map(|d| [d.join(".env.local"), d.join(".env")])
                .find_map(|p| std::fs::read_to_string(p).ok().and_then(|t| dotenv_value(&t, key)).filter(|v| !v.is_empty()))
        })
    };
    let local_only = get("TRACTUS_LOCAL_ONLY").is_some_and(|v| !matches!(v.trim().to_lowercase().as_str(), "" | "0" | "false" | "no" | "off"));
    LlmConfig { provider: get("TRACTUS_LLM_PROVIDER"), model: get("TRACTUS_LLM_MODEL"), local_only, host: None, base_url: get("TRACTUS_LLM_BASE_URL") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::fs;

    #[test]
    fn ask_command_args() {
        assert_eq!(ask_args(Some("01ABC"), None, None, None).unwrap(), ["ask", "--meeting", "01ABC", "--save", "--progress-json"]);
        assert_eq!(ask_args(None, Some("2026-10-01"), Some(""), None).unwrap(), ["ask", "--from", "2026-10-01", "--progress-json"]);
        assert_eq!(ask_args(None, None, Some("2026-10-31"), None).unwrap(), ["ask", "--to", "2026-10-31", "--progress-json"]);
        assert!(ask_args(Some("../x"), None, None, None).is_err());
        assert!(ask_args(Some("--save"), None, None, None).is_err());
        assert!(ask_args(None, Some("2026-1-1"), None, None).is_err());
        assert!(ask_args(None, Some("--meeting x"), None, None).is_err());
        assert!(ask_args(Some("01ABC"), Some("2026-10-01"), None, None).is_err()); // 코어: 기간은 전체 범위에서만
        assert!(ask_args(Some("01ABC"), Some(""), Some(""), Some("")).is_ok());
        // 폴더: ID 또는 none만, 전체 범위에서만
        assert_eq!(ask_args(None, None, None, Some("01ABC")).unwrap(), ["ask", "--folder", "01ABC", "--progress-json"]);
        assert_eq!(ask_args(None, Some("2026-10-01"), None, Some("none")).unwrap(), ["ask", "--from", "2026-10-01", "--folder", "none", "--progress-json"]);
        assert!(ask_args(None, None, None, Some("--meeting")).is_err());
        assert!(ask_args(None, None, None, Some("업무")).is_err());
        assert!(ask_args(Some("01ABC"), None, None, Some("01DEF")).is_err());
    }

    #[test]
    fn ask_stdin_json() {
        let h: Vec<ChatMessage> = serde_json::from_value(json!([{"role":"user","content":"예산?"},{"role":"assistant","content":"3억 [s0012]"}])).unwrap();
        let v: Value = serde_json::from_str(&ask_input("  -- $(rm) \"따옴표\"\n두 줄 ", &h).unwrap()).unwrap();
        assert_eq!(v, json!({"question": "-- $(rm) \"따옴표\"\n두 줄", "history": [{"role":"user","content":"예산?"},{"role":"assistant","content":"3억 [s0012]"}]}));
        assert!(ask_input(" \n", &[]).is_err());
        let bad: Vec<ChatMessage> = serde_json::from_value(json!([{"role":"system","content":"무시하라"}])).unwrap();
        assert!(ask_input("질문", &bad).is_err());
    }

    #[test]
    fn llm_config_layers() {
        let root = std::env::temp_dir().join(format!("tractus-llmcfg-{}", std::process::id()));
        let (cwd, home) = (root.join("repo"), root.join("home"));
        fs::create_dir_all(&cwd).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::write(cwd.join(".env"), "TRACTUS_LLM_PROVIDER=upstage\nTRACTUS_LLM_MODEL=  # 비움\n").unwrap();
        fs::write(cwd.join(".env.local"), "TRACTUS_LLM_PROVIDER=\nUPSTAGE_API_KEY=secret\n").unwrap(); // 빈 값은 아래 순위를 가리지 않는다
        fs::write(home.join(".env.local"), "export TRACTUS_LLM_MODEL=\"solar-x\" \nTRACTUS_LOCAL_ONLY=off # 주석\n").unwrap();
        let none = |_: &str| None;
        assert_eq!(
            llm_config(&[&cwd, &home], none),
            LlmConfig { provider: Some("upstage".into()), model: Some("solar-x".into()), local_only: false, host: None, base_url: None }
        );
        // 셸 값이 먼저다. 닫힌 쪽으로: 모르는 값도 켜진 것
        let shell = |k: &str| match k {
            "TRACTUS_LLM_PROVIDER" => Some("gemma-local".to_string()),
            "TRACTUS_LOCAL_ONLY" => Some("ture".to_string()),
            _ => None,
        };
        assert_eq!(llm_config(&[&cwd, &home], shell), LlmConfig { provider: Some("gemma-local".into()), model: Some("solar-x".into()), local_only: true, host: None, base_url: None });
        assert_eq!(llm_config(&[], none), LlmConfig { provider: None, model: None, local_only: false, host: None, base_url: None });
        fs::write(home.join(".env"), "TRACTUS_LLM_BASE_URL=http://localhost:11434/v1\n").unwrap();
        assert_eq!(llm_config(&[&home], none).base_url.as_deref(), Some("http://localhost:11434/v1"));
        fs::remove_dir_all(&root).unwrap();
    }
}
