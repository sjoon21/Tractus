//! 검색·AI 공급자·요약 유형·요약·회의록·질의·스마트 교정 서브커맨드.

mod ask;
mod polish;
mod search;
mod summarize;
mod templates;

pub use ask::run_ask;
pub use polish::run_polish;
pub use search::{run_llm, run_search};
pub use summarize::run_summarize;
pub use templates::{run_minutes, run_summaries, run_templates};

use crate::{fail_cli, ResolvedEnv};
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use tractus_core::ask::AskWords;
use tractus_core::minutes::MinutesEditError;
use tractus_core::summary_io::SpecError;
use tractus_core::summary_templates::TemplateError;
use tractus_llm::provider::{resolve_all_env, resolve_provider, LlmError, LlmWords, Provider};

pub(super) fn llm_words(lang_en: bool) -> LlmWords {
    if lang_en {
        LlmWords::english()
    } else {
        LlmWords::korean()
    }
}

pub(super) fn ask_words(lang_en: bool) -> AskWords {
    if lang_en {
        AskWords::english()
    } else {
        AskWords::korean()
    }
}

pub(super) fn read_stdin_string() -> Result<String, String> {
    let mut raw = String::new();
    io::stdin()
        .read_to_string(&mut raw)
        .map_err(|e| format!("stdin 읽기 실패: {e}"))?;
    Ok(raw)
}

pub(super) fn canon_dir_str(dir: &Path) -> String {
    fs::canonicalize(dir)
        .unwrap_or_else(|_| dir.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

pub(super) fn parse_iso_date(raw: &str, flag: &str) -> Result<String, String> {
    let bytes = raw.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return Err(format!("{flag} 값은 YYYY-MM-DD 형식이어야 합니다: {raw}"));
    }
    let y: u32 = raw[0..4]
        .parse()
        .map_err(|_| format!("{flag} 값은 YYYY-MM-DD 형식이어야 합니다: {raw}"))?;
    let m: u32 = raw[5..7]
        .parse()
        .map_err(|_| format!("{flag} 값은 YYYY-MM-DD 형식이어야 합니다: {raw}"))?;
    let d: u32 = raw[8..10]
        .parse()
        .map_err(|_| format!("{flag} 값은 YYYY-MM-DD 형식이어야 합니다: {raw}"))?;
    let leap = (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400);
    let max_d = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Err(format!("{flag} 값은 올바른 날짜가 아닙니다: {raw}")),
    };
    if d == 0 || d > max_d {
        return Err(format!("{flag} 값은 올바른 날짜가 아닙니다: {raw}"));
    }
    Ok(raw.to_string())
}

pub(super) fn resolve_env_provider(
    env: &ResolvedEnv,
    provider: Option<&str>,
    model: Option<&str>,
    need_model: bool,
) -> Result<(Provider, String, String), LlmError> {
    let env_map = resolve_all_env(&[&env.cwd, &env.home]);
    resolve_provider(
        provider,
        model,
        need_model,
        |k| env_map.get(k).cloned(),
        &llm_words(env.lang_en),
    )
}

pub(super) fn fail_llm(events: bool, err: &LlmError) -> i32 {
    if err.code == "llm_invalid" {
        eprintln!("{}", err.message);
    }
    fail_cli(events, &err.message, Some(err.code), None, None, 1)
}

pub(super) fn template_err_msg(err: &TemplateError) -> String {
    match err {
        TemplateError::NameEmpty => "이름을 입력하세요.".to_string(),
        TemplateError::NameTooLong => "이름은 40자까지입니다.".to_string(),
        TemplateError::DescTooLong => "설명은 100자까지입니다.".to_string(),
        TemplateError::PromptEmpty => "요약 방법을 입력하세요.".to_string(),
        TemplateError::PromptTooLong => "요약 방법은 4000자까지입니다.".to_string(),
        TemplateError::TooManyUserTemplates => "내 요약 유형은 50개까지 만들 수 있습니다.".to_string(),
        TemplateError::BuiltinFixed => "기본 요약 유형은 바꾸거나 지울 수 없습니다.".to_string(),
        TemplateError::NotFound => "요약 유형을 찾을 수 없습니다.".to_string(),
        TemplateError::Io(s) => s.clone(),
    }
}

pub(super) fn spec_err_msg(err: &SpecError) -> String {
    match err {
        SpecError::ConflictTemplateAndCustom => "요약 유형과 직접 입력은 함께 쓸 수 없습니다.".to_string(),
        SpecError::BadInput => r#"입력은 {"prompt": "…"} 형식이어야 합니다"#.to_string(),
        SpecError::Template(t) => template_err_msg(t),
    }
}

pub(super) fn minutes_edit_err_msg(err: &MinutesEditError) -> String {
    match err {
        MinutesEditError::NoMinutes => "회의록을 찾을 수 없습니다.".to_string(),
        MinutesEditError::BadEdit => "고친 회의록 형식이 맞지 않습니다.".to_string(),
        MinutesEditError::Io(s) => s.clone(),
    }
}

