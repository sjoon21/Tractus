//! Tractus macOS Apple Silicon 로컬 MLX 추론 (`dlopen` `mlx-c 0.8.0`).
//!
//! - `silero_vad`: Silero VAD v6 (`vad_16k.*`)
//! - `kure_embed`: KURE-v3-mlx-8bit (Matryoshka 1024)
//! - `qwen3_embed`: Qwen3-Embedding-0.6B-8bit
//! - `onnx_mlx`: ONNX 26개 연산자 MLX 실행기 + CAM++ `VoiceEmbedder`
//! - `qwen3_asr` · `forced_aligner` · `whisper` · `asr`: macOS 로컬 음성 인식 및 단어 정렬
//! - `nemotron`: Nemotron 3 Diarization(`dlopen` `mlx-c 0.8.0`) 및 실시간 화자 추적

pub mod asr;
pub mod error;
pub mod forced_aligner;
pub mod kure_embed;
pub mod mlx;
pub mod nemotron;
pub mod onnx_mlx;
pub mod qwen3_asr;
pub mod qwen3_common;
pub mod qwen3_embed;
pub mod qwen3_tokenizer;
pub mod silero_vad;
pub mod whisper;

pub use error::{MlxError, Result};
pub use mlx::{
    active_memory_bytes, cache_memory_bytes, clear_cache, is_available, peak_memory_bytes,
    reset_peak_memory, CACHE_LIMIT_BYTES,
};
