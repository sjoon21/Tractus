//! 오래 걸리는 작업: 변환·요약·단어 싱크·가져오기("job"), 질문("ask"), 검색 정보 갱신.
//! 도는 동안 대상을 쓰는 중으로 표시하고(`hold`), 끝나면(exit 이벤트) 푼다.

use crate::applog;
use crate::i18n::{ask_words, doc_words, llm_words, t, tv};
use super::{ask, attach, blocking, cancel_index, hold, is_busy, is_meeting_id, last_error_line, llm_key, meetings, procs, release, search, AppState, BusyGuard, Cancellable};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::Path;
use tauri::{AppHandle, Emitter, State};
use tractus_core::ask::{done_event, evidence, finalize, save_chat, too_long, transcript_sources, ChatTurn};
use tractus_core::organize::{load_folders, resolve_folder};
use tractus_core::store::{is_recorded, read_transcript, find_meeting_dir};
use tractus_index::{Index, SearchFilter};
use tractus_llm::{CancelToken, ChatMessage as LlmChatMsg, LlmClient};

/// 가져오기 작업이 쓰는 표시 대상 (노트 ID나 녹음 폴더가 아니므로 삭제를 막지 않는다)
const IMPORT_TARGET: &str = "<import>";
/// 백그라운드 검색 정보 갱신이 쓰는 표시 대상
const INDEX_TARGET: &str = "<index>";
/// 노트 하나에 묶이지 않는 질문(전체 범위)이 쓰는 표시 대상 (갱신이 비켜 간다. 삭제는 막지 않는다)
const ASK_TARGET: &str = "<ask>";

/// 작업 종류 → tractus 인수. 대상은 종류마다 검사한다
fn job_args(home: &Path, kind: &str, target: &str) -> Result<Vec<String>, String> {
    let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
    match kind {
        "transcribe" => {
            // 녹음 폴더만 받는다 (임의 경로 전사 방지. 성공하면 코어가 이 폴더를 지운다)
            if !meetings::is_recording_dir(home, Path::new(target)) {
                return Err(tv("녹음 폴더가 아닙니다: {path}", &[("path", target.to_string())]));
            }
            Ok(args(&["transcribe", "--recording", target, "--progress-json"]))
        }
        "summarize" if is_meeting_id(target) => Ok(args(&["summarize", target, "--progress-json"])),
        // 단어 타이밍 (Phase 6.1). words가 없는 세그먼트만 맞춘다. 정렬하는 동안 앱에서 고친 문장은 코어가 덮어쓰지 않는다
        "align" if is_meeting_id(target) => Ok(args(&["align", target, "--progress-json"])),
        // 파일 가져오기 (Phase 5.5). 원본 파일은 건드리지 않는다. 이미 전사한 파일이면 코어가 duplicate 경고 + done
        "import" => import_args(Path::new(target)),
        _ => Err(tv("잘못된 작업: {kind} {target}", &[("kind", kind.to_string()), ("target", target.to_string())])),
    }
}

/// 전사·요약·단어 타이밍 작업. 이벤트는 "job"으로 보내고 {job, kind}를 덧붙인다. job은 프론트엔드가 만든 ID.
/// append_to: 글만 있는 노트의 ID. 있으면(transcribe·import만) 새 노트를 만들지 않고 그 노트에 녹음을 덧붙인다 (`--append-to`, docs/desktop.md §2.11). 작업하는 동안 그 노트는 삭제할 수 없다
#[tauri::command]
pub fn job_start(app: AppHandle, state: State<'_, AppState>, kind: String, target: String, job: String, append_to: Option<String>, provider: Option<String>) -> Result<(), String> {
    if kind == "summarize" {
        if let Some(id) = append_to.as_deref() {
            return Err(tv("잘못된 작업: {kind} {id}", &[("kind", kind), ("id", id.to_string())]));
        }
        if !is_meeting_id(&target) {
            return Err(tv("잘못된 작업: {kind} {target}", &[("kind", kind), ("target", target)]));
        }
        return crate::summaries::summary_start(app, state, target, job, None, None, provider);
    }
    let s = state.settings();
    let args = s.with_asr_engine(attach::with_target(job_args(&s.home(), &kind, &target)?, &kind, append_to.as_deref(), &s.home(), |t| is_busy(&state.busy, t))?);
    let cmd = match kind.as_str() {
        "transcribe" | "import" => s.tractus_embed(&args), // 끝나면 색인한다
        _ => s.tractus(&args),
    };
    let tag = json!({"job": job, "kind": kind}).as_object().unwrap().clone();
    // 노트·녹음을 쓰는 동안은 삭제를 거절한다. 가져오기는 대상이 아직 없어 IMPORT_TARGET으로 표시만 한다 (백그라운드 검색 정보 갱신이 비켜 간다)
    let held = if kind == "import" { IMPORT_TARGET } else { target.as_str() };
    let key = Some((state.busy.clone(), hold(&state.busy, held)));
    let note = append_to.as_deref().map(|id| (state.busy.clone(), hold(&state.busy, id)));
    cancel_index(&state.index);
    let (slot, note_slot) = (key.clone(), note.clone());
    // stdin은 쓰지 않으므로 바로 닫는다
    let started = procs::spawn_streaming(cmd, tag, move |ev| {
        if let (true, Some((busy, k))) = (ev["event"] == "exit", &slot) {
            release(busy, k);
        }
        if let (true, Some((busy, k))) = (ev["event"] == "exit", &note_slot) {
            release(busy, k);
        }
        let _ = app.emit("job", ev);
    });
    match (started, key) {
        (Ok(_), _) => Ok(()),
        (Err(e), key) => {
            for (busy, k) in key.into_iter().chain(note) {
                release(&busy, &k);
            }
            Err(e)
        }
    }
}

/// 회의 질의 (Phase 6.3, 프로세스 내 직접 실행). 이벤트는 "ask"로 보내고 {job}을 덧붙인다.
/// meeting이 있으면 그 회의만 보고 chat.json에 남긴다.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // 프론트엔드 invoke 인수 그대로
pub fn ask_start(
    app: AppHandle,
    state: State<'_, AppState>,
    job: String,
    meeting: Option<String>,
    from: Option<String>,
    to: Option<String>,
    folder: Option<String>,
    question: String,
    history: Vec<ask::ChatMessage>,
    provider: Option<String>,
) -> Result<(), String> {
    let _ = ask::ask_args(meeting.as_deref(), from.as_deref(), to.as_deref(), folder.as_deref())?;
    let _ = ask::ask_input(&question, &history)?;
    let s = state.settings();
    s.llm_choice(provider.as_deref())?;
    let config_dir = state.config_path.parent().map(Path::to_path_buf);

    let (from_s, to_s, folder_s) = (
        from.filter(|d| !d.is_empty()),
        to.filter(|d| !d.is_empty()),
        folder.filter(|f| !f.is_empty()),
    );
    let q_trimmed = question.trim().to_string();
    let hist_turns: Vec<ChatTurn> = history
        .iter()
        .map(|m| ChatTurn {
            role: m.role.clone(),
            content: m.content.clone(),
        })
        .collect();

    let (asks, key) = (state.asks.clone(), job.clone());
    let held = Some((
        state.busy.clone(),
        hold(&state.busy, meeting.as_deref().unwrap_or(ASK_TARGET)),
    ));
    cancel_index(&state.index);
    let cancel = CancelToken::new();
    state
        .asks
        .lock()
        .unwrap()
        .insert(job.clone(), Cancellable::Token(cancel.clone()));

    #[cfg(not(target_os = "macos"))]
    let mcp = state.mcp.clone();
    let local_embed = state.local_embed.clone();
    let aw = ask_words();
    let lw = llm_words();
    let dw = doc_words();

    std::thread::spawn(move || {
        struct Cleanup<'a> {
            asks: &'a std::sync::Mutex<std::collections::HashMap<String, Cancellable>>,
            job: String,
            held: Option<(crate::Busy, String)>,
        }
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                self.asks.lock().unwrap().remove(&self.job);
                if let Some((busy, k)) = &self.held {
                    release(busy, k);
                }
            }
        }
        let _clean = Cleanup {
            asks: &asks,
            job: key,
            held,
        };

        let emit_err = |msg: &str, code: Option<&str>| {
            applog::write(&format!("ask failed: {msg}"));
            let mut ev = json!({"job": &job, "event": "error", "message": msg});
            if let Some(c) = code {
                ev["code"] = json!(c);
            }
            let _ = app.emit("ask", ev);
            let _ = app.emit("ask", json!({"job": &job, "event": "exit", "code": 1, "stderr": msg}));
        };

        let q_chars = q_trimmed.chars().count();
        if q_chars > tractus_core::ask::MAX_QUESTION {
            let msg = aw
                .too_long_question
                .replace("{n}", &q_chars.to_string())
                .replace("{max}", &tractus_core::ask::MAX_QUESTION.to_string());
            emit_err(&msg, Some("bad_input"));
            return;
        }

        let home = s.home();
        let scope = if meeting.is_some() { "meeting" } else { "global" };

        let (allowed_ids, scope_meta): (Option<HashSet<String>>, Option<Value>) = if meeting.is_none() {
            let mut sc = serde_json::Map::new();
            if let Some(ref f) = from_s {
                sc.insert("from".into(), json!(f));
            }
            if let Some(ref t) = to_s {
                sc.insert("to".into(), json!(t));
            }
            if let Some(ref fld) = folder_s {
                match resolve_folder(&home, fld) {
                    Ok(fid) => {
                        let only = match search::resolve_allowed_ids(&home, false, &[], Some(fld)) {
                            Ok(o) => o,
                            Err(e) => {
                                emit_err(&e, Some("bad_input"));
                                return;
                            }
                        };
                        if let Some(ref id_str) = fid {
                            sc.insert("folder".into(), json!(id_str));
                            if let Some(fname) = load_folders(&home).into_iter().find(|f| &f.id == id_str).map(|f| f.name) {
                                sc.insert("folder_name".into(), json!(fname));
                            }
                        } else {
                            sc.insert("folder".into(), json!("none"));
                        }
                        (only, (!sc.is_empty()).then_some(Value::Object(sc)))
                    }
                    Err(_) => {
                        emit_err(&t("폴더를 찾지 못했습니다. 노트 목록을 다시 불러 주세요."), Some("bad_input"));
                        return;
                    }
                }
            } else {
                (None, (!sc.is_empty()).then_some(Value::Object(sc)))
            }
        } else {
            (None, None)
        };

        let (prov, model_id, api_key) = match llm_key::resolve_llm(
            &s,
            config_dir.as_deref(),
            provider.as_deref(),
            true,
            |k| std::env::var(k).ok(),
        ) {
            Ok(v) => v,
            Err(Ok(e)) => {
                emit_err(&e.message, Some(e.code));
                return;
            }
            Err(Err(msg)) => {
                emit_err(&msg, Some("llm_config"));
                return;
            }
        };
        let client = match LlmClient::new() {
            Ok(c) => c,
            Err(e) => {
                emit_err(&e.message, Some(e.code));
                return;
            }
        };

        let _ = app.emit("ask", json!({"job": &job, "event": "stage", "stage": "retrieve"}));
        if cancel.is_cancelled() {
            let _ = app.emit("ask", json!({"job": &job, "event": "exit", "code": Value::Null, "stderr": ""}));
            return;
        }

        let meeting_dir = if let Some(ref mref) = meeting {
            match find_meeting_dir(&home.join("meetings"), mref) {
                Ok(d) => Some(d),
                Err(_) => {
                    emit_err(&t("노트를 찾을 수 없습니다. 삭제되었거나 옮겨졌을 수 있습니다."), Some("bad_input"));
                    return;
                }
            }
        } else {
            None
        };

        let run_indexed_search = |scoped_mid: Option<&str>| -> Vec<Value> {
            let Ok(mut idx) = Index::open(&home) else {
                return Vec::new();
            };
            let _ = idx.sync_keywords();
            let filter = SearchFilter {
                date_from: from_s.as_deref(),
                date_to: to_s.as_deref(),
                meeting_id: scoped_mid,
                meeting_ids: allowed_ids.as_ref(),
            };
            #[cfg(not(target_os = "macos"))]
            {
                let use_local_mcp = s.embedding_provider == "local"
                    && s.has_local_embedding_model()
                    && !tractus_core::ask::is_recap(&q_trimmed, from_s.is_some() || to_s.is_some());
                if use_local_mcp {
                    let mut mcp_args = json!({"query": &q_trimmed, "limit": tractus_core::ask::GLOBAL_HITS});
                    if let Some(ref f) = from_s {
                        mcp_args["date_from"] = json!(f);
                    }
                    if let Some(ref t) = to_s {
                        mcp_args["date_to"] = json!(t);
                    }
                    if let Some(ref fld) = folder_s {
                        mcp_args["folder"] = json!(fld);
                    }
                    if let Some(mid) = scoped_mid {
                        mcp_args["meeting_id"] = json!(mid);
                    }
                    if let Ok(res) = mcp.call_tool("search_meetings", mcp_args) {
                        if let Ok(hits) = search::hits_from_mcp_result(&res) {
                            return tractus_index::ask_search::sources_from_hits(&idx, &hits, &dw.speaker);
                        }
                    }
                }
            }
            let allow_vector = s.embedding_provider == "upstage"
                || !tractus_core::ask::is_recap(&q_trimmed, from_s.is_some() || to_s.is_some());
            search::ask_indexed_sources(&mut idx, &s, &local_embed, &cancel, &q_trimmed, &hist_turns, &filter, &dw.speaker, allow_vector)
        };

        let (sources, note_mid) = if let Some(ref dir) = meeting_dir {
            let note = match read_transcript(dir) {
                Ok(n) => n,
                Err(_) => {
                    emit_err(&t("노트를 찾을 수 없습니다. 삭제되었거나 옮겨졌을 수 있습니다."), Some("bad_input"));
                    return;
                }
            };
            let src = transcript_sources(&note, None, &dw.speaker);
            if is_recorded(&note) && src.is_empty() {
                let _ = app.emit("ask", json!({
                    "job": &job,
                    "event": "warning",
                    "code": "not_converted",
                    "message": t("먼저 텍스트로 변환하세요."),
                }));
            }
            let mid = note.get("meeting_id").and_then(Value::as_str).unwrap_or("").to_string();
            let chosen = if too_long(&src) {
                run_indexed_search(Some(&mid))
            } else {
                src
            };
            (chosen, Some(mid))
        } else {
            (run_indexed_search(None), None)
        };

        if cancel.is_cancelled() {
            let _ = app.emit("ask", json!({"job": &job, "event": "exit", "code": Value::Null, "stderr": ""}));
            return;
        }

        let _ = app.emit("ask", json!({"job": &job, "event": "sources", "sources": evidence(&sources)}));
        if sources.is_empty() {
            let mut done = done_event(&aw.no_evidence, &[], None, None);
            done["job"] = json!(&job);
            if let Some(ref sc) = scope_meta {
                done["scope"] = sc.clone();
            }
            let _ = app.emit("ask", done);
            let _ = app.emit("ask", json!({"job": &job, "event": "exit", "code": 0, "stderr": ""}));
            return;
        }

        let _ = app.emit("ask", json!({"job": &job, "event": "stage", "stage": "answer"}));
        let msgs_val = tractus_core::ask::build_messages(&q_trimmed, &hist_turns, &sources, scope, None, &aw.no_evidence);
        let msgs: Vec<LlmChatMsg> = msgs_val
            .into_iter()
            .filter_map(|m| {
                Some(LlmChatMsg {
                    role: m.get("role")?.as_str()?.to_string(),
                    content: m.get("content")?.as_str()?.to_string(),
                })
            })
            .collect();

        let mut answer_buf = String::new();
        match client.stream_chat_cancellable(
            &prov,
            &model_id,
            &api_key,
            &msgs,
            |delta| {
                answer_buf.push_str(delta);
                let _ = app.emit("ask", json!({"job": &job, "event": "delta", "text": delta}));
            },
            Some(cancel.clone()),
            &lw,
        ) {
            Ok(()) => {}
            Err(e) if e.code == "cancelled" => {
                let _ = app.emit("ask", json!({"job": &job, "event": "exit", "code": Value::Null, "stderr": ""}));
                return;
            }
            Err(e) => {
                emit_err(&e.message, Some(e.code));
                return;
            }
        }

        if answer_buf.trim().is_empty() {
            emit_err(&t("AI가 빈 답변을 보냈습니다. 다시 질문해 주세요."), Some("llm_invalid"));
            return;
        }

        let (answer, citations) = finalize(&answer_buf, &sources, scope);
        let mut done = done_event(&answer, &citations, Some(prov.name), Some(&model_id));
        if let Some(ref sc) = scope_meta {
            done["scope"] = sc.clone();
        }
        if let (Some(ref dir), Some(ref mid)) = (&meeting_dir, &note_mid) {
            let turn = json!({
                "question": q_trimmed,
                "answer": done["answer"],
                "citations": done["citations"],
                "provider": done["provider"],
                "model": done["model"],
                "no_evidence": done["no_evidence"],
            });
            if let Err(e) = save_chat(dir, mid, &turn, None) {
                let _ = app.emit("ask", json!({
                    "job": &job,
                    "event": "warning",
                    "code": "chat_save_failed",
                    "message": tv("질문 기록을 저장하지 못했습니다: {error}", &[("error", e.to_string())]),
                }));
            }
        }
        done["job"] = json!(&job);
        let _ = app.emit("ask", done);
        let _ = app.emit("ask", json!({"job": &job, "event": "exit", "code": 0, "stderr": ""}));
    });
    Ok(())
}

/// 질문 멈추기. 이미 끝났으면 아무것도 하지 않는다
#[tauri::command]
pub fn ask_cancel(state: State<'_, AppState>, job: String) {
    let handle = state.asks.lock().unwrap().get(&job).cloned();
    if let Some(h) = handle {
        h.cancel();
    }
}

/// 수정한 문장을 검색에 반영한다: macOS에서는 Upstage·로컬 MLX 모두 프로세스 내에서 직접 동기화한다.
/// 비-macOS는 로컬 MLX 모델이 있으면 `tractus index`, 그 외는 `tractus-index` 직접 동기화.
/// 다른 작업이 하나라도 돌고 있거나 이미 갱신 중이면 하지 않고 false를 돌려준다.
#[tauri::command]
pub async fn index_refresh(state: State<'_, AppState>) -> Result<bool, String> {
    let s = state.settings();
    let Some(guard) = BusyGuard::new_if_idle(&state.busy, INDEX_TARGET) else { return Ok(false) };
    let (busy, slot) = (state.busy.clone(), state.index.clone());
    #[cfg(not(target_os = "macos"))]
    if s.embedding_provider == "local" && s.has_local_embedding_model() {
        return blocking(move || {
            let _guard = guard;
            let (tx, rx) = std::sync::mpsc::channel();
            let (stdin, child) = procs::spawn_streaming(s.tractus_embed(&["index".to_string()]), serde_json::Map::new(), move |ev| {
                if ev["event"] == "exit" {
                    let _ = tx.send(ev);
                }
            })?;
            drop(stdin);
            *slot.lock().unwrap() = Some(Cancellable::Child(child));
            if busy.lock().unwrap().len() > 1 {
                cancel_index(&slot);
            }
            let exit = rx.recv().map_err(|e| e.to_string());
            *slot.lock().unwrap() = None;
            index_outcome(&exit?)
        })
        .await;
    }

    let local_embed = state.local_embed.clone();
    blocking(move || {
        let _guard = guard;
        let cancel = CancelToken::new();
        *slot.lock().unwrap() = Some(Cancellable::Token(cancel.clone()));
        if busy.lock().unwrap().len() > 1 {
            cancel_index(&slot);
        }
        let res = search::refresh_in_process(&s, &local_embed, &cancel, |k| std::env::var(k).ok());
        *slot.lock().unwrap() = None;
        res
    })
    .await
}

/// 검색 정보 갱신 프로세스의 exit 이벤트 → 했으면 true, 다른 작업에 밀려 멈췄으면 false(신호로 끝나 종료 코드가 없다), 실패는 오류 문장
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn index_outcome(exit: &Value) -> Result<bool, String> {
    match exit["code"].as_i64() {
        Some(0) => Ok(true),
        None => Ok(false),
        Some(code) => Err(last_error_line(exit["stderr"].as_str().unwrap_or("")).unwrap_or_else(|| tv("스마트 검색 정보를 갱신하지 못했습니다 (종료 코드 {code})", &[("code", code.to_string())]))),
    }
}

/// 가져올 수 있는 파일 (lib.ts IMPORT_EXTS와 같다). 대소문자 무시
const IMPORT_EXTS: &[&str] = &["m4a", "mp3", "wav", "aac", "flac", "ogg", "opus", "webm", "mp4", "mov", "m4v"];

/// `tractus transcribe <파일> --progress-json`. 절대 경로의 기존 파일이고 확장자가 allowlist에 있을 때만
fn import_args(path: &Path) -> Result<Vec<String>, String> {
    let ext_ok = path.extension().and_then(OsStr::to_str).is_some_and(|e| IMPORT_EXTS.contains(&e.to_ascii_lowercase().as_str()));
    if !(path.is_absolute() && ext_ok && path.is_file()) {
        return Err(tv("가져올 수 없는 파일입니다: {path}", &[("path", path.display().to_string())]));
    }
    Ok(vec!["transcribe".into(), path.to_string_lossy().into_owned(), "--progress-json".into()])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Busy;
    use std::path::PathBuf;

    #[test]
    fn import_command_args() {
        let dir = std::env::temp_dir().join(format!("tractus-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("회의 녹음.MOV"); // 대소문자 무시
        std::fs::write(&file, b"x").unwrap();
        let args = import_args(&file).unwrap();
        assert_eq!(args, ["transcribe", file.to_str().unwrap(), "--progress-json"]);
        for bad in [dir.join("없음.m4a"), dir.clone(), PathBuf::from("rel/a.m4a")] {
            assert!(import_args(&bad).is_err(), "{bad:?}");
        }
        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        assert!(import_args(&dir.join("a.txt")).is_err());
        std::fs::write(dir.join(".m4a"), b"x").unwrap();
        assert!(import_args(&dir.join(".m4a")).is_err()); // 확장자가 아니라 숨김 파일 이름
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn job_command_args() {
        let home = Path::new("/h");
        assert_eq!(job_args(home, "align", "01ABC").unwrap(), ["align", "01ABC", "--progress-json"]);
        assert_eq!(job_args(home, "summarize", "01ABC").unwrap(), ["summarize", "01ABC", "--progress-json"]);
        assert_eq!(job_args(home, "transcribe", "/h/recordings/01REC").unwrap(), ["transcribe", "--recording", "/h/recordings/01REC", "--progress-json"]);
        for (kind, target) in [("align", "../x"), ("align", ""), ("align", "01ABC --force"), ("summarize", "a/b"), ("transcribe", "/etc"), ("rm", "01ABC")] {
            assert!(job_args(home, kind, target).is_err(), "{kind} {target}");
        }
    }

    #[test]
    fn index_refresh_runs_only_when_nothing_else_is_busy_and_one_at_a_time() {
        let busy = Busy::default();
        let first = BusyGuard::new_if_idle(&busy, INDEX_TARGET).expect("한가하면 잡는다");
        assert!(BusyGuard::new_if_idle(&busy, INDEX_TARGET).is_none(), "이미 갱신 중이면 하나만");
        drop(first);
        // 변환·요약·수정·녹음·가져오기 같은 다른 표시가 있으면 비켜 간다
        for target in ["01AAA", "/h/recordings/01REC", IMPORT_TARGET] {
            let key = hold(&busy, target);
            assert!(BusyGuard::new_if_idle(&busy, INDEX_TARGET).is_none(), "{target}");
            release(&busy, &key);
        }
        assert!(BusyGuard::new_if_idle(&busy, INDEX_TARGET).is_some());
        // 갱신 표시는 어느 노트의 삭제도 막지 않는다
        let _g = BusyGuard::new(&busy, INDEX_TARGET);
        assert!(!is_busy(&busy, "01AAA"));
    }

    #[test]
    fn index_outcome_maps_exit_events() {
        assert_eq!(index_outcome(&json!({"code": 0, "stderr": ""})), Ok(true));
        assert_eq!(index_outcome(&json!({"code": null, "stderr": ""})), Ok(false)); // kill로 비켜 줬다
        assert_eq!(index_outcome(&json!({"code": 1, "stderr": "log\nError: 디스크가 가득 찼습니다"})), Err("디스크가 가득 찼습니다".into()));
        assert!(index_outcome(&json!({"code": 2, "stderr": ""})).unwrap_err().contains("종료 코드 2"));
    }

    #[test]
    fn global_ask_holds_a_busy_mark_that_blocks_index_but_not_delete() {
        let busy = Busy::default();
        let key = hold(&busy, ASK_TARGET);
        assert!(BusyGuard::new_if_idle(&busy, INDEX_TARGET).is_none());
        assert!(!is_busy(&busy, "01AAA"));
        release(&busy, &key);
    }
}
