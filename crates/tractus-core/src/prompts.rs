//! AI 프롬프트 문구 로더 (`src/tractus/prompts/__init__.py` · `i18n.ai_prompt` 1:1 이식).

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const COMMON_MD: &str = include_str!("../../../src/tractus/prompts/common.md");
const SUMMARIZE_MD: &str = include_str!("../../../src/tractus/prompts/summarize.md");
const SUMMARIES_MD: &str = include_str!("../../../src/tractus/prompts/summaries.md");
const MINUTES_MD: &str = include_str!("../../../src/tractus/prompts/minutes.md");
const ENHANCE_MD: &str = include_str!("../../../src/tractus/prompts/enhance.md");
const POLISH_MD: &str = include_str!("../../../src/tractus/prompts/polish.md");
const ASK_MD: &str = include_str!("../../../src/tractus/prompts/ask.md");

fn raw_source(name: &str) -> Option<&'static str> {
    match name {
        "common" => Some(COMMON_MD),
        "summarize" => Some(SUMMARIZE_MD),
        "summaries" => Some(SUMMARIES_MD),
        "minutes" => Some(MINUTES_MD),
        "enhance" => Some(ENHANCE_MD),
        "polish" => Some(POLISH_MD),
        "ask" => Some(ASK_MD),
        _ => None,
    }
}

/// `src/tractus/prompts/__init__.py::load` 1:1 구현:
/// `## ([a-z_]+)\n` 섹션을 분리하고 앞뒤 `\n`만 뗀 뒤, 같은 파일 안의 `{{이름}}`을 한 단계 치환한다.
pub fn parse_blocks(raw: &str) -> BTreeMap<String, String> {
    let norm = raw.replace("\r\n", "\n");
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut cur_buf = String::new();
    for chunk in norm.split_inclusive('\n') {
        let line = chunk.strip_suffix('\n').unwrap_or(chunk);
        if let Some(name) = line.strip_prefix("## ") {
            if !name.is_empty() && name.bytes().all(|b| matches!(b, b'a'..=b'z' | b'_')) {
                if let Some(prev) = cur_name.take() {
                    sections.push((prev, cur_buf.trim_matches('\n').to_string()));
                }
                cur_name = Some(name.to_string());
                cur_buf.clear();
                continue;
            }
        }
        if cur_name.is_some() {
            cur_buf.push_str(chunk);
        }
    }
    if let Some(last) = cur_name {
        sections.push((last, cur_buf.trim_matches('\n').to_string()));
    }
    let raw_map: BTreeMap<String, String> = sections.into_iter().collect();
    raw_map
        .iter()
        .map(|(k, v)| (k.clone(), expand_refs(v, &raw_map)))
        .collect()
}

fn expand_refs(input: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("}}") {
            let key = &after[..end];
            if !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                if let Some(val) = vars.get(key) {
                    out.push_str(val);
                    rest = &after[end + 2..];
                    continue;
                }
            }
        }
        out.push_str("{{");
        rest = after;
    }
    out.push_str(rest);
    out
}

/// 내장 프롬프트(`common`·`summarize`·`summaries`·`minutes`·`enhance`·`polish`·`ask`)를 읽는다.
pub fn load(name: &str) -> BTreeMap<String, String> {
    raw_source(name).map(parse_blocks).unwrap_or_default()
}

/// 영어 화면일 때 `ko_rule`을 `common["lang_en"]`으로 치환한다 (`tractus.i18n.ai_prompt`).
pub fn ai_prompt(prompt: &str, ko_rule: &str, lang_en: bool) -> String {
    if !lang_en {
        return prompt.to_string();
    }
    let common = load("common");
    let en_rule = common.get("lang_en").map(String::as_str).unwrap_or("");
    prompt.replace(ko_rule, en_rule)
}

/// 프롬프트 SHA-256 앞 12자 (`prompt_hash`).
pub fn prompt_hash12(prompt: &str) -> String {
    let digest = Sha256::digest(prompt.as_bytes());
    let mut hex = String::with_capacity(12);
    for b in &digest[..6] {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    hex
}
