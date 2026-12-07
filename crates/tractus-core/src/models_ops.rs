//! 모델 로컬 관리 (`src/tractus/models_install.py`의 계획·잠금·삭제·정리·이동·커스텀 레지스트리).
//! 네트워크 전송(HF/URL/도우미 다운로드·`add_custom`)은 `tractus-llm::models_download`가 맡는다.

use crate::fs_compat::{self, DownloadLock};
use crate::models_registry::{
    builtin_models, custom_models, dir_bytes, find_model, inspect, valid_repo, ModelSpec,
    ModelState, ModelWords, Platform, CUSTOM_FILE, CUSTOM_PREFIX, LOCK_NAME, MARKER,
};
use crate::store::json_pretty_1;
use chrono::{SecondsFormat, Utc};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const DISK_MARGIN: f64 = 1.1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelError {
    pub code: String,
    pub message: String,
    pub model: Option<String>,
}

impl ModelError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            model: None,
        }
    }

    pub fn with_model(
        code: impl Into<String>,
        message: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            model: Some(model.into()),
        }
    }
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ModelError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnregisteredDir {
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PruneResult {
    pub removed: Vec<UnregisteredDir>,
    pub freed_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemoveResult {
    pub id: String,
    pub removed: bool,
    pub freed_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MoveResult {
    pub moved: Vec<String>,
    pub freed_bytes: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub leftover: Vec<String>,
}

pub fn format_gb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1e9)
}

pub fn format_margin_gb(bytes: u64) -> String {
    format!("{:.1}", (bytes as f64 * DISK_MARGIN) / 1e9)
}

pub fn is_disk_full_io(err: &io::Error) -> bool {
    #[cfg(unix)]
    {
        if err.raw_os_error() == Some(libc::ENOSPC) {
            return true;
        }
    }
    #[cfg(windows)]
    {
        if matches!(err.raw_os_error(), Some(39) | Some(112)) {
            return true;
        }
    }
    false
}

/// 모델 폴더에 대한 비차단 배타 잠금 획득 (`busy` 오류 매핑).
pub fn acquire_download_lock(root: &Path, w: &ModelWords) -> Result<DownloadLock, ModelError> {
    match fs_compat::try_lock_exclusive_pid(&root.join(LOCK_NAME)) {
        Ok(Some(guard)) => Ok(guard),
        Ok(None) => Err(ModelError::new("busy", w.busy.clone())),
        Err(e) => Err(ModelError::new("unknown", e.to_string())),
    }
}

pub fn write_marker(m: &ModelSpec, dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let files_obj: Map<String, Value> = m
        .files
        .iter()
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect();
    let payload = json!({
        "id": m.id,
        "revision": m.revision,
        "files": files_obj,
        "completed_at": Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false),
    });
    fs_compat::write_atomic(&dir.join(MARKER), &json_pretty_1(&payload))
}

/// 설치되지 않은 모델 목록과 추가로 필요한 총 바이트 수 계산 (손상 모델은 `corrupt` 오류).
pub fn plan(
    ids: &[String],
    root: &Path,
    platform: Platform,
    diar_bin: Option<&Path>,
    w: &ModelWords,
) -> Result<(Vec<String>, u64), ModelError> {
    let mut todo = Vec::new();
    let mut need = 0u64;
    for id in ids {
        let Some(m) = find_model(id, root, platform, w) else {
            return Err(ModelError::with_model(
                "bad_argument",
                w.unknown_model.replace("{id}", id).replace("{choices}", ""),
                id.clone(),
            ));
        };
        let st = inspect(&m, root, diar_bin);
        if st.installed() {
            continue;
        }
        if st.state == ModelState::Corrupt {
            return Err(ModelError::with_model(
                "corrupt",
                w.corrupt_hint.replace("{id}", id),
                id.clone(),
            ));
        }
        todo.push(id.clone());
        need = need.saturating_add(m.size_bytes.saturating_sub(st.installed_bytes));
    }
    Ok((todo, need))
}

/// `need * 1.1` 바이트 이상의 여유 공간이 있는지 확인한다.
pub fn check_disk_space(root: &Path, need: u64, w: &ModelWords) -> Result<(), ModelError> {
    if need == 0 {
        return Ok(());
    }
    let free = fs_compat::disk_free(root);
    let required = (need as f64 * DISK_MARGIN) as u64;
    if free < required {
        return Err(ModelError::new(
            "disk_full",
            w.disk_full
                .replace("{need}", &format_margin_gb(need))
                .replace("{free}", &format_gb(free))
                .replace("{path}", &root.display().to_string()),
        ));
    }
    Ok(())
}

fn canonical_or_norm(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn is_symlink(p: &Path) -> bool {
    fs::symlink_metadata(p)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

fn inside_root(path: &Path, root: &Path) -> bool {
    if is_symlink(path) {
        return false;
    }
    let root_canon = canonical_or_norm(root);
    if path.exists() {
        canonical_or_norm(path)
            .parent()
            .is_some_and(|parent| parent == root_canon)
    } else {
        path.parent()
            .is_some_and(|parent| canonical_or_norm(parent) == root_canon)
    }
}

pub fn is_notes_home(root: &Path, home_dir: &Path) -> bool {
    canonical_or_norm(root) == canonical_or_norm(home_dir)
        || root.join("meetings").exists()
        || root.join("recordings").exists()
}

fn looks_like_model(dir: &Path) -> bool {
    if dir.join(MARKER).is_file() || dir.join("config.json").is_file() {
        return true;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        if let Some(name) = entry.file_name().to_str() {
            if !name.starts_with('.') && name.ends_with(".safetensors") {
                return true;
            }
        }
    }
    false
}

pub fn unregistered(
    root: &Path,
    home_dir: &Path,
    platform: Platform,
    w: &ModelWords,
) -> Vec<UnregisteredDir> {
    let mut known: HashSet<String> = builtin_models(Platform::Mac, w)
        .into_iter()
        .chain(builtin_models(Platform::Windows, w))
        .chain(custom_models(root, platform, w))
        .map(|m| m.local_dir)
        .collect();
    if platform != Platform::Mac {
        for m in custom_models(root, Platform::Mac, w) {
            known.insert(m.local_dir);
        }
    }
    if !root.is_dir()
        || is_notes_home(root, home_dir)
        || !known.iter().any(|d| root.join(d).is_dir())
    {
        return vec![];
    }
    let Ok(entries) = fs::read_dir(root) else {
        return vec![];
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if name.starts_with('.') || known.contains(&name) || is_symlink(&path) || !path.is_dir() {
            continue;
        }
        if looks_like_model(&path) {
            out.push(UnregisteredDir {
                name,
                bytes: dir_bytes(&path),
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn prune(
    root: &Path,
    home_dir: &Path,
    platform: Platform,
    w: &ModelWords,
) -> Result<PruneResult, ModelError> {
    if unregistered(root, home_dir, platform, w).is_empty() {
        return Ok(PruneResult {
            removed: vec![],
            freed_bytes: 0,
        });
    }
    let _lock = acquire_download_lock(root, w)?;
    let current = unregistered(root, home_dir, platform, w);
    let mut removed = Vec::new();
    let mut freed_bytes = 0u64;
    for u in current {
        let p = root.join(&u.name);
        if !inside_root(&p, root) {
            return Err(ModelError::new(
                "unsafe_path",
                w.unsafe_path_outside.replace("{path}", &p.display().to_string()),
            ));
        }
        fs::remove_dir_all(&p).map_err(|e| ModelError::new("unknown", e.to_string()))?;
        freed_bytes = freed_bytes.saturating_add(u.bytes);
        removed.push(u);
    }
    Ok(PruneResult {
        removed,
        freed_bytes,
    })
}

pub fn remove(
    model_id: &str,
    root: &Path,
    platform: Platform,
    w: &ModelWords,
) -> Result<RemoveResult, ModelError> {
    let Some(m) = find_model(model_id, root, platform, w) else {
        return Err(ModelError::with_model(
            "bad_argument",
            w.unknown_model.replace("{id}", model_id).replace("{choices}", ""),
            model_id.to_string(),
        ));
    };
    let path = root.join(&m.local_dir);
    if !inside_root(&path, root) {
        return Err(ModelError::with_model(
            "unsafe_path",
            w.unsafe_path_outside
                .replace("{path}", &path.display().to_string()),
            model_id.to_string(),
        ));
    }
    if !path.exists() {
        let removed = if m.custom() {
            forget_custom(model_id, root, w)?
        } else {
            false
        };
        return Ok(RemoveResult {
            id: model_id.to_string(),
            removed,
            freed_bytes: 0,
        });
    }
    if !path.is_dir() {
        return Err(ModelError::with_model(
            "unsafe_path",
            w.unsafe_path_not_dir
                .replace("{path}", &path.display().to_string()),
            model_id.to_string(),
        ));
    }
    let freed = {
        let _lock = acquire_download_lock(root, w)?;
        let freed = dir_bytes(&path);
        fs::remove_dir_all(&path).map_err(|e| ModelError::new("unknown", e.to_string()))?;
        freed
    };
    if m.custom() {
        let _ = forget_custom(model_id, root, w)?;
    }
    Ok(RemoveResult {
        id: model_id.to_string(),
        removed: true,
        freed_bytes: freed,
    })
}

pub fn read_custom_raw(root: &Path) -> Vec<Value> {
    let Ok(raw) = fs::read_to_string(root.join(CUSTOM_FILE)) else {
        return vec![];
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return vec![];
    };
    let Some(arr) = v.get("models").and_then(Value::as_array) else {
        return vec![];
    };
    arr.iter().filter(|e| e.is_object()).cloned().collect()
}

pub fn write_custom_raw(root: &Path, entries: &[Value]) -> io::Result<()> {
    fs::create_dir_all(root)?;
    let payload = json!({ "models": entries });
    fs_compat::write_atomic(&root.join(CUSTOM_FILE), &json_pretty_1(&payload))
}

pub fn forget_custom(model_id: &str, root: &Path, w: &ModelWords) -> Result<bool, ModelError> {
    let _lock = acquire_download_lock(root, w)?;
    let entries = read_custom_raw(root);
    let kept: Vec<Value> = entries
        .iter()
        .filter(|e| e.get("id").and_then(Value::as_str) != Some(model_id))
        .cloned()
        .collect();
    if kept.len() != entries.len() {
        write_custom_raw(root, &kept).map_err(|e| ModelError::new("unknown", e.to_string()))?;
        return Ok(true);
    }
    Ok(false)
}

/// HF 저장소 ID → `custom-<소문자-이름>` (최대 40자, 겹치면 `-2`, `-3`).
pub fn custom_id(repo: &str, taken: &HashSet<String>) -> String {
    let lower = repo.to_ascii_lowercase();
    let mut slug = String::with_capacity(lower.len());
    let mut prev_dash = false;
    for ch in lower.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            slug.push(ch);
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    let slug = slug.trim_matches('-');
    let joined = format!("{CUSTOM_PREFIX}{slug}");
    let capped = if joined.len() > 37 {
        &joined[..37]
    } else {
        &joined
    };
    let base = capped.trim_end_matches('-');
    let mut mid = base.to_string();
    let mut n = 2usize;
    while taken.contains(&mid) {
        mid = format!("{base}-{n}");
        n += 1;
    }
    mid
}

pub fn matches_custom_pattern(filename: &str) -> bool {
    if filename.is_empty() || filename.contains('/') || filename.contains("..") {
        return false;
    }
    filename == "am.mvn"
        || filename.ends_with(".json")
        || filename.ends_with(".safetensors")
        || filename.ends_with(".npz")
        || filename.ends_with(".txt")
        || filename.ends_with(".tiktoken")
        || filename.ends_with(".model")
}

/// `config.json`의 `model_type` → 지원 엔진 계열 (`qwen3` | `whisper`). `sensevoice`는 제외.
pub fn engine_of_config(cfg: &Value) -> Option<&'static str> {
    let kind = cfg.get("model_type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "qwen3_asr" => Some("qwen3"),
        "whisper" => Some("whisper"),
        _ => None,
    }
}

pub fn missing_files(engine: &str, files: &BTreeMap<String, u64>) -> Vec<String> {
    let groups: &[&[&str]] = match engine {
        "qwen3" => &[&["vocab.json", "tokenizer.json"], &["preprocessor_config.json"]],
        "whisper" => &[&["tokenizer.json", "vocab.json"], &["preprocessor_config.json"]],
        _ => &[],
    };
    let mut missing = Vec::new();
    for group in groups {
        let satisfied = group.iter().any(|req| {
            files.keys().any(|k| {
                k == req || (req.starts_with('.') && k.ends_with(req))
            })
        });
        if !satisfied {
            missing.push(group.join(" / "));
        }
    }
    missing
}

#[allow(clippy::too_many_arguments)]
pub fn register_custom_entry(
    repo: &str,
    revision: &str,
    engine: &str,
    files: &BTreeMap<String, u64>,
    license: &str,
    root: &Path,
    platform: Platform,
    w: &ModelWords,
) -> Result<ModelSpec, ModelError> {
    let repo = repo.trim();
    if !valid_repo(repo) {
        return Err(ModelError::new(
            "bad_repo",
            w.bad_repo.replace("{repo}", repo),
        ));
    }
    if !files.contains_key("config.json")
        || !files
            .keys()
            .any(|k| k.ends_with(".safetensors") || k.ends_with(".npz"))
    {
        return Err(ModelError::new(
            "unsupported_model",
            w.unsupported_model_weights.clone(),
        ));
    }
    let missing = missing_files(engine, files);
    if !missing.is_empty() {
        return Err(ModelError::new(
            "unsupported_model",
            w.unsupported_model_missing
                .replace("{files}", &missing.join(", ")),
        ));
    }

    let _lock = acquire_download_lock(root, w)?;
    let mut entries = read_custom_raw(root);
    let mut taken: HashSet<String> = builtin_models(platform, w)
        .into_iter()
        .map(|m| m.id)
        .collect();
    for e in &entries {
        if let Some(id) = e.get("id").and_then(Value::as_str) {
            taken.insert(id.to_string());
        }
    }
    let existing_idx = entries
        .iter()
        .position(|e| e.get("repo").and_then(Value::as_str) == Some(repo));
    let mid = match existing_idx {
        Some(idx) => entries[idx]
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| custom_id(repo, &taken)),
        None => custom_id(repo, &taken),
    };
    let files_map: Map<String, Value> = files.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    let entry = json!({
        "id": mid,
        "repo": repo,
        "revision": revision,
        "engine": engine,
        "files": files_map,
        "name": repo,
        "license": license,
        "added_at": Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false),
    });
    if let Some(idx) = existing_idx {
        entries[idx] = entry.clone();
    } else {
        entries.push(entry.clone());
    }
    write_custom_raw(root, &entries).map_err(|e| ModelError::new("unknown", e.to_string()))?;
    crate::models_registry::custom_entry_from_value(&entry, w)
        .ok_or_else(|| ModelError::new("unknown", "invalid custom entry produced"))
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        let meta = fs::symlink_metadata(&sp)?;
        if meta.file_type().is_symlink() {
            let target = fs::read_link(&sp)?;
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(&target, &dp)?;
            }
            #[cfg(windows)]
            {
                if sp.is_dir() {
                    std::os::windows::fs::symlink_dir(&target, &dp)?;
                } else {
                    std::os::windows::fs::symlink_file(&target, &dp)?;
                }
            }
        } else if meta.is_dir() {
            copy_dir_recursive(&sp, &dp)?;
        } else {
            fs::copy(&sp, &dp)?;
        }
    }
    Ok(())
}

pub fn move_models(
    src: &Path,
    dest: &Path,
    home_dir: &Path,
    platform: Platform,
    w: &ModelWords,
) -> Result<MoveResult, ModelError> {
    let src_canon = canonical_or_norm(src);
    let user_home = crate::models_registry::user_home_dir();
    let dest_expanded = crate::models_registry::expand_user_path(
        &dest.to_string_lossy(),
        user_home.as_deref(),
    );
    let dest_canon = canonical_or_norm(&dest_expanded);

    if is_notes_home(&dest_canon, home_dir) {
        return Err(ModelError::new(
            "bad_argument",
            w.bad_argument_notes_home
                .replace("{path}", &dest_canon.display().to_string()),
        ));
    }
    if src_canon == dest_canon
        || dest_canon.starts_with(&src_canon)
        || src_canon.starts_with(&dest_canon)
    {
        return Err(ModelError::new(
            "bad_argument",
            w.bad_argument_same_or_nested
                .replace("{path}", &dest_canon.display().to_string()),
        ));
    }

    let models = crate::models_registry::all_models(&src_canon, platform, w);
    let found: Vec<ModelSpec> = models
        .into_iter()
        .filter(|m| {
            let p = src_canon.join(&m.local_dir);
            p.is_dir() && !is_symlink(&p)
        })
        .collect();
    if found.is_empty() {
        return Ok(MoveResult {
            moved: vec![],
            freed_bytes: 0,
            leftover: vec![],
        });
    }

    let clash: Vec<&str> = found
        .iter()
        .filter(|m| dest_canon.join(&m.local_dir).exists())
        .map(|m| m.id.as_str())
        .collect();
    if !clash.is_empty() {
        return Err(ModelError::new(
            "exists",
            w.exists_in_dest.replace("{ids}", &clash.join(", ")),
        ));
    }

    let size: u64 = found
        .iter()
        .map(|m| dir_bytes(&src_canon.join(&m.local_dir)))
        .sum();
    let same_volume = fs_compat::same_volume(&src_canon, &dest_canon);
    if !same_volume {
        check_disk_space(&dest_canon, size, w)?;
    }

    let mut moved = Vec::new();
    let mut leftover = Vec::new();
    {
        let _lock_src = acquire_download_lock(&src_canon, w)?;
        let _lock_dst = acquire_download_lock(&dest_canon, w)?;
        for m in &found {
            let a = src_canon.join(&m.local_dir);
            let b = dest_canon.join(&m.local_dir);
            let res = if same_volume {
                fs::create_dir_all(&dest_canon).and_then(|()| fs::rename(&a, &b))
            } else {
                copy_dir_recursive(&a, &b)
            };
            if let Err(e) = res {
                if !same_volume {
                    let _ = fs::remove_dir_all(&b);
                }
                return Err(ModelError::with_model(
                    "unknown",
                    w.move_failed
                        .replace("{name}", &m.name)
                        .replace("{error}", &e.to_string()),
                    m.id.clone(),
                ));
            }
            if !same_volume {
                if let Err(e) = fs::remove_dir_all(&a) {
                    leftover.push(m.local_dir.clone());
                    eprintln!(
                        "{}",
                        w.leftover_warning
                            .replace("{path}", &a.display().to_string())
                            .replace("{error}", &e.to_string())
                    );
                }
            }
            moved.push(m.id.clone());
        }
        let custom_src = src_canon.join(CUSTOM_FILE);
        if custom_src.is_file() {
            let mut merged: BTreeMap<String, Value> = BTreeMap::new();
            for entry in read_custom_raw(&dest_canon)
                .into_iter()
                .chain(read_custom_raw(&src_canon))
            {
                if let Some(id) = entry.get("id").and_then(Value::as_str) {
                    if !id.is_empty() {
                        merged.insert(id.to_string(), entry);
                    }
                }
            }
            let values: Vec<Value> = merged.into_values().collect();
            if let Err(e) = write_custom_raw(&dest_canon, &values) {
                return Err(ModelError::new("unknown", e.to_string()));
            }
            let _ = fs::remove_file(&custom_src);
        }
    }

    Ok(MoveResult {
        moved,
        freed_bytes: if same_volume { 0 } else { size },
        leftover,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp(tag: &str) -> PathBuf {
        let ns = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("tractus_ops_{tag}_{ns}"));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn engine_of_config_supports_only_qwen3_and_whisper() {
        assert_eq!(engine_of_config(&json!({"model_type": "qwen3_asr"})), Some("qwen3"));
        assert_eq!(engine_of_config(&json!({"model_type": "whisper"})), Some("whisper"));
        assert_eq!(engine_of_config(&json!({"model_type": "sensevoice"})), None);
        assert_eq!(engine_of_config(&json!({"model_type": "other"})), None);
    }

    #[test]
    fn custom_id_and_register_and_prune_and_remove_work() {
        let d = tmp("ops");
        let root = d.join("models");
        let home = d.join("home");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&home).unwrap();
        let w = ModelWords::korean();

        let files = BTreeMap::from([
            ("config.json".into(), 100),
            ("model.safetensors".into(), 200),
            ("vocab.json".into(), 50),
            ("preprocessor_config.json".into(), 20),
        ]);
        let added = register_custom_entry(
            "owner/Qwen3-ASR-Test",
            "abc123",
            "qwen3",
            &files,
            "apache-2.0",
            &root,
            Platform::Mac,
            &w,
        )
        .unwrap();
        assert_eq!(added.id, "custom-owner-qwen3-asr-test");

        // Place valid custom dir + unregistered stale model + photo dir
        fs::create_dir_all(root.join(&added.local_dir)).unwrap();
        fs::write(root.join(&added.local_dir).join("config.json"), "{}").unwrap();
        let old = root.join("old-model");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("config.json"), "{}").unwrap();
        let photos = root.join("photos");
        fs::create_dir_all(&photos).unwrap();

        let unreg = unregistered(&root, &home, Platform::Mac, &w);
        assert_eq!(unreg.len(), 1);
        assert_eq!(unreg[0].name, "old-model");

        let pruned = prune(&root, &home, Platform::Mac, &w).unwrap();
        assert_eq!(pruned.removed.len(), 1);
        assert!(!old.exists());
        assert!(photos.exists());

        let rem = remove(&added.id, &root, Platform::Mac, &w).unwrap();
        assert!(rem.removed);
        assert!(custom_models(&root, Platform::Mac, &w).is_empty());

        let _ = fs::remove_dir_all(&d);
    }
}
