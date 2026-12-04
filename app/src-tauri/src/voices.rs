//! 목소리 프로필 (Phase 7.1 + 2-B, docs/desktop.md §2.7).
//! 등록·삭제·목록 조회는 `tractus-core`·`tractus-onnx`를 프로세스 안에서 직접 호출한다.
//! 벡터는 `$TRACTUS_HOME/voices.json`(권한 `0o600`)에만 두고 앱 IPC·응답·로그로 내보내지 않는다.

use super::{blocking, is_meeting_id, is_tagged, meetings, AppState, BusyGuard};
use crate::edits::map_store_err;
use crate::i18n::{doc_words, model_words, t, tv};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::State;
use tractus_core::audio::{self, AudioError};
use tractus_core::models_registry::{capability_locked, Platform};
use tractus_core::store::{
    apply_speaker_edit, find_meeting_dir, is_memo, is_recorded, note_lock, read_transcript,
    save_transcript, SpeakerEdit as CoreSpeakerEdit, StoreError,
};
use tractus_core::voices::{
    self, forget_from_meetings, load_profiles, model_present, needs_reenroll, profiles_lock,
    restore_profiles, save_profiles, speaker_embedding, VoiceError, VoicePerson, VOICES_FILE,
};
use tractus_index::Index;
#[cfg(target_os = "macos")]
use tractus_mlx::onnx_mlx::CamppMlxEmbedder as PlatformCamppEmbedder;
#[cfg(not(target_os = "macos"))]
use tractus_onnx::campp::CamppEmbedder as PlatformCamppEmbedder;

/// 등록된 사람 한 명. samples는 저장된 목소리 표본 수(최대 5)
#[derive(Serialize, Debug, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub samples: u64,
    pub created_at: String,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct VoiceList {
    pub people: Vec<Person>,
    /// voices.json의 임베딩 모델이 지금 모델과 달라 맞춰 보지 않는다 → 다시 등록해야 한다
    pub needs_reenroll: bool,
    /// 목소리 인식 모델 파일을 지금 쓸 수 있는지
    pub model_present: bool,
}

#[derive(Serialize, Debug)]
pub struct EnrollResult {
    pub samples: u64,
    pub meeting: meetings::MeetingDetail,
}

fn read_failed() -> String {
    t("참석자 목소리 프로필을 읽지 못했습니다")
}

fn bundled_ffmpeg_hint() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        return std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|d| d.join("bin").join("ffmpeg.exe")))
            .filter(|p| p.is_file());
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn map_audio_err(err: AudioError) -> String {
    match err {
        AudioError::Missing => t("음성 파일을 읽는 데 필요한 ffmpeg가 없습니다. 터미널에서 brew install ffmpeg로 설치하세요."),
        other => tv("음성 파일을 읽지 못했습니다: {error}", &[("error", other.to_string())]),
    }
}

fn validate_enroll(id: &str, label: &str, name: &str, consent: bool) -> Result<String, String> {
    if !consent {
        return Err(t("목소리를 등록하려면 본인이거나 녹음·등록에 동의를 받은 사람이어야 합니다"));
    }
    let name = name.trim();
    if !is_meeting_id(id) || !is_tagged(label, 'S') || name.is_empty() || name.contains(['\n', '\r']) {
        return Err(t("목소리를 등록할 수 없습니다 (잘못된 요청)"));
    }
    Ok(name.to_string())
}

fn validate_forget_id(person: &str) -> Result<(), String> {
    if !is_meeting_id(person) {
        return Err(tv("잘못된 사람 ID: {person}", &[("person", person.to_string())]));
    }
    Ok(())
}

fn list_sync(home: &Path, models_dir: &Path) -> Result<VoiceList, String> {
    let data = load_profiles(home).map_err(|_| read_failed())?;
    let reenroll = needs_reenroll(&data);
    let people = data
        .people
        .into_iter()
        .filter(|p| !p.id.is_empty())
        .map(|p| Person {
            samples: p.samples.len() as u64,
            id: p.id,
            name: p.name,
            created_at: p.created_at,
        })
        .collect();
    Ok(VoiceList {
        people,
        needs_reenroll: reenroll,
        model_present: model_present(models_dir),
    })
}

fn load_platform_campp(models_dir: &Path) -> Result<Option<PlatformCamppEmbedder>, VoiceError> {
    #[cfg(target_os = "macos")]
    {
        PlatformCamppEmbedder::load_from_models_dir(models_dir)
    }
    #[cfg(not(target_os = "macos"))]
    {
        PlatformCamppEmbedder::load_from_models_dir(models_dir, None)
    }
}

fn enroll_sync(
    home: &Path,
    models_dir: &Path,
    meeting: &str,
    label: &str,
    raw_name: &str,
) -> Result<EnrollResult, String> {
    let mw = model_words();
    if capability_locked("voices", Platform::current(), &mw) {
        return Err(mw.platform_locked);
    }
    let fail = t("목소리를 등록하지 못했습니다");
    let dw = doc_words();

    let dir = find_meeting_dir(&home.join("meetings"), meeting).map_err(|e| map_store_err(e, &fail))?;
    let note = read_transcript(&dir).map_err(|e| map_store_err(e, &fail))?;
    if is_memo(&note) {
        return Err(t("녹음이 없는 노트라 목소리를 등록할 수 없습니다."));
    }
    if is_recorded(&note) {
        return Err(map_store_err(StoreError::NotConverted, &fail));
    }
    let preview = apply_speaker_edit(
        &note,
        CoreSpeakerEdit::Rename {
            label,
            name: raw_name,
        },
    )
    .map_err(|e| map_store_err(e, &fail))?;
    let clean = preview["speakers"][label]["name"]
        .as_str()
        .unwrap_or("")
        .to_string();
    if clean.is_empty() {
        return Err(t("이름을 입력하세요."));
    }

    let embedder = match load_platform_campp(models_dir) {
        Ok(Some(e)) => e,
        Ok(None) => return Err(t("목소리 인식에 필요한 파일이 없습니다.")),
        Err(VoiceError::InvalidModel(p, _)) => {
            return Err(tv(
                "목소리 인식 파일이 올바르지 않습니다. 다시 받아 주세요: {path}",
                &[("path", p.display().to_string())],
            ));
        }
        Err(e) => return Err(format!("{fail}: {e}")),
    };

    let ffmpeg = audio::require_ffmpeg(bundled_ffmpeg_hint().as_deref()).map_err(map_audio_err)?;
    let audio_file = note["audio"]["file"].as_str().unwrap_or("audio.ogg");
    let pcm = audio::decode(&ffmpeg, &[dir.join(audio_file)]).map_err(map_audio_err)?;
    let segs = note["segments"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let emb = match speaker_embedding(&embedder, &pcm, segs, label) {
        Ok(Some(v)) => v,
        Ok(None) => {
            return Err(tv(
                "이 참석자가 {sec}초 이상 이어서 말한 부분이 없어 목소리를 등록할 수 없습니다.",
                &[("sec", "1.5".to_string())],
            ));
        }
        Err(e) => return Err(format!("{fail}: {e}")),
    };

    let saved_person: VoicePerson = note_lock(&dir, || {
        let cur = read_transcript(&dir)?;
        let updated = apply_speaker_edit(
            &cur,
            CoreSpeakerEdit::Rename {
                label,
                name: &clean,
            },
        )?;
        let meeting_id = cur["meeting_id"].as_str().unwrap_or("").to_string();
        let _prof_lock = profiles_lock(home).map_err(|e| StoreError::Io(e.to_string()))?;
        let had_file = home.join(VOICES_FILE).exists();
        let prev = load_profiles(home).map_err(|e| StoreError::InvalidInput(e.to_string()))?;
        let (next, person) = voices::enroll(&prev, &clean, &emb, &meeting_id);
        save_profiles(home, &next).map_err(|e| StoreError::Io(e.to_string()))?;
        if let Err(e) = save_transcript(&dir, &updated, &dw) {
            let _ = restore_profiles(home, had_file.then_some(&prev));
            return Err(e);
        }
        Ok(person)
    })
    .map_err(|e| map_store_err(e, &fail))?;

    let _ = Index::open(home).and_then(|mut idx| idx.sync_keywords());
    Ok(EnrollResult {
        samples: saved_person.samples.len() as u64,
        meeting: meetings::load(home, meeting)?,
    })
}

fn forget_sync(home: &Path, person_id: &str) -> Result<u64, String> {
    let fail = t("목소리를 지우지 못했습니다");
    let gone = {
        let _lock = profiles_lock(home).map_err(|e| format!("{fail}: {e}"))?;
        let data = load_profiles(home).map_err(|e| format!("{fail}: {e}"))?;
        let (next, gone) = voices::forget(&data, person_id);
        if !gone.is_empty() {
            save_profiles(home, &next).map_err(|e| format!("{fail}: {e}"))?;
        }
        gone
    };
    if !gone.is_empty() {
        forget_from_meetings(home, &gone, &doc_words());
    }
    Ok(gone.len() as u64)
}

#[tauri::command]
pub async fn voices_list(state: State<'_, AppState>) -> Result<VoiceList, String> {
    let s = state.settings();
    let home = s.home();
    let models_dir = s.models_dir_resolved();
    blocking(move || list_sync(&home, &models_dir)).await
}

/// 이름 바꾸기 + 목소리 기억하기 한 번에 (rename까지 처리한다). 고친 회의와 그 사람의 표본 수를 돌려준다
#[tauri::command]
pub async fn voices_enroll(
    state: State<'_, AppState>,
    meeting: String,
    label: String,
    name: String,
    consent: bool,
) -> Result<EnrollResult, String> {
    let clean_name = validate_enroll(&meeting, &label, &name, consent)?;
    let s = state.settings();
    let home = s.home();
    let models_dir = s.models_dir_resolved();
    let guard = BusyGuard::new(&state.busy, &meeting);
    blocking(move || {
        let _guard = guard;
        enroll_sync(&home, &models_dir, &meeting, &label, &clean_name)
    })
    .await
}

/// 지운 사람 수
#[tauri::command]
pub async fn voices_forget(state: State<'_, AppState>, id: String) -> Result<u64, String> {
    validate_forget_id(&id)?;
    let s = state.settings();
    let home = s.home();
    blocking(move || forget_sync(&home, &id)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp(tag: &str) -> PathBuf {
        let ns = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("tractus_app_voices_{tag}_{ns}"));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn enroll_requires_consent_and_valid_ids() {
        assert_eq!(validate_enroll("01ABC", "S2", " -홍길동 ", true).unwrap(), "-홍길동");
        assert!(validate_enroll("01ABC", "S2", "홍길동", false).unwrap_err().contains("동의"));
        for (id, label, name) in [
            ("../x", "S1", "a"),
            ("01ABC", "S1; rm", "a"),
            ("01ABC", "new", "a"),
            ("01ABC", "S1", "  "),
            ("01ABC", "S1", "a\nb"),
        ] {
            assert!(validate_enroll(id, label, name, true).is_err(), "{id} {label} {name:?}");
        }
    }

    #[test]
    fn forget_by_id_only() {
        assert!(validate_forget_id("01K6PERSON").is_ok());
        for bad in ["", "홍길동", "--all", "../x"] {
            assert!(validate_forget_id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn in_process_list_hides_embeddings_and_forget_cleans_profiles_and_notes() {
        let d = tmp("inproc");
        let home = d.join("home");
        let models = d.join("models");
        let m1 = home.join("meetings/2026-10-01_a_01M1");
        fs::create_dir_all(&m1).unwrap();
        fs::create_dir_all(&models).unwrap();

        let p1 = "01P1AAAAAAAAAAAAAAAAAAAAAA";
        let profiles = serde_json::json!({
            "version": 1,
            "model": voices::MODEL_ID,
            "people": [{
                "id": p1,
                "name": "유나",
                "created_at": "2026-10-07T14:02:17+09:00",
                "consent": true,
                "samples": [{"embedding": [0.1, 0.2, 0.3], "meeting_id": "01M1", "added_at": "2026-10-07T14:02:17+09:00"}]
            }]
        });
        fs::write(home.join("voices.json"), serde_json::to_string(&profiles).unwrap()).unwrap();
        fs::write(
            m1.join("transcript.json"),
            serde_json::to_string_pretty(&serde_json::json!({
                "schema_version": 2,
                "meeting_id": "01M1",
                "title": "A",
                "created_at": "2026-10-01T14:00:00+09:00",
                "audio": {"file": "audio.ogg", "duration_sec": 5.0, "source": "x.wav", "sha256": "abc"},
                "speakers": {"S1": {"name": serde_json::Value::Null, "suggested": {"person_id": p1, "name": "유나", "score": 0.91}}},
                "segments": [{"id": "s0001", "start": 0.0, "end": 2.0, "text": "안녕", "speaker": "S1"}]
            }))
            .unwrap(),
        )
        .unwrap();

        let listed = list_sync(&home, &models).unwrap();
        assert_eq!(
            listed,
            VoiceList {
                people: vec![Person {
                    id: p1.into(),
                    name: "유나".into(),
                    samples: 1,
                    created_at: "2026-10-07T14:02:17+09:00".into(),
                }],
                needs_reenroll: false,
                model_present: false,
            }
        );
        // 앱으로 넘기는 JSON에 생체 벡터(embedding)가 절대 없다
        assert!(!serde_json::to_string(&listed).unwrap().contains("embedding"));

        assert_eq!(forget_sync(&home, p1).unwrap(), 1);
        let after = list_sync(&home, &models).unwrap();
        assert!(after.people.is_empty());
        let tr_after = read_transcript(&m1).unwrap();
        assert!(tr_after["speakers"]["S1"].get("suggested").is_none());

        // 깨진 voices.json은 오류
        fs::write(home.join("voices.json"), "{bad").unwrap();
        assert!(list_sync(&home, &models).is_err());

        let _ = fs::remove_dir_all(&d);
    }
}
