//! 노트를 고치는 짧은 명령: 메모·제목·대화 내용·참석자·AI 다듬기 제안·녹음 중 메모·예시 노트·내보내기.
//! 9종 모두 `tractus-core` + `tractus-index`를 프로세스 안에서 직접 호출한다(`BusyGuard`).

use crate::applog::log_eprintln;
use crate::i18n::{doc_words, export_words, lang, summary_words, t, tv};
use super::{blocking, is_meeting_id, is_tagged, meetings, summaries, AppState, BusyGuard};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use tauri::State;
use tractus_core::calendar_event::clean_event as clean_core_event;
use tractus_core::export::{render_export, write_bytes_atomic, ExportError};
use tractus_core::notes;
use tractus_core::polish;
use tractus_core::sample_note;
use tractus_core::store::{
    apply_speaker_edit, apply_text_edits, edit_transcript, find_meeting_dir, is_memo, is_recorded,
    memo_lines, note_lock, read_transcript, save_memos, SpeakerEdit as CoreSpeakerEdit, StoreError,
    TextEdit as CoreTextEdit,
};
use tractus_core::summary_io::read_summary_data;
use tractus_index::Index;

fn sync_index_quietly(home: &Path) {
    let res = Index::open(home).and_then(|mut idx| idx.sync_keywords());
    if let Err(e) = res {
        log_eprintln!("sync_index_quietly failed: {e}");
    }
}

pub(crate) fn map_store_err(err: StoreError, fallback: &str) -> String {
    match err {
        StoreError::NotFound(r) => tv(
            "‘{ref}’에 해당하는 노트가 없습니다. 삭제되었거나 옮겨졌을 수 있습니다.",
            &[("ref", r)],
        ),
        StoreError::Ambiguous {
            reference,
            count,
            names,
        } => tv(
            "‘{ref}’에 해당하는 노트가 {n}개입니다: {names}",
            &[
                ("ref", reference),
                ("n", count.to_string()),
                ("names", names.join(", ")),
            ],
        ),
        StoreError::IsMemo => t("메모에는 참석자를 지정할 수 없습니다."),
        StoreError::NotConverted => t("먼저 텍스트로 변환하세요."),
        StoreError::SpeakerGone => t("참석자를 찾지 못했습니다. 노트를 다시 열어 주세요."),
        StoreError::SegmentGone => t("해당 대화를 찾지 못했습니다. 노트를 다시 열어 주세요."),
        StoreError::SameSpeaker => t("같은 참석자끼리는 합칠 수 없습니다."),
        StoreError::SegmentEmpty => t("대화 내용을 비워 둘 수 없습니다."),
        StoreError::SpeakerNameInvalidChars => {
            t("이름에 쓸 수 있는 글자가 없습니다 ([ ] < > * _ ` \\ 는 쓸 수 없습니다).")
        }
        StoreError::SpeakerNameReserved(name) => tv(
            "‘참석자 1’, ‘S1’처럼 자동으로 붙는 이름은 쓸 수 없습니다: {name}",
            &[("name", name)],
        ),
        StoreError::TitleEmpty => t("제목을 입력하세요."),
        StoreError::TitleTooLong => tv(
            "제목은 {TITLE_MAX}자까지 쓸 수 있습니다.",
            &[("TITLE_MAX", TITLE_MAX.to_string())],
        ),
        StoreError::BodyTooLong => t("메모는 200,000자까지 쓸 수 있습니다."),
        StoreError::LinesTooLong => t("메모는 5,000줄까지 쓸 수 있습니다."),
        StoreError::MarkNotFound => {
            t("없는 메모는 고칠 수 없습니다 (새로 남기거나 시각·종류를 바꿀 수 없습니다)")
        }
        StoreError::InvalidMarkShape | StoreError::InvalidInput(_) => fallback.to_string(),
        StoreError::Incomplete(chunks) => format!("{fallback}: incomplete chunks {chunks:?}"),
        StoreError::Io(msg) | StoreError::Json(msg) => format!("{fallback}: {msg}"),
    }
}

fn marks_save_in(home: &Path, id: &str, marks: &Value) -> Result<Value, String> {
    if !is_meeting_id(id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.to_string())]));
    }
    let fail = t("메모를 저장하지 못했습니다");
    let dir = find_meeting_dir(&home.join("meetings"), id).map_err(|e| map_store_err(e, &fail))?;
    let saved = save_memos(&dir, marks, &doc_words()).map_err(|e| map_store_err(e, &fail))?;
    Ok(json!({ "marks": saved }))
}

/// 녹음 중 남긴 메모·북마크 고치기·지우기. 남은 목록만 보낸다 → {"marks": […]}.
#[tauri::command]
pub async fn marks_save(state: State<'_, AppState>, id: String, marks: Value) -> Result<Value, String> {
    if !is_meeting_id(&id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.clone())]));
    }
    let home = state.settings().home();
    let guard = BusyGuard::new(&state.busy, &id);
    blocking(move || {
        let _guard = guard;
        marks_save_in(&home, &id, &marks)
    })
    .await
}

/// 참석자 편집 (docs/desktop.md §2.1). 프런트엔드가 {"op":"rename","label":"S1","name":"김민수"} 꼴로 보낸다.
#[derive(Deserialize, Debug)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum SpeakerEdit {
    Rename { label: String, name: String },
    Set { segment: String, label: String },
    Merge { from: String, into: String },
    Dismiss { label: String },
}

fn validate_speaker_edit<'a>(id: &str, edit: &'a SpeakerEdit) -> Result<CoreSpeakerEdit<'a>, String> {
    if !is_meeting_id(id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.to_string())]));
    }
    match edit {
        SpeakerEdit::Rename { label, name } if is_tagged(label, 'S') && !name.contains(['\n', '\r']) => {
            Ok(CoreSpeakerEdit::Rename {
                label: label.as_str(),
                name: name.trim(),
            })
        }
        SpeakerEdit::Set { segment, label }
            if is_tagged(segment, 's') && (is_tagged(label, 'S') || label == "new") =>
        {
            Ok(CoreSpeakerEdit::Set {
                segment: segment.as_str(),
                label: label.as_str(),
            })
        }
        SpeakerEdit::Merge { from, into }
            if is_tagged(from, 'S') && is_tagged(into, 'S') && from != into =>
        {
            Ok(CoreSpeakerEdit::Merge {
                src: from.as_str(),
                dst: into.as_str(),
            })
        }
        SpeakerEdit::Dismiss { label } if is_tagged(label, 'S') => Ok(CoreSpeakerEdit::Dismiss {
            label: label.as_str(),
        }),
        _ => Err(t("잘못된 참석자 편집입니다")),
    }
}

fn edit_speakers_in(home: &Path, id: &str, edit: &SpeakerEdit) -> Result<meetings::MeetingDetail, String> {
    let core_edit = validate_speaker_edit(id, edit)?;
    let fail = t("참석자를 고치지 못했습니다");
    let dir = find_meeting_dir(&home.join("meetings"), id).map_err(|e| map_store_err(e, &fail))?;
    let note = read_transcript(&dir).map_err(|e| map_store_err(e, &fail))?;
    if is_memo(&note) {
        return Err(t("메모에는 참석자를 지정할 수 없습니다."));
    }
    if is_recorded(&note) {
        return Err(t("먼저 텍스트로 변환하세요."));
    }
    edit_transcript(&dir, &doc_words(), |tr| {
        let next = apply_speaker_edit(&tr, core_edit.clone())?;
        Ok((next, ()))
    })
    .map_err(|e| map_store_err(e, &fail))?;
    sync_index_quietly(home);
    meetings::load(home, id)
}

/// 참석자 편집을 코어 모듈로 직접 처리하고 고친 노트를 다시 읽어 돌려준다.
#[tauri::command]
pub async fn edit_speakers(
    state: State<'_, AppState>,
    id: String,
    edit: SpeakerEdit,
) -> Result<meetings::MeetingDetail, String> {
    validate_speaker_edit(&id, &edit)?;
    let home = state.settings().home();
    let guard = BusyGuard::new(&state.busy, &id);
    blocking(move || {
        let _guard = guard;
        edit_speakers_in(&home, &id, &edit)
    })
    .await
}

/// 문장 편집 한 건 (Phase 5.3). text가 원문과 같으면 `corrected_text`를 해제한다.
#[derive(Deserialize, Serialize, Debug)]
pub struct TextEdit {
    id: String,
    text: String,
}

fn validate_text_edits(id: &str, edits: &[TextEdit]) -> Result<Vec<CoreTextEdit>, String> {
    if !is_meeting_id(id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.to_string())]));
    }
    if edits.is_empty() || edits.iter().any(|e| !is_tagged(&e.id, 's') || e.text.trim().is_empty()) {
        return Err(t("빈 내용은 저장할 수 없습니다"));
    }
    Ok(edits
        .iter()
        .map(|e| CoreTextEdit {
            id: e.id.clone(),
            text: e.text.clone(),
            by: None,
        })
        .collect())
}

/// 문장 편집 결과: 실제로 바뀐 대화 수(`changed`)와 고친 노트.
#[derive(Serialize)]
pub struct EditResult {
    changed: u64,
    meeting: meetings::MeetingDetail,
}

fn edit_segments_in(home: &Path, id: &str, edits: &[TextEdit]) -> Result<EditResult, String> {
    let core_edits = validate_text_edits(id, edits)?;
    let fail = t("대화 내용을 수정하지 못했습니다");
    let dir = find_meeting_dir(&home.join("meetings"), id).map_err(|e| map_store_err(e, &fail))?;
    let note = read_transcript(&dir).map_err(|e| map_store_err(e, &fail))?;
    if is_memo(&note) {
        return Err(t("메모의 내용은 메모 화면에서 직접 고칩니다."));
    }
    if is_recorded(&note) {
        return Err(t("먼저 텍스트로 변환하세요."));
    }
    let changed = edit_transcript(&dir, &doc_words(), |tr| apply_text_edits(&tr, &core_edits))
        .map_err(|e| map_store_err(e, &fail))?;
    if changed > 0 {
        sync_index_quietly(home);
    }
    Ok(EditResult {
        changed: changed as u64,
        meeting: meetings::load(home, id)?,
    })
}

/// 문장 편집 묶음을 한 번에 저장하고 고친 노트를 돌려준다.
#[tauri::command]
pub async fn edit_segments(
    state: State<'_, AppState>,
    id: String,
    edits: Vec<TextEdit>,
) -> Result<EditResult, String> {
    validate_text_edits(&id, &edits)?;
    let home = state.settings().home();
    let guard = BusyGuard::new(&state.busy, &id);
    blocking(move || {
        let _guard = guard;
        edit_segments_in(&home, &id, &edits)
    })
    .await
}

fn validate_polish_ids(id: &str, ids: &[String]) -> Result<HashSet<String>, String> {
    if !is_meeting_id(id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.to_string())]));
    }
    if ids.is_empty() || ids.iter().any(|i| !is_tagged(i, 's')) {
        return Err(t("고를 제안이 없습니다"));
    }
    Ok(ids.iter().cloned().collect())
}

fn polish_resolve_in(
    home: &Path,
    id: &str,
    ids: &[String],
    accept: bool,
) -> Result<EditResult, String> {
    let id_set = validate_polish_ids(id, ids)?;
    let fail = if accept {
        t("제안을 수락하지 못했습니다")
    } else {
        t("제안을 거절하지 못했습니다")
    };
    let dir = find_meeting_dir(&home.join("meetings"), id).map_err(|e| map_store_err(e, &fail))?;
    let note = read_transcript(&dir).map_err(|e| map_store_err(e, &fail))?;
    if is_memo(&note) {
        return Err(t("녹음이 없는 노트는 스마트 교정을 쓸 수 없습니다"));
    }
    if is_recorded(&note) {
        return Err(t("먼저 텍스트로 변환하세요."));
    }

    let words = doc_words();
    let changed = if accept {
        let edits: Vec<CoreTextEdit> = polish::pending(&dir, &note)
            .into_iter()
            .filter_map(|x| {
                let sid = x.get("id")?.as_str()?;
                if !id_set.contains(sid) {
                    return None;
                }
                let text = x.get("text")?.as_str()?.to_string();
                Some(CoreTextEdit {
                    id: sid.to_string(),
                    text,
                    by: Some("ai".to_string()),
                })
            })
            .collect();
        if edits.is_empty() {
            0
        } else {
            edit_transcript(&dir, &words, |tr| apply_text_edits(&tr, &edits))
                .map_err(|e| map_store_err(e, &fail))?
        }
    } else {
        0
    };

    note_lock(&dir, || {
        let latest = read_transcript(&dir)?;
        let _ = polish::resolve(&dir, &latest, &id_set)?;
        Ok(())
    })
    .map_err(|e| map_store_err(e, &fail))?;

    if changed > 0 {
        sync_index_quietly(home);
    }

    Ok(EditResult {
        changed: changed as u64,
        meeting: meetings::load(home, id)?,
    })
}

/// AI 다듬기 제안 받기·버리기. 고친 노트(남은 제안 포함)를 돌려준다.
#[tauri::command]
pub async fn polish_resolve(
    state: State<'_, AppState>,
    id: String,
    ids: Vec<String>,
    accept: bool,
) -> Result<EditResult, String> {
    validate_polish_ids(&id, &ids)?;
    let home = state.settings().home();
    let guard = BusyGuard::new(&state.busy, &id);
    blocking(move || {
        let _guard = guard;
        polish_resolve_in(&home, &id, &ids, accept)
    })
    .await
}

const MEMO_BODY_MAX: usize = notes::MAX_BODY;
const TITLE_MAX: usize = notes::MAX_TITLE;

/// 제목: 공백·줄바꿈은 한 칸으로 줄이고 앞뒤를 자른다. 1~120자.
pub(crate) fn clean_title(raw: &str) -> Result<String, String> {
    let title = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    match title.chars().count() {
        0 => Err(t("제목을 입력하세요.")),
        n if n > TITLE_MAX => Err(tv(
            "제목은 {TITLE_MAX}자까지 쓸 수 있습니다.",
            &[("TITLE_MAX", TITLE_MAX.to_string())],
        )),
        _ => Ok(title),
    }
}

/// 새 메모 노트 결과.
#[derive(Serialize)]
pub struct NoteNew {
    meeting_id: String,
}

fn note_new_in(home: &Path, title: Option<&str>, event: Option<&Value>) -> Result<NoteNew, String> {
    let fail = t("메모를 만들지 못했습니다");
    let clean_t = match title.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(clean_title(raw)?),
        None => None,
    };
    let core_event = match event {
        Some(ev) => {
            let cleaned_val = crate::calendar::clean_event(ev)?;
            Some(
                clean_core_event(&cleaned_val)
                    .ok_or_else(|| t("일정 정보가 올바르지 않습니다"))?,
            )
        }
        None => None,
    };
    let (_, note) = notes::create_memo(
        &home.join("meetings"),
        clean_t.as_deref(),
        "",
        core_event.as_ref(),
        &t("메모 {time}"),
        &doc_words(),
    )
    .map_err(|e| map_store_err(e, &fail))?;
    let meeting_id = note
        .get("meeting_id")
        .and_then(Value::as_str)
        .filter(|id| is_meeting_id(id))
        .ok_or_else(|| fail.clone())?
        .to_string();
    sync_index_quietly(home);
    Ok(NoteNew { meeting_id })
}

#[tauri::command]
pub async fn note_new(
    state: State<'_, AppState>,
    title: Option<String>,
    event: Option<Value>,
) -> Result<NoteNew, String> {
    let home = state.settings().home();
    blocking(move || note_new_in(&home, title.as_deref(), event.as_ref())).await
}

/// 메모 저장 결과: 만든 줄(대화) 수와 고친 노트.
#[derive(Serialize)]
pub struct NoteSaved {
    segments: u64,
    meeting: meetings::MeetingDetail,
}

fn validate_note_save(id: &str, body: &str) -> Result<(), String> {
    if !is_meeting_id(id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.to_string())]));
    }
    if body.chars().count() > MEMO_BODY_MAX {
        return Err(t("메모는 200,000자까지 쓸 수 있습니다."));
    }
    Ok(())
}

fn note_save_in(home: &Path, id: &str, body: &str) -> Result<NoteSaved, String> {
    validate_note_save(id, body)?;
    let fail = t("메모를 저장하지 못했습니다");
    let clean_b = notes::clean_body(body).map_err(|e| map_store_err(e, &fail))?;
    let dir = find_meeting_dir(&home.join("meetings"), id).map_err(|e| map_store_err(e, &fail))?;
    let (changed, count) = edit_transcript(&dir, &doc_words(), |tr| {
        let (new, changed) = notes::apply_body(&tr, &clean_b)?;
        let count = if is_memo(&new) {
            new.get("segments")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        } else {
            memo_lines(&new).len()
        };
        Ok((new, (changed, count)))
    })
    .map_err(|e| map_store_err(e, &fail))?;
    if changed {
        sync_index_quietly(home);
    }
    Ok(NoteSaved {
        segments: count as u64,
        meeting: meetings::load(home, id)?,
    })
}

/// 메모 본문을 저장하고 고친 노트를 돌려준다.
#[tauri::command]
pub async fn note_save(
    state: State<'_, AppState>,
    id: String,
    body: String,
) -> Result<NoteSaved, String> {
    validate_note_save(&id, &body)?;
    let home = state.settings().home();
    let guard = BusyGuard::new(&state.busy, &id);
    blocking(move || {
        let _guard = guard;
        note_save_in(&home, &id, &body)
    })
    .await
}

fn note_sample_in(home: &Path) -> Result<String, String> {
    let fail = t("예시 노트를 만들지 못했습니다");
    let (_, mid, _) = sample_note::create(
        home,
        lang() == "en",
        &t("예시"),
        &doc_words(),
        &summary_words(),
    )
    .map_err(|e| map_store_err(e, &fail))?;
    if !is_meeting_id(&mid) {
        return Err(fail);
    }
    Ok(mid)
}

/// 예시 노트(온보딩)를 만들고 그 ID를 돌려준다 (`tractus-core` 직접 호출).
#[tauri::command]
pub async fn note_sample(state: State<'_, AppState>) -> Result<String, String> {
    let home = state.settings().home();
    blocking(move || note_sample_in(&home)).await
}

fn note_title_in(home: &Path, id: &str, raw_title: &str) -> Result<String, String> {
    if !is_meeting_id(id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.to_string())]));
    }
    let title = clean_title(raw_title)?;
    let fail = t("제목을 바꾸지 못했습니다");
    let dir = find_meeting_dir(&home.join("meetings"), id).map_err(|e| map_store_err(e, &fail))?;
    let words = doc_words();
    note_lock(&dir, || {
        edit_transcript(&dir, &words, |tr| {
            let new = notes::apply_title(&tr, &title)?;
            Ok((new, ()))
        })?;
        notes::retitle_summary(&dir, &title);
        Ok(())
    })
    .map_err(|e| map_store_err(e, &fail))?;
    sync_index_quietly(home);
    Ok(title)
}

/// 노트 제목을 바꾼다 (녹음·메모 모두). 폴더 이름은 그대로다.
#[tauri::command]
pub async fn note_title(
    state: State<'_, AppState>,
    id: String,
    title: String,
) -> Result<String, String> {
    if !is_meeting_id(&id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.clone())]));
    }
    clean_title(&title)?;
    let home = state.settings().home();
    let guard = BusyGuard::new(&state.busy, &id);
    blocking(move || {
        let _guard = guard;
        note_title_in(&home, &id, &title)
    })
    .await
}

const EXPORT_FORMATS: &[&str] = &["txt", "md", "srt", "vtt", "csv", "docx", "bundle"];
const EXPORT_PARTS: &[&str] = &["transcript", "memo", "marks"];

fn validate_export(
    id: &str,
    format: &str,
    out: &Path,
    summaries: &[String],
    parts: Option<&[String]>,
) -> Result<(Vec<String>, Option<HashSet<String>>), String> {
    let picks_ok = match parts {
        Some(p) => {
            ["md", "docx"].contains(&format)
                && p.iter().all(|x| EXPORT_PARTS.contains(&x.as_str()))
                && summaries.iter().all(|k| summaries::is_summary_key(k))
        }
        None => summaries.is_empty(),
    };
    if !is_meeting_id(id)
        || !EXPORT_FORMATS.contains(&format)
        || !out.is_absolute()
        || out.file_name().is_none()
        || !picks_ok
    {
        return Err(tv(
            "잘못된 내보내기: {id} {format} {path}",
            &[
                ("id", id.to_string()),
                ("format", format.to_string()),
                ("path", out.display().to_string()),
            ],
        ));
    }
    let mut uniq_keys = Vec::new();
    for k in summaries {
        if !uniq_keys.contains(k) {
            uniq_keys.push(k.clone());
        }
    }
    let picked = parts.map(|p| {
        p.iter()
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect::<HashSet<_>>()
    });
    Ok((uniq_keys, picked))
}

fn export_meeting_in(
    home: &Path,
    id: &str,
    format: &str,
    out: &Path,
    summaries: &[String],
    parts: Option<&[String]>,
) -> Result<String, String> {
    let (uniq_keys, picked) = validate_export(id, format, out, summaries, parts)?;
    let fail = t("내보내지 못했습니다");
    let dir = find_meeting_dir(&home.join("meetings"), id).map_err(|e| map_store_err(e, &fail))?;
    if uniq_keys.iter().any(|k| read_summary_data(&dir, k).is_none()) {
        return Err(t("요약을 찾을 수 없습니다."));
    }
    let bytes = render_export(
        &dir,
        format,
        None,
        Some(&uniq_keys),
        picked.as_ref(),
        &export_words(),
    )
    .map_err(|e| match e {
        ExportError::NoSubtitlesMemo => t("메모는 자막 파일로 내보낼 수 없습니다."),
        ExportError::NoSubtitlesRecorded => t("아직 텍스트로 변환하지 않아 자막 파일로 내보낼 수 없습니다. 먼저 텍스트로 변환하세요."),
        ExportError::NoSelectOutsideMdDocx => t("요약과 넣을 내용은 Markdown·Word에서만 고를 수 있습니다."),
        ExportError::InvalidXmlChar(_) => t("제목이나 대화 내용에 쓸 수 없는 글자가 있습니다."),
        ExportError::Store(s) => map_store_err(s, &fail),
        ExportError::Io(msg) => tv(
            "{path}에 저장할 수 없습니다 ({error})",
            &[("path", out.display().to_string()), ("error", msg)],
        ),
        ExportError::UnsupportedFormat(_) | ExportError::Zip(_) => format!("{fail}\n{e}"),
    })?;
    write_bytes_atomic(out, &bytes).map_err(|e| {
        tv(
            "{path}에 저장할 수 없습니다 ({error})",
            &[("path", out.display().to_string()), ("error", e.to_string())],
        )
    })?;
    Ok(fs::canonicalize(out)
        .unwrap_or_else(|_| out.to_path_buf())
        .to_string_lossy()
        .into_owned())
}

/// 내보내고 Finder에서 그 파일을 보여 준다 (`tractus-core` 직접 호출).
#[tauri::command]
pub async fn export_meeting(
    state: State<'_, AppState>,
    id: String,
    format: String,
    out: String,
    summaries: Vec<String>,
    parts: Option<Vec<String>>,
) -> Result<String, String> {
    let out_path = Path::new(&out).to_path_buf();
    let _ = validate_export(&id, &format, &out_path, &summaries, parts.as_deref())?;
    let home = state.settings().home();
    let guard = BusyGuard::new(&state.busy, &id);
    blocking(move || {
        let _guard = guard;
        let path = export_meeting_in(&home, &id, &format, &out_path, &summaries, parts.as_deref())?;
        if let Err(e) = tauri_plugin_opener::reveal_item_in_dir(&path) {
            log_eprintln!("Finder에서 보여 주지 못했습니다: {e}");
        }
        Ok(path)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};
    use tractus_index::SearchFilter;

    fn temp_home(tag: &str) -> PathBuf {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("tractus_edits_test_{tag}_{uniq}"))
    }

    #[test]
    fn speakers_validation() {
        let edit = |v: Value| serde_json::from_value::<SpeakerEdit>(v).unwrap();
        assert!(matches!(
            validate_speaker_edit("01ABC", &edit(json!({"op":"rename","label":"S1","name":" 김민수 "}))),
            Ok(CoreSpeakerEdit::Rename { label: "S1", name: "김민수" })
        ));
        assert!(matches!(
            validate_speaker_edit("01ABC", &edit(json!({"op":"set","segment":"s0012","label":"new"}))),
            Ok(CoreSpeakerEdit::Set { segment: "s0012", label: "new" })
        ));
        assert!(matches!(
            validate_speaker_edit("01ABC", &edit(json!({"op":"merge","from":"S3","into":"S1"}))),
            Ok(CoreSpeakerEdit::Merge { src: "S3", dst: "S1" })
        ));
        assert!(matches!(
            validate_speaker_edit("01ABC", &edit(json!({"op":"dismiss","label":"S2"}))),
            Ok(CoreSpeakerEdit::Dismiss { label: "S2" })
        ));
        for bad in [
            json!({"op":"rename","label":"S1; rm","name":"x"}),
            json!({"op":"rename","label":"S1","name":"a\nb"}),
            json!({"op":"set","segment":"../x","label":"S1"}),
            json!({"op":"set","segment":"s0001","label":"S"}),
            json!({"op":"merge","from":"S1","into":"S1"}),
            json!({"op":"merge","from":"new","into":"S1"}),
            json!({"op":"dismiss","label":"new"}),
        ] {
            assert!(validate_speaker_edit("01ABC", &edit(bad.clone())).is_err(), "{bad}");
        }
        assert!(validate_speaker_edit("../01ABC", &edit(json!({"op":"merge","from":"S2","into":"S1"}))).is_err());
    }

    #[test]
    fn text_edits_and_polish_validation() {
        let e = |id: &str, text: &str| TextEdit {
            id: id.into(),
            text: text.into(),
        };
        assert!(validate_text_edits("01ABC", &[e("s0012", "새 문장")]).is_ok());
        assert!(validate_text_edits("../x", &[e("s0001", "a")]).is_err());
        assert!(validate_text_edits("01ABC", &[]).is_err());
        assert!(validate_text_edits("01ABC", &[e("S1", "a")]).is_err());
        assert!(validate_text_edits("01ABC", &[e("s0001", "  ")]).is_err());

        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(validate_polish_ids("01ABC", &ids(&["s0012", "s0013"])).is_ok());
        assert!(validate_polish_ids("../x", &ids(&["s0001"])).is_err());
        assert!(validate_polish_ids("01ABC", &[]).is_err());
        assert!(validate_polish_ids("01ABC", &ids(&["m0001"])).is_err());
    }

    #[test]
    fn note_validation() {
        assert!(clean_title(" 회의 😀\t정리\n").unwrap() == "회의 😀 정리");
        assert!(clean_title(&"😀".repeat(120)).is_ok());
        assert_eq!(
            clean_title(&"😀".repeat(121)).unwrap_err(),
            "제목은 120자까지 쓸 수 있습니다."
        );
        assert_eq!(clean_title(" \n ").unwrap_err(), "제목을 입력하세요.");

        assert!(validate_note_save("01ABC", "").is_ok());
        assert!(validate_note_save("../x", "a").is_err());
        assert!(validate_note_save("01ABC", &"가".repeat(200_000)).is_ok());
        assert_eq!(
            validate_note_save("01ABC", &"가".repeat(200_001)).unwrap_err(),
            "메모는 200,000자까지 쓸 수 있습니다."
        );
    }

    #[test]
    fn in_process_note_and_transcript_edits_sync_index() {
        let home = temp_home("e2e");
        let created = note_new_in(&home, Some("주간 메모"), None).unwrap();
        let saved = note_save_in(&home, &created.meeting_id, "클라우드 배포 점검\n인건비 검토").unwrap();
        assert_eq!(saved.segments, 2);
        let new_title = note_title_in(&home, &created.meeting_id, "새 주간 메모").unwrap();
        assert_eq!(new_title, "새 주간 메모");

        let idx = Index::open(&home).unwrap();
        let hit = idx
            .search("클라우드", 10, &SearchFilter::default(), None)
            .unwrap();
        assert_eq!(hit.hits.len(), 1);
        assert_eq!(hit.hits[0].title, "새 주간 메모");

        // 녹음 노트 편집: 참석자·대화·다듬기 제안·녹음 중 메모
        let rdir = home.join("meetings").join("2026-12-04_녹음_01REC1");
        fs::create_dir_all(&rdir).unwrap();
        fs::write(
            rdir.join("transcript.json"),
            serde_json::to_string_pretty(&json!({
                "schema_version": 2,
                "meeting_id": "01REC1",
                "title": "녹음 노트",
                "created_at": "2026-12-04T10:00:00+09:00",
                "audio": { "file": "audio.ogg", "duration_sec": 20.0, "source": "mic", "sha256": "h" },
                "speakers": { "S1": { "name": null } },
                "segments": [
                    { "id": "s0001", "start": 0.0, "end": 5.0, "text": "원문 문장입니다", "speaker": "S1", "corrected_text": null, "words": null }
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            rdir.join("memos.json"),
            serde_json::to_string(&json!([{"t": 1.0, "kind": "memo", "text": "초기"}])).unwrap(),
        )
        .unwrap();
        fs::write(
            rdir.join("polish.json"),
            serde_json::to_string(&json!({
                "schema_version": 1,
                "meeting_id": "01REC1",
                "suggestions": [
                    { "id": "s0001", "start": 0.0, "before": "원문 문장입니다", "text": "다듬은 문장입니다", "kind": "word", "flags": [] }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        let spk_res = edit_speakers_in(
            &home,
            "01REC1",
            &SpeakerEdit::Rename {
                label: "S1".into(),
                name: "김민수".into(),
            },
        )
        .unwrap();
        assert_eq!(
            spk_res.speakers.get("S1").and_then(|s| s.name.as_deref()),
            Some("김민수")
        );

        let pol_res = polish_resolve_in(&home, "01REC1", &["s0001".to_string()], true).unwrap();
        assert_eq!(pol_res.changed, 1);
        assert!(!rdir.join("polish.json").exists());

        let seg_res = edit_segments_in(
            &home,
            "01REC1",
            &[TextEdit {
                id: "s0001".into(),
                text: "직접 수정한 문장".into(),
            }],
        )
        .unwrap();
        assert_eq!(seg_res.changed, 1);

        let marks_res = marks_save_in(
            &home,
            "01REC1",
            &json!([{"t": 1.0, "kind": "memo", "text": "고친 메모"}]),
        )
        .unwrap();
        assert_eq!(marks_res["marks"][0]["text"], "고친 메모");

        let idx2 = Index::open(&home).unwrap();
        let h2 = idx2
            .search("직접 수정한", 10, &SearchFilter::default(), None)
            .unwrap();
        assert_eq!(h2.hits.len(), 1);
        assert_eq!(h2.hits[0].meeting_id, "01REC1");

        let _ = fs::remove_dir_all(&home);
    }

    #[cfg(unix)]
    #[test]
    fn export_validation_and_in_process_sample_and_export() {
        let out = Path::new("/Users/me/Desktop/2026-10-02_주간회의.docx");
        assert!(validate_export("01ABC", "docx", out, &[], None).is_ok());
        assert!(validate_export("01ABC", "pdf", out, &[], None).is_err());
        assert!(validate_export("01ABC", "--force", out, &[], None).is_err());
        assert!(validate_export("01ABC", "txt", Path::new("rel.txt"), &[], None).is_err());
        assert!(validate_export("../x", "txt", out, &[], None).is_err());

        let md_out = Path::new("/Users/me/Desktop/a.md");
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let (keys, parts) = validate_export(
            "01ABC",
            "md",
            md_out,
            &s(&["minutes", "brief"]),
            Some(&s(&["transcript", "marks"])),
        )
        .unwrap();
        assert_eq!(keys, ["minutes", "brief"]);
        assert_eq!(
            parts.unwrap(),
            HashSet::from(["transcript".to_string(), "marks".to_string()])
        );
        assert!(validate_export("01ABC", "docx", md_out, &s(&["meeting"]), Some(&[])).is_ok());
        assert!(validate_export("01ABC", "md", md_out, &s(&["../x"]), Some(&[])).is_err());
        assert!(validate_export("01ABC", "md", md_out, &s(&["--force"]), Some(&[])).is_err());
        assert!(validate_export("01ABC", "md", md_out, &[], Some(&s(&["audio"]))).is_err());
        assert!(validate_export("01ABC", "md", md_out, &[], Some(&s(&["transcript,memo"]))).is_err());
        assert!(validate_export("01ABC", "txt", md_out, &[], Some(&s(&["transcript"]))).is_err());
        assert!(validate_export("01ABC", "md", md_out, &s(&["brief"]), None).is_err());

        let home = temp_home("sample_exp");
        let mid = note_sample_in(&home).unwrap();
        let md_file = home.join("out.md");
        let docx_file = home.join("out.docx");
        let res_md = export_meeting_in(&home, &mid, "md", &md_file, &[], None).unwrap();
        assert!(fs::read_to_string(&res_md).unwrap().contains("주간 개발 회의"));
        let res_docx = export_meeting_in(
            &home,
            &mid,
            "docx",
            &docx_file,
            &["meeting".into(), "enhanced".into()],
            Some(&["transcript".into(), "memo".into()]),
        )
        .unwrap();
        assert!(fs::metadata(&res_docx).unwrap().len() > 100);
        let _ = fs::remove_dir_all(&home);
    }
}
