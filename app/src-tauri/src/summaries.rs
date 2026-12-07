//! 요약 유형(템플릿)과 한 노트의 여러 요약·회의록·노트 완성·스마트 교정 (`tractus-core` + `tractus-llm` + `tractus-index` 직접 호출).
//! 모든 key·ID 모양을 검증해 경로 조작을 막는다.

use crate::applog::{self, log_eprintln};
use crate::edits::map_store_err;
use crate::i18n::{lang, llm_words, summary_words, t, tv};
use crate::llm_key;
use super::{blocking, cancel_index, hold, is_meeting_id, meetings, release, AppState, BusyGuard};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use tauri::{AppHandle, Emitter, State};
use tractus_core::calendar_event::load_event;
use tractus_core::glossary;
use tractus_core::minutes::{self, MinutesEditError};
use tractus_core::polish;
use tractus_core::store::{
    find_meeting_dir, is_memo, is_recorded, note_lock, read_transcript, seg_text, StoreError,
};
use tractus_core::summary_io::{
    delete_summary, enhance_prompt_hash, read_summary_data, resolve_spec, write_enhanced,
    write_generic, write_summary, SpecError, ENHANCED_KEY, MINUTES_KEY,
};
use tractus_core::summary_templates::{
    all_templates, delete_user_template, save_user_template, Template, TemplateError,
    MAX_USER_TEMPLATES,
};
use tractus_index::Index;
use tractus_llm::workflows::{enhance_note, make_minutes, polish_suggest, summarize_default, summarize_generic};
use tractus_llm::LlmClient;

const MAX_PROMPT: usize = 4000;
const MAX_NAME: usize = 40;
/// 기본 요약(summary.json)의 key
const DEFAULT_KEY: &str = "meeting";

fn is_hex8(s: &str) -> bool {
    s.len() == 8 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// 내 요약 유형 ID: `u-` + 16진수 8자
pub fn is_user_template_id(id: &str) -> bool {
    id.strip_prefix("u-").is_some_and(is_hex8)
}

/// 기본 유형(소문자 3–12자) 또는 내 유형 ID
pub fn is_template_id(id: &str) -> bool {
    is_user_template_id(id) || ((3..=12).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase()))
}

/// 요약 key: 유형 ID 또는 한 번만 쓴 직접 요약(`c-` + 16진수 8자)
pub fn is_summary_key(key: &str) -> bool {
    is_template_id(key) || key.strip_prefix("c-").is_some_and(is_hex8)
}

/// 직접 쓴 요약 방법으로 요약할 때 stdin으로 넘기는 값
#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct CustomSummary {
    pub prompt: String,
    /// 이름을 주면 내 요약 유형으로도 저장한다
    #[serde(default)]
    pub save_as: Option<String>,
    /// 한 번만 쓴 요약(c-…)을 다시 만들 때 같은 key로 덮어쓴다
    #[serde(default)]
    pub key: Option<String>,
}

fn check_prompt(prompt: &str) -> Result<String, String> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return Err(t("요약 방법을 입력하세요."));
    }
    if prompt.chars().count() > MAX_PROMPT {
        return Err(t("요약 방법은 4,000자까지 쓸 수 있습니다."));
    }
    Ok(prompt.to_string())
}

fn check_name(name: &str) -> Result<String, String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(t("이름을 입력하세요."));
    }
    if name.chars().count() > MAX_NAME {
        return Err(t("이름은 40자까지 쓸 수 있습니다."));
    }
    Ok(name)
}

/// 직접 요약 입력 검사 -> JSON 문자열 (`resolve_spec`에 전달)
pub fn custom_input(c: &CustomSummary) -> Result<String, String> {
    let mut body = serde_json::Map::new();
    body.insert("prompt".into(), json!(check_prompt(&c.prompt)?));
    if let Some(name) = c.save_as.as_deref().filter(|n| !n.trim().is_empty()) {
        body.insert("save_as".into(), json!(check_name(name)?));
    } else if let Some(key) = &c.key {
        if !key.strip_prefix("c-").is_some_and(is_hex8) {
            return Err(t("요약을 찾을 수 없습니다."));
        }
        body.insert("key".into(), json!(key));
    }
    Ok(Value::Object(body).to_string())
}

/// 요약 유형 하나. prompt는 요약 방법 본문
#[derive(Deserialize, Serialize, Debug, PartialEq, Default)]
#[serde(default)]
pub struct TemplateInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub prompt: String,
    pub builtin: bool,
}

impl From<Template> for TemplateInfo {
    fn from(tpl: Template) -> Self {
        Self {
            id: tpl.id,
            name: tpl.name,
            description: tpl.description,
            prompt: tpl.prompt,
            builtin: tpl.builtin,
        }
    }
}

fn map_template_err(err: TemplateError, fallback: &str) -> String {
    match err {
        TemplateError::NameEmpty => t("이름을 입력하세요."),
        TemplateError::NameTooLong => t("이름은 40자까지 쓸 수 있습니다."),
        TemplateError::DescTooLong => t("설명은 100자까지 쓸 수 있습니다."),
        TemplateError::PromptEmpty => t("요약 방법을 입력하세요."),
        TemplateError::PromptTooLong => t("요약 방법은 4,000자까지 쓸 수 있습니다."),
        TemplateError::TooManyUserTemplates => tv("내 요약 유형은 {n}개까지 만들 수 있습니다.", &[("n", MAX_USER_TEMPLATES.to_string())]),
        TemplateError::BuiltinFixed => t("기본 요약 유형은 고치거나 삭제할 수 없습니다."),
        TemplateError::NotFound => t("요약 유형을 찾을 수 없습니다."),
        TemplateError::Io(msg) => format!("{fallback}: {msg}"),
    }
}

/// 노트에 요약 파일이 하나라도 있는지 (summary.json 또는 summaries/*.json). 노트 목록의 `요약 없음` 배지에 쓴다
pub fn any_summary(dir: &Path) -> bool {
    dir.join("summary.json").is_file()
        || std::fs::read_dir(dir.join("summaries"))
            .map(|rd| rd.flatten().any(|e| e.path().extension().is_some_and(|x| x == "json") && e.path().file_stem().and_then(|s| s.to_str()).is_some_and(is_summary_key)))
            .unwrap_or(false)
}

fn read_doc(path: &Path, key: &str) -> Option<Value> {
    let Value::Object(mut obj) = serde_json::from_str::<Value>(&std::fs::read_to_string(path).ok()?).ok()? else { return None };
    obj.insert("key".into(), json!(key));
    Some(Value::Object(obj))
}

/// 노트의 요약들(기본 → summaries/ 만든 시각 순, 같으면 key 순). 만든 시각이 없으면 맨 앞. 내 유형·직접 요약의 key는 무작위라 key 순은 만든 순서가 아니다. 원본 JSON에 `key`를 덧붙여 돌려준다 (옛 스키마도 그대로: 화면이 가른다). 깨진 파일은 건너뛴다
pub fn read_docs(dir: &Path) -> Vec<Value> {
    let mut out: Vec<Value> = read_doc(&dir.join("summary.json"), DEFAULT_KEY).into_iter().collect();
    let Ok(rd) = std::fs::read_dir(dir.join("summaries")) else { return out };
    let mut paths: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    paths.sort();
    let mut rest: Vec<Value> = paths
        .iter()
        .filter_map(|p| {
            let key = p.file_stem()?.to_str()?;
            (is_summary_key(key) && key != DEFAULT_KEY).then(|| read_doc(p, key)).flatten()
        })
        .collect();
    let made = |v: &Value| v["generated_at"].as_str().unwrap_or("").to_string();
    rest.sort_by_cached_key(|v| (made(v), v["key"].as_str().unwrap_or("").to_string())); // 안정 정렬이라 key 순(위)이 같은 시각 안에서 유지된다
    out.extend(rest);
    out
}

#[tauri::command]
pub async fn templates_list(state: State<'_, AppState>) -> Result<Vec<TemplateInfo>, String> {
    let home = state.settings().home();
    let en = lang() == "en";
    blocking(move || Ok(all_templates(&home, en).into_iter().map(TemplateInfo::from).collect())).await
}

/// 내 요약 유형 만들기(id 없음)·고치기. 저장한 유형을 돌려준다
#[tauri::command]
pub async fn templates_save(state: State<'_, AppState>, id: Option<String>, name: String, description: String, prompt: String) -> Result<TemplateInfo, String> {
    if let Some(tid) = id.as_deref() {
        if !is_user_template_id(tid) {
            return Err(t("요약 유형을 찾을 수 없습니다."));
        }
    }
    let home = state.settings().home();
    let fail = t("요약 유형을 저장하지 못했습니다");
    blocking(move || {
        save_user_template(&home, &name, &prompt, &description, id.as_deref())
            .map(TemplateInfo::from)
            .map_err(|e| map_template_err(e, &fail))
    })
    .await
}

#[tauri::command]
pub async fn templates_delete(state: State<'_, AppState>, id: String) -> Result<(), String> {
    if !is_user_template_id(&id) {
        return Err(t("기본 요약 유형은 고치거나 삭제할 수 없습니다."));
    }
    let home = state.settings().home();
    let fail = t("요약 유형을 삭제하지 못했습니다");
    blocking(move || delete_user_template(&home, &id).map_err(|e| map_template_err(e, &fail))).await
}

/// 노트의 요약 전부 (원본 JSON + key)
#[tauri::command]
pub async fn summaries_list(state: State<'_, AppState>, id: String) -> Result<Vec<Value>, String> {
    let home = state.settings().home();
    blocking(move || Ok(read_docs(&meetings::find_dir(&home, &id)?))).await
}

#[tauri::command]
pub async fn summaries_delete(state: State<'_, AppState>, id: String, key: String) -> Result<(), String> {
    if !is_meeting_id(&id) || !is_summary_key(&key) {
        return Err(t("요약을 찾을 수 없습니다."));
    }
    let home = state.settings().home();
    let fail = t("요약을 삭제하지 못했습니다");
    let guard = BusyGuard::new(&state.busy, &id);
    blocking(move || {
        let _guard = guard;
        let dir = find_meeting_dir(&home.join("meetings"), &id).map_err(|e| map_store_err(e, &fail))?;
        delete_summary(&dir, &key).map_err(|e| match e {
            StoreError::NotFound(_) => t("요약을 찾을 수 없습니다."),
            other => map_store_err(other, &fail),
        })
    })
    .await
}

/// 회의록: 칸·위키용 Markdown·짧은 판. 없으면 {"minutes": null}
#[tauri::command]
pub async fn minutes_show(state: State<'_, AppState>, id: String) -> Result<Value, String> {
    if !is_meeting_id(&id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.to_string())]));
    }
    let home = state.settings().home();
    let fail = t("회의록을 읽지 못했습니다"); // words-ok: 회의록은 문서 이름
    blocking(move || {
        let dir = find_meeting_dir(&home.join("meetings"), &id).map_err(|e| map_store_err(e, &fail))?;
        let transcript = read_transcript(&dir).map_err(|e| map_store_err(e, &fail))?;
        let data = read_summary_data(&dir, MINUTES_KEY);
        Ok(minutes::show(data.as_ref(), &transcript, &summary_words()))
    })
    .await
}

/// 회의록 칸 고치기. 모양·근거 ID 검사를 거쳐 저장하고 돌려주는 값은 minutes_show와 같다
#[tauri::command]
pub async fn minutes_save(state: State<'_, AppState>, id: String, minutes: Value) -> Result<Value, String> {
    if !is_meeting_id(&id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.to_string())]));
    }
    let home = state.settings().home();
    let fail = t("회의록을 저장하지 못했습니다"); // words-ok: 회의록은 문서 이름
    let guard = BusyGuard::new(&state.busy, &id);
    blocking(move || {
        let _guard = guard;
        let dir = find_meeting_dir(&home.join("meetings"), &id).map_err(|e| map_store_err(e, &fail))?;
        let transcript = read_transcript(&dir).map_err(|e| map_store_err(e, &fail))?;
        minutes::save_edit(&dir, &transcript, &minutes, None, &summary_words()).map_err(|e| match e {
            MinutesEditError::NoMinutes => t("이 노트에는 회의록이 없습니다"), // words-ok: 회의록은 문서 이름
            MinutesEditError::BadEdit => t("회의록을 저장하지 못했습니다: 형식이 맞지 않습니다"), // words-ok: 회의록은 문서 이름
            MinutesEditError::Io(msg) => format!("{fail}: {msg}"),
        })
    })
    .await
}

fn emit_job_fail(app: &AppHandle, job: &str, kind: &str, message: &str, code: Option<&str>, exit_code: i32) {
    applog::write(&format!("{kind} failed (code {exit_code}): {message}"));
    let mut err_ev = json!({"job": job, "kind": kind, "event": "error", "message": message});
    if let Some(c) = code {
        err_ev["code"] = json!(c);
    }
    let _ = app.emit("job", err_ev);
    let _ = app.emit("job", json!({"job": job, "kind": kind, "event": "exit", "code": exit_code, "stderr": message}));
}

fn check_note_for_llm(
    transcript: &Value,
    require_recording: bool,
    no_rec_msg: &str,
    no_seg_msg: &str,
) -> Result<(), (String, &'static str, i32)> {
    if require_recording && is_memo(transcript) {
        return Err((no_rec_msg.to_string(), "no_recording", 2));
    }
    if is_recorded(transcript) {
        return Err((t("먼저 텍스트로 변환하세요."), "not_converted", 2));
    }
    if transcript
        .get("segments")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty)
    {
        return Err((no_seg_msg.to_string(), "no_segments", 1));
    }
    Ok(())
}

/// 요약 하나 만들기. 이벤트는 "job"으로 보내고 {job, kind: "summarize"}를 덧붙인다 (`job_start("summarize")`에서도 직접 부른다).
/// provider: 고른 AI 공급자 (없으면 기본 공급자). template이 없고 custom도 없으면 기본(회의록). 작업하는 동안 그 노트는 삭제할 수 없다
#[tauri::command]
pub fn summary_start(app: AppHandle, state: State<'_, AppState>, id: String, job: String, template: Option<String>, custom: Option<CustomSummary>, provider: Option<String>) -> Result<(), String> {
    if !is_meeting_id(&id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.to_string())]));
    }
    if template.is_some() && custom.is_some() {
        return Err(t("요약 유형과 직접 입력은 함께 쓸 수 없습니다."));
    }
    if let Some(tpl) = template.as_deref() {
        if !is_template_id(tpl) {
            return Err(t("요약 유형을 찾을 수 없습니다."));
        }
    }
    let custom_raw = custom.as_ref().map(custom_input).transpose()?;
    let s = state.settings();
    s.llm_choice(provider.as_deref())?;
    let config_dir = state.config_path.parent().map(Path::to_path_buf);
    let home = s.home();
    let en = lang() == "en";
    let sum_words = summary_words();
    let llm_words = llm_words();
    let (busy, key) = (state.busy.clone(), hold(&state.busy, &id));
    cancel_index(&state.index);

    std::thread::spawn(move || {
        struct Release<'a>(&'a crate::Busy, &'a str);
        impl Drop for Release<'_> {
            fn drop(&mut self) {
                release(self.0, self.1);
            }
        }
        let _rel = Release(&busy, &key);

        let dir = match find_meeting_dir(&home.join("meetings"), &id) {
            Ok(d) => d,
            Err(e) => {
                let msg = map_store_err(e, &t("노트를 찾을 수 없습니다. 삭제되었거나 옮겨졌을 수 있습니다."));
                emit_job_fail(&app, &job, "summarize", &msg, Some("bad_input"), 2);
                return;
            }
        };
        let transcript = match read_transcript(&dir) {
            Ok(tr) => tr,
            Err(e) => {
                let msg = map_store_err(e, &t("노트를 찾을 수 없습니다. 삭제되었거나 옮겨졌을 수 있습니다."));
                emit_job_fail(&app, &job, "summarize", &msg, None, 1);
                return;
            }
        };

        type ResolvedLlm = (tractus_llm::Provider, String, String, LlmClient);
        let resolve_provider = || -> Result<ResolvedLlm, (String, &'static str, i32)> {
            let (p, m, api_key) = llm_key::resolve_llm(&s, config_dir.as_deref(), provider.as_deref(), true, |k| std::env::var(k).ok())
                .map_err(|r| match r {
                    Ok(e) => (e.message, e.code, 1),
                    Err(msg) => (msg, "llm_config", 1),
                })?;
            let client = LlmClient::new().map_err(|e| (e.message, e.code, 1))?;
            Ok((p, m, api_key, client))
        };

        let outcome: Result<String, (String, Option<&'static str>, i32)> = match template.as_deref() {
            Some(ENHANCED_KEY) => (|| {
                let no_seg = t("인식된 대화가 없어 노트를 완성할 수 없습니다");
                let no_rec = t("녹음이 없는 노트는 노트 완성을 할 수 없습니다");
                check_note_for_llm(&transcript, true, &no_rec, &no_seg).map_err(|(m, c, ec)| (m, Some(c), ec))?;
                let (p, m, api_key, client) = resolve_provider().map_err(|(m, c, ec)| (m, Some(c), ec))?;
                let _ = app.emit("job", json!({"job": &job, "kind": "summarize", "event": "stage", "stage": "summarize"}));
                let result = enhance_note(&client, &p, &m, &api_key, &transcript, &dir, en, &sum_words, &llm_words).map_err(|e| {
                    if e.code == "llm_invalid" {
                        log_eprintln!("{e}");
                        (t("AI 응답이 형식에 맞지 않아 노트를 완성하지 못했습니다"), Some(e.code), 1)
                    } else {
                        (e.message, Some(e.code), 1)
                    }
                })?;
                let title = result.get("title").and_then(Value::as_str).unwrap_or("");
                write_enhanced(&dir, &transcript, title, &result["sections"], p.name, &m, &enhance_prompt_hash(en), None, &sum_words)
                    .map_err(|e| (e.to_string(), None, 1))
            })(),
            Some(MINUTES_KEY) => (|| {
                let no_rec = t("녹음이 없는 노트는 회의록을 만들 수 없습니다"); // words-ok: 회의록은 문서 이름
                let no_seg = t("인식된 대화가 없어 회의록을 만들 수 없습니다"); // words-ok: 회의록은 문서 이름
                check_note_for_llm(&transcript, true, &no_rec, &no_seg).map_err(|(m, c, ec)| (m, Some(c), ec))?;
                let (p, m, api_key, client) = resolve_provider().map_err(|(m, c, ec)| (m, Some(c), ec))?;
                let _ = app.emit("job", json!({"job": &job, "kind": "summarize", "event": "stage", "stage": "summarize"}));
                let gloss = glossary::load(&home.join("glossary.md")).unwrap_or_default();
                let res = make_minutes(&client, &p, &m, &api_key, &transcript, &gloss, en, &llm_words).map_err(|e| {
                    if e.code == "llm_invalid" {
                        log_eprintln!("{e}");
                        (t("AI 응답이 형식에 맞지 않아 회의록을 만들지 못했습니다"), Some(e.code), 1) // words-ok: 회의록은 문서 이름
                    } else {
                        (e.message, Some(e.code), 1)
                    }
                })?;
                let ev = load_event(&dir).and_then(|e| serde_json::to_value(e).ok());
                let people = minutes::attendees(&transcript, ev.as_ref());
                minutes::write(&dir, &transcript, &res, &people, p.name, &m, None, &sum_words, en)
                    .map_err(|e| (e.to_string(), None, 1))
            })(),
            _ => (|| {
                let spec = resolve_spec(&home, template.as_deref(), custom_raw.as_deref(), en, &sum_words.custom_name).map_err(|err| {
                    let msg = match err {
                        SpecError::ConflictTemplateAndCustom => t("요약 유형과 직접 입력은 함께 쓸 수 없습니다."),
                        SpecError::BadInput => t("요약 유형을 찾을 수 없습니다."),
                        SpecError::Template(te) => map_template_err(te, &t("요약 유형을 찾을 수 없습니다.")),
                    };
                    (msg, Some("bad_input"), 2)
                })?;
                let no_seg = if is_memo(&transcript) {
                    t("메모가 비어 있어 요약할 수 없습니다")
                } else {
                    t("인식된 대화가 없어 요약할 수 없습니다")
                };
                check_note_for_llm(&transcript, false, "", &no_seg).map_err(|(m, c, ec)| (m, Some(c), ec))?;
                let (p, m, api_key, client) = resolve_provider().map_err(|(m, c, ec)| (m, Some(c), ec))?;
                let _ = app.emit("job", json!({"job": &job, "kind": "summarize", "event": "stage", "stage": "summarize"}));
                if spec.is_default() {
                    let res = summarize_default(&client, &p, &m, &api_key, &transcript, en, &llm_words).map_err(|e| {
                        if e.code == "llm_invalid" {
                            log_eprintln!("{e}");
                            (t("AI 응답이 형식에 맞지 않아 요약하지 못했습니다"), Some(e.code), 1)
                        } else {
                            (e.message, Some(e.code), 1)
                        }
                    })?;
                    write_summary(&dir, &res, &transcript, p.name, &m, None, &sum_words)
                        .map_err(|e| (e.to_string(), None, 1))?;
                    let _ = app.emit("job", json!({"job": &job, "kind": "summarize", "event": "stage", "stage": "index"}));
                    if let Err(e) = Index::open(&home).and_then(|mut idx| idx.sync_keywords()) {
                        log_eprintln!("sync_index_quietly failed: {e}");
                    }
                    Ok(DEFAULT_KEY.to_string())
                } else {
                    let res = summarize_generic(&client, &p, &m, &api_key, &transcript, &spec, en, &llm_words).map_err(|e| {
                        if e.code == "llm_invalid" {
                            log_eprintln!("{e}");
                            (t("AI 응답이 형식에 맞지 않아 요약하지 못했습니다"), Some(e.code), 1)
                        } else {
                            (e.message, Some(e.code), 1)
                        }
                    })?;
                    write_generic(&home, &dir, &spec, &res, &transcript, p.name, &m, None, &sum_words)
                        .map_err(|e| (map_template_err(e, &t("요약 유형을 저장하지 못했습니다")), Some("bad_input"), 2))
                }
            })(),
        };

        match outcome {
            Ok(summary_key) => {
                let mid = transcript.get("meeting_id").and_then(Value::as_str).unwrap_or(&id);
                let abs = fs::canonicalize(&dir).unwrap_or(dir);
                let _ = app.emit("job", json!({
                    "job": &job,
                    "kind": "summarize",
                    "event": "done",
                    "meeting_id": mid,
                    "meeting_dir": abs.to_string_lossy(),
                    "summary_key": summary_key,
                }));
                let _ = app.emit("job", json!({"job": &job, "kind": "summarize", "event": "exit", "code": 0, "stderr": ""}));
            }
            Err((msg, code, exit_code)) => emit_job_fail(&app, &job, "summarize", &msg, code, exit_code),
        }
    });
    Ok(())
}

/// AI 다듬기 제안 만들기 (`docs/design/transcript-polish.md`). 이벤트는 "job"으로 {job, kind: "polish"}를 덧붙인다.
/// 창이 끝날 때마다 progress에 그 구간의 suggestions가 온다. provider: 고른 AI 공급자. 작업하는 동안 그 노트는 삭제할 수 없다
#[tauri::command]
pub fn polish_start(app: AppHandle, state: State<'_, AppState>, id: String, job: String, provider: Option<String>) -> Result<(), String> {
    if !is_meeting_id(&id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.to_string())]));
    }
    let s = state.settings();
    s.llm_choice(provider.as_deref())?;
    let config_dir = state.config_path.parent().map(Path::to_path_buf);
    let home = s.home();
    let llm_words = llm_words();
    let (busy, key) = (state.busy.clone(), hold(&state.busy, &id));
    cancel_index(&state.index);

    std::thread::spawn(move || {
        struct Release<'a>(&'a crate::Busy, &'a str);
        impl Drop for Release<'_> {
            fn drop(&mut self) {
                release(self.0, self.1);
            }
        }
        let _rel = Release(&busy, &key);

        let dir = match find_meeting_dir(&home.join("meetings"), &id) {
            Ok(d) => d,
            Err(e) => {
                let msg = map_store_err(e, &t("노트를 찾을 수 없습니다. 삭제되었거나 옮겨졌을 수 있습니다."));
                emit_job_fail(&app, &job, "polish", &msg, None, 2);
                return;
            }
        };
        let transcript = match read_transcript(&dir) {
            Ok(tr) => tr,
            Err(e) => {
                let msg = map_store_err(e, &t("노트를 찾을 수 없습니다. 삭제되었거나 옮겨졌을 수 있습니다."));
                emit_job_fail(&app, &job, "polish", &msg, None, 1);
                return;
            }
        };
        let no_rec = t("녹음이 없는 노트는 스마트 교정을 쓸 수 없습니다");
        let no_seg = t("인식된 대화가 없어 교정할 수 없습니다");
        if let Err((msg, code, exit_code)) = check_note_for_llm(&transcript, true, &no_rec, &no_seg) {
            emit_job_fail(&app, &job, "polish", &msg, Some(code), exit_code);
            return;
        }

        let (p, m, api_key) = match llm_key::resolve_llm(&s, config_dir.as_deref(), provider.as_deref(), true, |k| std::env::var(k).ok()) {
            Ok(v) => v,
            Err(Ok(e)) => {
                emit_job_fail(&app, &job, "polish", &e.message, Some(e.code), 1);
                return;
            }
            Err(Err(msg)) => {
                emit_job_fail(&app, &job, "polish", &msg, Some("llm_config"), 1);
                return;
            }
        };
        let client = match LlmClient::new() {
            Ok(c) => c,
            Err(e) => {
                emit_job_fail(&app, &job, "polish", &e.message, Some(e.code), 1);
                return;
            }
        };

        let _ = app.emit("job", json!({"job": &job, "kind": "polish", "event": "stage", "stage": "polish"}));
        let gloss = glossary::load(&home.join("glossary.md")).unwrap_or_default();
        let found = match polish_suggest(
            &client,
            &p,
            &m,
            &api_key,
            &transcript,
            &gloss,
            None,
            |done, total, got, (a, b)| {
                let _ = app.emit("job", json!({
                    "job": &job,
                    "kind": "polish",
                    "event": "progress",
                    "done": done,
                    "total": total,
                    "suggestions": got,
                    "range": [a, b],
                }));
            },
            &llm_words,
        ) {
            Ok(v) => v,
            Err(e) => {
                let msg = if e.code == "llm_invalid" {
                    log_eprintln!("{e}");
                    t("AI 응답이 형식에 맞지 않아 교정하지 못했습니다")
                } else {
                    e.message
                };
                emit_job_fail(&app, &job, "polish", &msg, Some(e.code), 1);
                return;
            }
        };

        let written: Result<usize, StoreError> = note_lock(&dir, || {
            let latest = read_transcript(&dir)?;
            let segs = latest.get("segments").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
            let mut now = std::collections::HashMap::with_capacity(segs.len());
            for seg in segs {
                if let Some(sid) = seg.get("id").and_then(Value::as_str) {
                    now.insert(sid.to_string(), seg_text(seg));
                }
            }
            let valid: Vec<Value> = found
                .into_iter()
                .filter(|x| {
                    let id = x.get("id").and_then(Value::as_str).unwrap_or("");
                    let before = x.get("before").and_then(Value::as_str).unwrap_or("");
                    now.get(id).is_some_and(|cur| cur == before)
                })
                .collect();
            let count = valid.len();
            polish::write(&dir, &latest, &valid, p.name, &m, None)?;
            Ok(count)
        });

        match written {
            Ok(count) => {
                let mid = transcript.get("meeting_id").and_then(Value::as_str).unwrap_or(&id);
                let abs = fs::canonicalize(&dir).unwrap_or(dir);
                let _ = app.emit("job", json!({
                    "job": &job,
                    "kind": "polish",
                    "event": "done",
                    "meeting_id": mid,
                    "meeting_dir": abs.to_string_lossy(),
                    "suggestions": count,
                }));
                let _ = app.emit("job", json!({"job": &job, "kind": "polish", "event": "exit", "code": 0, "stderr": ""}));
            }
            Err(e) => {
                let msg = map_store_err(e, &t("AI 응답이 형식에 맞지 않아 교정하지 못했습니다"));
                emit_job_fail(&app, &job, "polish", &msg, None, 1);
            }
        }
    });
    Ok(())
}

#[cfg(test)]
const MAX_DESC: usize = 100;

#[cfg(test)]
fn summarize_args(id: &str, template: Option<&str>, custom: bool) -> Result<Vec<String>, String> {
    if !is_meeting_id(id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.to_string())]));
    }
    let mut args: Vec<String> = ["summarize", id, "--progress-json"].map(String::from).to_vec();
    match (template, custom) {
        (Some(_), true) => return Err(t("요약 유형과 직접 입력은 함께 쓸 수 없습니다.")),
        (Some(t), false) if is_template_id(t) => args.extend(["--template".into(), t.into()]),
        (Some(_), false) => return Err(t("요약 유형을 찾을 수 없습니다.")),
        (None, true) => args.push("--custom".into()),
        (None, false) => {}
    }
    Ok(args)
}

#[cfg(test)]
fn save_template_args(id: Option<&str>, name: &str, description: &str, prompt: &str) -> Result<(Vec<String>, String), String> {
    let name = check_name(name)?;
    let description = description.split_whitespace().collect::<Vec<_>>().join(" ");
    if description.chars().count() > MAX_DESC {
        return Err(t("설명은 100자까지 쓸 수 있습니다."));
    }
    let mut args: Vec<String> = vec!["templates".into(), "save".into(), format!("--name={name}"), format!("--description={description}")];
    if let Some(id) = id {
        if !is_user_template_id(id) {
            return Err(t("요약 유형을 찾을 수 없습니다."));
        }
        args.extend(["--id".into(), id.into()]);
    }
    Ok((args, json!({ "prompt": check_prompt(prompt)? }).to_string()))
}

#[cfg(test)]
fn parse_templates(out: &str) -> Result<Vec<TemplateInfo>, String> {
    let v = super::stdout_json(out).map_err(|_| "요약 유형을 읽지 못했습니다".to_string())?;
    let items = v.get("templates").and_then(Value::as_array).cloned().unwrap_or_else(|| vec![v.clone()]);
    Ok(items.into_iter().filter_map(|t| serde_json::from_value::<TemplateInfo>(t).ok()).filter(|t| !t.id.is_empty()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(prompt: &str, save_as: Option<&str>, key: Option<&str>) -> CustomSummary {
        CustomSummary { prompt: prompt.into(), save_as: save_as.map(String::from), key: key.map(String::from) }
    }

    #[test]
    fn id_and_key_shapes() {
        for ok in ["meeting", "brief", "u-1a2b3c4d", "c-00ff00ff"] {
            assert!(is_summary_key(ok), "{ok}");
        }
        for bad in ["", "ab", "Brief", "../x", "u-1A2B3C4D", "u-1a2b3c4", "c-1a2b3c4dd", "a/b", "brief ", "toolongtemplates", "-x"] {
            assert!(!is_summary_key(bad), "{bad}");
        }
        assert!(is_template_id("brief") && is_template_id("u-1a2b3c4d") && !is_template_id("c-1a2b3c4d"));
        assert!(is_user_template_id("u-1a2b3c4d") && !is_user_template_id("brief"));
    }

    #[test]
    fn summarize_args_by_template_or_custom() {
        assert_eq!(summarize_args("01ABC", None, false).unwrap(), ["summarize", "01ABC", "--progress-json"]);
        assert_eq!(summarize_args("01ABC", Some("brief"), false).unwrap(), ["summarize", "01ABC", "--progress-json", "--template", "brief"]);
        assert_eq!(summarize_args("01ABC", None, true).unwrap(), ["summarize", "01ABC", "--progress-json", "--custom"]);
        for (id, t, c) in [("../x", None, false), ("", None, false), ("01A", Some("--force"), false), ("01A", Some("../x"), false), ("01A", Some("c-1a2b3c4d"), false), ("01A", Some("brief"), true)] {
            assert!(summarize_args(id, t, c).is_err(), "{id} {t:?} {c}");
        }
    }

    #[test]
    fn custom_input_validates_and_prefers_save_as_over_key() {
        let v: Value = serde_json::from_str(&custom_input(&custom("  한 줄로  ", None, None)).unwrap()).unwrap();
        assert_eq!(v, json!({"prompt": "한 줄로"}));
        let v: Value = serde_json::from_str(&custom_input(&custom("p", Some(" 주간  보고 "), Some("c-1a2b3c4d"))).unwrap()).unwrap();
        assert_eq!(v, json!({"prompt": "p", "save_as": "주간 보고"}));
        let v: Value = serde_json::from_str(&custom_input(&custom("p", Some("  "), Some("c-1a2b3c4d"))).unwrap()).unwrap();
        assert_eq!(v, json!({"prompt": "p", "key": "c-1a2b3c4d"}));
        assert!(custom_input(&custom(" \n", None, None)).is_err());
        assert!(custom_input(&custom(&"가".repeat(4001), None, None)).is_err());
        assert!(custom_input(&custom(&"가".repeat(4000), None, None)).is_ok());
        assert!(custom_input(&custom("p", Some(&"가".repeat(41)), None)).is_err());
        assert!(custom_input(&custom("p", None, Some("brief"))).is_err());
        assert!(custom_input(&custom("p", None, Some("c-../../x"))).is_err());
    }

    #[test]
    fn save_template_args_put_values_after_equals_and_validate() {
        let (args, input) = save_template_args(None, " -박 보고 ", "금주  한 일", " 방법 ").unwrap();
        assert_eq!(args, ["templates", "save", "--name=-박 보고", "--description=금주 한 일"]);
        assert_eq!(serde_json::from_str::<Value>(&input).unwrap(), json!({"prompt": "방법"}));
        let (args, _) = save_template_args(Some("u-1a2b3c4d"), "n", "", "p").unwrap();
        assert_eq!(args[2..], ["--name=n", "--description=", "--id", "u-1a2b3c4d"]);
        assert!(save_template_args(Some("brief"), "n", "", "p").is_err());
        assert!(save_template_args(None, "", "", "p").is_err());
        assert!(save_template_args(None, "n", &"가".repeat(101), "p").is_err());
        assert!(save_template_args(None, "n", "", "").is_err());
    }

    #[test]
    fn parse_templates_is_lenient() {
        let out = "잡음\n{\"templates\": [{\"id\": \"brief\", \"name\": \"핵심 요약\", \"description\": \"d\", \"prompt\": \"p\", \"builtin\": true}, {\"name\": \"id 없음\"}, 3, {\"id\": \"u-1a2b3c4d\", \"name\": \"내 것\", \"extra\": 1}]}\n";
        let t = parse_templates(out).unwrap();
        assert_eq!(t.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["brief", "u-1a2b3c4d"]);
        assert!(t[0].builtin && !t[1].builtin && t[1].prompt.is_empty());
        let one = parse_templates("{\"id\": \"u-1a2b3c4d\", \"name\": \"n\", \"description\": \"\", \"prompt\": \"p\", \"builtin\": false}").unwrap();
        assert_eq!(one.len(), 1);
        assert!(parse_templates("not json").is_err());
    }

    fn temp_note(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tractus-summaries-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("summaries")).unwrap();
        d
    }

    #[test]
    fn read_docs_lists_default_then_summaries_and_skips_bad_files() {
        let d = temp_note("docs");
        assert!(read_docs(&d).is_empty() && !any_summary(&d));
        std::fs::write(d.join("summaries/brief.json"), r#"{"schema_version": 2, "title": "핵심", "overview": "o", "sections": []}"#).unwrap();
        assert!(any_summary(&d));
        std::fs::write(d.join("summaries/broken.json"), "{").unwrap();
        std::fs::write(d.join("summaries/list.json"), "[1]").unwrap();
        std::fs::write(d.join("summaries/Bad Key.json"), "{}").unwrap();
        std::fs::write(d.join("summaries/meeting.json"), "{}").unwrap(); // 기본은 summary.json만
        std::fs::write(d.join("summaries/c-1a2b3c4d.json"), r#"{"title": "직접"}"#).unwrap();
        std::fs::write(d.join("summaries/brief.md"), "# x").unwrap();
        std::fs::write(d.join("summary.json"), r#"{"summary": "옛", "decisions": []}"#).unwrap();
        let docs = read_docs(&d);
        let keys: Vec<_> = docs.iter().map(|v| v["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["meeting", "brief", "c-1a2b3c4d"]);
        assert_eq!(docs[1]["title"], "핵심");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn read_docs_orders_custom_summaries_by_creation_time_not_by_random_key() {
        let d = temp_note("order");
        for (key, at) in [("c-ffffffff", "2026-10-13T09:00:00+09:00"), ("u-00000001", "2026-10-13T10:00:00+09:00"), ("c-0a0a0a0a", "2026-10-13T11:00:00+09:00"), ("c-5b5b5b5b", "2026-10-13T08:00:00+09:00")] {
            std::fs::write(d.join(format!("summaries/{key}.json")), format!(r#"{{"title": "t", "generated_at": "{at}"}}"#)).unwrap();
        }
        let keys: Vec<String> = read_docs(&d).iter().map(|v| v["key"].as_str().unwrap().to_string()).collect();
        assert_eq!(keys, ["c-5b5b5b5b", "c-ffffffff", "u-00000001", "c-0a0a0a0a"]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn any_summary_ignores_unrelated_files() {
        let d = temp_note("any");
        std::fs::write(d.join("summaries/notes.txt"), "x").unwrap();
        std::fs::write(d.join("summaries/Bad.json"), "{}").unwrap();
        assert!(!any_summary(&d));
        std::fs::write(d.join("summary.json"), "{}").unwrap();
        assert!(any_summary(&d));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
