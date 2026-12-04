//! `tractus-mlx` 오류 타입.

use std::fmt;

#[derive(Debug)]
pub enum MlxError {
    UnsupportedPlatform,
    LibraryLoad(String),
    Runtime(String),
    Model(String),
    Io(std::io::Error),
    Json(serde_json::Error),
}

impl fmt::Display for MlxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedPlatform => write!(f, "MLX는 macOS(Apple Silicon)에서만 쓸 수 있습니다"),
            Self::LibraryLoad(msg) => write!(f, "mlx-c 라이브러리 로드 오류: {msg}"),
            Self::Runtime(msg) => write!(f, "MLX 실행 오류: {msg}"),
            Self::Model(msg) => write!(f, "MLX 모델 오류: {msg}"),
            Self::Io(e) => write!(f, "I/O 오류: {e}"),
            Self::Json(e) => write!(f, "JSON 오류: {e}"),
        }
    }
}

impl std::error::Error for MlxError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Json(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for MlxError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<serde_json::Error> for MlxError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

pub type Result<T> = std::result::Result<T, MlxError>;
