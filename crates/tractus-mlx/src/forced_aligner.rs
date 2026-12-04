//! `Qwen3-ForcedAligner-0.6B-8bit` 단어 타임스탬프 정렬기 (`qwen3_forced_aligner.py` · `src/tractus/align.py` 1:1 이식).

use crate::error::{MlxError, Result};
use crate::mlx::{argmax_axis, clear_cache, load_safetensors_dir, MlxArray, Stream};
use crate::qwen3_common::{
    merge_audio_embeds, sanitize_qwen3_weights, AudioEncoder, AudioEncoderConfig, LinearLayer,
    QuantConfig, Qwen3TextModel, TextConfig,
};
use crate::qwen3_tokenizer::load_tokenizer;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use tokenizers::Tokenizer;
use tractus_core::align::{
    fix_timestamp, postprocess_aligned_words, tokenize, Word, WordAligner, MAX_SLICE_S, SR,
};

pub const MODEL_REPO: &str = "mlx-community/Qwen3-ForcedAligner-0.6B-8bit";
pub const MODEL_DIR: &str = tractus_core::align::MODEL_DIR;
const DEFAULT_AUDIO_TOKEN_ID: u32 = 151_676;
const DEFAULT_TIMESTAMP_TOKEN_ID: u32 = 151_705;
const DEFAULT_TIMESTAMP_SEGMENT_MS: f64 = 80.0;

#[derive(Debug, Deserialize)]
struct AlignerRootConfig {
    #[serde(default)]
    thinker_config: Option<AlignerThinkerConfig>,
    #[serde(default)]
    audio_config: Option<AudioEncoderConfig>,
    #[serde(default)]
    text_config: Option<TextConfig>,
    #[serde(default)]
    audio_token_id: Option<u32>,
    #[serde(default)]
    timestamp_token_id: Option<u32>,
    #[serde(default)]
    timestamp_segment_time: Option<f64>,
    #[serde(default)]
    quantization: Option<QuantConfig>,
    #[serde(default)]
    quantization_config: Option<QuantConfig>,
}

#[derive(Debug, Deserialize)]
struct AlignerThinkerConfig {
    audio_config: AudioEncoderConfig,
    text_config: TextConfig,
    #[serde(default)]
    audio_token_id: Option<u32>,
    #[serde(default)]
    timestamp_token_id: Option<u32>,
    #[serde(default)]
    timestamp_segment_time: Option<f64>,
}

pub struct ForcedAlignerMlx {
    stream: Stream,
    tokenizer: Tokenizer,
    audio_tower: AudioEncoder,
    model: Qwen3TextModel,
    lm_head: LinearLayer,
    audio_token_id: u32,
    timestamp_token_id: u32,
    timestamp_segment_time: f64,
}

impl ForcedAlignerMlx {
    pub fn load(model_dir: &Path) -> Result<Self> {
        let cfg_raw = fs::read_to_string(model_dir.join("config.json"))?;
        let root: AlignerRootConfig = serde_json::from_str(&cfg_raw)?;
        let quant = root.quantization.or(root.quantization_config);

        let (audio_cfg, text_cfg, audio_token_id, timestamp_token_id, timestamp_segment_time) =
            if let Some(thinker) = root.thinker_config {
                (
                    thinker.audio_config,
                    thinker.text_config,
                    thinker.audio_token_id.unwrap_or(DEFAULT_AUDIO_TOKEN_ID),
                    thinker
                        .timestamp_token_id
                        .unwrap_or(DEFAULT_TIMESTAMP_TOKEN_ID),
                    thinker
                        .timestamp_segment_time
                        .unwrap_or(DEFAULT_TIMESTAMP_SEGMENT_MS),
                )
            } else {
                let ac = root.audio_config.ok_or_else(|| {
                    MlxError::Model("ForcedAligner config에 audio_config가 없습니다".into())
                })?;
                let tc = root.text_config.ok_or_else(|| {
                    MlxError::Model("ForcedAligner config에 text_config가 없습니다".into())
                })?;
                (
                    ac,
                    tc,
                    root.audio_token_id.unwrap_or(DEFAULT_AUDIO_TOKEN_ID),
                    root.timestamp_token_id.unwrap_or(DEFAULT_TIMESTAMP_TOKEN_ID),
                    root.timestamp_segment_time
                        .unwrap_or(DEFAULT_TIMESTAMP_SEGMENT_MS),
                )
            };

        let tokenizer = load_tokenizer(model_dir)?;
        let cpu = Stream::default_cpu()?;
        let stream = Stream::default_gpu()?;
        let raw_weights = load_safetensors_dir(model_dir, &cpu)?;
        let mut weights: HashMap<String, MlxArray> =
            sanitize_qwen3_weights(raw_weights, true, &stream)?;

        let audio_tower = AudioEncoder::take(&mut weights, &audio_cfg, &stream)?;
        let model = Qwen3TextModel::take(&mut weights, &text_cfg, quant.as_ref(), &stream)?;
        let lm_head = LinearLayer::take(&mut weights, "lm_head", quant.as_ref(), &stream)?;

        Ok(Self {
            stream,
            tokenizer,
            audio_tower,
            model,
            lm_head,
            audio_token_id,
            timestamp_token_id,
            timestamp_segment_time,
        })
    }

    pub fn load_optional(models_dir: &Path) -> Result<Option<Self>> {
        let dir = models_dir.join(MODEL_DIR);
        if !dir.join("model.safetensors").is_file() || !dir.join("config.json").is_file() {
            return Ok(None);
        }
        Self::load(&dir).map(Some)
    }

    /// 16 kHz PCM 슬라이스와 텍스트를 정렬해 슬라이스 기준 상대 시각의 단어 목록을 반환한다 (`align.py::Aligner.align` 1:1).
    pub fn align(&mut self, pcm: &[f32], text: &str) -> Result<Option<Vec<Word>>> {
        let word_list = tokenize(text);
        if word_list.is_empty() || (pcm.len() as f64) > MAX_SLICE_S * (SR as f64) {
            return Ok(None);
        }
        let ([_, n_mels, n_frames], mel_data) = tractus_core::mel::log_mel(pcm);
        if n_frames == 0 {
            return Ok(None);
        }

        let res = self.align_inner(pcm.len(), &mel_data, n_mels, n_frames, text, &word_list);
        let _ = clear_cache();
        res
    }

    fn align_inner(
        &mut self,
        pcm_len: usize,
        mel_data: &[f32],
        n_mels: usize,
        n_frames: usize,
        text: &str,
        word_list: &[String],
    ) -> Result<Option<Vec<Word>>> {
        let s = &self.stream;
        let audio_features = self.audio_tower.forward(mel_data, n_mels, n_frames, s)?;
        audio_features.eval()?;
        let n_audio = audio_features.shape().first().copied().unwrap_or(0) as usize;
        if n_audio == 0 {
            return Ok(None);
        }

        let pads = "<|audio_pad|>".repeat(n_audio);
        let body = word_list.join("<timestamp><timestamp>");
        let prompt = format!("<|audio_start|>{pads}<|audio_end|>{body}<timestamp><timestamp>");
        let enc = self
            .tokenizer
            .encode(prompt.as_str(), false)
            .map_err(|e| MlxError::Model(format!("정렬 프롬프트 토크나이즈 실패: {e}")))?;
        let ids = enc.get_ids();
        let ids_i32: Vec<i32> = ids.iter().map(|&id| id as i32).collect();
        let ids_arr = MlxArray::from_i32(&ids_i32, &[1, ids_i32.len() as i32])?;

        let text_embeds = self.model.embed_tokens.forward(&ids_arr, s)?;
        let inputs_embeds =
            merge_audio_embeds(&text_embeds, ids, self.audio_token_id, &audio_features, s)?;
        let hidden = self.model.forward_embeds(&inputs_embeds, None, s)?;
        let logits = self.lm_head.forward(&hidden, s)?;
        let pred = argmax_axis(&logits, -1, false, s)?;
        let pred_ids = pred.to_vec_i32(s)?;

        if pred_ids.len() != ids.len() {
            return Ok(None);
        }

        let raw_ms: Vec<i64> = ids
            .iter()
            .zip(pred_ids.iter())
            .filter_map(|(&in_id, &out_id)| {
                (in_id == self.timestamp_token_id)
                    .then_some(((out_id.max(0) as f64) * self.timestamp_segment_time).round() as i64)
            })
            .collect();
        if raw_ms.len() != word_list.len() * 2 {
            return Ok(None);
        }

        let fixed = fix_timestamp(&raw_ms);
        let round3 = |ms: i64| (((ms as f64) / 1000.0) * 1000.0).round_ties_even() / 1000.0;
        let spans: Vec<(f64, f64)> = (0..word_list.len())
            .map(|i| (round3(fixed[i * 2]), round3(fixed[i * 2 + 1])))
            .collect();
        let dur = (pcm_len as f64) / (SR as f64);
        Ok(postprocess_aligned_words(text, dur, &spans))
    }
}

impl WordAligner for ForcedAlignerMlx {
    fn align(&mut self, pcm: &[f32], text: &str) -> std::result::Result<Option<Vec<Word>>, String> {
        ForcedAlignerMlx::align(self, pcm, text).map_err(|e| e.to_string())
    }
}
