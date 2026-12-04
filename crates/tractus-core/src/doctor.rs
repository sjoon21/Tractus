//! `tractus doctor` 및 `tractus models list --json` 점검 (`src/tractus/doctor.py` 1:1 이식).
//! 무엇이 없어도 실패하지 않는다.

use crate::audio::find_ffmpeg_in;
use crate::fs_compat;
use crate::models_ops::{acquire_download_lock, unregistered, UnregisteredDir};
use crate::models_registry::{
    all_models, capability_status, find_model, inspect, pick_asr, preferred_asr, CapabilityStatus,
    ModelSpec, ModelWords, Platform, LOCK_NAME,
};
use serde::Serialize;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const MIN_MACOS: (u32, u32) = (14, 4);
pub const MIN_WINDOWS_BUILD: (u32, u32, u32) = (10, 0, 19041);

pub fn track_of(model_id: &str) -> &str {
    match model_id {
        "asr-std" => "standard",
        "asr-lite" => "lite",
        other => other,
    }
}

/// 점검 실행 환경. 운영체제·하드웨어 값 재정의를 허용해 결정적 단위 테스트가 가능하다.
#[derive(Debug, Clone)]
pub struct DoctorEnv {
    pub models_dir: PathBuf,
    pub home_dir: PathBuf,
    pub platform: Platform,
    pub rec_bin: PathBuf,
    pub diar_bin: PathBuf,
    pub bundled_ffmpeg: Option<PathBuf>,
    pub path_env: Option<String>,
    pub extra_ffmpeg_dirs: Vec<PathBuf>,
    pub brew_candidates: Vec<PathBuf>,
    pub repo_root: Option<PathBuf>,
    pub memory_override: Option<u64>,
    pub arch_override: Option<String>,
    pub os_name_override: Option<String>,
    pub macos_ver_override: Option<String>,
    pub win_build_override: Option<(u32, u32, u32)>,
}

impl DoctorEnv {
    pub fn from_runtime(
        models_dir: PathBuf,
        home_dir: PathBuf,
        rec_bin: PathBuf,
        diar_bin: PathBuf,
        bundled_ffmpeg: Option<PathBuf>,
        repo_root: Option<PathBuf>,
    ) -> Self {
        let extra_ffmpeg_dirs = if cfg!(target_os = "macos") {
            vec![PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin")]
        } else {
            vec![]
        };
        let brew_candidates = if cfg!(windows) {
            vec![]
        } else {
            let mut c = Vec::new();
            if let Some(p) = find_bin_in_path("brew", std::env::var_os("PATH").as_deref()) {
                c.push(p);
            }
            c.push(PathBuf::from("/opt/homebrew/bin/brew"));
            c.push(PathBuf::from("/usr/local/bin/brew"));
            c
        };
        Self {
            models_dir,
            home_dir,
            platform: Platform::current(),
            rec_bin,
            diar_bin,
            bundled_ffmpeg,
            path_env: std::env::var("PATH").ok(),
            extra_ffmpeg_dirs,
            brew_candidates,
            repo_root,
            memory_override: None,
            arch_override: None,
            os_name_override: None,
            macos_ver_override: None,
            win_build_override: None,
        }
    }

    pub fn diar_bin_opt(&self) -> Option<&Path> {
        Some(self.diar_bin.as_path())
    }

    pub fn memory(&self) -> u64 {
        self.memory_override.unwrap_or_else(fs_compat::physical_memory)
    }

    pub fn download_lock_held(&self) -> bool {
        let lock_path = self.models_dir.join(LOCK_NAME);
        if fs_compat::lock_held(&lock_path) {
            return true;
        }
        // POSIX에서는 다른 프로세스가 flock을 쥔 채 PID 파일 쓰기 직전일 수 있으므로 추가 검사 없음
        let _ = &acquire_download_lock;
        false
    }
}

fn find_bin_in_path(name: &str, path_env: Option<&OsStr>) -> Option<PathBuf> {
    let env_val = path_env?;
    for dir in std::env::split_paths(env_val) {
        let cand = dir.join(name);
        if fs_compat::is_executable(&cand) {
            return Some(cand);
        }
    }
    None
}

pub fn parse_numeric_prefix_parts(s: &str, max_parts: usize) -> Vec<u32> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            cur.push(ch);
        } else if !cur.is_empty() {
            if let Ok(n) = cur.parse::<u32>() {
                out.push(n);
                if out.len() >= max_parts {
                    return out;
                }
            }
            cur.clear();
        }
    }
    if !cur.is_empty() && out.len() < max_parts {
        if let Ok(n) = cur.parse::<u32>() {
            out.push(n);
        }
    }
    out
}

pub fn ffmpeg_version(bin: &Path) -> Option<String> {
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    cmd.arg("-version");
    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let idx = text.find("ffmpeg version ")?;
    let rest = &text[idx + "ffmpeg version ".len()..];
    let ver = rest.split_whitespace().next()?;
    (!ver.is_empty()).then(|| ver.to_string())
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolInfo {
    pub found: bool,
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolsMap {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brew: Option<ToolInfo>,
    pub ffmpeg: ToolInfo,
    pub recorder: ToolInfo,
    pub diar_helper: ToolInfo,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SystemInfo {
    pub arch: String,
    pub macos_version: String,
    pub memory_gb: f64,
    pub meets_min: bool,
    pub problems: Vec<String>,
    pub standard_recommended: bool,
    pub disk_free_bytes: u64,
    pub models_dir: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelRowJson {
    pub id: String,
    pub name: String,
    pub purpose: String,
    pub level: String,
    pub level_note: Option<String>,
    pub size_bytes: u64,
    pub installed: bool,
    pub installed_bytes: u64,
    pub state: String,
    pub needed_by: Vec<String>,
    pub group: String,
    pub path: String,
    pub model_name: String,
    pub publisher: String,
    pub converted_by: Option<String>,
    pub source: String,
    pub revision: Option<String>,
    pub license: String,
    pub languages: Option<String>,
    pub params: Option<String>,
    pub engine: Option<String>,
    pub custom: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelsListJson {
    pub models_dir: String,
    pub disk_free_bytes: u64,
    pub download_active: bool,
    pub models: Vec<ModelRowJson>,
    pub unregistered: Vec<UnregisteredDir>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DoctorModelSummary {
    pub id: String,
    pub level: String,
    pub level_note: Option<String>,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DoctorReportJson {
    pub system: SystemInfo,
    pub tools: ToolsMap,
    pub models: Vec<DoctorModelSummary>,
    pub capabilities: Vec<CapabilityStatus>,
    pub recommended_track: String,
    pub effective_track: Option<String>,
}

pub fn tools_info(env: &DoctorEnv) -> ToolsMap {
    let extra_refs: Vec<&Path> = env.extra_ffmpeg_dirs.iter().map(PathBuf::as_path).collect();
    let ffmpeg_bin = find_ffmpeg_in(
        env.bundled_ffmpeg.as_deref(),
        env.path_env.as_deref().map(OsStr::new),
        &extra_refs,
    );
    let ffmpeg = match ffmpeg_bin {
        Some(p) => {
            let ver = ffmpeg_version(&p);
            ToolInfo {
                found: true,
                path: Some(p.to_string_lossy().into_owned()),
                version: ver,
            }
        }
        None => ToolInfo {
            found: false,
            path: None,
            version: None,
        },
    };
    let recorder = ToolInfo {
        found: fs_compat::is_executable(&env.rec_bin),
        path: Some(env.rec_bin.to_string_lossy().into_owned()),
        version: None,
    };
    let diar_helper = ToolInfo {
        found: fs_compat::is_executable(&env.diar_bin),
        path: Some(env.diar_bin.to_string_lossy().into_owned()),
        version: None,
    };
    let brew = if env.platform == Platform::Windows {
        None
    } else {
        let found_brew = env
            .brew_candidates
            .iter()
            .find(|p| fs_compat::is_executable(p))
            .map(|p| p.to_string_lossy().into_owned());
        Some(ToolInfo {
            found: found_brew.is_some(),
            path: found_brew,
            version: None,
        })
    };
    ToolsMap {
        brew,
        ffmpeg,
        recorder,
        diar_helper,
    }
}

pub fn system_info(env: &DoctorEnv) -> SystemInfo {
    let memory = env.memory();
    let os_name = env
        .os_name_override
        .as_deref()
        .unwrap_or_else(|| fs_compat::os_name());
    let arch = env
        .arch_override
        .as_deref()
        .unwrap_or_else(|| fs_compat::os_arch());
    let mac_ver = env
        .macos_ver_override
        .clone()
        .unwrap_or_else(|| {
            if os_name == "Windows" {
                String::new()
            } else {
                fs_compat::macos_version()
            }
        });
    let mut problems = Vec::new();
    if os_name == "Windows" {
        let lower_arch = arch.to_ascii_lowercase();
        if lower_arch != "amd64" && lower_arch != "x86_64" {
            problems.push("unsupported_arch".to_string());
        }
        let build = env
            .win_build_override
            .unwrap_or_else(fs_compat::windows_build);
        if build < MIN_WINDOWS_BUILD {
            problems.push("windows_too_old".to_string());
        }
    } else {
        if arch != "arm64" {
            problems.push("not_apple_silicon".to_string());
        }
        let parsed = parse_numeric_prefix_parts(&mac_ver, 2);
        let mac_tuple = (
            parsed.first().copied().unwrap_or(0),
            parsed.get(1).copied().unwrap_or(0),
        );
        if os_name != "Darwin" || mac_tuple < MIN_MACOS {
            problems.push("macos_too_old".to_string());
        }
    }
    if memory < crate::models_registry::MIN_MEMORY {
        problems.push("memory_low".to_string());
    }
    let memory_gb = ((memory as f64 / (1024.0 * 1024.0 * 1024.0)) * 10.0).round() / 10.0;
    SystemInfo {
        arch: arch.to_string(),
        macos_version: mac_ver,
        memory_gb,
        meets_min: problems.is_empty(),
        problems,
        standard_recommended: memory >= crate::models_registry::STANDARD_MIN_MEMORY,
        disk_free_bytes: fs_compat::disk_free(&env.models_dir),
        models_dir: env.models_dir.to_string_lossy().into_owned(),
    }
}

pub fn model_row(
    m: &ModelSpec,
    env: &DoctorEnv,
    caps: &[crate::models_registry::CapabilitySpec],
    all: &[ModelSpec],
) -> ModelRowJson {
    let st = inspect(m, &env.models_dir, env.diar_bin_opt());
    ModelRowJson {
        id: m.id.clone(),
        name: m.name.clone(),
        purpose: m.purpose.clone(),
        level: m.level.clone(),
        level_note: m.level_note.clone(),
        size_bytes: m.size_bytes,
        installed: st.installed(),
        installed_bytes: st.installed_bytes,
        state: st.state.as_str().to_string(),
        needed_by: m.needed_by(caps, all),
        group: m.group.clone(),
        path: env.models_dir.join(&m.local_dir).to_string_lossy().into_owned(),
        model_name: m.model_name.clone(),
        publisher: m.publisher.clone(),
        converted_by: m.converted_by.clone(),
        source: m.source().to_string(),
        revision: m.revision.clone(),
        license: m.license.clone(),
        languages: m.languages.clone(),
        params: m.params.clone(),
        engine: m.engine.clone(),
        custom: m.custom(),
    }
}

pub fn models_list(env: &DoctorEnv, w: &ModelWords) -> ModelsListJson {
    let models = all_models(&env.models_dir, env.platform, w);
    let caps = crate::models_registry::capabilities(&models, w);
    let rows = models
        .iter()
        .map(|m| model_row(m, env, &caps, &models))
        .collect();
    ModelsListJson {
        models_dir: env.models_dir.to_string_lossy().into_owned(),
        disk_free_bytes: fs_compat::disk_free(&env.models_dir),
        download_active: env.download_lock_held(),
        models: rows,
        unregistered: unregistered(&env.models_dir, &env.home_dir, env.platform, w),
    }
}

pub fn effective_track(env: &DoctorEnv, w: &ModelWords) -> Option<String> {
    let picked = pick_asr(
        &env.models_dir,
        env.platform,
        env.memory(),
        env.diar_bin_opt(),
        w,
    )?;
    Some(track_of(&picked).to_string())
}

pub fn model_display_name(
    model_id: &str,
    env: &DoctorEnv,
    w: &ModelWords,
) -> Option<String> {
    find_model(model_id, &env.models_dir, env.platform, w).map(|m| m.name)
}

pub fn report(env: &DoctorEnv, w: &ModelWords) -> DoctorReportJson {
    let t = tools_info(env);
    let models = all_models(&env.models_dir, env.platform, w);
    let mut states: HashMap<String, String> = HashMap::new();
    let mut summaries = Vec::with_capacity(models.len());
    for m in &models {
        let st = inspect(m, &env.models_dir, env.diar_bin_opt())
            .state
            .as_str()
            .to_string();
        states.insert(m.id.clone(), st.clone());
        summaries.push(DoctorModelSummary {
            id: m.id.clone(),
            level: m.level.clone(),
            level_note: m.level_note.clone(),
            state: st,
        });
    }
    let tool_flags = HashMap::from([
        ("ffmpeg".to_string(), t.ffmpeg.found),
        ("recorder".to_string(), t.recorder.found),
        ("diar_helper".to_string(), t.diar_helper.found),
    ]);
    let memory = env.memory();
    let caps = capability_status(
        &states,
        &tool_flags,
        env.platform,
        memory,
        env.repo_root.as_deref(),
        w,
    );
    let rec = track_of(preferred_asr(env.platform, memory)).to_string();
    let eff = effective_track(env, w);
    DoctorReportJson {
        system: system_info(env),
        tools: t,
        models: summaries,
        capabilities: caps,
        recommended_track: rec,
        effective_track: eff,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn system_checks_mac_and_windows_problems() {
        let ns = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("tractus_doc_{ns}"));
        std::fs::create_dir_all(&dir).unwrap();
        let mut env = DoctorEnv::from_runtime(
            dir.clone(),
            dir.clone(),
            dir.join("missing-rec"),
            dir.join("missing-diar"),
            None,
            None,
        );
        env.os_name_override = Some("Darwin".into());
        env.arch_override = Some("arm64".into());
        env.macos_ver_override = Some("14.3".into());
        env.memory_override = Some(6 * 1024 * 1024 * 1024);
        let sys = system_info(&env);
        assert!(!sys.meets_min);
        assert_eq!(sys.problems, ["macos_too_old", "memory_low"]);

        env.platform = Platform::Windows;
        env.os_name_override = Some("Windows".into());
        env.arch_override = Some("AMD64".into());
        env.macos_ver_override = Some(String::new());
        env.win_build_override = Some((10, 0, 19040));
        env.memory_override = Some(16 * 1024 * 1024 * 1024);
        let wsys = system_info(&env);
        assert_eq!(wsys.problems, ["windows_too_old"]);
        let tmap = tools_info(&env);
        assert!(tmap.brew.is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
