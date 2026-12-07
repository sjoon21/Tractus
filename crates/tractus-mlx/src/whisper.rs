//! `Whisper` (BuzzASR / standard MLX Whisper) 추론 백엔드 (`mlx_audio/stt/models/whisper/{whisper.py,decoding.py}` 이식).

use crate::error::{MlxError, Result};
use crate::mlx::{
    add, clear_cache, conv1d, gelu, layer_norm, load_safetensors_dir, reshape, sdpa, slice,
    softmax_axis, transpose_axes, MlxArray, MlxDtype, Stream,
};
use crate::qwen3_common::{build_sinusoids, EmbeddingLayer, KvCache, LinearLayer, QuantConfig, Rng};
use crate::qwen3_tokenizer::load_tokenizer;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use tokenizers::Tokenizer;
use tractus_core::asr::{AsrBackend, AsrOutput};
use tractus_core::mel::{log_mel_whisper, pad_or_trim_mel_frames, N_FRAMES_30S, N_SAMPLES_30S};

const TEMPERATURES: [f32; 6] = [0.0, 0.2, 0.4, 0.6, 0.8, 1.0];
const COMPRESSION_RATIO_THRESHOLD: f64 = 2.4;
const LOGPROB_THRESHOLD: f64 = -1.0;
const NO_SPEECH_THRESHOLD: f64 = 0.6;
const CHUNK_LENGTH_S: f64 = 30.0;

pub const WHISPER_LANGUAGES: &[(&str, &str)] = &[
    ("en", "english"),
    ("zh", "chinese"),
    ("de", "german"),
    ("es", "spanish"),
    ("ru", "russian"),
    ("ko", "korean"),
    ("fr", "french"),
    ("ja", "japanese"),
    ("pt", "portuguese"),
    ("tr", "turkish"),
    ("pl", "polish"),
    ("ca", "catalan"),
    ("nl", "dutch"),
    ("ar", "arabic"),
    ("sv", "swedish"),
    ("it", "italian"),
    ("id", "indonesian"),
    ("hi", "hindi"),
    ("fi", "finnish"),
    ("vi", "vietnamese"),
    ("he", "hebrew"),
    ("uk", "ukrainian"),
    ("el", "greek"),
    ("ms", "malay"),
    ("cs", "czech"),
    ("ro", "romanian"),
    ("da", "danish"),
    ("hu", "hungarian"),
    ("ta", "tamil"),
    ("no", "norwegian"),
    ("th", "thai"),
    ("ur", "urdu"),
    ("hr", "croatian"),
    ("bg", "bulgarian"),
    ("lt", "lithuanian"),
    ("la", "latin"),
    ("mi", "maori"),
    ("ml", "malayalam"),
    ("cy", "welsh"),
    ("sk", "slovak"),
    ("te", "telugu"),
    ("fa", "persian"),
    ("lv", "latvian"),
    ("bn", "bengali"),
    ("sr", "serbian"),
    ("az", "azerbaijani"),
    ("sl", "slovenian"),
    ("kn", "kannada"),
    ("et", "estonian"),
    ("mk", "macedonian"),
    ("br", "breton"),
    ("eu", "basque"),
    ("is", "icelandic"),
    ("hy", "armenian"),
    ("ne", "nepali"),
    ("mn", "mongolian"),
    ("bs", "bosnian"),
    ("kk", "kazakh"),
    ("sq", "albanian"),
    ("sw", "swahili"),
    ("gl", "galician"),
    ("mr", "marathi"),
    ("pa", "punjabi"),
    ("si", "sinhala"),
    ("km", "khmer"),
    ("sn", "shona"),
    ("yo", "yoruba"),
    ("so", "somali"),
    ("af", "afrikaans"),
    ("oc", "occitan"),
    ("ka", "georgian"),
    ("be", "belarusian"),
    ("tg", "tajik"),
    ("sd", "sindhi"),
    ("gu", "gujarati"),
    ("am", "amharic"),
    ("yi", "yiddish"),
    ("lo", "lao"),
    ("uz", "uzbek"),
    ("fo", "faroese"),
    ("ht", "haitian creole"),
    ("ps", "pashto"),
    ("tk", "turkmen"),
    ("nn", "nynorsk"),
    ("mt", "maltese"),
    ("sa", "sanskrit"),
    ("lb", "luxembourgish"),
    ("my", "myanmar"),
    ("bo", "tibetan"),
    ("tl", "tagalog"),
    ("mg", "malagasy"),
    ("as", "assamese"),
    ("tt", "tatar"),
    ("haw", "hawaiian"),
    ("ln", "lingala"),
    ("ha", "hausa"),
    ("ba", "bashkir"),
    ("jw", "javanese"),
    ("su", "sundanese"),
    ("yue", "cantonese"),
];

pub fn normalize_language_code(lang: &str) -> String {
    let low = lang.trim().to_ascii_lowercase();
    if WHISPER_LANGUAGES.iter().any(|&(c, _)| c == low) {
        return low;
    }
    if let Some(&(code, _)) = WHISPER_LANGUAGES.iter().find(|&&(_, name)| name == low) {
        return code.to_string();
    }
    match low.as_str() {
        "burmese" => "my".to_string(),
        "valencian" => "ca".to_string(),
        "flemish" => "nl".to_string(),
        "haitian" => "ht".to_string(),
        "letzeburgesch" => "lb".to_string(),
        "pushto" => "ps".to_string(),
        "panjabi" => "pa".to_string(),
        "moldavian" | "moldovan" => "ro".to_string(),
        "sinhalese" => "si".to_string(),
        "castilian" => "es".to_string(),
        "mandarin" => "zh".to_string(),
        _ => low,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelDimensions {
    pub n_mels: usize,
    pub n_audio_ctx: usize,
    pub n_audio_state: i32,
    pub n_audio_head: i32,
    pub n_audio_layer: usize,
    pub n_vocab: usize,
    pub n_text_ctx: usize,
    pub n_text_state: i32,
    pub n_text_head: i32,
    pub n_text_layer: usize,
}

#[derive(Debug, Deserialize)]
struct WhisperConfigRaw {
    // MLX format
    n_mels: Option<usize>,
    n_audio_ctx: Option<usize>,
    n_audio_state: Option<i32>,
    n_audio_head: Option<i32>,
    n_audio_layer: Option<usize>,
    n_vocab: Option<usize>,
    n_text_ctx: Option<usize>,
    n_text_state: Option<i32>,
    n_text_head: Option<i32>,
    n_text_layer: Option<usize>,
    // HuggingFace transformers format
    d_model: Option<i32>,
    num_mel_bins: Option<usize>,
    max_source_positions: Option<usize>,
    encoder_attention_heads: Option<i32>,
    encoder_layers: Option<usize>,
    vocab_size: Option<usize>,
    max_target_positions: Option<usize>,
    decoder_attention_heads: Option<i32>,
    decoder_layers: Option<usize>,
    // Quantization
    quantization: Option<QuantConfig>,
    quantization_config: Option<QuantConfig>,
}

impl ModelDimensions {
    pub fn parse(raw_json: &str) -> Result<(Self, Option<QuantConfig>)> {
        let cfg: WhisperConfigRaw = serde_json::from_str(raw_json)?;
        let quant = cfg.quantization.or(cfg.quantization_config);
        let dims = if cfg.d_model.is_some() || cfg.encoder_layers.is_some() {
            let d = cfg.d_model.unwrap_or(1280);
            Self {
                n_mels: cfg.num_mel_bins.unwrap_or(128),
                n_audio_ctx: cfg.max_source_positions.unwrap_or(1500),
                n_audio_state: d,
                n_audio_head: cfg.encoder_attention_heads.unwrap_or(20),
                n_audio_layer: cfg.encoder_layers.unwrap_or(32),
                n_vocab: cfg.vocab_size.unwrap_or(51866),
                n_text_ctx: cfg.max_target_positions.unwrap_or(448),
                n_text_state: d,
                n_text_head: cfg.decoder_attention_heads.unwrap_or(20),
                n_text_layer: cfg.decoder_layers.unwrap_or(32),
            }
        } else {
            Self {
                n_mels: cfg
                    .n_mels
                    .ok_or_else(|| MlxError::Model("Whisper config n_mels 누락".into()))?,
                n_audio_ctx: cfg
                    .n_audio_ctx
                    .ok_or_else(|| MlxError::Model("Whisper config n_audio_ctx 누락".into()))?,
                n_audio_state: cfg
                    .n_audio_state
                    .ok_or_else(|| MlxError::Model("Whisper config n_audio_state 누락".into()))?,
                n_audio_head: cfg
                    .n_audio_head
                    .ok_or_else(|| MlxError::Model("Whisper config n_audio_head 누락".into()))?,
                n_audio_layer: cfg
                    .n_audio_layer
                    .ok_or_else(|| MlxError::Model("Whisper config n_audio_layer 누락".into()))?,
                n_vocab: cfg
                    .n_vocab
                    .ok_or_else(|| MlxError::Model("Whisper config n_vocab 누락".into()))?,
                n_text_ctx: cfg
                    .n_text_ctx
                    .ok_or_else(|| MlxError::Model("Whisper config n_text_ctx 누락".into()))?,
                n_text_state: cfg
                    .n_text_state
                    .ok_or_else(|| MlxError::Model("Whisper config n_text_state 누락".into()))?,
                n_text_head: cfg
                    .n_text_head
                    .ok_or_else(|| MlxError::Model("Whisper config n_text_head 누락".into()))?,
                n_text_layer: cfg
                    .n_text_layer
                    .ok_or_else(|| MlxError::Model("Whisper config n_text_layer 누락".into()))?,
            }
        };
        Ok((dims, quant))
    }

    pub fn is_multilingual(&self) -> bool {
        self.n_vocab >= 51_865
    }

    pub fn num_languages(&self) -> usize {
        if self.n_vocab >= 51_765 + usize::from(self.is_multilingual()) {
            self.n_vocab - 51_765 - usize::from(self.is_multilingual())
        } else {
            99
        }
    }
}

pub fn sanitize_whisper_weights(
    weights: HashMap<String, MlxArray>,
    s: &Stream,
) -> Result<HashMap<String, MlxArray>> {
    let is_hf = weights.keys().any(|k| k.starts_with("model."));
    if !is_hf {
        return Ok(weights);
    }

    const KEY_MAP: &[(&str, Option<&str>)] = &[
        ("encoder.embed_positions.weight", None),
        ("decoder.embed_positions.weight", Some("decoder.positional_embedding")),
        ("encoder.layer_norm.", Some("encoder.ln_post.")),
        ("decoder.layer_norm.", Some("decoder.ln.")),
        ("encoder.layers.", Some("encoder.blocks.")),
        ("decoder.layers.", Some("decoder.blocks.")),
        (".self_attn_layer_norm.", Some(".attn_ln.")),
        (".final_layer_norm.", Some(".mlp_ln.")),
        (".encoder_attn_layer_norm.", Some(".cross_attn_ln.")),
        (".fc1.", Some(".mlp1.")),
        (".fc2.", Some(".mlp2.")),
        (".self_attn.q_proj.", Some(".attn.query.")),
        (".self_attn.k_proj.", Some(".attn.key.")),
        (".self_attn.v_proj.", Some(".attn.value.")),
        (".self_attn.out_proj.", Some(".attn.out.")),
        (".encoder_attn.q_proj.", Some(".cross_attn.query.")),
        (".encoder_attn.k_proj.", Some(".cross_attn.key.")),
        (".encoder_attn.v_proj.", Some(".cross_attn.value.")),
        (".encoder_attn.out_proj.", Some(".cross_attn.out.")),
        ("decoder.embed_tokens.", Some("decoder.token_embedding.")),
    ];

    let mut out = HashMap::with_capacity(weights.len());
    for (raw_k, mut v) in weights {
        let mut k = raw_k.strip_prefix("model.").unwrap_or(&raw_k).to_string();
        let mut skip = false;
        for &(old, new_opt) in KEY_MAP {
            if k.contains(old) {
                match new_opt {
                    None => {
                        skip = true;
                        break;
                    }
                    Some(new) => {
                        k = k.replace(old, new);
                    }
                }
            }
        }
        if skip {
            continue;
        }
        if (k.contains("conv1.weight") || k.contains("conv2.weight")) && v.ndim() == 3 {
            v = transpose_axes(&v, &[0, 2, 1], s)?;
            v.eval()?;
        }
        out.insert(k, v);
    }
    Ok(out)
}

struct Conv1dBias {
    weight: MlxArray,
    bias: Option<MlxArray>,
    stride: i32,
    padding: i32,
    dtype: MlxDtype,
}

impl Conv1dBias {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        stride: i32,
        padding: i32,
    ) -> Result<Self> {
        let weight = weights
            .remove(&format!("{prefix}.weight"))
            .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.weight")))?;
        let bias = weights.remove(&format!("{prefix}.bias"));
        let dtype = weight.dtype();
        Ok(Self {
            weight,
            bias,
            stride,
            padding,
            dtype,
        })
    }

    fn forward(&self, x: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let x_in = if x.dtype() == self.dtype {
            x.clone()
        } else {
            x.astype(self.dtype, s)?
        };
        let mut y = conv1d(&x_in, &self.weight, self.stride, self.padding, 1, 1, s)?;
        if let Some(ref b) = self.bias {
            let b_cast = if b.dtype() == y.dtype() {
                b.clone()
            } else {
                b.astype(y.dtype(), s)?
            };
            y = add(&y, &b_cast, s)?;
        }
        Ok(y)
    }
}

struct WhisperMha {
    query: LinearLayer,
    key: LinearLayer,
    value: LinearLayer,
    out: LinearLayer,
    n_head: i32,
    head_dim: i32,
    scale: f32,
}

impl WhisperMha {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        n_state: i32,
        n_head: i32,
        q: Option<&QuantConfig>,
        s: &Stream,
    ) -> Result<Self> {
        let head_dim = n_state / n_head;
        Ok(Self {
            query: LinearLayer::take(weights, &format!("{prefix}.query"), q, s)?,
            key: LinearLayer::take(weights, &format!("{prefix}.key"), q, s)?,
            value: LinearLayer::take(weights, &format!("{prefix}.value"), q, s)?,
            out: LinearLayer::take(weights, &format!("{prefix}.out"), q, s)?,
            n_head,
            head_dim,
            scale: (head_dim as f32).powf(-0.5),
        })
    }

    fn forward_self(
        &self,
        x: &MlxArray,
        causal: bool,
        kv_cache: Option<&mut KvCache>,
        s: &Stream,
    ) -> Result<MlxArray> {
        let sh = x.shape();
        let b = sh[0];
        let l = sh[1];
        let q = transpose_axes(
            &reshape(&self.query.forward(x, s)?, &[b, l, self.n_head, self.head_dim], s)?,
            &[0, 2, 1, 3],
            s,
        )?;
        let k = transpose_axes(
            &reshape(&self.key.forward(x, s)?, &[b, l, self.n_head, self.head_dim], s)?,
            &[0, 2, 1, 3],
            s,
        )?;
        let v = transpose_axes(
            &reshape(&self.value.forward(x, s)?, &[b, l, self.n_head, self.head_dim], s)?,
            &[0, 2, 1, 3],
            s,
        )?;
        let (k, v) = if let Some(cache) = kv_cache {
            cache.update_and_fetch(&k, &v, s)?
        } else {
            (k, v)
        };
        let attn = sdpa(&q, &k, &v, self.scale, causal, s)?;
        let attn = transpose_axes(&attn, &[0, 2, 1, 3], s)?;
        let attn = reshape(&attn, &[b, l, self.n_head * self.head_dim], s)?;
        self.out.forward(&attn, s)
    }

    fn forward_cross(
        &self,
        x: &MlxArray,
        xa: &MlxArray,
        cross_kv: &mut Option<(MlxArray, MlxArray)>,
        s: &Stream,
    ) -> Result<MlxArray> {
        let sh = x.shape();
        let b = sh[0];
        let l = sh[1];
        let q = transpose_axes(
            &reshape(&self.query.forward(x, s)?, &[b, l, self.n_head, self.head_dim], s)?,
            &[0, 2, 1, 3],
            s,
        )?;
        if cross_kv.is_none() {
            let xash = xa.shape();
            let la = xash[1];
            let k = transpose_axes(
                &reshape(&self.key.forward(xa, s)?, &[xash[0], la, self.n_head, self.head_dim], s)?,
                &[0, 2, 1, 3],
                s,
            )?;
            let v = transpose_axes(
                &reshape(
                    &self.value.forward(xa, s)?,
                    &[xash[0], la, self.n_head, self.head_dim],
                    s,
                )?,
                &[0, 2, 1, 3],
                s,
            )?;
            *cross_kv = Some((k, v));
        }
        let (k, v) = cross_kv.as_ref().unwrap();
        let attn = sdpa(&q, k, v, self.scale, false, s)?;
        let attn = transpose_axes(&attn, &[0, 2, 1, 3], s)?;
        let attn = reshape(&attn, &[b, l, self.n_head * self.head_dim], s)?;
        self.out.forward(&attn, s)
    }
}

struct ResidualAttentionBlock {
    attn: WhisperMha,
    attn_ln_w: MlxArray,
    attn_ln_b: MlxArray,
    cross_attn: Option<WhisperMha>,
    cross_attn_ln_w: Option<MlxArray>,
    cross_attn_ln_b: Option<MlxArray>,
    mlp1: LinearLayer,
    mlp2: LinearLayer,
    mlp_ln_w: MlxArray,
    mlp_ln_b: MlxArray,
}

impl ResidualAttentionBlock {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        n_state: i32,
        n_head: i32,
        cross_attention: bool,
        q: Option<&QuantConfig>,
        s: &Stream,
    ) -> Result<Self> {
        let (cross_attn, cross_attn_ln_w, cross_attn_ln_b) = if cross_attention {
            (
                Some(WhisperMha::take(
                    weights,
                    &format!("{prefix}.cross_attn"),
                    n_state,
                    n_head,
                    q,
                    s,
                )?),
                Some(
                    weights
                        .remove(&format!("{prefix}.cross_attn_ln.weight"))
                        .ok_or_else(|| {
                            MlxError::Model(format!("가중치 누락: {prefix}.cross_attn_ln.weight"))
                        })?,
                ),
                Some(
                    weights
                        .remove(&format!("{prefix}.cross_attn_ln.bias"))
                        .ok_or_else(|| {
                            MlxError::Model(format!("가중치 누락: {prefix}.cross_attn_ln.bias"))
                        })?,
                ),
            )
        } else {
            (None, None, None)
        };

        Ok(Self {
            attn: WhisperMha::take(weights, &format!("{prefix}.attn"), n_state, n_head, q, s)?,
            attn_ln_w: weights
                .remove(&format!("{prefix}.attn_ln.weight"))
                .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.attn_ln.weight")))?,
            attn_ln_b: weights
                .remove(&format!("{prefix}.attn_ln.bias"))
                .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.attn_ln.bias")))?,
            cross_attn,
            cross_attn_ln_w,
            cross_attn_ln_b,
            mlp1: LinearLayer::take(weights, &format!("{prefix}.mlp1"), q, s)?,
            mlp2: LinearLayer::take(weights, &format!("{prefix}.mlp2"), q, s)?,
            mlp_ln_w: weights
                .remove(&format!("{prefix}.mlp_ln.weight"))
                .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.mlp_ln.weight")))?,
            mlp_ln_b: weights
                .remove(&format!("{prefix}.mlp_ln.bias"))
                .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.mlp_ln.bias")))?,
        })
    }

    fn forward_encoder(&self, x: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let h = layer_norm(x, Some(&self.attn_ln_w), Some(&self.attn_ln_b), 1e-5, s)?;
        let a = self.attn.forward_self(&h, false, None, s)?;
        let x = add(x, &a, s)?;

        let mh = layer_norm(&x, Some(&self.mlp_ln_w), Some(&self.mlp_ln_b), 1e-5, s)?;
        let m = self.mlp2.forward(&gelu(&self.mlp1.forward(&mh, s)?, s)?, s)?;
        add(&x, &m, s)
    }

    fn forward_decoder(
        &self,
        x: &MlxArray,
        xa: &MlxArray,
        self_kv: &mut KvCache,
        cross_kv: &mut Option<(MlxArray, MlxArray)>,
        s: &Stream,
    ) -> Result<MlxArray> {
        let causal = x.shape()[1] > 1;
        let h = layer_norm(x, Some(&self.attn_ln_w), Some(&self.attn_ln_b), 1e-5, s)?;
        let a = self.attn.forward_self(&h, causal, Some(self_kv), s)?;
        let mut x = add(x, &a, s)?;

        if let Some(ref cross) = self.cross_attn {
            let ch = layer_norm(
                &x,
                self.cross_attn_ln_w.as_ref(),
                self.cross_attn_ln_b.as_ref(),
                1e-5,
                s,
            )?;
            let ca = cross.forward_cross(&ch, xa, cross_kv, s)?;
            x = add(&x, &ca, s)?;
        }

        let mh = layer_norm(&x, Some(&self.mlp_ln_w), Some(&self.mlp_ln_b), 1e-5, s)?;
        let m = self.mlp2.forward(&gelu(&self.mlp1.forward(&mh, s)?, s)?, s)?;
        add(&x, &m, s)
    }
}

struct WhisperEncoder {
    conv1: Conv1dBias,
    conv2: Conv1dBias,
    pos_emb: MlxArray,
    blocks: Vec<ResidualAttentionBlock>,
    ln_post_w: MlxArray,
    ln_post_b: MlxArray,
}

impl WhisperEncoder {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        dims: &ModelDimensions,
        q: Option<&QuantConfig>,
        model_dtype: MlxDtype,
        s: &Stream,
    ) -> Result<Self> {
        let conv1 = Conv1dBias::take(weights, "encoder.conv1", 1, 1)?;
        let conv2 = Conv1dBias::take(weights, "encoder.conv2", 2, 1)?;
        let pos_f32 = build_sinusoids(dims.n_audio_ctx as i32, dims.n_audio_state, 10000.0, s)?;
        let pos_emb = if pos_f32.dtype() == model_dtype {
            pos_f32
        } else {
            let p = pos_f32.astype(model_dtype, s)?;
            p.eval()?;
            p
        };
        let mut blocks = Vec::with_capacity(dims.n_audio_layer);
        for i in 0..dims.n_audio_layer {
            blocks.push(ResidualAttentionBlock::take(
                weights,
                &format!("encoder.blocks.{i}"),
                dims.n_audio_state,
                dims.n_audio_head,
                false,
                q,
                s,
            )?);
        }
        let ln_post_w = weights
            .remove("encoder.ln_post.weight")
            .ok_or_else(|| MlxError::Model("가중치 누락: encoder.ln_post.weight".into()))?;
        let ln_post_b = weights
            .remove("encoder.ln_post.bias")
            .ok_or_else(|| MlxError::Model("가중치 누락: encoder.ln_post.bias".into()))?;
        Ok(Self {
            conv1,
            conv2,
            pos_emb,
            blocks,
            ln_post_w,
            ln_post_b,
        })
    }

    fn forward(&self, mel_b_l_c: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let mut x = gelu(&self.conv1.forward(mel_b_l_c, s)?, s)?;
        x = gelu(&self.conv2.forward(&x, s)?, s)?;
        let len = x.shape()[1];
        let pos_slice = slice(&self.pos_emb, &[0, 0], &[len, self.pos_emb.shape()[1]], &[1, 1], s)?;
        x = add(&x, &pos_slice, s)?;
        for b in &self.blocks {
            x = b.forward_encoder(&x, s)?;
        }
        layer_norm(&x, Some(&self.ln_post_w), Some(&self.ln_post_b), 1e-5, s)
    }
}

struct WhisperDecoder {
    token_embedding: EmbeddingLayer,
    positional_embedding: MlxArray,
    blocks: Vec<ResidualAttentionBlock>,
    ln_w: MlxArray,
    ln_b: MlxArray,
    n_text_state: i32,
}

impl WhisperDecoder {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        dims: &ModelDimensions,
        q: Option<&QuantConfig>,
        s: &Stream,
    ) -> Result<Self> {
        let token_embedding =
            EmbeddingLayer::take(weights, "decoder.token_embedding", q, s)?;
        let positional_embedding = weights
            .remove("decoder.positional_embedding")
            .ok_or_else(|| MlxError::Model("가중치 누락: decoder.positional_embedding".into()))?;
        let mut blocks = Vec::with_capacity(dims.n_text_layer);
        for i in 0..dims.n_text_layer {
            blocks.push(ResidualAttentionBlock::take(
                weights,
                &format!("decoder.blocks.{i}"),
                dims.n_text_state,
                dims.n_text_head,
                true,
                q,
                s,
            )?);
        }
        let ln_w = weights
            .remove("decoder.ln.weight")
            .ok_or_else(|| MlxError::Model("가중치 누락: decoder.ln.weight".into()))?;
        let ln_b = weights
            .remove("decoder.ln.bias")
            .ok_or_else(|| MlxError::Model("가중치 누락: decoder.ln.bias".into()))?;
        Ok(Self {
            token_embedding,
            positional_embedding,
            blocks,
            ln_w,
            ln_b,
            n_text_state: dims.n_text_state,
        })
    }

    fn forward(
        &self,
        tokens: &MlxArray,
        xa: &MlxArray,
        self_kv: &mut [KvCache],
        cross_kv: &mut [Option<(MlxArray, MlxArray)>],
        s: &Stream,
    ) -> Result<MlxArray> {
        let seq_len = tokens.shape()[1];
        let offset = self_kv.first().map_or(0, |c| c.offset);
        let tok_emb = self.token_embedding.forward(tokens, s)?;
        let pos_slice = slice(
            &self.positional_embedding,
            &[offset, 0],
            &[offset + seq_len, self.n_text_state],
            &[1, 1],
            s,
        )?;
        let mut x = add(&tok_emb, &pos_slice, s)?;
        for (i, b) in self.blocks.iter().enumerate() {
            x = b.forward_decoder(&x, xa, &mut self_kv[i], &mut cross_kv[i], s)?;
        }
        let x = layer_norm(&x, Some(&self.ln_w), Some(&self.ln_b), 1e-5, s)?;
        self.token_embedding.as_linear(&x, s)
    }
}

struct WhisperTokens {
    eot: u32,
    sot: u32,
    sot_lm: Option<u32>,
    sot_prev: Option<u32>,
    transcribe: u32,
    translate: u32,
    no_timestamps: u32,
    no_speech: Option<u32>,
    timestamp_begin: u32,
    non_speech_tokens: Vec<u32>,
    blank_tokens: Vec<u32>,
    lang_tokens: Vec<(String, u32)>,
    lang_map: HashMap<String, u32>,
}

impl WhisperTokens {
    fn from_tokenizer(tok: &Tokenizer, num_languages: usize, vocab_size: usize) -> Result<Self> {
        let req = |name: &str| -> Result<u32> {
            tok.token_to_id(name)
                .ok_or_else(|| MlxError::Model(format!("Whisper 특수 토큰 누락: {name}")))
        };
        let sot = req("<|startoftranscript|>")?;
        let eot = req("<|endoftext|>")?;
        let transcribe = req("<|transcribe|>")?;
        let translate = req("<|translate|>")?;
        let no_timestamps = req("<|notimestamps|>")?;
        let timestamp_begin = req("<|0.00|>")?;
        let sot_lm = tok.token_to_id("<|startoflm|>");
        let sot_prev = tok.token_to_id("<|startofprev|>");
        let no_speech = tok.token_to_id("<|nospeech|>");

        let mut lang_tokens = Vec::new();
        let mut lang_map = HashMap::new();
        for &(code, _) in WHISPER_LANGUAGES.iter().take(num_languages) {
            let tag = format!("<|{code}|>");
            if let Some(id) = tok.token_to_id(&tag) {
                lang_tokens.push((code.to_string(), id));
                lang_map.insert(code.to_string(), id);
            }
        }

        let mut non_speech_set = HashSet::new();
        if let Ok(enc) = tok.encode(" -", false) {
            if let Some(&id) = enc.get_ids().first() {
                non_speech_set.insert(id);
            }
        }
        if let Ok(enc) = tok.encode(" '", false) {
            if let Some(&id) = enc.get_ids().first() {
                non_speech_set.insert(id);
            }
        }
        let mut syms: Vec<String> = "\"#()*+/:;<=>@[\\]^_`{|}~「」『』"
            .chars()
            .map(|c| c.to_string())
            .collect();
        for extra in [
            "<<", ">>", "<<<", ">>>", "--", "---", "-(", "-[", "('", "(\"", "((", "))", "(((",
            ")))", "[[", "]]", "{{", "}}", "♪♪", "♪♪♪",
        ] {
            syms.push(extra.to_string());
        }
        let misc: HashSet<&str> = ["♩", "♪", "♫", "♬", "♭", "♮", "♯"].into_iter().collect();
        for &m in &misc {
            syms.push(m.to_string());
        }
        for sym in syms {
            let is_misc = misc.contains(sym.as_str());
            for cand in [sym.clone(), format!(" {sym}")] {
                if let Ok(enc) = tok.encode(cand.as_str(), false) {
                    let ids = enc.get_ids();
                    if ids.len() == 1 || (is_misc && !ids.is_empty()) {
                        non_speech_set.insert(ids[0]);
                    }
                }
            }
        }
        non_speech_set.retain(|&id| (id as usize) < vocab_size);
        let mut non_speech_tokens: Vec<u32> = non_speech_set.into_iter().collect();
        non_speech_tokens.sort_unstable();

        let mut blank_tokens = Vec::new();
        if let Ok(enc) = tok.encode(" ", false) {
            blank_tokens.extend(enc.get_ids().iter().copied());
        }
        blank_tokens.push(eot);

        Ok(Self {
            eot,
            sot,
            sot_lm,
            sot_prev,
            transcribe,
            translate,
            no_timestamps,
            no_speech,
            timestamp_begin,
            non_speech_tokens,
            blank_tokens,
            lang_tokens,
            lang_map,
        })
    }

    fn decode_plain(&self, tok: &Tokenizer, tokens: &[u32]) -> Result<String> {
        let filtered: Vec<u32> = tokens
            .iter()
            .copied()
            .filter(|&t| t < self.timestamp_begin)
            .collect();
        tok.decode(&filtered, true)
            .map_err(|e| MlxError::Model(format!("Whisper 토큰 디코드 실패: {e}")))
    }

    fn suppress_list(&self) -> Vec<u32> {
        let mut set: HashSet<u32> = self.non_speech_tokens.iter().copied().collect();
        set.insert(self.transcribe);
        set.insert(self.translate);
        set.insert(self.sot);
        if let Some(id) = self.sot_prev {
            set.insert(id);
        }
        if let Some(id) = self.sot_lm {
            set.insert(id);
        }
        if let Some(id) = self.no_speech {
            set.insert(id);
        }
        let mut out: Vec<u32> = set.into_iter().collect();
        out.sort_unstable();
        out
    }
}

/// 순수 Rust LZ77 슬라이딩 윈도우 기반 `compression_ratio` 추정 (외부 크레이트 무추가, `decoding.py` 2.4 판정 호환).
pub fn estimate_compression_ratio(text: &str) -> f64 {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return 1.0;
    }
    let mut i = 0usize;
    let mut encoded_bytes = 2usize; // deflate wrapper header overhead analog
    while i < bytes.len() {
        let win_start = i.saturating_sub(4096);
        let max_len = (bytes.len() - i).min(258);
        let mut best_len = 0usize;
        if max_len >= 3 {
            let mut j = i;
            while j > win_start {
                j -= 1;
                if bytes[j] != bytes[i] || bytes[j + 1] != bytes[i + 1] || bytes[j + 2] != bytes[i + 2] {
                    continue;
                }
                let mut l = 3usize;
                while l < max_len && bytes[j + l] == bytes[i + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    if best_len == max_len {
                        break;
                    }
                }
            }
        }
        if best_len >= 3 {
            encoded_bytes += 2;
            i += best_len;
        } else {
            encoded_bytes += 1;
            i += 1;
        }
    }
    (bytes.len() as f64) / (encoded_bytes.max(1) as f64)
}

fn log_softmax_vec(logits: &[f32]) -> Vec<f64> {
    let max_v = logits
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(f64::NEG_INFINITY, |acc, v| acc.max(v as f64));
    if !max_v.is_finite() {
        return vec![f64::NEG_INFINITY; logits.len()];
    }
    let sum_exp: f64 = logits
        .iter()
        .filter(|v| v.is_finite())
        .map(|&v| ((v as f64) - max_v).exp())
        .sum();
    let lse = max_v + sum_exp.ln();
    logits
        .iter()
        .map(|&v| {
            if v == f32::NEG_INFINITY {
                f64::NEG_INFINITY
            } else {
                (v as f64) - lse
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub fn apply_whisper_logit_filters(
    logits: &mut [f32],
    seq_after_prompt: &[u32],
    eot: u32,
    no_timestamps: u32,
    timestamp_begin: u32,
    blank_tokens: &[u32],
    suppress_tokens: &[u32],
    without_timestamps: bool,
    max_initial_timestamp_idx: Option<usize>,
) {
    if seq_after_prompt.is_empty() {
        for &b in blank_tokens {
            if let Some(slot) = logits.get_mut(b as usize) {
                *slot = f32::NEG_INFINITY;
            }
        }
    }
    for &s_tok in suppress_tokens {
        if let Some(slot) = logits.get_mut(s_tok as usize) {
            *slot = f32::NEG_INFINITY;
        }
    }
    if without_timestamps {
        return;
    }

    let tb = timestamp_begin as usize;
    if let Some(slot) = logits.get_mut(no_timestamps as usize) {
        *slot = f32::NEG_INFINITY;
    }

    let last_was_ts = seq_after_prompt
        .last()
        .is_some_and(|&t| t >= timestamp_begin);
    let penult_was_ts =
        seq_after_prompt.len() < 2 || seq_after_prompt[seq_after_prompt.len() - 2] >= timestamp_begin;

    let logits_len = logits.len();
    if last_was_ts {
        if penult_was_ts {
            for slot in logits.iter_mut().skip(tb) {
                *slot = f32::NEG_INFINITY;
            }
        } else {
            for slot in logits.iter_mut().take((eot as usize).min(logits_len)) {
                *slot = f32::NEG_INFINITY;
            }
        }
    }

    if let Some(&last_ts) = seq_after_prompt.iter().rev().find(|&&v| v >= timestamp_begin) {
        let mut bound = last_ts as usize;
        if last_ts == timestamp_begin || penult_was_ts {
            bound += 1;
        }
        let end = bound.min(logits_len);
        if tb < end {
            for slot in &mut logits[tb..end] {
                *slot = f32::NEG_INFINITY;
            }
        }
    }

    if seq_after_prompt.is_empty() {
        for slot in logits.iter_mut().take(tb.min(logits_len)) {
            *slot = f32::NEG_INFINITY;
        }
        if let Some(max_idx) = max_initial_timestamp_idx {
            let cut = (tb + max_idx + 1).min(logits_len);
            for slot in &mut logits[cut..] {
                *slot = f32::NEG_INFINITY;
            }
        }
    }

    let lp = log_softmax_vec(logits);
    if tb < lp.len() {
        let max_ts = lp[tb..]
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .fold(f64::NEG_INFINITY, f64::max);
        let ts_logprob = if max_ts.is_finite() {
            let sum_e: f64 = lp[tb..]
                .iter()
                .filter(|v| v.is_finite())
                .map(|&v| (v - max_ts).exp())
                .sum();
            max_ts + sum_e.ln()
        } else {
            f64::NEG_INFINITY
        };
        let max_text = lp[..tb]
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .fold(f64::NEG_INFINITY, f64::max);
        if ts_logprob > max_text {
            for slot in &mut logits[tb..] {
                let _ = slot;
            }
            for slot in &mut logits[..tb] {
                *slot = f32::NEG_INFINITY;
            }
        }
    }
}

pub struct WhisperMlx {
    stream: Stream,
    dims: ModelDimensions,
    model_dtype: MlxDtype,
    tokenizer: Tokenizer,
    tokens: WhisperTokens,
    encoder: WhisperEncoder,
    decoder: WhisperDecoder,
    suppress_list: Vec<u32>,
    rng: Rng,
}

impl WhisperMlx {
    pub fn load(model_dir: &Path) -> Result<Self> {
        let cfg_raw = fs::read_to_string(model_dir.join("config.json"))?;
        let (dims, quant) = ModelDimensions::parse(&cfg_raw)?;
        let tokenizer = load_tokenizer(model_dir)?;
        let tokens = WhisperTokens::from_tokenizer(&tokenizer, dims.num_languages(), dims.n_vocab)?;
        let suppress_list = tokens.suppress_list();

        let cpu = Stream::default_cpu()?;
        let stream = Stream::default_gpu()?;
        let raw_weights = load_safetensors_dir(model_dir, &cpu)?;
        let mut weights = sanitize_whisper_weights(raw_weights, &stream)?;

        let model_dtype = weights
            .get("decoder.ln.weight")
            .or_else(|| weights.get("encoder.conv1.weight"))
            .map(|a| a.dtype())
            .unwrap_or(MlxDtype::Float16);

        let encoder = WhisperEncoder::take(&mut weights, &dims, quant.as_ref(), model_dtype, &stream)?;
        let decoder = WhisperDecoder::take(&mut weights, &dims, quant.as_ref(), &stream)?;

        Ok(Self {
            stream,
            dims,
            model_dtype,
            tokenizer,
            tokens,
            encoder,
            decoder,
            suppress_list,
            rng: Rng::from_entropy(),
        })
    }

    fn detect_language(&self, mel_seg: &MlxArray) -> Result<(u32, String)> {
        if !self.dims.is_multilingual() {
            return Ok((self.tokens.sot, "en".to_string()));
        }
        let s = &self.stream;
        let audio_features = self.encoder.forward(mel_seg, s)?;
        let mut self_kv: Vec<KvCache> = (0..self.dims.n_text_layer).map(|_| KvCache::new()).collect();
        let mut cross_kv: Vec<Option<(MlxArray, MlxArray)>> = vec![None; self.dims.n_text_layer];
        let x = MlxArray::from_i32(&[self.tokens.sot as i32], &[1, 1])?;
        let logits = self
            .decoder
            .forward(&x, &audio_features, &mut self_kv, &mut cross_kv, s)?;
        let logits_vec = logits.to_vec_f32(s)?;
        let mut best_lang = "en".to_string();
        let mut best_tok = self.tokens.lang_tokens.first().map_or(self.tokens.sot, |&(_, id)| id);
        let mut best_val = f32::NEG_INFINITY;
        for &(ref code, tid) in &self.tokens.lang_tokens {
            if let Some(&v) = logits_vec.get(tid as usize) {
                if v > best_val {
                    best_val = v;
                    best_lang = code.clone();
                    best_tok = tid;
                }
            }
        }
        Ok((best_tok, best_lang))
    }

    fn decode_window(
        &mut self,
        audio_features: &MlxArray,
        initial_tokens: &[u32],
        temperature: f32,
        without_timestamps: bool,
    ) -> Result<(Vec<u32>, f64, f64, f64)> {
        let s = &self.stream;
        let sample_len = self.dims.n_text_ctx / 2;
        let sot_idx = initial_tokens
            .iter()
            .position(|&t| t == self.tokens.sot)
            .unwrap_or(0);
        let precision = CHUNK_LENGTH_S / (self.dims.n_audio_ctx as f64);
        let max_init_idx = Some((1.0 / precision).round() as usize);

        let mut self_kv: Vec<KvCache> = (0..self.dims.n_text_layer).map(|_| KvCache::new()).collect();
        let mut cross_kv: Vec<Option<(MlxArray, MlxArray)>> = vec![None; self.dims.n_text_layer];

        let mut seq: Vec<u32> = Vec::new();
        let mut sum_logprob = 0.0_f64;
        let mut no_speech_prob = f64::NAN;

        let prompt_i32: Vec<i32> = initial_tokens.iter().map(|&t| t as i32).collect();
        let mut inputs = MlxArray::from_i32(&prompt_i32, &[1, prompt_i32.len() as i32])?;
        let vocab = self.dims.n_vocab as i32;

        for step in 0..sample_len {
            if initial_tokens.len() + seq.len() > self.dims.n_text_ctx {
                break;
            }
            let logits = self
                .decoder
                .forward(&inputs, audio_features, &mut self_kv, &mut cross_kv, s)?;
            let seq_in = logits.shape()[1];
            if step == 0 {
                if let Some(ns_tok) = self.tokens.no_speech {
                    let sot_slice =
                        slice(&logits, &[0, sot_idx as i32, 0], &[1, sot_idx as i32 + 1, vocab], &[1; 3], s)?;
                    let probs = softmax_axis(&sot_slice, -1, true, s)?.to_vec_f32(s)?;
                    if let Some(&p) = probs.get(ns_tok as usize) {
                        no_speech_prob = p as f64;
                    }
                }
            }
            let last_slice = slice(&logits, &[0, seq_in - 1, 0], &[1, seq_in, vocab], &[1; 3], s)?;
            let mut logits_vec = last_slice.to_vec_f32(s)?;

            apply_whisper_logit_filters(
                &mut logits_vec,
                &seq,
                self.tokens.eot,
                self.tokens.no_timestamps,
                self.tokens.timestamp_begin,
                &self.tokens.blank_tokens,
                &self.suppress_list,
                without_timestamps,
                max_init_idx,
            );

            let chosen = if temperature <= 0.0 {
                let mut best_i = 0usize;
                let mut best_v = f32::NEG_INFINITY;
                for (i, &v) in logits_vec.iter().enumerate() {
                    if v > best_v {
                        best_v = v;
                        best_i = i;
                    }
                }
                best_i as u32
            } else {
                let f_arr = MlxArray::from_f32(&logits_vec, &[logits_vec.len() as i32])?;
                crate::qwen3_common::sample_next_token(&f_arr, temperature, &mut self.rng, s)?
            };

            let lp = log_softmax_vec(&logits_vec);
            if let Some(&l) = lp.get(chosen as usize) {
                if l.is_finite() {
                    sum_logprob += l;
                }
            }

            if chosen == self.tokens.eot {
                break;
            }
            seq.push(chosen);
            inputs = MlxArray::from_i32(&[chosen as i32], &[1, 1])?;
        }

        let avg_logprob = sum_logprob / ((seq.len() + 1) as f64);
        let text = self.tokens.decode_plain(&self.tokenizer, &seq)?;
        let cr = estimate_compression_ratio(&text);
        Ok((seq, avg_logprob, no_speech_prob, cr))
    }

    pub fn generate(&mut self, audio: &[f32], language: Option<&str>, temperature: f32) -> Result<AsrOutput> {
        let (total_frames, mel_raw) = log_mel_whisper(audio, self.dims.n_mels, N_SAMPLES_30S);
        let content_frames = total_frames.saturating_sub(N_FRAMES_30S);
        if content_frames == 0 {
            return Ok(AsrOutput {
                text: String::new(),
                language: language.map(normalize_language_code),
                generation_tokens: 0,
            });
        }

        let res = self.generate_inner(&mel_raw, content_frames, language, temperature);
        let _ = clear_cache();
        res
    }

    fn generate_inner(
        &mut self,
        mel_raw: &[f32],
        content_frames: usize,
        language: Option<&str>,
        temperature: f32,
    ) -> Result<AsrOutput> {
        let lang_code = if let Some(l) = language {
            normalize_language_code(l)
        } else {
            let s = &self.stream;
            let first = pad_or_trim_mel_frames(
                mel_raw,
                self.dims.n_mels,
                0,
                content_frames.min(N_FRAMES_30S),
                N_FRAMES_30S,
            );
            let m = MlxArray::from_f32(&first, &[1, N_FRAMES_30S as i32, self.dims.n_mels as i32])?
                .astype(self.model_dtype, s)?;
            let (_, code) = self.detect_language(&m)?;
            code
        };

        let lang_tok = self
            .tokens
            .lang_map
            .get(&lang_code)
            .copied()
            .unwrap_or_else(|| self.tokens.lang_tokens.first().map_or(self.tokens.sot, |&(_, id)| id));
        let mut sot_seq = if self.dims.is_multilingual() {
            vec![self.tokens.sot, lang_tok, self.tokens.transcribe]
        } else {
            vec![self.tokens.sot]
        };
        if sot_seq.is_empty() {
            sot_seq.push(self.tokens.sot);
        }

        let temps: Vec<f32> = if temperature > 0.0 {
            vec![temperature]
        } else {
            TEMPERATURES.to_vec()
        };

        let mut all_tokens: Vec<u32> = Vec::new();
        let mut seek = 0usize;
        let input_stride = (N_FRAMES_30S / self.dims.n_audio_ctx).max(1);

        while seek < content_frames {
            let seg_size = (content_frames - seek).min(N_FRAMES_30S);
            let seg_mel = pad_or_trim_mel_frames(
                mel_raw,
                self.dims.n_mels,
                seek,
                seg_size,
                N_FRAMES_30S,
            );
            let audio_features = {
                let s = &self.stream;
                let mel_arr = MlxArray::from_f32(
                    &seg_mel,
                    &[1, N_FRAMES_30S as i32, self.dims.n_mels as i32],
                )?
                .astype(self.model_dtype, s)?;
                let af = self.encoder.forward(&mel_arr, s)?;
                af.eval()?;
                af
            };

            let mut best_tokens = Vec::new();
            let mut best_ns = f64::NAN;
            let mut best_lp = f64::NAN;

            for &t in &temps {
                let (toks, avg_lp, ns_prob, cr) =
                    self.decode_window(&audio_features, &sot_seq, t, false)?;
                best_tokens = toks;
                best_ns = ns_prob;
                best_lp = avg_lp;
                let mut needs_fallback = cr > COMPRESSION_RATIO_THRESHOLD || avg_lp < LOGPROB_THRESHOLD;
                if ns_prob > NO_SPEECH_THRESHOLD && avg_lp < LOGPROB_THRESHOLD {
                    needs_fallback = false;
                }
                if !needs_fallback {
                    break;
                }
            }

            if best_ns > NO_SPEECH_THRESHOLD && best_lp <= LOGPROB_THRESHOLD {
                seek += seg_size;
                continue;
            }

            let tb = self.tokens.timestamp_begin;
            let ts_flags: Vec<bool> = best_tokens.iter().map(|&t| t >= tb).collect();
            let single_ts_ending =
                ts_flags.len() >= 2 && !ts_flags[ts_flags.len() - 2] && ts_flags[ts_flags.len() - 1];
            let mut consecutive = Vec::new();
            for i in 0..ts_flags.len().saturating_sub(1) {
                if ts_flags[i] && ts_flags[i + 1] {
                    consecutive.push(i + 1);
                }
            }

            if !consecutive.is_empty() {
                let mut slices = consecutive;
                if single_ts_ending {
                    slices.push(best_tokens.len());
                }
                let mut last_slice = 0usize;
                for &end_slice in &slices {
                    all_tokens.extend(
                        best_tokens[last_slice..end_slice]
                            .iter()
                            .copied()
                            .filter(|&t| t < self.tokens.eot),
                    );
                    last_slice = end_slice;
                }
                if single_ts_ending {
                    seek += seg_size;
                } else {
                    let last_ts_pos = (best_tokens[last_slice - 1] - tb) as usize;
                    seek += (last_ts_pos * input_stride).max(1);
                }
            } else {
                all_tokens.extend(
                    best_tokens
                        .iter()
                        .copied()
                        .filter(|&t| t < self.tokens.eot),
                );
                seek += seg_size;
            }
        }

        let generation_tokens = all_tokens.len();
        let text = self
            .tokens
            .decode_plain(&self.tokenizer, &all_tokens)?
            .trim()
            .to_string();
        Ok(AsrOutput {
            text,
            language: Some(lang_code),
            generation_tokens,
        })
    }
}

impl AsrBackend for WhisperMlx {
    fn generate(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        _hotwords: Option<&[String]>,
        _max_tokens: usize,
        temperature: f32,
    ) -> std::result::Result<AsrOutput, String> {
        WhisperMlx::generate(self, audio, language, temperature).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_mlx_and_hf_whisper_configs() {
        let mlx_cfg = r#"{"n_mels":80,"n_audio_ctx":1500,"n_audio_state":384,"n_audio_head":6,"n_audio_layer":4,"n_vocab":51865,"n_text_ctx":448,"n_text_state":384,"n_text_head":6,"n_text_layer":4}"#;
        let (d1, q1) = ModelDimensions::parse(mlx_cfg).unwrap();
        assert_eq!(d1.n_mels, 80);
        assert!(d1.is_multilingual());
        assert_eq!(d1.num_languages(), 99);
        assert!(q1.is_none());

        let hf_cfg = r#"{"num_mel_bins":128,"max_source_positions":1500,"d_model":1280,"encoder_attention_heads":20,"encoder_layers":32,"vocab_size":51866,"max_target_positions":448,"decoder_attention_heads":20,"decoder_layers":32,"quantization":{"group_size":64,"bits":8}}"#;
        let (d2, q2) = ModelDimensions::parse(hf_cfg).unwrap();
        assert_eq!(d2.n_mels, 128);
        assert_eq!(d2.n_audio_state, 1280);
        assert_eq!(d2.num_languages(), 100);
        assert_eq!(q2.unwrap().bits, 8);
    }

    #[test]
    fn compression_ratio_distinguishes_normal_vs_repetitive_text() {
        let normal = "오늘은 Tractus 네이티브 이관 2단계를 점검하고 테스트를 통과시켰습니다.";
        let looped = "네 안녕하세요 반갑습니다 ".repeat(20);
        assert!(estimate_compression_ratio(normal) < 2.0);
        assert!(estimate_compression_ratio(&looped) > COMPRESSION_RATIO_THRESHOLD);
    }

    #[test]
    fn timestamp_rules_enforces_initial_and_pairs() {
        let mut logits = vec![0.0_f32; 200];
        let eot = 90;
        let no_ts = 91;
        let tb = 100;
        apply_whisper_logit_filters(&mut logits, &[], eot, no_ts, tb, &[10, eot], &[20], false, Some(50));
        // 시작에는 timestamp만 허용, max_initial_timestamp 50 초과는 -inf
        assert!(logits[..100].iter().all(|&v| v == f32::NEG_INFINITY));
        assert!(logits[100].is_finite());
        assert!(logits[150].is_finite());
        assert_eq!(logits[151], f32::NEG_INFINITY);

        // 첫 타임스탬프 뒤에는 일반 텍스트만 허용 (timestamp 및 eot 제외, 단 penult=true이므로 첫 타임스탬프 직후엔 텍스트!)
        let mut logits2 = vec![0.0_f32; 200];
        apply_whisper_logit_filters(&mut logits2, &[105], eot, no_ts, tb, &[10, eot], &[20], false, Some(50));
        assert!(logits2[5].is_finite());
        assert_eq!(logits2[20], f32::NEG_INFINITY);
        assert!(logits2[(tb as usize)..].iter().all(|&v| v == f32::NEG_INFINITY));
    }

    #[test]
    fn normalizes_whisper_language_aliases() {
        assert_eq!(normalize_language_code("Korean"), "ko");
        assert_eq!(normalize_language_code("ko"), "ko");
        assert_eq!(normalize_language_code("Mandarin"), "zh");
    }
}
