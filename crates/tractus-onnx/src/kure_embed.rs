//! `nlpai-lab/KURE-v3` (`voyagar/KURE-v3-onnx-int8`, weight-only `MatMulNBits` 8-bit) ONNX Runtime 로컬 임베딩.
//!
//! ONNX 출력 `sentence_embedding [batch, 2048]`에서 Matryoshka 1024차원을 자르고 L2 재정규화한다.

use crate::runtime::{init_runtime, OnnxError};
use ort::session::Session;
use ort::value::TensorRef;
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use tokenizers::Tokenizer;

pub const MODEL_REPO: &str = "voyagar/KURE-v3-onnx-int8";
pub const MODEL_REVISION: &str = "1401ac801f2f8de9c589bdb4391d9cc2c5d4f9e7";
pub const MODEL_DIR: &str = "kure-v3-onnx-int8";
pub const MODEL_FILE: &str = "model.int8.onnx";
pub const DIM: usize = 1024;
pub const FULL_DIM: usize = 2048;
pub const BATCH_SIZE: usize = 8;
pub const MAX_TOKENS: usize = 1024;
pub const QUERY_PREFIX: &str = "query: ";
pub const DOCUMENT_PREFIX: &str = "passage: ";
pub const MODEL_ID: &str = "voyagar/KURE-v3-onnx-int8@1401ac80/int8/1024";
const DEFAULT_PAD_ID: i64 = 11;

pub fn format_query(text: &str) -> String {
    format!("{QUERY_PREFIX}{text}")
}

pub fn format_document(text: &str) -> String {
    format!("{DOCUMENT_PREFIX}{text}")
}

pub fn truncate_and_normalize(row: &[f32], dim: usize) -> Result<Vec<f32>, OnnxError> {
    if row.len() < dim {
        return Err(OnnxError::Ort(format!(
            "KURE-v3 ONNX 출력 차원({})이 기대 차원({dim})보다 작습니다",
            row.len()
        )));
    }
    let slice = &row[..dim];
    let norm = slice
        .iter()
        .map(|&x| f64::from(x) * f64::from(x))
        .sum::<f64>()
        .sqrt()
        .max(1e-12);
    Ok(slice.iter().map(|&x| (f64::from(x) / norm) as f32).collect())
}

#[derive(Debug, Default, Deserialize)]
struct KureConfig {
    #[serde(default = "default_pad_id")]
    pad_token_id: i64,
}

fn default_pad_id() -> i64 {
    DEFAULT_PAD_ID
}

pub struct KureEmbedOnnx {
    session: Session,
    tokenizer: Tokenizer,
    pad_id: i64,
}

impl KureEmbedOnnx {
    pub fn load(model_dir: &Path, dylib_path: Option<&Path>) -> Result<Self, OnnxError> {
        let model_path = model_dir.join(MODEL_FILE);
        let tok_path = model_dir.join("tokenizer.json");
        let mut missing = Vec::new();
        if !model_path.is_file() {
            missing.push(MODEL_FILE.to_string());
        }
        if !tok_path.is_file() {
            missing.push("tokenizer.json".to_string());
        }
        if !missing.is_empty() {
            return Err(OnnxError::MissingFiles {
                dir: model_dir.to_path_buf(),
                files: missing,
            });
        }

        let pad_id = fs::read_to_string(model_dir.join("config.json"))
            .ok()
            .and_then(|raw| serde_json::from_str::<KureConfig>(&raw).ok())
            .map_or(DEFAULT_PAD_ID, |c| c.pad_token_id);

        let tokenizer = Tokenizer::from_file(&tok_path)
            .map_err(|e| OnnxError::Tokenizer(format!("KURE-v3 토크나이저 로드 실패: {e}")))?;

        let env = init_runtime(dylib_path)?;
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 8))
            .unwrap_or(4);
        let session = Session::builder(env)?
            .with_intra_threads(threads)?
            .commit_from_file(&model_path)?;

        Ok(Self {
            session,
            tokenizer,
            pad_id,
        })
    }

    pub fn embed(&mut self, texts: &[&str], is_query: bool) -> Result<Vec<Vec<f32>>, OnnxError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let owned: Vec<String> = texts
            .iter()
            .map(|t| {
                if is_query {
                    format_query(t)
                } else {
                    format_document(t)
                }
            })
            .collect();
        let mut order: Vec<usize> = (0..owned.len()).collect();
        order.sort_by_key(|&i| owned[i].chars().count());

        let mut out = vec![Vec::new(); owned.len()];
        for chunk in order.chunks(BATCH_SIZE) {
            let mut batch_ids = Vec::with_capacity(chunk.len());
            for &idx in chunk {
                let enc = self
                    .tokenizer
                    .encode(owned[idx].as_str(), true)
                    .map_err(|e| OnnxError::Tokenizer(format!("KURE-v3 토큰화 실패: {e}")))?;
                let mut ids: Vec<i64> = enc
                    .get_ids()
                    .iter()
                    .take(MAX_TOKENS)
                    .map(|&id| i64::from(id))
                    .collect();
                if ids.is_empty() {
                    ids.push(self.pad_id);
                }
                batch_ids.push(ids);
            }
            let rows = self.embed_ids_batch(&batch_ids)?;
            for (pos, &orig_idx) in chunk.iter().enumerate() {
                out[orig_idx] = rows[pos].clone();
            }
        }
        Ok(out)
    }

    fn embed_ids_batch(&mut self, seqs: &[Vec<i64>]) -> Result<Vec<Vec<f32>>, OnnxError> {
        let batch = seqs.len();
        let width = seqs.iter().map(Vec::len).max().unwrap_or(1);
        let mut flat_ids = vec![self.pad_id; batch * width];
        let mut flat_mask = vec![0_i64; batch * width];
        for (row, ids) in seqs.iter().enumerate() {
            let base = row * width;
            for (col, &tok) in ids.iter().enumerate() {
                flat_ids[base + col] = tok;
                flat_mask[base + col] = 1;
            }
        }

        let ids_t = TensorRef::from_array_view(([batch, width], flat_ids.as_slice()))?;
        let mask_t = TensorRef::from_array_view(([batch, width], flat_mask.as_slice()))?;
        let outputs = self.session.run(ort::inputs! {
            "input_ids" => ids_t,
            "attention_mask" => mask_t,
        })?;
        let (_, val) = outputs
            .into_iter()
            .next()
            .ok_or_else(|| OnnxError::Ort("KURE-v3 ONNX 출력 텐서가 비어 있습니다".to_string()))?;
        let (shape, data) = val.try_extract_tensor::<f32>()?;
        if shape.len() != 2 || shape[0] as usize != batch {
            return Err(OnnxError::Ort(format!(
                "예상치 못한 KURE-v3 ONNX 출력 모양: {shape:?} (batch={batch})"
            )));
        }
        let full_dim = shape[1] as usize;
        let mut out = Vec::with_capacity(batch);
        for row in 0..batch {
            let start = row * full_dim;
            let end = start + full_dim;
            out.push(truncate_and_normalize(&data[start..end], DIM)?);
        }
        Ok(out)
    }
}

/// 처음 `embed()` 호출 시에만 ONNX 세션을 여는 지연 로더.
pub struct LazyKureOnnxEmbedder {
    model_dir: PathBuf,
    dylib_path: Option<PathBuf>,
    inner: Option<KureEmbedOnnx>,
}

impl LazyKureOnnxEmbedder {
    pub fn new(model_dir: PathBuf) -> Self {
        Self {
            model_dir,
            dylib_path: None,
            inner: None,
        }
    }

    pub fn from_models_dir(models_dir: &Path) -> Self {
        Self::new(models_dir.join(MODEL_DIR))
    }

    pub fn with_dylib(mut self, dylib_path: PathBuf) -> Self {
        self.dylib_path = Some(dylib_path);
        self
    }

    pub fn model_dir(&self) -> &Path {
        &self.model_dir
    }

    pub fn model_id(&self) -> &str {
        MODEL_ID
    }

    pub fn dim(&self) -> usize {
        DIM
    }

    pub fn is_loaded(&self) -> bool {
        self.inner.is_some()
    }

    pub fn unload(&mut self) {
        self.inner = None;
    }

    pub fn embed(&mut self, texts: &[&str], is_query: bool) -> Result<Vec<Vec<f32>>, OnnxError> {
        if self.inner.is_none() {
            self.inner = Some(KureEmbedOnnx::load(
                &self.model_dir,
                self.dylib_path.as_deref(),
            )?);
        }
        self.inner.as_mut().unwrap().embed(texts, is_query)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompts_match_kure_v3_spec() {
        assert_eq!(format_query("예산 회의"), "query: 예산 회의");
        assert_eq!(format_document("내년 예산 확정"), "passage: 내년 예산 확정");
    }

    #[test]
    fn truncate_and_normalize_produces_unit_vector() {
        let mut raw = vec![0.0_f32; FULL_DIM];
        raw[0] = 3.0;
        raw[1] = 4.0;
        raw[FULL_DIM - 1] = 100.0; // Matryoshka 슬라이스 바깥 값
        let out = truncate_and_normalize(&raw, DIM).unwrap();
        assert_eq!(out.len(), DIM);
        assert!((out[0] - 0.6).abs() < 1e-6);
        assert!((out[1] - 0.8).abs() < 1e-6);
        let norm: f32 = out.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-6);
    }

    #[test]
    fn lazy_embedder_metadata_does_not_load_session() {
        let emb = LazyKureOnnxEmbedder::new(PathBuf::from("/nonexistent/kure-v3-onnx"));
        assert!(!emb.is_loaded());
        assert_eq!(emb.model_id(), MODEL_ID);
        assert_eq!(emb.dim(), DIM);
    }
}
