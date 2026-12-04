//! `Qwen3-ASR` (1.7B / 1.7B-ko / 0.6B 8-bit MLX) 추론 백엔드 (`qwen3_asr.py` 1:1 이식).

use crate::error::{MlxError, Result};
use crate::mlx::{clear_cache, load_safetensors_dir, slice, MlxArray, Stream};
use crate::qwen3_common::{
    merge_audio_embeds, sanitize_qwen3_weights, sample_next_token, AudioEncoder,
    AudioEncoderConfig, KvCache, LinearLayer, QuantConfig, Qwen3TextModel, Rng, TextConfig,
};
use crate::qwen3_tokenizer::load_tokenizer;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use tokenizers::Tokenizer;
use tractus_core::asr::{
    build_prompt, canonical_language, pad_short, parse_language, AsrBackend, AsrOutput,
};

const DEFAULT_AUDIO_TOKEN_ID: u32 = 151_676;
const DEFAULT_EOS_IDS: [u32; 2] = [151_645, 151_643];
const PREFILL_STEP_SIZE: i32 = 2048;

#[derive(Debug, Deserialize)]
struct RootConfig {
    #[serde(default)]
    thinker_config: Option<ThinkerConfig>,
    #[serde(default)]
    audio_config: Option<AudioEncoderConfig>,
    #[serde(default)]
    text_config: Option<TextConfig>,
    #[serde(default)]
    audio_token_id: Option<u32>,
    #[serde(default)]
    eos_token_id: Option<Value>,
    #[serde(default)]
    quantization: Option<QuantConfig>,
    #[serde(default)]
    quantization_config: Option<QuantConfig>,
}

#[derive(Debug, Deserialize)]
struct ThinkerConfig {
    audio_config: AudioEncoderConfig,
    text_config: TextConfig,
    #[serde(default)]
    audio_token_id: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
struct GenerationConfig {
    #[serde(default)]
    eos_token_id: Option<Value>,
}

fn collect_eos_from_value(val: &Value, out: &mut HashSet<u32>) {
    match val {
        Value::Number(n) => {
            if let Some(id) = n.as_u64() {
                out.insert(id as u32);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_eos_from_value(item, out);
            }
        }
        _ => {}
    }
}

pub struct Qwen3AsrMlx {
    stream: Stream,
    tokenizer: Tokenizer,
    audio_tower: AudioEncoder,
    model: Qwen3TextModel,
    lm_head: Option<LinearLayer>,
    audio_token_id: u32,
    hidden_size: i32,
    eos_ids: HashSet<u32>,
    rng: Rng,
}

impl Qwen3AsrMlx {
    pub fn load(model_dir: &Path) -> Result<Self> {
        let cfg_raw = fs::read_to_string(model_dir.join("config.json"))?;
        let root: RootConfig = serde_json::from_str(&cfg_raw)?;
        let quant = root.quantization.or(root.quantization_config);

        let (audio_cfg, text_cfg, audio_token_id) = if let Some(thinker) = root.thinker_config {
            (
                thinker.audio_config,
                thinker.text_config,
                thinker.audio_token_id.unwrap_or(DEFAULT_AUDIO_TOKEN_ID),
            )
        } else {
            let ac = root
                .audio_config
                .ok_or_else(|| MlxError::Model("config.json에 audio_config가 없습니다".into()))?;
            let tc = root
                .text_config
                .ok_or_else(|| MlxError::Model("config.json에 text_config가 없습니다".into()))?;
            (
                ac,
                tc,
                root.audio_token_id.unwrap_or(DEFAULT_AUDIO_TOKEN_ID),
            )
        };

        let tokenizer = load_tokenizer(model_dir)?;
        let mut eos_ids = HashSet::new();
        if let Some(ref v) = root.eos_token_id {
            collect_eos_from_value(v, &mut eos_ids);
        }
        let gen_cfg_path = model_dir.join("generation_config.json");
        if gen_cfg_path.is_file() {
            if let Ok(raw) = fs::read_to_string(&gen_cfg_path) {
                if let Ok(gc) = serde_json::from_str::<GenerationConfig>(&raw) {
                    if let Some(ref v) = gc.eos_token_id {
                        collect_eos_from_value(v, &mut eos_ids);
                    }
                }
            }
        }
        for special in ["<|im_end|>", "<|endoftext|>"] {
            if let Some(id) = tokenizer.token_to_id(special) {
                eos_ids.insert(id);
            }
        }
        if eos_ids.is_empty() {
            eos_ids.extend(DEFAULT_EOS_IDS);
        }

        let cpu = Stream::default_cpu()?;
        let stream = Stream::default_gpu()?;
        let raw_weights = load_safetensors_dir(model_dir, &cpu)?;
        let mut weights: HashMap<String, MlxArray> =
            sanitize_qwen3_weights(raw_weights, !text_cfg.tie_word_embeddings, &stream)?;

        let audio_tower = AudioEncoder::take(&mut weights, &audio_cfg, &stream)?;
        let model = Qwen3TextModel::take(&mut weights, &text_cfg, quant.as_ref(), &stream)?;
        let lm_head = if !text_cfg.tie_word_embeddings && weights.contains_key("lm_head.weight") {
            Some(LinearLayer::take(&mut weights, "lm_head", quant.as_ref(), &stream)?)
        } else {
            None
        };

        Ok(Self {
            stream,
            tokenizer,
            audio_tower,
            model,
            lm_head,
            audio_token_id,
            hidden_size: text_cfg.hidden_size,
            eos_ids,
            rng: Rng::from_entropy(),
        })
    }

    fn project_lm_head(&self, hidden: &MlxArray) -> Result<MlxArray> {
        if let Some(ref head) = self.lm_head {
            head.forward(hidden, &self.stream)
        } else {
            self.model.embed_tokens.as_linear(hidden, &self.stream)
        }
    }

    pub fn generate(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        hotwords: Option<&[String]>,
        max_tokens: usize,
        temperature: f32,
    ) -> Result<AsrOutput> {
        let padded = pad_short(audio);
        let ([_, n_mels, n_frames], mel_data) = tractus_core::mel::log_mel(&padded);
        if n_frames == 0 {
            return Ok(AsrOutput {
                text: String::new(),
                language: language.map(canonical_language),
                generation_tokens: 0,
            });
        }

        let out = self.generate_inner(
            &mel_data,
            n_mels,
            n_frames,
            language,
            hotwords,
            max_tokens,
            temperature,
        );
        let _ = clear_cache();
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn generate_inner(
        &mut self,
        mel_data: &[f32],
        n_mels: usize,
        n_frames: usize,
        language: Option<&str>,
        hotwords: Option<&[String]>,
        max_tokens: usize,
        temperature: f32,
    ) -> Result<AsrOutput> {
        let s = &self.stream;
        let audio_features = self.audio_tower.forward(mel_data, n_mels, n_frames, s)?;
        audio_features.eval()?;
        let n_audio = audio_features.shape().first().copied().unwrap_or(0) as usize;

        let hw_refs: Vec<&str> = hotwords
            .unwrap_or(&[])
            .iter()
            .map(String::as_str)
            .collect();
        let prompt = build_prompt(n_audio, language, &hw_refs);
        let enc = self
            .tokenizer
            .encode(prompt.as_str(), false)
            .map_err(|e| MlxError::Model(format!("프롬프트 토크나이즈 실패: {e}")))?;
        let ids: Vec<u32> = enc.get_ids().to_vec();
        let ids_i32: Vec<i32> = ids.iter().map(|&id| id as i32).collect();
        let ids_arr = MlxArray::from_i32(&ids_i32, &[1, ids_i32.len() as i32])?;

        let text_embeds = self.model.embed_tokens.forward(&ids_arr, s)?;
        let inputs_embeds =
            merge_audio_embeds(&text_embeds, &ids, self.audio_token_id, &audio_features, s)?;
        inputs_embeds.eval()?;
        drop(audio_features);
        drop(text_embeds);
        drop(ids_arr);

        if max_tokens == 0 {
            return Ok(AsrOutput {
                text: String::new(),
                language: language.map(canonical_language),
                generation_tokens: 0,
            });
        }

        let seq_len = ids.len() as i32;
        let mut cache: Vec<KvCache> = (0..self.model.num_layers())
            .map(|_| KvCache::new())
            .collect();
        let mut processed = 0_i32;
        let mut last_hidden: Option<MlxArray> = None;

        while processed < seq_len {
            let chunk_end = (processed + PREFILL_STEP_SIZE).min(seq_len);
            let chunk = slice(
                &inputs_embeds,
                &[0, processed, 0],
                &[1, chunk_end, self.hidden_size],
                &[1, 1, 1],
                s,
            )?;
            let h = self.model.forward_embeds(&chunk, Some(&mut cache), s)?;
            if chunk_end < seq_len {
                h.eval()?;
            } else {
                let len = chunk_end - processed;
                let tail = slice(
                    &h,
                    &[0, len - 1, 0],
                    &[1, len, self.hidden_size],
                    &[1, 1, 1],
                    s,
                )?;
                last_hidden = Some(tail);
            }
            processed = chunk_end;
        }
        drop(inputs_embeds);

        let logits = self.project_lm_head(last_hidden.as_ref().unwrap())?;
        drop(last_hidden);

        let mut out_ids: Vec<u32> = Vec::new();
        let mut next_tok = sample_next_token(&logits, temperature, &mut self.rng, s)?;
        drop(logits);

        while !self.eos_ids.contains(&next_tok) && out_ids.len() < max_tokens {
            out_ids.push(next_tok);
            if out_ids.len() >= max_tokens {
                break;
            }
            let tok_arr = MlxArray::from_i32(&[next_tok as i32], &[1, 1])?;
            let emb = self.model.embed_tokens.forward(&tok_arr, s)?;
            let h = self.model.forward_embeds(&emb, Some(&mut cache), s)?;
            let step_logits = self.project_lm_head(&h)?;
            next_tok = sample_next_token(&step_logits, temperature, &mut self.rng, s)?;
        }
        drop(cache);

        let generation_tokens = out_ids.len();
        let decoded = self
            .tokenizer
            .decode(&out_ids, true)
            .map_err(|e| MlxError::Model(format!("토큰 디코드 실패: {e}")))?;
        let (lang, text) = match language {
            Some(fixed) => (canonical_language(fixed), decoded),
            None => parse_language(&decoded),
        };
        Ok(AsrOutput {
            text,
            language: Some(lang),
            generation_tokens,
        })
    }
}

impl AsrBackend for Qwen3AsrMlx {
    fn generate(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        hotwords: Option<&[String]>,
        max_tokens: usize,
        temperature: f32,
    ) -> std::result::Result<AsrOutput, String> {
        Qwen3AsrMlx::generate(self, audio, language, hotwords, max_tokens, temperature)
            .map_err(|e| e.to_string())
    }
}
