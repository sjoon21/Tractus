//! Tractus macOS Apple Silicon 로컬 MLX 추론 (`dlopen` `mlx-c 0.8.0`).
//!
//! - `silero_vad`: Silero VAD v6 (`vad_16k.*`)
//! - `qwen3_embed`: Qwen3-Embedding-0.6B-8bit (`tractus_index::Embedder` 구현)
//! - `onnx_mlx`: ONNX 26개 연산자 MLX 실행기 + CAM++ `VoiceEmbedder`

pub mod error;
pub mod mlx;
pub mod onnx_mlx;
pub mod qwen3_embed;
pub mod silero_vad;

pub use error::{MlxError, Result};
pub use mlx::{
    active_memory_bytes, cache_memory_bytes, clear_cache, is_available, peak_memory_bytes,
    reset_peak_memory,
};
