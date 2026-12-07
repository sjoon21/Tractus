//! 3D-Speaker CAM++ 화자 임베딩(`VoiceEmbedder` on MLX).

use super::host_tensor::{DType, HostTensor};
use super::proto::{load_onnx, OnnxGraph};
use super::runner::run_graph;
use crate::error::{MlxError, Result};
use crate::mlx::{MlxArray, Stream};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use tractus_core::fbank::{kaldi_fbank, NUM_MEL_BINS, SR as FBANK_SR};
use tractus_core::voices::{unit_vec, verify_model_file, VoiceEmbedder, VoiceError};

struct CamppInner {
    stream: Stream,
    graph: OnnxGraph,
    mlx_weights: HashMap<String, MlxArray>,
    input_name: String,
}

pub struct CamppMlxEmbedder {
    inner: Mutex<CamppInner>,
}

impl CamppMlxEmbedder {
    pub fn load(model_path: &Path) -> Result<Self> {
        let graph = load_onnx(model_path)?;
        let meta = &graph.meta;
        if meta.get("feature_normalize_type").map(String::as_str) != Some("global-mean")
            || meta.get("normalize_samples").map(String::as_str).unwrap_or("1") != "1"
            || meta
                .get("sample_rate")
                .map(String::as_str)
                .unwrap_or("16000")
                .parse::<usize>()
                .ok()
                != Some(FBANK_SR)
            || graph.inputs.len() != 1
        {
            return Err(MlxError::Model(format!(
                "unsupported CAM++ metadata/inputs (meta={meta:?}, inputs={:?})",
                graph.inputs
            )));
        }

        let stream = Stream::default_gpu()?;
        let mut mlx_weights = HashMap::new();
        for (name, tensor) in &graph.weights {
            if matches!(tensor.data.dtype(), DType::F32 | DType::F64) {
                mlx_weights.insert(name.clone(), tensor.to_mlx()?);
            }
        }
        let input_name = graph.inputs[0].clone();
        Ok(Self {
            inner: Mutex::new(CamppInner {
                stream,
                graph,
                mlx_weights,
                input_name,
            }),
        })
    }

    pub fn load_from_models_dir(
        models_dir: &Path,
    ) -> std::result::Result<Option<Self>, VoiceError> {
        let Some(path) = verify_model_file(models_dir)? else {
            return Ok(None);
        };
        Self::load(&path)
            .map(Some)
            .map_err(|e| match e {
                MlxError::Model(msg) => VoiceError::InvalidModel(path, msg),
                other => VoiceError::EmbedFailed(other.to_string()),
            })
    }
}

impl VoiceEmbedder for CamppMlxEmbedder {
    fn embed(&self, pcm: &[f32]) -> std::result::Result<Vec<f32>, VoiceError> {
        let (n_frames, feats) = kaldi_fbank(pcm);
        if n_frames == 0 {
            return Err(VoiceError::ClipTooShort);
        }
        let guard = self
            .inner
            .lock()
            .map_err(|_| VoiceError::EmbedFailed("CAM++ MLX mutex poisoned".into()))?;
        let input = HostTensor::from_f32(vec![1, n_frames, NUM_MEL_BINS], feats)
            .map_err(|e| VoiceError::EmbedFailed(e.to_string()))?;
        let mut feeds = HashMap::new();
        feeds.insert(guard.input_name.as_str(), input);
        let outs = run_graph(&guard.graph, Some(&guard.mlx_weights), &feeds, &guard.stream)
            .map_err(|e| VoiceError::EmbedFailed(e.to_string()))?;
        let first = outs
            .into_iter()
            .next()
            .ok_or_else(|| VoiceError::EmbedFailed("CAM++ 출력 텐서가 없습니다".into()))?;
        Ok(unit_vec(&first.to_f32_vec()))
    }
}

