//! 모델·점검 (docs/desktop.md §2.15).
//! 목록·삭제·이동·정리·추가는 `tractus-core` / `tractus-llm`을 프로세스 안에서 직접 호출하고,
//! 내려받기는 `tractus-llm::models_download`를 백그라운드 스레드에서 실행해 `"job"` 이벤트(kind "models")로 보낸다.

use super::{blocking, expand, procs, AppState, Settings};
use crate::i18n::{t, tv};
use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{AppHandle, Emitter, State};
use tractus_core::doctor::{
    models_list as core_models_list, report as core_doctor_report, DoctorEnv, ModelRowJson,
    ToolInfo,
};
use tractus_core::fs_compat;
use tractus_core::models_ops::{move_models, prune, remove};
use tractus_core::models_registry::{find_model, inspect, resolve_ids, Platform, PRESETS};
use tractus_llm::models_download::{DownloadConfig, DownloadOutcome, ModelDownloader};
use tractus_llm::{resolve_all_env, CancelToken};

const ID_MAX: usize = 40;
const IDS_MAX: usize = 16;

fn busy() -> String {
    t("다른 모델을 받는 중입니다. 끝난 뒤에 다시 시도하세요.")
}

/// 모델 ID: 소문자·숫자·`-`만, 처음은 `-`가 아니다 (코어 레지스트리 ID, 옵션처럼 읽히지 않게)
pub fn valid_id(id: &str) -> bool {
    (1..=ID_MAX).contains(&id.len())
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Hugging Face 저장소 ID 모양: `이름/저장소` (영문·숫자·`_.-`, 앞은 영문·숫자). 코어 models_ops 규칙과 같다
pub fn valid_repo(repo: &str) -> bool {
    tractus_core::models_registry::valid_repo(repo)
}

fn validate_remove_id(id: &str) -> Result<String, String> {
    if !valid_id(id) {
        return Err(tv("잘못된 모델 ID입니다: {id}", &[("id", id.to_string())]));
    }
    Ok(id.to_string())
}

fn validate_add_repo(repo: &str) -> Result<String, String> {
    let repo = repo.trim();
    if !valid_repo(repo) {
        return Err(tv(
            "Hugging Face 저장소 ID를 확인하세요 (예: 이름/저장소): {repo}",
            &[("repo", repo.to_string())],
        ));
    }
    Ok(repo.to_string())
}

/// 목적지는 절대 경로(`~/`는 펼친다)만: 옵션처럼 읽히지 않게
fn validate_move_dest(dest: &str) -> Result<PathBuf, String> {
    let dest = expand(dest);
    if !dest.is_absolute() || dest.to_string_lossy().contains('\0') {
        return Err(tv(
            "폴더는 전체 경로로 지정하세요: {path}",
            &[("path", dest.display().to_string())],
        ));
    }
    Ok(dest)
}

fn validate_download_req(
    ids: &[String],
    preset: Option<&str>,
) -> Result<(Vec<String>, Option<String>), String> {
    let mut uniq: Vec<String> = Vec::new();
    for id in ids {
        if !valid_id(id) {
            return Err(tv("잘못된 모델 ID입니다: {id}", &[("id", id.to_string())]));
        }
        if !uniq.contains(id) {
            uniq.push(id.clone());
        }
    }
    if uniq.len() > IDS_MAX {
        return Err(t("한 번에 받을 수 있는 모델 수를 넘었습니다"));
    }
    if let Some(p) = preset {
        if !PRESETS.contains(&p) {
            return Err(tv("알 수 없는 구성입니다: {p}", &[("p", p.to_string())]));
        }
    }
    if uniq.is_empty() && preset.is_none() {
        return Err(t("받을 모델이 없습니다"));
    }
    Ok((uniq, preset.map(str::to_string)))
}

fn repo_root() -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)?;
    root.join("recorder").join("Package.swift").is_file().then(|| root.to_path_buf())
}

fn resolve_diar_bin() -> PathBuf {
    if let Ok(val) = std::env::var("TRACTUS_DIAR_BIN") {
        if !val.is_empty() {
            return expand(&val);
        }
    }
    let name = if cfg!(windows) {
        "tractus-diar.exe"
    } else {
        "tractus-diar"
    };
    let repo_rel = if cfg!(windows) {
        "recorder/diar/.build/release/tractus-diar.exe"
    } else {
        "recorder/diar/.build/release/tractus-diar"
    };
    let repo_cand = repo_root()
        .map(|r| r.join(repo_rel))
        .unwrap_or_else(|| PathBuf::from(repo_rel));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            #[cfg(windows)]
            let bundled = dir.join("bin").join(name);
            #[cfg(not(windows))]
            let bundled = dir
                .parent()
                .map(|c| c.join("Resources").join("bin").join(name))
                .unwrap_or_else(|| dir.join("bin").join(name));
            if bundled.is_file() {
                return bundled;
            }
        }
    }
    repo_cand
}

fn bundled_ffmpeg() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|p| p.join("bin").join("ffmpeg.exe")))
    } else {
        None
    }
}

fn build_doctor_env(s: &Settings) -> DoctorEnv {
    let models_dir = s.models_dir_resolved();
    let home_dir = s.home();
    let rec_bin = PathBuf::from(s.rec_resolved().path);
    let diar_bin = resolve_diar_bin();
    let mut env = DoctorEnv::from_runtime(
        models_dir,
        home_dir,
        rec_bin,
        diar_bin,
        bundled_ffmpeg(),
        repo_root(),
    );
    if cfg!(target_os = "macos") && env.path_env.as_deref().is_none_or(str::is_empty) {
        env.path_env = Some(
            "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin".to_string(),
        );
    }
    env
}

fn build_download_config(s: &Settings, diar_bin: PathBuf) -> DownloadConfig {
    let cwd = s.tractus_cwd();
    let home = s.home();
    let env_map = resolve_all_env(&[cwd.as_path(), home.as_path()]);
    let mut cfg = DownloadConfig::from_env(Some(diar_bin), repo_root());
    if let Some(ep) = env_map
        .get("HF_ENDPOINT")
        .map(|v| v.trim().trim_end_matches('/').to_string())
        .filter(|v| !v.is_empty())
    {
        cfg.hf_endpoint = Some(ep);
    }
    if let Some(tok) = env_map
        .get("HF_TOKEN")
        .filter(|v| !v.is_empty())
        .or_else(|| {
            env_map
                .get("HUGGING_FACE_HUB_TOKEN")
                .filter(|v| !v.is_empty())
        })
    {
        cfg.hf_token = Some(tok.clone());
    }
    cfg
}

// ── 응답 타입 (docs/desktop.md §2.15) ──

#[derive(Serialize, Debug, PartialEq)]
pub struct ModelRow {
    pub id: String,
    pub name: String,
    pub purpose: String,
    /// required | recommended | optional
    pub level: String,
    pub size_bytes: u64,
    pub installed: bool,
    pub installed_bytes: u64,
    /// installed | missing | partial | corrupt
    pub state: String,
    pub needed_by: Vec<String>,
    pub group: String,
    pub level_note: Option<String>,
    pub model_name: Option<String>,
    pub publisher: Option<String>,
    pub converted_by: Option<String>,
    pub source: Option<String>,
    pub revision: Option<String>,
    pub license: Option<String>,
    pub languages: Option<String>,
    pub params: Option<String>,
    pub engine: Option<String>,
    pub custom: bool,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct ModelsList {
    pub models_dir: String,
    pub disk_free_bytes: Option<u64>,
    pub download_active: bool,
    pub models: Vec<ModelRow>,
    pub unregistered: Vec<Unregistered>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Unregistered {
    pub name: String,
    pub bytes: u64,
}

fn opt_str(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

fn map_model_row(r: ModelRowJson) -> ModelRow {
    ModelRow {
        installed: r.state == "installed",
        id: r.id,
        name: r.name,
        purpose: r.purpose,
        level: r.level,
        size_bytes: r.size_bytes,
        installed_bytes: r.installed_bytes,
        state: r.state,
        needed_by: r.needed_by,
        group: r.group,
        level_note: r.level_note,
        model_name: opt_str(r.model_name),
        publisher: opt_str(r.publisher),
        converted_by: r.converted_by,
        source: opt_str(r.source),
        revision: r.revision,
        license: opt_str(r.license),
        languages: r.languages,
        params: r.params,
        engine: r.engine,
        custom: r.custom,
    }
}

#[derive(Serialize, Debug, PartialEq, Default)]
pub struct Tool {
    pub found: bool,
    pub path: Option<String>,
    pub version: Option<String>,
}

fn map_tool(t: ToolInfo) -> Tool {
    Tool {
        found: t.found,
        path: t.path,
        version: t.version,
    }
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Tools {
    pub ffmpeg: Tool,
    pub recorder: Tool,
    pub diar_helper: Tool,
    pub brew: Option<Tool>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct System {
    pub arch: Option<String>,
    pub macos_version: Option<String>,
    pub memory_gb: Option<f64>,
    pub meets_min: Option<bool>,
    pub disk_free_bytes: Option<u64>,
    pub standard_recommended: Option<bool>,
    pub problems: Vec<String>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct ModelSummary {
    pub id: String,
    pub state: String,
    pub installed: bool,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Capability {
    pub id: String,
    pub name: String,
    pub ready: bool,
    pub missing: Vec<String>,
    pub hint: String,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Doctor {
    pub system: System,
    pub tools: Tools,
    pub models: Vec<ModelSummary>,
    pub capabilities: Vec<Capability>,
    pub recommended_track: Option<String>,
}

/// `doctor` 명령의 결과.
#[derive(Serialize, Debug)]
pub struct DoctorReport {
    pub doctor: Option<Doctor>,
    pub core_error: Option<String>,
    pub tractus_bin: String,
    pub tractus_bin_exists: bool,
    pub tractus_source: &'static str,
    pub rec_bin: String,
    pub rec_bin_exists: bool,
    pub rec_source: &'static str,
    pub stale_saved: Vec<String>,
    pub home: String,
    pub home_risk: Option<&'static str>,
}

/// 스마트 검색을 Upstage로 쓰면 이 Mac의 검색 모델은 필요 없다: Upstage 키가 있으면 준비됨, 없으면 `upstage-key` / `local-only`로 알린다.
fn apply_embedding(d: &mut Doctor, s: &Settings, local_only: bool) {
    if s.embedding_provider != "upstage" {
        return;
    }
    let missing = if local_only {
        Some("local-only")
    } else if s.key_saved("upstage") {
        None
    } else {
        Some("upstage-key")
    };
    for c in d.capabilities.iter_mut().filter(|c| c.id == "smart-search") {
        c.ready = missing.is_none();
        c.missing = missing.map(String::from).into_iter().collect();
    }
}

fn doctor_report(s: &Settings) -> DoctorReport {
    let (core, rec) = (s.tractus_resolved(), s.rec_resolved());
    let (tractus_bin_exists, rec_bin_exists) = (core.source != "none", rec.source != "none");
    let core_error = (!tractus_bin_exists)
        .then(|| procs::cannot_run(&core.path, "No such file or directory"));
    let env = build_doctor_env(s);
    let raw = core_doctor_report(&env, &crate::i18n::model_words());
    let mut d = Doctor {
        system: System {
            arch: opt_str(raw.system.arch),
            macos_version: opt_str(raw.system.macos_version),
            memory_gb: Some(raw.system.memory_gb),
            meets_min: Some(raw.system.meets_min),
            disk_free_bytes: Some(raw.system.disk_free_bytes),
            standard_recommended: Some(raw.system.standard_recommended),
            problems: raw.system.problems,
        },
        tools: Tools {
            ffmpeg: map_tool(raw.tools.ffmpeg),
            recorder: map_tool(raw.tools.recorder),
            diar_helper: map_tool(raw.tools.diar_helper),
            brew: raw.tools.brew.map(map_tool),
        },
        models: raw
            .models
            .into_iter()
            .map(|m| ModelSummary {
                installed: m.state == "installed",
                id: m.id,
                state: m.state,
            })
            .collect(),
        capabilities: raw
            .capabilities
            .into_iter()
            .map(|c| Capability {
                id: c.id,
                name: c.name,
                ready: c.ready,
                missing: c.missing,
                hint: c.hint,
            })
            .collect(),
        recommended_track: opt_str(raw.recommended_track),
    };
    let local_only =
        crate::ask::llm_config(&[&s.tractus_cwd(), &s.home()], |k| std::env::var(k).ok())
            .local_only;
    apply_embedding(&mut d, s, local_only);
    let home = s.home();
    DoctorReport {
        doctor: Some(d),
        core_error,
        tractus_bin: core.path,
        tractus_bin_exists,
        tractus_source: core.source,
        rec_bin: rec.path,
        rec_bin_exists,
        rec_source: rec.source,
        stale_saved: s.stale.clone(),
        home_risk: crate::paths::sync_risk(&home),
        home: home.to_string_lossy().into_owned(),
    }
}

// ── 받기 (한 번에 하나) ──

struct Held {
    job: String,
    cancel: Arc<CancelToken>,
}

type Slot = Arc<Mutex<Option<Held>>>;

fn slot() -> &'static Slot {
    static SLOT: OnceLock<Slot> = OnceLock::new();
    SLOT.get_or_init(Slot::default)
}

fn with_tag(job: &str, mut val: Value) -> Value {
    if let Some(obj) = val.as_object_mut() {
        obj.insert("job".into(), json!(job));
        obj.insert("kind".into(), json!("models"));
    }
    val
}

fn clear_slot(slot: &Slot, job: &str) {
    let mut h = slot.lock().unwrap();
    if h.as_ref().is_some_and(|x| x.job == job) {
        *h = None;
    }
}

fn start_download_job(
    slot: &Slot,
    s: Settings,
    job: &str,
    ids: Vec<String>,
    preset: Option<String>,
    emit: impl Fn(Value) + Send + Sync + 'static,
) -> Result<(), String> {
    let mut held = slot.lock().unwrap();
    if held.is_some() {
        return Err(busy());
    }
    let cancel = CancelToken::new();
    *held = Some(Held {
        job: job.to_string(),
        cancel: Arc::clone(&cancel),
    });
    drop(held);

    let done_slot = slot.clone();
    let job_name = job.to_string();
    std::thread::spawn(move || {
        let exit_code = run_download_worker(&s, &job_name, &ids, preset.as_deref(), &cancel, &emit);
        clear_slot(&done_slot, &job_name);
        emit(with_tag(&job_name, json!({"event": "exit", "code": exit_code})));
    });
    Ok(())
}

fn run_download_worker(
    s: &Settings,
    job: &str,
    ids: &[String],
    preset: Option<&str>,
    cancel: &CancelToken,
    emit: &impl Fn(Value),
) -> i32 {
    let words = crate::i18n::model_words();
    let doc_env = build_doctor_env(s);
    let helper = fs_compat::is_executable(&doc_env.diar_bin);
    let wanted = match resolve_ids(
        ids,
        preset,
        &doc_env.models_dir,
        Platform::current(),
        doc_env.memory(),
        helper,
        &words,
    ) {
        Ok(list) if !list.is_empty() => list,
        Ok(_) => {
            emit(with_tag(
                job,
                json!({"event": "error", "message": t("받을 모델이 없습니다"), "code": "bad_argument"}),
            ));
            return 2;
        }
        Err(msg) => {
            emit(with_tag(
                job,
                json!({"event": "error", "message": msg, "code": "bad_argument"}),
            ));
            return 2;
        }
    };

    if preset == Some("all") && !helper {
        emit(with_tag(
            job,
            json!({
                "event": "warn",
                "code": "fluid_skipped",
                "message": t("도우미 프로그램(tractus-diar)이 없어 9명 이상 참석자 구분 모델은 건너뜁니다"),
            }),
        ));
    }

    let installed_before: Vec<String> = wanted
        .iter()
        .filter(|id| {
            find_model(id, &doc_env.models_dir, Platform::current(), &words).is_some_and(|m| {
                inspect(&m, &doc_env.models_dir, Some(&doc_env.diar_bin)).installed()
            })
        })
        .cloned()
        .collect();

    let downloader = match ModelDownloader::new() {
        Ok(d) => d,
        Err(e) => {
            emit(with_tag(
                job,
                json!({"event": "error", "message": e.message, "code": e.code}),
            ));
            return 1;
        }
    };
    let dl_cfg = build_download_config(s, doc_env.diar_bin);
    match downloader.download(
        &wanted,
        &doc_env.models_dir,
        &dl_cfg,
        cancel,
        &words,
        &mut |ev| {
            emit(with_tag(job, ev.to_json()));
        },
    ) {
        Ok(DownloadOutcome::Completed(done)) => {
            emit(with_tag(
                job,
                json!({"event": "done", "models": done, "already": installed_before}),
            ));
            0
        }
        Ok(DownloadOutcome::Cancelled) => {
            emit(with_tag(job, json!({"event": "cancelled"})));
            130
        }
        Err(e) => {
            let mut obj = serde_json::Map::new();
            obj.insert("event".into(), json!("error"));
            obj.insert("message".into(), json!(e.message));
            obj.insert("code".into(), json!(e.code));
            if let Some(mid) = e.model {
                obj.insert("model".into(), json!(mid));
            }
            emit(with_tag(job, Value::Object(obj)));
            1
        }
    }
}

fn stop(slot: &Slot) -> bool {
    let guard = slot.lock().unwrap();
    if let Some(h) = guard.as_ref() {
        h.cancel.cancel();
        true
    } else {
        false
    }
}

/// 앱을 끌 때: 받기가 돌고 있으면 취소 토큰을 울린다 (받은 부분은 남고 다시 받으면 이어진다)
pub fn stop_download() {
    stop(slot());
}

fn downloading() -> bool {
    slot().lock().unwrap().is_some()
}

// ── 명령 ──

#[tauri::command]
pub async fn models_list(state: State<'_, AppState>) -> Result<ModelsList, String> {
    let s = state.settings();
    blocking(move || {
        let env = build_doctor_env(&s);
        let raw = core_models_list(&env, &crate::i18n::model_words());
        Ok(ModelsList {
            models_dir: raw.models_dir,
            disk_free_bytes: Some(raw.disk_free_bytes),
            download_active: raw.download_active,
            models: raw.models.into_iter().map(map_model_row).collect(),
            unregistered: raw
                .unregistered
                .into_iter()
                .map(|u| Unregistered {
                    name: u.name,
                    bytes: u.bytes,
                })
                .collect(),
        })
    })
    .await
}

/// 점검. 실패하지 않는다: 코어를 못 불러도 점검 결과와 도구 상태를 돌려준다
#[tauri::command]
pub async fn doctor(state: State<'_, AppState>) -> Result<DoctorReport, String> {
    let s = state.settings();
    blocking(move || Ok(doctor_report(&s))).await
}

/// 받기 시작. 이벤트는 "job"으로 {job, kind: "models"}를 덧붙여 보낸다. ids 또는 preset이 있어야 하고, 이미 받는 중이면 거절한다
#[tauri::command]
pub fn models_download(
    app: AppHandle,
    state: State<'_, AppState>,
    job: String,
    ids: Vec<String>,
    preset: Option<String>,
) -> Result<(), String> {
    let s = state.settings();
    let (ids, preset) = validate_download_req(&ids, preset.as_deref())?;
    start_download_job(slot(), s, &job, ids, preset, move |ev| {
        let _ = app.emit("job", ev);
    })
}

/// 받기 멈추기. 받는 중이 아니면 아무 일도 없다
#[tauri::command]
pub fn models_cancel() {
    stop(slot());
}

#[tauri::command]
pub async fn models_remove(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let id = validate_remove_id(&id)?;
    if downloading() {
        return Err(t("모델을 받는 중에는 삭제할 수 없습니다"));
    }
    let s = state.settings();
    let local_embed = state.local_embed.clone();
    blocking(move || {
        let words = crate::i18n::model_words();
        let root = s.models_dir_resolved();
        let resolved = resolve_ids(
            &[id],
            None,
            &root,
            Platform::current(),
            fs_compat::physical_memory(),
            false,
            &words,
        )?;
        let model_id = resolved.into_iter().next().unwrap_or_default();
        remove(&model_id, &root, Platform::current(), &words).map_err(|e| e.message)?;
        if !s.has_local_embedding_model() {
            local_embed.clear();
        }
        Ok(())
    })
    .await
}

/// 변환 엔진 직접 추가 (`models add <저장소>`, docs/design/asr-engines.md). 받지는 않는다: 화면이 이어서 받기를 시작한다.
#[tauri::command]
pub async fn models_add(state: State<'_, AppState>, repo: String) -> Result<Value, String> {
    let repo = validate_add_repo(&repo)?;
    let s = state.settings();
    blocking(move || {
        let words = crate::i18n::model_words();
        let root = s.models_dir_resolved();
        let diar_bin = resolve_diar_bin();
        let dl_cfg = build_download_config(&s, diar_bin);
        let downloader = ModelDownloader::new().map_err(|e| e.message)?;
        let m = downloader
            .add_custom(&repo, &root, None, &dl_cfg, &words)
            .map_err(|e| e.message)?;
        Ok(json!({
            "id": m.id,
            "repo": m.repo,
            "revision": m.revision,
            "engine": m.engine,
            "size_bytes": m.size_bytes,
            "license": m.license,
        }))
    })
    .await
}

/// 모델 폴더 옮기기 (지금 모델 폴더 → dest, 등록된 모델만). 설정은 건드리지 않는다: 화면이 성공한 뒤에 `models_dir`을 저장한다.
#[tauri::command]
pub async fn models_move(state: State<'_, AppState>, dest: String) -> Result<Value, String> {
    let dest_path = validate_move_dest(&dest)?;
    if downloading() {
        return Err(t("모델을 받는 중에는 옮길 수 없습니다"));
    }
    let s = state.settings();
    blocking(move || {
        let words = crate::i18n::model_words();
        let res = move_models(
            &s.models_dir_resolved(),
            &dest_path,
            &s.home(),
            Platform::current(),
            &words,
        )
        .map_err(|e| e.message)?;
        Ok(serde_json::to_value(res).unwrap_or_else(|_| json!({})))
    })
    .await
}

/// 등록되지 않은 폴더 정리. → {"removed": [{"name","bytes"}], "freed_bytes"}
#[tauri::command]
pub async fn models_prune(state: State<'_, AppState>) -> Result<Value, String> {
    if downloading() {
        return Err(t("모델을 받는 중에는 정리할 수 없습니다"));
    }
    let s = state.settings();
    blocking(move || {
        let words = crate::i18n::model_words();
        let res = prune(
            &s.models_dir_resolved(),
            &s.home(),
            Platform::current(),
            &words,
        )
        .map_err(|e| e.message)?;
        Ok(serde_json::to_value(res).unwrap_or_else(|_| json!({})))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn tmp(name: &str) -> PathBuf {
        let ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let d = std::env::temp_dir().join(format!("tractus-models-{name}-{ns}"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn repo_ids_for_adding_an_engine() {
        for ok in [
            "BuzzASR/korean",
            "mlx-community/whisper-large-v3-turbo",
            "a_b/c.d-e",
        ] {
            assert!(valid_repo(ok), "{ok}");
        }
        for bad in [
            "",
            "korean",
            "a/b/c",
            "../x",
            "-a/b",
            "a/.b",
            "a/ b",
            "a/b;rm",
            "a/b --revision x",
        ] {
            assert!(!valid_repo(bad), "{bad}");
        }
        assert_eq!(validate_add_repo(" BuzzASR/korean ").unwrap(), "BuzzASR/korean");
        assert!(validate_add_repo("a/b --yes").is_err());
    }

    #[test]
    fn ids_are_lowercase_kebab_only() {
        for ok in ["vad", "asr-std", "qwen3-embedding", "a1"] {
            assert!(valid_id(ok), "{ok}");
        }
        for bad in [
            "",
            "-x",
            "--preset",
            "VAD",
            "a b",
            "a/b",
            "../x",
            "a;b",
            "한글",
            &"a".repeat(41),
        ] {
            assert!(!valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn download_args_are_validated() {
        assert_eq!(
            validate_download_req(&ids(&["vad", "asr-std", "vad"]), None).unwrap(),
            (ids(&["vad", "asr-std"]), None)
        );
        assert_eq!(
            validate_download_req(&[], Some("standard")).unwrap(),
            (vec![], Some("standard".into()))
        );
        for bad in [ids(&["--force"]), ids(&["vad", "../x"]), ids(&["VAD"])] {
            assert!(validate_download_req(&bad, None).is_err());
        }
        assert!(validate_download_req(&[], Some("everything")).is_err());
        assert!(validate_download_req(&[], None).is_err());
        assert!(
            validate_download_req(&(0..17).map(|i| format!("m{i}")).collect::<Vec<_>>(), None)
                .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn move_takes_an_absolute_destination_only() {
        assert_eq!(
            validate_move_dest("/Volumes/ext/models").unwrap(),
            PathBuf::from("/Volumes/ext/models")
        );
        let expanded = validate_move_dest("~/m").unwrap();
        assert!(expanded.ends_with("m") && !expanded.starts_with("~"));
        for bad in ["", "models", "--yes", "../x"] {
            assert!(validate_move_dest(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn upstage_search_needs_the_key_not_the_local_model() {
        let cap = |ready| Capability {
            id: "smart-search".into(),
            name: "스마트 검색".into(),
            ready,
            missing: if ready {
                vec![]
            } else {
                vec!["embedding".into()]
            },
            hint: String::new(),
        };
        let mut d = Doctor {
            system: System {
                arch: None,
                macos_version: None,
                memory_gb: None,
                meets_min: None,
                disk_free_bytes: None,
                standard_recommended: None,
                problems: vec![],
            },
            tools: Tools {
                ffmpeg: Tool::default(),
                recorder: Tool::default(),
                diar_helper: Tool::default(),
                brew: None,
            },
            models: vec![],
            capabilities: vec![cap(false)],
            recommended_track: None,
        };
        let d0 = std::env::temp_dir().join(format!("tractus-embcap-{}", std::process::id()));
        let s = Settings {
            embedding_provider: "upstage".into(),
            config_dir: Some(d0.clone()),
            ..Default::default()
        };
        apply_embedding(&mut d, &s, false);
        assert_eq!(
            (d.capabilities[0].ready, d.capabilities[0].missing.as_slice()),
            (false, ["upstage-key".to_string()].as_slice())
        );
        crate::llm_key::save(&d0, "upstage", "test-key-123").unwrap();
        apply_embedding(&mut d, &s, false);
        assert_eq!((d.capabilities[0].ready, d.capabilities[0].missing.len()), (true, 0));
        apply_embedding(&mut d, &s, true);
        assert_eq!(
            (d.capabilities[0].ready, d.capabilities[0].missing.as_slice()),
            (false, ["local-only".to_string()].as_slice())
        );
        let _ = std::fs::remove_dir_all(&d0);
    }

    #[test]
    fn doctor_report_works_in_process_even_without_python_core() {
        let d = tmp("nocore");
        let models_dir = d.join("models");
        std::fs::create_dir_all(&models_dir).unwrap();
        crate::paths::NO_AUTO.set(true);
        let s = Settings {
            tractus_bin: d.join("missing-tractus").to_string_lossy().into_owned(),
            rec_bin: d.join("missing-rec").to_string_lossy().into_owned(),
            home: d.join("home").to_string_lossy().into_owned(),
            models_dir: models_dir.to_string_lossy().into_owned(),
            ..Default::default()
        };
        let r = doctor_report(&s);
        crate::paths::NO_AUTO.set(false);
        assert!(r.doctor.is_some());
        assert!(!r.tractus_bin_exists && !r.rec_bin_exists);
        assert_eq!((r.tractus_source, r.rec_source), ("none", "none"));
        assert!(r.core_error.unwrap().contains("Tractus 엔진을 실행할 수 없습니다"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn in_process_models_list_add_download_cancel_and_remove_work() {
        let d = tmp("inproc");
        let home = d.join("home");
        let models_dir = d.join("models");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&models_dir).unwrap();

        let cfg_bytes = br#"{"model_type":"qwen3_asr"}"#;
        let weights_bytes = b"0123456789ABCDEF";
        let vocab_bytes = b"{}";
        let pre_bytes = b"{}";

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let shut = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let shut_c = Arc::clone(&shut);
        std::thread::spawn(move || {
            let _ = listener.set_nonblocking(true);
            while !shut_c.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut st, _)) => {
                        std::thread::spawn(move || {
                            let _ = st.set_nonblocking(false);
                            let mut r = BufReader::new(st.try_clone().unwrap());
                            let mut line = String::new();
                            let _ = r.read_line(&mut line);
                            let path = line.split_whitespace().nth(1).unwrap_or("");
                            let (status, body): (&str, Vec<u8>) =
                                if path == "/api/models/owner/app-m?blobs=true" {
                                    (
                                        "200 OK",
                                        serde_json::to_vec(&json!({
                                            "sha": "r1",
                                            "cardData": {"license": "apache-2.0"},
                                            "siblings": [
                                                {"rfilename":"config.json","size":cfg_bytes.len()},
                                                {"rfilename":"model.safetensors","size":weights_bytes.len()},
                                                {"rfilename":"vocab.json","size":vocab_bytes.len()},
                                                {"rfilename":"preprocessor_config.json","size":pre_bytes.len()}
                                            ]
                                        }))
                                        .unwrap(),
                                    )
                                } else if path.ends_with("/config.json") {
                                    ("200 OK", cfg_bytes.to_vec())
                                } else if path.ends_with("/model.safetensors") {
                                    // Pause briefly when testing cancel if queried
                                    std::thread::sleep(Duration::from_millis(250));
                                    ("200 OK", weights_bytes.to_vec())
                                } else if path.ends_with("/vocab.json")
                                    || path.ends_with("/preprocessor_config.json")
                                {
                                    ("200 OK", b"{}".to_vec())
                                } else {
                                    ("404 Not Found", b"no".to_vec())
                                };
                            let head = format!(
                                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = st.write_all(head.as_bytes());
                            let _ = st.write_all(&body);
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let s = Settings {
            home: home.to_string_lossy().into_owned(),
            models_dir: models_dir.to_string_lossy().into_owned(),
            ..Default::default()
        };
        let ep = format!("http://{addr}");
        let words = crate::i18n::model_words();
        let mut dl_cfg = build_download_config(&s, resolve_diar_bin());
        dl_cfg.hf_endpoint = Some(ep.clone());

        #[cfg(target_os = "windows")]
        {
            let err = ModelDownloader::new()
                .unwrap()
                .add_custom("owner/app-m", &models_dir, None, &dl_cfg, &words)
                .unwrap_err();
            assert_eq!(err.code, "unsupported_platform");
            let list_raw = core_models_list(&build_doctor_env(&s), &words);
            assert!(!list_raw.models.is_empty());
        }

        #[cfg(not(target_os = "windows"))]
        {
            let added = ModelDownloader::new()
                .unwrap()
                .add_custom("owner/app-m", &models_dir, None, &dl_cfg, &words)
                .unwrap();
            assert_eq!(added.id, "custom-owner-app-m");

            // Write .env in home with HF_ENDPOINT so start_download_job picks it up automatically
            std::fs::write(home.join(".env"), format!("HF_ENDPOINT={ep}\n")).unwrap();

            let list_raw = core_models_list(&build_doctor_env(&s), &words);
            assert!(list_raw.models.iter().any(|m| m.id == added.id));

            let slot = Slot::default();
            let (tx, rx) = channel();
            start_download_job(
                &slot,
                s.clone(),
                "J1",
                vec![added.id.clone()],
                None,
                move |v| tx.send(v).unwrap(),
            )
            .unwrap();
            // Concurrent second job rejected immediately
            let (tx2, _) = channel::<Value>();
            assert_eq!(
                start_download_job(&slot, s.clone(), "J2", vec![added.id.clone()], None, move |v| {
                    tx2.send(v).unwrap()
                })
                .unwrap_err(),
                busy()
            );

            let mut events = Vec::new();
            loop {
                let ev = rx.recv_timeout(Duration::from_secs(10)).unwrap();
                let done = ev["event"] == "exit";
                events.push(ev);
                if done {
                    break;
                }
            }
            assert!(slot.lock().unwrap().is_none());
            assert_eq!(events.last().unwrap()["code"], 0);
            assert!(events.iter().any(|e| e["event"] == "done"));

            // Cancel test
            remove(&added.id, &models_dir, Platform::current(), &words).unwrap();
            let added2 = ModelDownloader::new()
                .unwrap()
                .add_custom("owner/app-m", &models_dir, None, &dl_cfg, &words)
                .unwrap();
            let (tx3, rx3) = channel();
            start_download_job(
                &slot,
                s.clone(),
                "J3",
                vec![added2.id.clone()],
                None,
                move |v| tx3.send(v).unwrap(),
            )
            .unwrap();
            std::thread::sleep(Duration::from_millis(80));
            assert!(stop(&slot));
            let mut cev = Vec::new();
            loop {
                let ev = rx3.recv_timeout(Duration::from_secs(10)).unwrap();
                let done = ev["event"] == "exit";
                cev.push(ev);
                if done {
                    break;
                }
            }
            assert!(slot.lock().unwrap().is_none());
            assert_eq!(cev.last().unwrap()["code"], 130);
        }

        shut.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(addr);
        let _ = std::fs::remove_dir_all(&d);
    }
}
