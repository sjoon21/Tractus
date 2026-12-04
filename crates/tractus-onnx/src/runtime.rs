//! ONNX Runtime 동적 라이브러리 탐색 및 프로세스 단일 환경 초기화 (`ort` `load-dynamic`).

use ort::environment::Environment;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnnxError {
    RuntimeMissing(String),
    MissingFiles { dir: PathBuf, files: Vec<String> },
    Config(String),
    Io(String),
    Ort(String),
    Tokenizer(String),
    InvalidInput(String),
}

impl fmt::Display for OnnxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RuntimeMissing(msg) => write!(f, "ONNX Runtime 라이브러리를 불러오지 못했습니다: {msg}"),
            Self::MissingFiles { dir, files } => {
                write!(f, "ONNX model files missing in {}: {}", dir.display(), files.join(", "))
            }
            Self::Config(msg) => write!(f, "ONNX 모델 설정 오류: {msg}"),
            Self::Io(msg) => write!(f, "I/O 오류: {msg}"),
            Self::Ort(msg) => write!(f, "ONNX Runtime 추론 오류: {msg}"),
            Self::Tokenizer(msg) => write!(f, "토크나이저 오류: {msg}"),
            Self::InvalidInput(msg) => write!(f, "잘못된 입력: {msg}"),
        }
    }
}

impl std::error::Error for OnnxError {}

impl<R> From<ort::Error<R>> for OnnxError {
    fn from(err: ort::Error<R>) -> Self {
        Self::Ort(err.to_string())
    }
}

impl From<std::io::Error> for OnnxError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

static ORT_ENV: OnceLock<Environment> = OnceLock::new();
static INIT_LOCK: Mutex<()> = Mutex::new(());

fn platform_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    #[cfg(target_os = "macos")]
    {
        out.push(PathBuf::from("/opt/homebrew/opt/onnxruntime/lib/libonnxruntime.dylib"));
        out.push(PathBuf::from("/usr/local/opt/onnxruntime/lib/libonnxruntime.dylib"));
        out.push(PathBuf::from("libonnxruntime.dylib"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                out.push(dir.join("onnxruntime.dll"));
                out.push(dir.join("lib").join("onnxruntime.dll"));
                if let Some(grand) = dir.parent() {
                    out.push(grand.join("lib").join("onnxruntime.dll"));
                }
            }
        }
        out.push(PathBuf::from("onnxruntime.dll"));
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        out.push(PathBuf::from("libonnxruntime.so"));
    }
    out
}

fn candidate_paths(dylib_path: Option<&Path>) -> Vec<PathBuf> {
    if let Some(explicit) = dylib_path {
        return vec![explicit.to_path_buf()];
    }
    if let Some(env_path) = std::env::var_os("ORT_DYLIB_PATH") {
        if !env_path.is_empty() {
            return vec![PathBuf::from(env_path)];
        }
    }
    platform_candidates()
}

/// ONNX Runtime 동적 라이브러리를 찾고 프로세스 단일 `Environment`를 초기화한다.
/// 실패 시에는 상태를 캐시하지 않으므로 이후 올바른 경로로 다시 시도할 수 있다.
pub fn init_runtime(dylib_path: Option<&Path>) -> Result<&'static Environment, OnnxError> {
    if let Some(env) = ORT_ENV.get() {
        return Ok(env);
    }

    let _guard = INIT_LOCK
        .lock()
        .map_err(|_| OnnxError::Ort("runtime init lock poisoned".to_string()))?;
    if let Some(env) = ORT_ENV.get() {
        return Ok(env);
    }

    let candidates = candidate_paths(dylib_path);
    let mut errors = Vec::new();
    for cand in &candidates {
        let builder = match ort::init_from(cand) {
            Ok(b) => b,
            Err(e) => {
                errors.push(format!("{}: {e}", cand.display()));
                continue;
            }
        };
        let env = builder
            .with_name("tractus-onnx")
            .build()
            .map_err(|e| OnnxError::Ort(e.to_string()))?;
        let _ = ORT_ENV.set(env);
        return ORT_ENV
            .get()
            .ok_or_else(|| OnnxError::Ort("failed to store initialized ORT environment".to_string()));
    }

    Err(OnnxError::RuntimeMissing(errors.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_explicit_dylib_reports_runtime_missing() {
        let missing = Path::new("/nonexistent/tractus/does_not_exist_libonnxruntime.dylib");
        let err = init_runtime(Some(missing)).expect_err("expected RuntimeMissing");
        match err {
            OnnxError::RuntimeMissing(msg) => assert!(msg.contains("does_not_exist_libonnxruntime")),
            other => panic!("unexpected error variant: {other:?}"),
        }
    }
}
