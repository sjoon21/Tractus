//! NVIDIA `Nemotron-3-Diarization` (`mlx-c 0.8.0` `dlopen`) 화자 분리 · 실시간 화자 추적 백엔드.
//! (`mlx_audio/vad/models/nemotron_diarization/nemotron_diarization.py` 1:1 이식)

use crate::error::{MlxError, Result};
use crate::mlx::{
    add, broadcast_to, concatenate_axis, conv1d, expand_dims_axes, gelu, layer_norm,
    load_safetensors_dir, log, matmul, mean_axis, multiply, pad, relu, reshape, rope, sdpa_masked,
    sigmoid, slice, split, squeeze_axes, take_axis, transpose_axes, where_op, zeros, MlxArray,
    MlxDtype, Stream,
};
use crate::qwen3_common::{LinearLayer, QuantConfig};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use tractus_core::diarize::{
    nemotron_params, smooth, DiarizationInfo, DiarizerBackend, Turn, MODEL_DIR, MODEL_REPO,
    MODEL_REVISION, NEMOTRON,
};
use tractus_core::live::{SpeakerTrackBuffer, SpeakerTracker};
use tractus_core::mel::{nemo_hann_window, nemo_slaney_fb, nemo_stft_power};

const LOG_GUARD: f32 = 1.0 / ((1_u32 << 24) as f32); // 2^-24

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamingPreset {
    Offline,
    Low,
    VeryLow,
    UltraLow,
}

impl StreamingPreset {
    fn tuple(self) -> (usize, usize, usize, usize) {
        match self {
            Self::Offline => (340, 40, 40, 300),
            Self::Low => (9, 4, 264, 222),
            Self::VeryLow => (6, 2, 264, 222),
            Self::UltraLow => (3, 1, 264, 222),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct NemotronEncoderConfig {
    #[serde(default = "d_128")]
    pub feat_in: usize,
    #[serde(default = "d_512_i32")]
    pub d_model: i32,
    #[serde(default = "d_31")]
    pub n_layers: usize,
    #[serde(default = "d_8_i32")]
    pub n_heads: i32,
    #[serde(default = "d_8_usize")]
    pub subsampling_factor: usize,
    #[serde(default = "d_4_f32")]
    pub ff_expansion: f32,
    #[serde(default)]
    pub qkv_bias: bool,
    #[serde(default)]
    pub qk_norm: bool,
    #[serde(default = "d_true")]
    pub pre_block_norm: bool,
    #[serde(default)]
    pub xscaling: bool,
    #[serde(default = "d_10000")]
    pub rope_base: f32,
    #[serde(default = "d_1_f32")]
    pub rotary_fraction: f32,
}

impl Default for NemotronEncoderConfig {
    fn default() -> Self {
        Self {
            feat_in: 128,
            d_model: 512,
            n_layers: 31,
            n_heads: 8,
            subsampling_factor: 8,
            ff_expansion: 4.0,
            qkv_bias: false,
            qk_norm: false,
            pre_block_norm: true,
            xscaling: false,
            rope_base: 10000.0,
            rotary_fraction: 1.0,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct NemotronModulesConfig {
    #[serde(default = "d_8_usize")]
    pub num_speakers: usize,
    #[serde(default = "d_512_i32")]
    pub fc_d_model: i32,
    #[serde(default = "d_192_i32")]
    pub tf_d_model: i32,
    #[serde(default = "d_8_usize")]
    pub subsampling_factor: usize,
    #[serde(default = "d_340")]
    pub chunk_len: usize,
    #[serde(default = "d_40")]
    pub fifo_len: usize,
    #[serde(default = "d_264")]
    pub spkcache_len: usize,
    #[serde(default = "d_300")]
    pub spkcache_update_period: usize,
    #[serde(default)]
    pub chunk_left_context: usize,
    #[serde(default = "d_40")]
    pub chunk_right_context: usize,
    #[serde(default = "d_1_usize")]
    pub spkcache_sil_frames_per_spk: usize,
    #[serde(default = "d_025")]
    pub pred_score_threshold: f32,
    #[serde(default = "d_99999")]
    pub max_index: usize,
    #[serde(default = "d_005")]
    pub scores_boost_latest: f32,
    #[serde(default = "d_02")]
    pub sil_threshold: f32,
    #[serde(default = "d_075")]
    pub strong_boost_rate: f32,
    #[serde(default = "d_15")]
    pub weak_boost_rate: f32,
    #[serde(default = "d_05")]
    pub min_pos_scores_rate: f32,
    #[serde(default = "d_true")]
    pub use_aosc: bool,
    #[serde(default = "d_true")]
    pub use_learnable_sil_emb: bool,
    #[serde(default = "d_true")]
    pub use_activity_head: bool,
}

impl Default for NemotronModulesConfig {
    fn default() -> Self {
        Self {
            num_speakers: 8,
            fc_d_model: 512,
            tf_d_model: 192,
            subsampling_factor: 8,
            chunk_len: 340,
            fifo_len: 40,
            spkcache_len: 264,
            spkcache_update_period: 300,
            chunk_left_context: 0,
            chunk_right_context: 40,
            spkcache_sil_frames_per_spk: 1,
            pred_score_threshold: 0.25,
            max_index: 99999,
            scores_boost_latest: 0.05,
            sil_threshold: 0.2,
            strong_boost_rate: 0.75,
            weak_boost_rate: 1.5,
            min_pos_scores_rate: 0.5,
            use_aosc: true,
            use_learnable_sil_emb: true,
            use_activity_head: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct NemotronProcessorConfig {
    #[serde(default = "d_128")]
    pub feature_size: usize,
    #[serde(default = "d_16000")]
    pub sampling_rate: usize,
    #[serde(default = "d_160")]
    pub hop_length: usize,
    #[serde(default = "d_512_usize")]
    pub n_fft: usize,
    #[serde(default = "d_400")]
    pub win_length: usize,
    #[serde(default = "d_097")]
    pub preemphasis: f32,
    #[serde(default)]
    pub padding_value: f32,
    #[serde(default = "d_16")]
    pub pad_to: usize,
}

impl Default for NemotronProcessorConfig {
    fn default() -> Self {
        Self {
            feature_size: 128,
            sampling_rate: 16_000,
            hop_length: 160,
            n_fft: 512,
            win_length: 400,
            preemphasis: 0.97,
            padding_value: 0.0,
            pad_to: 16,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct NemotronConfig {
    #[serde(default = "d_model_type")]
    pub model_type: String,
    #[serde(default = "d_8_usize")]
    pub num_speakers: usize,
    #[serde(default = "d_dtype")]
    pub dtype: String,
    #[serde(default = "d_1_usize")]
    pub output_subsampling_factor: usize,
    #[serde(default)]
    pub quantization: Option<QuantConfig>,
    #[serde(default)]
    pub quantization_config: Option<QuantConfig>,
    #[serde(default)]
    pub encoder_config: NemotronEncoderConfig,
    #[serde(default)]
    pub modules_config: NemotronModulesConfig,
    #[serde(default)]
    pub processor_config: NemotronProcessorConfig,
    #[serde(default)]
    pub source_repo: Option<String>,
    #[serde(default)]
    pub source_revision: Option<String>,
}

impl NemotronConfig {
    pub fn validate(&self) -> Result<()> {
        let enc = &self.encoder_config;
        let mod_cfg = &self.modules_config;
        if enc.d_model <= 0 || enc.n_heads <= 0 || enc.d_model % enc.n_heads != 0 {
            return Err(MlxError::Model(
                "d_model must be positive and divisible by n_heads".into(),
            ));
        }
        let head_dim = enc.d_model / enc.n_heads;
        let rotary_dim = ((head_dim as f32) * enc.rotary_fraction) as i32;
        if rotary_dim < 2
            || rotary_dim % 2 != 0
            || enc.rotary_fraction <= 0.0
            || enc.rotary_fraction > 1.0
        {
            return Err(MlxError::Model(
                "rotary_fraction must select an even, positive head dimension".into(),
            ));
        }
        if enc.feat_in != self.processor_config.feature_size {
            return Err(MlxError::Model(
                "Encoder and preprocessor feature dimensions must match".into(),
            ));
        }
        if enc.d_model != mod_cfg.fc_d_model || self.num_speakers != mod_cfg.num_speakers {
            return Err(MlxError::Model(
                "Encoder and speaker head dimensions must match".into(),
            ));
        }
        if enc.subsampling_factor != mod_cfg.subsampling_factor {
            return Err(MlxError::Model(
                "Encoder and speaker head subsampling factors must match".into(),
            ));
        }
        if mod_cfg.chunk_len < 1 || mod_cfg.spkcache_update_period < 1 || mod_cfg.spkcache_len < 1 {
            return Err(MlxError::Model(
                "chunk_len, spkcache_update_period, and spkcache_len must be >= 1".into(),
            ));
        }
        if mod_cfg.chunk_left_context != 0 {
            return Err(MlxError::Model(
                "Feature stacking requires chunk_left_context=0".into(),
            ));
        }
        if mod_cfg.spkcache_len < (1 + mod_cfg.spkcache_sil_frames_per_spk) * self.num_speakers {
            return Err(MlxError::Model(
                "Speaker cache is too small for the number of speakers".into(),
            ));
        }
        if self.output_subsampling_factor < 1 {
            return Err(MlxError::Model(
                "output_subsampling_factor must be >= 1".into(),
            ));
        }
        if !(mod_cfg.chunk_len * enc.subsampling_factor)
            .is_multiple_of(self.output_subsampling_factor)
        {
            return Err(MlxError::Model(
                "Output stride must divide the chunk's feature frame count".into(),
            ));
        }
        if self.processor_config.hop_length == 0 || self.processor_config.n_fft == 0 {
            return Err(MlxError::Model(
                "hop_length and n_fft must be positive".into(),
            ));
        }
        Ok(())
    }

    pub fn quant(&self) -> Option<&QuantConfig> {
        self.quantization
            .as_ref()
            .or(self.quantization_config.as_ref())
    }
}

fn d_128() -> usize {
    128
}
fn d_512_i32() -> i32 {
    512
}
fn d_512_usize() -> usize {
    512
}
fn d_31() -> usize {
    31
}
fn d_8_i32() -> i32 {
    8
}
fn d_8_usize() -> usize {
    8
}
fn d_4_f32() -> f32 {
    4.0
}
fn d_true() -> bool {
    true
}
fn d_10000() -> f32 {
    10000.0
}
fn d_1_f32() -> f32 {
    1.0
}
fn d_192_i32() -> i32 {
    192
}
fn d_340() -> usize {
    340
}
fn d_40() -> usize {
    40
}
fn d_264() -> usize {
    264
}
fn d_300() -> usize {
    300
}
fn d_1_usize() -> usize {
    1
}
fn d_025() -> f32 {
    0.25
}
fn d_99999() -> usize {
    99999
}
fn d_005() -> f32 {
    0.05
}
fn d_02() -> f32 {
    0.2
}
fn d_075() -> f32 {
    0.75
}
fn d_15() -> f32 {
    1.5
}
fn d_05() -> f32 {
    0.5
}
fn d_16000() -> usize {
    16_000
}
fn d_160() -> usize {
    160
}
fn d_400() -> usize {
    400
}
fn d_097() -> f32 {
    0.97
}
fn d_16() -> usize {
    16
}
fn d_model_type() -> String {
    "nemotron_diarization".to_string()
}
fn d_dtype() -> String {
    "float32".to_string()
}

fn concat_non_empty(parts: &[&MlxArray], axis: i32, s: &Stream) -> Result<MlxArray> {
    let non_empty: Vec<&MlxArray> = parts
        .iter()
        .copied()
        .filter(|a| a.shape().get(axis as usize).copied().unwrap_or(0) > 0)
        .collect();
    if non_empty.is_empty() {
        return Ok(parts[0].clone());
    }
    if non_empty.len() == 1 {
        return Ok(non_empty[0].clone());
    }
    concatenate_axis(&non_empty, axis, s)
}

struct MelPreprocessor {
    cfg: NemotronProcessorConfig,
    window: Vec<f32>,
    fb_t: MlxArray, // [n_freqs, n_mels] F32
}

impl MelPreprocessor {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        cfg: &NemotronProcessorConfig,
        s: &Stream,
    ) -> Result<Self> {
        let window = match weights.remove("preprocessor.window") {
            Some(arr) => arr.astype_f32(s)?.to_vec_f32(s)?,
            None => nemo_hann_window(cfg.win_length),
        };
        let n_freqs = (cfg.n_fft / 2 + 1) as i32;
        let fb_t = match weights.remove("preprocessor.fb") {
            Some(fb) => {
                let fb32 = fb.astype_f32(s)?;
                let squeezed = if fb32.ndim() == 3 {
                    squeeze_axes(&fb32, &[0], s)?
                } else {
                    fb32
                };
                transpose_axes(&squeezed, &[1, 0], s)?
            }
            None => {
                let fb_vec = nemo_slaney_fb(cfg.sampling_rate, cfg.n_fft, cfg.feature_size);
                let fb = MlxArray::from_f32(&fb_vec, &[cfg.feature_size as i32, n_freqs])?;
                transpose_axes(&fb, &[1, 0], s)?
            }
        };
        fb_t.eval()?;
        Ok(Self {
            cfg: cfg.clone(),
            window,
            fb_t,
        })
    }

    fn compute(
        &self,
        audio: &[f32],
        start_frame: usize,
        count: usize,
        sample_offset: usize,
        total_samples: usize,
        s: &Stream,
    ) -> Result<MlxArray> {
        if count == 0 {
            return zeros(&[1, self.cfg.feature_size as i32, 0], MlxDtype::Float32, s);
        }
        let n_freqs = self.cfg.n_fft / 2 + 1;
        let power_vec = nemo_stft_power(
            audio,
            start_frame,
            count,
            sample_offset,
            total_samples,
            self.cfg.n_fft,
            self.cfg.hop_length,
            self.cfg.preemphasis,
            &self.window,
        );
        let power = MlxArray::from_f32(&power_vec, &[count as i32, n_freqs as i32])?;
        let mel = matmul(&power, &self.fb_t, s)?;
        let guard = MlxArray::scalar_f32(LOG_GUARD)?;
        let guarded = add(&mel, &guard, s)?;
        let mut features = log(&guarded, s)?;

        let valid_frames = total_samples / self.cfg.hop_length;
        if start_frame + count > valid_frames {
            let valid: Vec<bool> = (0..count).map(|i| start_frame + i < valid_frames).collect();
            let valid_mx = MlxArray::from_bool(&valid, &[count as i32, 1])?;
            let zero = MlxArray::scalar_f32(0.0)?;
            features = where_op(&valid_mx, &features, &zero, s)?;
        }
        let transposed = transpose_axes(&features, &[1, 0], s)?;
        expand_dims_axes(&transposed, &[0], s)
    }
}

struct FeatureStacking {
    factor: usize,
    proj: LinearLayer,
}

impl FeatureStacking {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        factor: usize,
        q: Option<&QuantConfig>,
        s: &Stream,
    ) -> Result<Self> {
        let proj = LinearLayer::take(weights, "encoder.pre_encode.proj", q, s)?;
        Ok(Self { factor, proj })
    }

    fn dtype(&self) -> MlxDtype {
        match &self.proj {
            LinearLayer::Quant { scales, .. } => scales.dtype(),
            LinearLayer::Dense { weight_t, .. } => weight_t.dtype(),
        }
    }

    fn forward(&self, features: &MlxArray, length: usize, s: &Stream) -> Result<(MlxArray, usize)> {
        let x = transpose_axes(features, &[0, 2, 1], s)?;
        let sh = x.shape();
        let (b, t, c) = (sh[0], sh[1], sh[2]);
        let factor = self.factor as i32;
        let rem = t % factor;
        let pad_len = if rem > 0 { factor - rem } else { 0 };
        let x = if pad_len > 0 {
            let zero = MlxArray::scalar_f32(0.0)?.astype(x.dtype(), s)?;
            pad(&x, &[1], &[0], &[pad_len], &zero, c"constant", s)?
        } else {
            x
        };
        let reshaped = reshape(&x, &[b, -1, c * factor], s)?;
        let out = self.proj.forward(&reshaped, s)?;
        let out_len = length.div_ceil(self.factor);
        Ok((out, out_len))
    }
}

struct NormLayer {
    weight: MlxArray,
    bias: MlxArray,
}

impl NormLayer {
    fn take(weights: &mut HashMap<String, MlxArray>, prefix: &str) -> Result<Self> {
        let weight = weights
            .remove(&format!("{prefix}.weight"))
            .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.weight")))?;
        let bias = weights
            .remove(&format!("{prefix}.bias"))
            .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.bias")))?;
        Ok(Self { weight, bias })
    }

    fn forward(&self, x: &MlxArray, s: &Stream) -> Result<MlxArray> {
        layer_norm(x, Some(&self.weight), Some(&self.bias), 1e-5, s)
    }
}

struct NemotronAttention {
    n_heads: i32,
    head_dim: i32,
    rotary_dim: i32,
    rope_base: f32,
    scale: f32,
    w_qkv: LinearLayer,
    out_proj: LinearLayer,
    q_norm: Option<NormLayer>,
    k_norm: Option<NormLayer>,
}

impl NemotronAttention {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        cfg: &NemotronEncoderConfig,
        q: Option<&QuantConfig>,
        s: &Stream,
    ) -> Result<Self> {
        let head_dim = cfg.d_model / cfg.n_heads;
        let rotary_dim = ((head_dim as f32) * cfg.rotary_fraction) as i32;
        let w_qkv = LinearLayer::take(weights, &format!("{prefix}.w_qkv"), q, s)?;
        let out_proj = LinearLayer::take(weights, &format!("{prefix}.out_proj"), q, s)?;
        let (q_norm, k_norm) = if cfg.qk_norm {
            (
                Some(NormLayer::take(weights, &format!("{prefix}.q_norm"))?),
                Some(NormLayer::take(weights, &format!("{prefix}.k_norm"))?),
            )
        } else {
            (None, None)
        };
        Ok(Self {
            n_heads: cfg.n_heads,
            head_dim,
            rotary_dim,
            rope_base: cfg.rope_base,
            scale: (head_dim as f32).powf(-0.5),
            w_qkv,
            out_proj,
            q_norm,
            k_norm,
        })
    }

    fn forward(&self, x: &MlxArray, mask: Option<&MlxArray>, s: &Stream) -> Result<MlxArray> {
        let sh = x.shape();
        let (b, t, d) = (sh[0], sh[1], sh[2]);
        let qkv = self.w_qkv.forward(x, s)?;
        let qkv = reshape(&qkv, &[b, t, 3, self.n_heads, self.head_dim], s)?;
        let parts = split(&qkv, 3, 2, s)?;
        let mut q = transpose_axes(&squeeze_axes(&parts[0], &[2], s)?, &[0, 2, 1, 3], s)?;
        let mut k = transpose_axes(&squeeze_axes(&parts[1], &[2], s)?, &[0, 2, 1, 3], s)?;
        let v = transpose_axes(&squeeze_axes(&parts[2], &[2], s)?, &[0, 2, 1, 3], s)?;

        if let (Some(qn), Some(kn)) = (&self.q_norm, &self.k_norm) {
            q = qn.forward(&q, s)?;
            k = kn.forward(&k, s)?;
        }
        q = rope(&q, self.rotary_dim, false, self.rope_base, 1.0, 0, s)?;
        k = rope(&k, self.rotary_dim, false, self.rope_base, 1.0, 0, s)?;
        let attn = sdpa_masked(&q, &k, &v, self.scale, mask, false, s)?;
        let attn = transpose_axes(&attn, &[0, 2, 1, 3], s)?;
        let flat = reshape(&attn, &[b, t, d], s)?;
        self.out_proj.forward(&flat, s)
    }
}

struct NemotronBlock {
    norm1: NormLayer,
    attn: NemotronAttention,
    norm2: NormLayer,
    ffn1: LinearLayer,
    ffn2: LinearLayer,
}

impl NemotronBlock {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        layer_idx: usize,
        cfg: &NemotronEncoderConfig,
        q: Option<&QuantConfig>,
        s: &Stream,
    ) -> Result<Self> {
        let p = format!("encoder.layers.{layer_idx}");
        Ok(Self {
            norm1: NormLayer::take(weights, &format!("{p}.norm1"))?,
            attn: NemotronAttention::take(weights, &format!("{p}.attn"), cfg, q, s)?,
            norm2: NormLayer::take(weights, &format!("{p}.norm2"))?,
            ffn1: LinearLayer::take(weights, &format!("{p}.ffn.linear1"), q, s)?,
            ffn2: LinearLayer::take(weights, &format!("{p}.ffn.linear2"), q, s)?,
        })
    }

    fn forward(&self, x: &MlxArray, mask: Option<&MlxArray>, s: &Stream) -> Result<MlxArray> {
        let h1 = self.attn.forward(&self.norm1.forward(x, s)?, mask, s)?;
        let r1 = add(x, &h1, s)?;
        let f1 = gelu(&self.ffn1.forward(&self.norm2.forward(&r1, s)?, s)?, s)?;
        let f2 = self.ffn2.forward(&f1, s)?;
        add(&r1, &f2, s)
    }
}

struct NemotronEncoder {
    pre_encode: FeatureStacking,
    embed_norm: Option<NormLayer>,
    layers: Vec<NemotronBlock>,
    final_norm: NormLayer,
    xscaling: Option<f32>,
}

impl NemotronEncoder {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        cfg: &NemotronEncoderConfig,
        q: Option<&QuantConfig>,
        s: &Stream,
    ) -> Result<Self> {
        let pre_encode = FeatureStacking::take(weights, cfg.subsampling_factor, q, s)?;
        let embed_norm = if cfg.pre_block_norm {
            Some(NormLayer::take(weights, "encoder.embed_norm")?)
        } else {
            None
        };
        let mut layers = Vec::with_capacity(cfg.n_layers);
        for i in 0..cfg.n_layers {
            layers.push(NemotronBlock::take(weights, i, cfg, q, s)?);
        }
        let final_norm = NormLayer::take(weights, "encoder.final_norm")?;
        let xscaling = cfg.xscaling.then(|| (cfg.d_model as f32).sqrt());
        Ok(Self {
            pre_encode,
            embed_norm,
            layers,
            final_norm,
            xscaling,
        })
    }

    fn forward(&self, x: &MlxArray, valid_len: usize, s: &Stream) -> Result<MlxArray> {
        let seq_len = x.shape()[1] as usize;
        let mask = if valid_len < seq_len {
            let valid: Vec<bool> = (0..seq_len).map(|i| i < valid_len).collect();
            Some(MlxArray::from_bool(&valid, &[1, 1, 1, seq_len as i32])?)
        } else {
            None
        };

        let mut h = if let Some(scale) = self.xscaling {
            let sc = MlxArray::scalar_f32(scale)?.astype(x.dtype(), s)?;
            multiply(x, &sc, s)?
        } else {
            x.clone()
        };
        if let Some(en) = &self.embed_norm {
            h = en.forward(&h, s)?;
        }
        for layer in &self.layers {
            h = layer.forward(&h, mask.as_ref(), s)?;
        }
        self.final_norm.forward(&h, s)
    }
}

struct SpeakerModules {
    tf_d_model: i32,
    encoder_proj: LinearLayer,
    subpixel_weight: MlxArray,
    subpixel_bias: Option<MlxArray>,
    first_hidden_to_hidden: LinearLayer,
    single_hidden_to_spks: LinearLayer,
    learnable_sil_emb: MlxArray,
}

impl SpeakerModules {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        cfg: &NemotronModulesConfig,
        q: Option<&QuantConfig>,
        s: &Stream,
    ) -> Result<Self> {
        let encoder_proj = LinearLayer::take(weights, "sortformer_modules.encoder_proj", q, s)?;
        let subpixel_weight = weights
            .remove("sortformer_modules.subpixel_upsample.weight")
            .ok_or_else(|| {
                MlxError::Model("가중치 누락: sortformer_modules.subpixel_upsample.weight".into())
            })?;
        let subpixel_bias = weights.remove("sortformer_modules.subpixel_upsample.bias");
        let first_hidden_to_hidden =
            LinearLayer::take(weights, "sortformer_modules.first_hidden_to_hidden", q, s)?;
        let single_hidden_to_spks =
            LinearLayer::take(weights, "sortformer_modules.single_hidden_to_spks", q, s)?;
        let learnable_sil_emb = weights
            .remove("sortformer_modules.learnable_sil_emb")
            .ok_or_else(|| {
                MlxError::Model("가중치 누락: sortformer_modules.learnable_sil_emb".into())
            })?;
        Ok(Self {
            tf_d_model: cfg.tf_d_model,
            encoder_proj,
            subpixel_weight,
            subpixel_bias,
            first_hidden_to_hidden,
            single_hidden_to_spks,
            learnable_sil_emb,
        })
    }

    fn forward(&self, x: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let proj = self.encoder_proj.forward(x, s)?;
        let conv_in = if proj.dtype() == self.subpixel_weight.dtype() {
            proj
        } else {
            proj.astype(self.subpixel_weight.dtype(), s)?
        };
        let mut up = conv1d(&conv_in, &self.subpixel_weight, 1, 1, 1, 1, s)?;
        if let Some(b) = &self.subpixel_bias {
            let b_cast = if b.dtype() == up.dtype() {
                b.clone()
            } else {
                b.astype(up.dtype(), s)?
            };
            up = add(&up, &b_cast, s)?;
        }
        let b_dim = up.shape()[0];
        let h = reshape(&up, &[b_dim, -1, self.tf_d_model], s)?;
        let h = relu(&h, s)?;
        let h = self.first_hidden_to_hidden.forward(&h, s)?;
        let h = relu(&h, s)?;
        let logits = self.single_hidden_to_spks.forward(&h, s)?;
        sigmoid(&logits, s)
    }
}

/// Sortformer AOSC(`Arrival-Order Speaker Cache`) 압축 인덱스 및 비활성 마스크 선택 (`sortformer.py::_compress_spkcache_aosc`).
pub(crate) fn aosc_select_indices(
    preds_flat: &[f32],
    n_frames: usize,
    cfg: &NemotronModulesConfig,
) -> (Vec<i32>, Vec<bool>) {
    let n_spk = cfg.num_speakers;
    let spkcache_len = cfg.spkcache_len;
    let sil_per_spk = cfg.spkcache_sil_frames_per_spk;
    let spkcache_len_per_spk = (spkcache_len / n_spk).saturating_sub(sil_per_spk);
    let strong_boost = ((spkcache_len_per_spk as f64) * (cfg.strong_boost_rate as f64)).floor() as usize;
    let weak_boost = ((spkcache_len_per_spk as f64) * (cfg.weak_boost_rate as f64)).floor() as usize;
    let min_pos = ((spkcache_len_per_spk as f64) * (cfg.min_pos_scores_rate as f64)).floor() as usize;

    let log_half = 0.5_f32.ln();
    let mut scores = vec![0.0_f32; n_frames * n_spk];
    let mut log_p = vec![0.0_f32; n_spk];
    let mut log_1m = vec![0.0_f32; n_spk];
    for f in 0..n_frames {
        let row = &preds_flat[f * n_spk..(f + 1) * n_spk];
        let mut sum_log_1m = 0.0_f32;
        for k in 0..n_spk {
            let lp = row[k].max(cfg.pred_score_threshold).ln();
            let lq = (1.0_f32 - row[k]).max(cfg.pred_score_threshold).ln();
            log_p[k] = lp;
            log_1m[k] = lq;
            sum_log_1m += lq;
        }
        for k in 0..n_spk {
            scores[f * n_spk + k] = log_p[k] - log_1m[k] + sum_log_1m - log_half;
        }
    }

    for f in 0..n_frames {
        for k in 0..n_spk {
            if preds_flat[f * n_spk + k] <= 0.5_f32 {
                scores[f * n_spk + k] = f32::NEG_INFINITY;
            }
        }
    }
    for k in 0..n_spk {
        let pos_count = (0..n_frames)
            .filter(|&f| scores[f * n_spk + k] > 0.0_f32)
            .count();
        if pos_count >= min_pos {
            for f in 0..n_frames {
                let val = &mut scores[f * n_spk + k];
                if *val != f32::NEG_INFINITY && *val <= 0.0_f32 {
                    *val = f32::NEG_INFINITY;
                }
            }
        }
    }

    if cfg.scores_boost_latest > 0.0 && n_frames > spkcache_len {
        for f in spkcache_len..n_frames {
            for k in 0..n_spk {
                scores[f * n_spk + k] += cfg.scores_boost_latest;
            }
        }
    }

    let mut apply_boost = |n_boost: usize, scale: f32| {
        if n_boost == 0 || n_frames == 0 {
            return;
        }
        let k_top = n_boost.min(n_frames);
        let boost_val = -scale * log_half;
        for spk in 0..n_spk {
            let mut order: Vec<usize> = (0..n_frames).collect();
            order.sort_by(|&a, &b| {
                scores[b * n_spk + spk]
                    .total_cmp(&scores[a * n_spk + spk])
                    .then_with(|| a.cmp(&b))
            });
            for &f in &order[..k_top] {
                if scores[f * n_spk + spk].is_finite() {
                    scores[f * n_spk + spk] += boost_val;
                }
            }
        }
    };
    apply_boost(strong_boost, 2.0);
    apply_boost(weak_boost, 1.0);

    let n_frames_pad = n_frames + sil_per_spk;
    let total_entries = n_spk * n_frames_pad;
    let max_idx_sentinel = cfg.max_index.max(total_entries + 1);
    let mut flat_items: Vec<(f32, usize)> = Vec::with_capacity(total_entries);
    for spk in 0..n_spk {
        for f in 0..n_frames {
            flat_items.push((scores[f * n_spk + spk], spk * n_frames_pad + f));
        }
        for s_off in 0..sil_per_spk {
            flat_items.push((f32::INFINITY, spk * n_frames_pad + n_frames + s_off));
        }
    }
    flat_items.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let take_k = spkcache_len.min(total_entries);
    let mut chosen: Vec<usize> = flat_items[..take_k]
        .iter()
        .map(|&(val, flat_idx)| {
            if val > f32::NEG_INFINITY {
                flat_idx
            } else {
                max_idx_sentinel
            }
        })
        .collect();
    chosen.sort_unstable();

    let mut out_indices = Vec::with_capacity(take_k);
    let mut out_disabled = Vec::with_capacity(take_k);
    for flat_idx in chosen {
        let is_max = flat_idx == max_idx_sentinel;
        let frame_idx = flat_idx % n_frames_pad;
        let disabled = is_max || frame_idx >= n_frames;
        out_disabled.push(disabled);
        out_indices.push(if disabled { 0 } else { frame_idx as i32 });
    }
    (out_indices, out_disabled)
}

fn compress_spkcache_aosc(
    embs: &MlxArray,
    preds: &MlxArray,
    learnable_sil_emb: &MlxArray,
    cfg: &NemotronModulesConfig,
    s: &Stream,
) -> Result<(MlxArray, MlxArray)> {
    let sh = embs.shape();
    let (batch, n_frames, emb_dim) = (sh[0], sh[1] as usize, sh[2]);
    let preds32 = preds.astype_f32(s)?;
    preds32.eval()?;
    let preds_flat = preds32.to_vec_f32(s)?;

    let (indices, disabled) = aosc_select_indices(&preds_flat, n_frames, cfg);
    let target_len = indices.len() as i32;
    let idx_mx = MlxArray::from_i32(&indices, &[target_len])?;
    let gathered_embs = take_axis(embs, &idx_mx, 1, s)?;
    let gathered_preds = take_axis(&preds32, &idx_mx, 1, s)?;

    let disabled_mask = MlxArray::from_bool(&disabled, &[batch, target_len, 1])?;
    let sil_emb = learnable_sil_emb.astype(embs.dtype(), s)?;
    let sil_3d = reshape(&sil_emb, &[1, 1, emb_dim], s)?;
    let sil_bc = broadcast_to(&sil_3d, &[batch, target_len, emb_dim], s)?;
    let out_embs = where_op(&disabled_mask, &sil_bc, &gathered_embs, s)?;

    let zero_pred = MlxArray::scalar_f32(0.0)?;
    let out_preds = where_op(&disabled_mask, &zero_pred, &gathered_preds, s)?;
    MlxArray::eval_many(&[&out_embs, &out_preds])?;
    Ok((out_embs, out_preds))
}

fn pool_output_probs(
    probs: &[f32],
    num_speakers: usize,
    factor: usize,
) -> (usize, Vec<f32>) {
    if probs.is_empty() || num_speakers == 0 {
        return (0, Vec::new());
    }
    let length = probs.len() / num_speakers;
    if factor <= 1 {
        return (length, probs.to_vec());
    }
    let groups = length.div_ceil(factor);
    let mut out = vec![0.0_f32; groups * num_speakers];
    for g in 0..groups {
        let start = g * factor;
        let count = factor.min(length - start) as f32;
        for off in 0..factor.min(length - start) {
            let src = &(probs[(start + off) * num_speakers..(start + off + 1) * num_speakers]);
            for k in 0..num_speakers {
                out[g * num_speakers + k] += src[k];
            }
        }
        for k in 0..num_speakers {
            out[g * num_speakers + k] /= count;
        }
    }
    (groups, out)
}

/// Nemotron 3 Diarization 스트리밍 상태 (80ms AOSC/FIFO + 경계 보존 CPU 오디오 버퍼).
pub struct StreamingState {
    spkcache: MlxArray,       // [1, cache_len, d_model]
    spkcache_preds: MlxArray, // [1, cache_len, n_spk] F32
    fifo: MlxArray,           // [1, fifo_len, d_model]
    fifo_preds: MlxArray,     // [1, fifo_len, n_spk] F32
    spkcache_compressed: bool,
    pub frames_processed: usize,
    pub samples_received: usize,
    pub sample_offset: usize,
    audio_buffer: Vec<f32>,
    pub finished: bool,
}

/// Apple Silicon MLX (`dlopen` `libmlxc.dylib`) 기반 Nemotron 3 Diarization 추론기.
pub struct NemotronDiarizerMlx {
    stream: Stream,
    pub config: NemotronConfig,
    model_dtype: MlxDtype,
    encoder: NemotronEncoder,
    modules: SpeakerModules,
    preprocessor: MelPreprocessor,
    info: DiarizationInfo,
}

impl NemotronDiarizerMlx {
    pub fn load(model_dir: &Path) -> Result<Self> {
        let cfg_path = model_dir.join("config.json");
        let cfg_text = fs::read_to_string(&cfg_path)
            .map_err(|e| MlxError::Model(format!("Nemotron 설정 읽기 실패({}): {e}", cfg_path.display())))?;
        let config: NemotronConfig = serde_json::from_str(&cfg_text)?;
        config.validate()?;

        let cpu = Stream::default_cpu()?;
        let stream = Stream::default_gpu()?;
        let mut weights = load_safetensors_dir(model_dir, &cpu)?;
        let quant = config.quant().cloned();

        let preprocessor = MelPreprocessor::take(&mut weights, &config.processor_config, &stream)?;
        let encoder = NemotronEncoder::take(&mut weights, &config.encoder_config, quant.as_ref(), &stream)?;
        let modules = SpeakerModules::take(&mut weights, &config.modules_config, quant.as_ref(), &stream)?;
        let model_dtype = encoder.pre_encode.dtype();

        Ok(Self {
            stream,
            config,
            model_dtype,
            encoder,
            modules,
            preprocessor,
            info: DiarizationInfo {
                engine: NEMOTRON.to_string(),
                model: MODEL_REPO.to_string(),
                revision: Some(MODEL_REVISION.to_string()),
                params: nemotron_params(None),
            },
        })
    }

    pub fn load_optional(models_dir: &Path) -> Result<Option<Self>> {
        let dir = models_dir.join(MODEL_DIR);
        if !dir.join("model.safetensors").is_file() || !dir.join("config.json").is_file() {
            return Ok(None);
        }
        Self::load(&dir).map(Some)
    }

    pub fn stride(&self) -> f64 {
        (self.config.processor_config.hop_length as f64)
            * (self.config.output_subsampling_factor as f64)
            / (self.config.processor_config.sampling_rate as f64)
    }

    pub fn init_streaming_state(&self) -> Result<StreamingState> {
        let d_model = self.config.encoder_config.d_model;
        let n_spk = self.config.num_speakers as i32;
        Ok(StreamingState {
            spkcache: zeros(&[1, 0, d_model], self.model_dtype, &self.stream)?,
            spkcache_preds: zeros(&[1, 0, n_spk], MlxDtype::Float32, &self.stream)?,
            fifo: zeros(&[1, 0, d_model], self.model_dtype, &self.stream)?,
            fifo_preds: zeros(&[1, 0, n_spk], MlxDtype::Float32, &self.stream)?,
            spkcache_compressed: false,
            frames_processed: 0,
            samples_received: 0,
            sample_offset: 0,
            audio_buffer: Vec::new(),
            finished: false,
        })
    }

    pub fn set_streaming_config(&mut self, preset: StreamingPreset) {
        let (chunk, right, fifo, period) = preset.tuple();
        self.config.modules_config.chunk_len = chunk;
        self.config.modules_config.chunk_right_context = right;
        self.config.modules_config.fifo_len = fifo;
        self.config.modules_config.spkcache_len = 264;
        self.config.modules_config.spkcache_update_period = period;
    }

    pub fn streaming_step(
        &self,
        features: &MlxArray,
        state: &mut StreamingState,
        central_frames: usize,
        feature_length: usize,
    ) -> Result<Vec<f32>> {
        let s = &self.stream;
        let cfg = &self.config.modules_config;
        let factor = self.config.encoder_config.subsampling_factor;
        let d_model = self.config.encoder_config.d_model;
        let n_spk = self.config.num_speakers as i32;

        let feat_in = if features.dtype() == self.model_dtype {
            features.clone()
        } else {
            features.astype(self.model_dtype, s)?
        };
        let (chunk, chunk_valid) = self.encoder.pre_encode.forward(&feat_in, feature_length, s)?;
        let cache_len = state.spkcache.shape()[1] as usize;
        let fifo_len = state.fifo.shape()[1] as usize;

        let combined = concat_non_empty(&[&state.spkcache, &state.fifo, &chunk], 1, s)?;
        let total_valid = cache_len + fifo_len + chunk_valid;
        let enc_out = self.encoder.forward(&combined, total_valid, s)?;
        let high = self.modules.forward(&enc_out, s)?;

        let high_t = high.shape()[1];
        let valid_high = (total_valid * factor) as i32;
        let high = if valid_high < high_t {
            let mask_vec: Vec<bool> = (0..high_t).map(|i| i < valid_high).collect();
            let valid_mx = MlxArray::from_bool(&mask_vec, &[1, high_t, 1])?;
            let zero = MlxArray::scalar_f32(0.0)?.astype(high.dtype(), s)?;
            where_op(&valid_mx, &high, &zero, s)?
        } else {
            high
        };

        let high32 = high.astype_f32(s)?;
        let high_low = reshape(&high32, &[1, -1, factor as i32, n_spk], s)?;
        let low = mean_axis(&high_low, 2, false, s)?;

        let n = central_frames.div_ceil(factor);
        let start = cache_len + fifo_len;
        let out_start = (start * factor) as i32;
        let out_stop = out_start + central_frames as i32;
        let result = slice(&high32, &[0, out_start, 0], &[1, out_stop, n_spk], &[1, 1, 1], s)?;

        let chunk_n = slice(&chunk, &[0, 0, 0], &[1, n as i32, d_model], &[1, 1, 1], s)?;
        state.fifo = concat_non_empty(&[&state.fifo, &chunk_n], 1, s)?;
        let new_fifo_end = (start + n) as i32;
        state.fifo_preds = slice(
            &low,
            &[0, cache_len as i32, 0],
            &[1, new_fifo_end, n_spk],
            &[1, 1, 1],
            s,
        )?;

        let fifo_new_len = state.fifo.shape()[1] as usize;
        if fifo_new_len > cfg.fifo_len {
            let pop = fifo_new_len.min(
                cfg.spkcache_update_period
                    .max(fifo_new_len - cfg.fifo_len),
            );
            let fifo_pop = slice(&state.fifo, &[0, 0, 0], &[1, pop as i32, d_model], &[1, 1, 1], s)?;
            state.spkcache = concat_non_empty(&[&state.spkcache, &fifo_pop], 1, s)?;

            let fifo_preds_pop = slice(
                &state.fifo_preds,
                &[0, 0, 0],
                &[1, pop as i32, n_spk],
                &[1, 1, 1],
                s,
            )?;
            let prev_preds = if state.spkcache_compressed {
                state.spkcache_preds.clone()
            } else {
                slice(&low, &[0, 0, 0], &[1, cache_len as i32, n_spk], &[1, 1, 1], s)?
            };
            state.spkcache_preds = concat_non_empty(&[&prev_preds, &fifo_preds_pop], 1, s)?;

            if pop < fifo_new_len {
                state.fifo = slice(
                    &state.fifo,
                    &[0, pop as i32, 0],
                    &[1, fifo_new_len as i32, d_model],
                    &[1, 1, 1],
                    s,
                )?;
                state.fifo_preds = slice(
                    &state.fifo_preds,
                    &[0, pop as i32, 0],
                    &[1, fifo_new_len as i32, n_spk],
                    &[1, 1, 1],
                    s,
                )?;
            } else {
                state.fifo = zeros(&[1, 0, d_model], self.model_dtype, s)?;
                state.fifo_preds = zeros(&[1, 0, n_spk], MlxDtype::Float32, s)?;
            }

            if (state.spkcache.shape()[1] as usize) > cfg.spkcache_len {
                let (c_embs, c_preds) = compress_spkcache_aosc(
                    &state.spkcache,
                    &state.spkcache_preds,
                    &self.modules.learnable_sil_emb,
                    cfg,
                    s,
                )?;
                state.spkcache = c_embs;
                state.spkcache_preds = c_preds;
                state.spkcache_compressed = true;
            }
        }

        state.frames_processed += central_frames;
        MlxArray::eval_many(&[
            &result,
            &state.spkcache,
            &state.spkcache_preds,
            &state.fifo,
            &state.fifo_preds,
        ])?;
        result.to_vec_f32(s)
    }

    /// 16kHz mono PCM 청크를 스트리밍 입력해 현재까지 생성된 `[T_out, num_speakers]` 확률과 프레임 수를 반환한다.
    pub fn feed(
        &self,
        audio: &[f32],
        state: &mut StreamingState,
        final_chunk: bool,
    ) -> Result<(usize, Vec<f32>)> {
        if state.finished {
            return Err(MlxError::Model(
                "This stream is finished; initialize a new state".into(),
            ));
        }
        if !audio.is_empty() {
            state.audio_buffer.extend_from_slice(audio);
            state.samples_received += audio.len();
        }

        let cfg = &self.config.modules_config;
        let proc = &self.config.processor_config;
        let factor = self.config.encoder_config.subsampling_factor;
        let central = cfg.chunk_len * factor;
        let right = cfg.chunk_right_context * factor;
        let mut all_probs: Vec<f32> = Vec::new();

        loop {
            let avail_total = state.samples_received / proc.hop_length;
            if avail_total <= state.frames_processed {
                break;
            }
            let available = avail_total - state.frames_processed;
            let needed = (state.frames_processed + central + right).saturating_sub(1)
                * proc.hop_length
                + proc.n_fft / 2;
            if !final_chunk && state.samples_received < needed {
                break;
            }
            let n = central.min(available);
            let window_frames = if final_chunk {
                let mut total_frames = state.samples_received / proc.hop_length + 1;
                if proc.pad_to > 0 {
                    let rem = total_frames % proc.pad_to;
                    if rem > 0 {
                        total_frames += proc.pad_to - rem;
                    }
                }
                (central + right).min(total_frames.saturating_sub(state.frames_processed))
            } else {
                central + right
            };

            let features = self.preprocessor.compute(
                &state.audio_buffer,
                state.frames_processed,
                window_frames,
                state.sample_offset,
                state.samples_received,
                &self.stream,
            )?;
            let step_probs =
                self.streaming_step(&features, state, n, window_frames.min(available))?;
            all_probs.extend_from_slice(&step_probs);

            let keep_from = (state.frames_processed * proc.hop_length)
                .saturating_sub(proc.n_fft / 2 + 1);
            let drain = keep_from
                .saturating_sub(state.sample_offset)
                .min(state.audio_buffer.len());
            if drain > 0 {
                state.audio_buffer.drain(..drain);
            }
            state.sample_offset = keep_from;
        }

        state.finished = final_chunk;
        if final_chunk {
            state.audio_buffer.clear();
        }
        Ok(pool_output_probs(
            &all_probs,
            self.config.num_speakers,
            self.config.output_subsampling_factor,
        ))
    }

    /// 16kHz mono 전체 오디오 → `(n_frames, [n_frames, num_speakers] f32)`.
    pub fn generate_probs(&self, pcm: &[f32]) -> Result<(usize, Vec<f32>)> {
        let mut state = self.init_streaming_state()?;
        let step = self.config.modules_config.chunk_len
            * self.config.encoder_config.subsampling_factor
            * self.config.processor_config.hop_length;
        let mut total_frames = 0usize;
        let mut out = Vec::new();
        for chunk in pcm.chunks(step.max(1)) {
            let (nf, probs) = self.feed(chunk, &mut state, false)?;
            total_frames += nf;
            out.extend_from_slice(&probs);
        }
        let (nf_fin, probs_fin) = self.feed(&[], &mut state, true)?;
        total_frames += nf_fin;
        out.extend_from_slice(&probs_fin);
        Ok((total_frames, out))
    }

    /// (1, n_mels, T) 단일 창 디버그/테스트용 포워드.
    pub fn forward_single_window(
        &self,
        audio_signal: &MlxArray,
        valid_frames: usize,
    ) -> Result<MlxArray> {
        let s = &self.stream;
        let factor = self.config.encoder_config.subsampling_factor;
        let x_in = if audio_signal.dtype() == self.model_dtype {
            audio_signal.clone()
        } else {
            audio_signal.astype(self.model_dtype, s)?
        };
        let (x, valid_sub) = self.encoder.pre_encode.forward(&x_in, valid_frames, s)?;
        let enc = self.encoder.forward(&x, valid_sub, s)?;
        let probs = self.modules.forward(&enc, s)?;
        let total_t = probs.shape()[1];
        let valid_i32 = (valid_sub * factor).min(valid_frames.next_multiple_of(factor)) as i32;
        if valid_i32 < total_t {
            let valid: Vec<bool> = (0..total_t).map(|i| i < valid_i32).collect();
            let valid_mx = MlxArray::from_bool(&valid, &[1, total_t, 1])?;
            let zero = MlxArray::scalar_f32(0.0)?.astype(probs.dtype(), s)?;
            where_op(&valid_mx, &probs, &zero, s)
        } else {
            Ok(probs)
        }
    }
}

impl DiarizerBackend for NemotronDiarizerMlx {
    fn info(&self) -> DiarizationInfo {
        self.info.clone()
    }

    fn diarize(&mut self, pcm: &[f32], max_speakers: Option<usize>) -> std::result::Result<Vec<Turn>, String> {
        self.info.params = nemotron_params(max_speakers);
        let (n_frames, probs) = self
            .generate_probs(pcm)
            .map_err(|e| format!("Nemotron 추론 실패: {e}"))?;
        Ok(smooth(
            &probs,
            n_frames,
            self.config.num_speakers,
            self.stride(),
            max_speakers,
        ))
    }
}

/// 실시간 자막(`tractus_core::live::Live`)용 Nemotron `'low'` 스트리밍 화자 추적기 (`live.py::SpeakerTrack`).
pub struct NemotronSpeakerTrack {
    diarizer: NemotronDiarizerMlx,
    state: StreamingState,
    buffer: SpeakerTrackBuffer,
}

impl NemotronSpeakerTrack {
    pub fn load(model_dir: &Path) -> Result<Self> {
        let mut diarizer = NemotronDiarizerMlx::load(model_dir)?;
        diarizer.set_streaming_config(StreamingPreset::Low);
        let state = diarizer.init_streaming_state()?;
        let n_spk = diarizer.config.num_speakers;
        Ok(Self {
            diarizer,
            state,
            buffer: SpeakerTrackBuffer::new(n_spk),
        })
    }

    pub fn load_optional(models_dir: &Path) -> Result<Option<Self>> {
        let dir = models_dir.join(MODEL_DIR);
        if !dir.join("model.safetensors").is_file() || !dir.join("config.json").is_file() {
            return Ok(None);
        }
        Self::load(&dir).map(Some)
    }
}

impl SpeakerTracker for NemotronSpeakerTrack {
    fn feed(&mut self, y: &[f32]) -> std::result::Result<(), String> {
        let (_n_frames, probs) = self
            .diarizer
            .feed(y, &mut self.state, false)
            .map_err(|e| e.to_string())?;
        if !probs.is_empty() {
            let n_spk = self.diarizer.config.num_speakers;
            self.buffer
                .push_frames(probs.chunks_exact(n_spk).map(|c| c.to_vec()));
        }
        Ok(())
    }

    fn label(&mut self, start: f64, end: f64) -> Option<String> {
        self.buffer.label(start, end)
    }

    fn reset(&mut self, t: f64) {
        if let Ok(st) = self.diarizer.init_streaming_state() {
            self.state = st;
        }
        self.buffer.reset(t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    mod synth {
        use std::fs;
        use std::path::{Path, PathBuf};
        use std::time::{SystemTime, UNIX_EPOCH};

        pub(super) fn tmp_dir(tag: &str) -> PathBuf {
            let ns = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let d = std::env::temp_dir().join(format!("tractus-nemotron-{tag}-{ns}"));
            fs::create_dir_all(&d).unwrap();
            d
        }

        pub(super) fn write_safetensors(
            path: &Path,
            tensors: &[(&str, &str, Vec<usize>, Vec<u8>)],
        ) {
            let mut header = serde_json::Map::new();
            let mut offset = 0usize;
            for (name, dtype, shape, bytes) in tensors {
                let end = offset + bytes.len();
                header.insert(
                    (*name).to_string(),
                    serde_json::json!({
                        "dtype": dtype,
                        "shape": shape,
                        "data_offsets": [offset, end]
                    }),
                );
                offset = end;
            }
            let header_bytes = serde_json::to_vec(&serde_json::Value::Object(header)).unwrap();
            let mut out = Vec::with_capacity(8 + header_bytes.len() + offset);
            out.extend_from_slice(&(header_bytes.len() as u64).to_le_bytes());
            out.extend_from_slice(&header_bytes);
            for (_, _, _, bytes) in tensors {
                out.extend_from_slice(bytes);
            }
            fs::write(path, out).unwrap();
        }

        pub(super) fn f32_bytes(len: usize, seed: f32) -> Vec<u8> {
            let mut out = Vec::with_capacity(len * 4);
            for i in 0..len {
                let v = ((i as f32) * 0.017 + seed).sin() * 0.08;
                out.extend_from_slice(&v.to_le_bytes());
            }
            out
        }

        pub(super) fn ones_f32_bytes(len: usize) -> Vec<u8> {
            let mut out = Vec::with_capacity(len * 4);
            for _ in 0..len {
                out.extend_from_slice(&1.0_f32.to_le_bytes());
            }
            out
        }

        pub(super) fn zeros_f32_bytes(len: usize) -> Vec<u8> {
            vec![0_u8; len * 4]
        }
    }

    #[cfg(target_os = "macos")]
    use synth::*;

    #[test]
    fn config_validation_and_presets_match_python() {
        let cfg = NemotronConfig::deserialize(serde_json::json!({})).unwrap();
        assert!(cfg.validate().is_ok());
        assert_eq!(StreamingPreset::Offline.tuple(), (340, 40, 40, 300));
        assert_eq!(StreamingPreset::Low.tuple(), (9, 4, 264, 222));
        assert_eq!(StreamingPreset::VeryLow.tuple(), (6, 2, 264, 222));
        assert_eq!(StreamingPreset::UltraLow.tuple(), (3, 1, 264, 222));

        let mut bad = cfg.clone();
        bad.modules_config.chunk_left_context = 1;
        assert!(bad.validate().is_err());

        let mut bad_cache = cfg;
        bad_cache.modules_config.spkcache_len = 8;
        assert!(bad_cache.validate().is_err());
    }

    #[test]
    fn aosc_select_indices_keeps_top_frames_and_marks_silence_disabled() {
        let cfg = NemotronModulesConfig {
            num_speakers: 2,
            spkcache_len: 6,
            spkcache_sil_frames_per_spk: 1,
            strong_boost_rate: 0.5,
            weak_boost_rate: 0.5,
            min_pos_scores_rate: 0.5,
            scores_boost_latest: 0.05,
            pred_score_threshold: 0.25,
            max_index: 99999,
            ..Default::default()
        };
        // 8 frames, 2 speakers: frames 0..3 spk0 active, 4..5 silent, 6..7 spk1 active
        let preds = [
            0.95, 0.02, // 0
            0.90, 0.03, // 1
            0.60, 0.10, // 2
            0.85, 0.05, // 3
            0.05, 0.05, // 4 (silence)
            0.05, 0.05, // 5 (silence)
            0.03, 0.92, // 6
            0.04, 0.88, // 7
        ];
        let (indices, disabled) = aosc_select_indices(&preds, 8, &cfg);
        assert_eq!(indices.len(), 6);
        assert_eq!(disabled.len(), 6);
        // spkcache_sil_frames_per_spk=1 x 2 speakers => 정확히 2개 무음 슬롯이 disabled=true
        let disabled_count = disabled.iter().filter(|&&d| d).count();
        assert_eq!(disabled_count, 2);
        let active: Vec<i32> = indices
            .iter()
            .zip(disabled.iter())
            .filter_map(|(&idx, &d)| (!d).then_some(idx))
            .collect();
        assert_eq!(active.len(), 4);
        assert!(active.contains(&6));
        assert!(active.contains(&7));
        assert!(active.iter().all(|&idx| idx < 8 && idx != 4 && idx != 5));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn synthetic_nemotron_gpu_streaming_aosc_and_speaker_track_release_memory() {
        if !crate::is_available() {
            return;
        }
        crate::clear_cache().unwrap();

        let dir = tmp_dir("synth");
        let feat_in = 8usize;
        let factor = 2usize;
        let d_model = 16i32;
        let n_heads = 2i32;
        let ff_exp = 2.0f32;
        let d_ff = (d_model as f32 * ff_exp) as i32;
        let tf_d = 8i32;
        let n_spk = 4usize;

        let cfg = serde_json::json!({
            "model_type": "nemotron_diarization",
            "num_speakers": n_spk,
            "dtype": "float32",
            "output_subsampling_factor": 1,
            "encoder_config": {
                "feat_in": feat_in,
                "d_model": d_model,
                "n_layers": 1,
                "n_heads": n_heads,
                "subsampling_factor": factor,
                "ff_expansion": ff_exp,
                "qkv_bias": false,
                "qk_norm": false,
                "pre_block_norm": true,
                "xscaling": true,
                "rope_base": 10000.0,
                "rotary_fraction": 1.0
            },
            "modules_config": {
                "num_speakers": n_spk,
                "fc_d_model": d_model,
                "tf_d_model": tf_d,
                "subsampling_factor": factor,
                "chunk_len": 2,
                "fifo_len": 2,
                "spkcache_len": 8,
                "spkcache_update_period": 2,
                "chunk_left_context": 0,
                "chunk_right_context": 1,
                "spkcache_sil_frames_per_spk": 1
            },
            "processor_config": {
                "feature_size": feat_in,
                "sampling_rate": 16000,
                "hop_length": 160,
                "n_fft": 32,
                "win_length": 24,
                "preemphasis": 0.97,
                "pad_to": 4
            }
        });
        fs::write(dir.join("config.json"), serde_json::to_vec_pretty(&cfg).unwrap()).unwrap();

        let dm = d_model as usize;
        let td = tf_d as usize;
        let n_freqs = 17usize;
        let tensors = vec![
            (
                "preprocessor.fb",
                "F32",
                vec![1, feat_in, n_freqs],
                ones_f32_bytes(feat_in * n_freqs),
            ),
            (
                "preprocessor.window",
                "F32",
                vec![24],
                f32_bytes(24, 0.2),
            ),
            (
                "encoder.pre_encode.proj.weight",
                "F32",
                vec![dm, feat_in * factor],
                f32_bytes(dm * feat_in * factor, 0.1),
            ),
            ("encoder.embed_norm.weight", "F32", vec![dm], ones_f32_bytes(dm)),
            ("encoder.embed_norm.bias", "F32", vec![dm], zeros_f32_bytes(dm)),
            ("encoder.final_norm.weight", "F32", vec![dm], ones_f32_bytes(dm)),
            ("encoder.final_norm.bias", "F32", vec![dm], zeros_f32_bytes(dm)),
            ("encoder.layers.0.norm1.weight", "F32", vec![dm], ones_f32_bytes(dm)),
            ("encoder.layers.0.norm1.bias", "F32", vec![dm], zeros_f32_bytes(dm)),
            ("encoder.layers.0.norm2.weight", "F32", vec![dm], ones_f32_bytes(dm)),
            ("encoder.layers.0.norm2.bias", "F32", vec![dm], zeros_f32_bytes(dm)),
            (
                "encoder.layers.0.attn.w_qkv.weight",
                "F32",
                vec![3 * dm, dm],
                f32_bytes(3 * dm * dm, 0.3),
            ),
            (
                "encoder.layers.0.attn.out_proj.weight",
                "F32",
                vec![dm, dm],
                f32_bytes(dm * dm, 0.4),
            ),
            (
                "encoder.layers.0.attn.out_proj.bias",
                "F32",
                vec![dm],
                zeros_f32_bytes(dm),
            ),
            (
                "encoder.layers.0.ffn.linear1.weight",
                "F32",
                vec![d_ff as usize, dm],
                f32_bytes((d_ff as usize) * dm, 0.5),
            ),
            (
                "encoder.layers.0.ffn.linear1.bias",
                "F32",
                vec![d_ff as usize],
                zeros_f32_bytes(d_ff as usize),
            ),
            (
                "encoder.layers.0.ffn.linear2.weight",
                "F32",
                vec![dm, d_ff as usize],
                f32_bytes(dm * (d_ff as usize), 0.6),
            ),
            (
                "encoder.layers.0.ffn.linear2.bias",
                "F32",
                vec![dm],
                zeros_f32_bytes(dm),
            ),
            (
                "sortformer_modules.encoder_proj.weight",
                "F32",
                vec![td, dm],
                f32_bytes(td * dm, 0.7),
            ),
            (
                "sortformer_modules.encoder_proj.bias",
                "F32",
                vec![td],
                zeros_f32_bytes(td),
            ),
            (
                "sortformer_modules.subpixel_upsample.weight",
                "F32",
                vec![td * factor, 3, td],
                f32_bytes(td * factor * 3 * td, 0.8),
            ),
            (
                "sortformer_modules.subpixel_upsample.bias",
                "F32",
                vec![td * factor],
                zeros_f32_bytes(td * factor),
            ),
            (
                "sortformer_modules.first_hidden_to_hidden.weight",
                "F32",
                vec![td, td],
                f32_bytes(td * td, 0.9),
            ),
            (
                "sortformer_modules.first_hidden_to_hidden.bias",
                "F32",
                vec![td],
                zeros_f32_bytes(td),
            ),
            (
                "sortformer_modules.single_hidden_to_spks.weight",
                "F32",
                vec![n_spk, td],
                f32_bytes(n_spk * td, 1.0),
            ),
            (
                "sortformer_modules.single_hidden_to_spks.bias",
                "F32",
                vec![n_spk],
                zeros_f32_bytes(n_spk),
            ),
            (
                "sortformer_modules.learnable_sil_emb",
                "F32",
                vec![dm],
                f32_bytes(dm, 1.1),
            ),
        ];
        write_safetensors(&dir.join("model.safetensors"), &tensors);

        {
            let mut model = NemotronDiarizerMlx::load(&dir).unwrap();
            // 1. Bool 마스크 포함 single-window sdpa_masked 검증
            let x_data = f32_bytes(feat_in * 7, 1.5);
            let x_f32: Vec<f32> = x_data
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
                .collect();
            let feat_mx = MlxArray::from_f32(&x_f32, &[1, feat_in as i32, 7]).unwrap();
            let sw = model.forward_single_window(&feat_mx, 5).unwrap();
            sw.eval().unwrap();
            assert_eq!(sw.shape(), vec![1, 8, n_spk as i32]);
            let sw_vec = sw.to_vec_f32(&model.stream).unwrap();
            assert!(sw_vec.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
            // 6..8 프레임은 valid_frames=5 이후라 마스킹돼 0이어야 한다 (ceil(5/2)*2 = 6).
            assert!(sw_vec[6 * n_spk..].iter().all(|&v| v == 0.0));

            // 2. AOSC 압축까지 유도하는 긴 스트리밍 오디오 (fifo_len=2, spkcache_len=8 => 12 sub frames 이상)
            let pcm: Vec<f32> = (0..16_000)
                .map(|i| 0.25 * ((i as f32) * 0.05).sin())
                .collect();
            let (nf, probs) = model.generate_probs(&pcm).unwrap();
            assert_eq!(nf, pcm.len() / 160);
            assert_eq!(probs.len(), nf * n_spk);
            assert!(probs.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
            let turns = model.diarize(&pcm, Some(2)).unwrap();
            assert!(turns.len() <= pcm.len() / 160);

            // 3. NemotronSpeakerTrack reset/feed/label 동작 확인
            let mut tracker = NemotronSpeakerTrack::load(&dir).unwrap();
            tracker.feed(&pcm[..8_000]).unwrap();
            let _ = tracker.label(0.0, 0.5);
            tracker.reset(1.0);
        }

        let _ = fs::remove_dir_all(&dir);
        crate::clear_cache().unwrap();
    }
}
