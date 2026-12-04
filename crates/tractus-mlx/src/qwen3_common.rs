//! Qwen3-ASR · Qwen3-ForcedAligner 공용 MLX 백본 (양자화 Linear/Embedding, KvCache, AudioEncoder, TextModel).

use crate::error::{MlxError, Result};
use crate::mlx::{
    add, arange, argmax_axis, concatenate_axis, conv2d, cos, dequantize_affine, expand_dims_axes,
    gelu, layer_norm, matmul, multiply, quantized_matmul_affine, reshape, rms_norm, rope, sdpa,
    sdpa_masked, sigmoid, sin, slice, slice_update, squeeze_axes, stack_axis, take_axis,
    transpose_axes, zeros, MlxArray, MlxDtype, Stream,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Deserialize)]
pub struct QuantConfig {
    pub group_size: i32,
    pub bits: i32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AudioEncoderConfig {
    #[serde(default = "d_1024")]
    pub d_model: i32,
    #[serde(default = "d_24")]
    pub encoder_layers: usize,
    #[serde(default = "d_16")]
    pub encoder_attention_heads: i32,
    #[serde(default = "d_4096")]
    pub encoder_ffn_dim: i32,
    #[serde(default = "d_480")]
    pub downsample_hidden_size: i32,
    #[serde(default = "d_1500")]
    pub max_source_positions: i32,
    #[serde(default = "d_128")]
    pub num_mel_bins: usize,
    #[serde(default = "d_50")]
    pub n_window: usize,
    #[serde(default = "d_800")]
    pub n_window_infer: usize,
    #[serde(default = "d_1024")]
    pub output_dim: i32,
}

fn d_1024() -> i32 {
    1024
}
fn d_24() -> usize {
    24
}
fn d_16() -> i32 {
    16
}
fn d_4096() -> i32 {
    4096
}
fn d_480() -> i32 {
    480
}
fn d_1500() -> i32 {
    1500
}
fn d_128() -> usize {
    128
}
fn d_50() -> usize {
    50
}
fn d_800() -> usize {
    800
}

#[derive(Debug, Clone, Deserialize)]
pub struct TextConfig {
    pub hidden_size: i32,
    pub num_hidden_layers: usize,
    pub num_attention_heads: i32,
    pub num_key_value_heads: i32,
    #[serde(default)]
    pub head_dim: Option<i32>,
    #[serde(default = "d_rms_eps")]
    pub rms_norm_eps: f32,
    #[serde(default = "d_rope_theta")]
    pub rope_theta: f32,
    #[serde(default = "d_true")]
    pub tie_word_embeddings: bool,
}

impl TextConfig {
    pub fn resolved_head_dim(&self) -> i32 {
        self.head_dim
            .unwrap_or_else(|| self.hidden_size / self.num_attention_heads.max(1))
    }
}

fn d_rms_eps() -> f32 {
    1e-6
}
fn d_rope_theta() -> f32 {
    1_000_000.0
}
fn d_true() -> bool {
    true
}

/// 양자화(affine) 또는 비양자화(bf16/f16/f32) Linear 레이어.
/// 양자화 zero-point(`{prefix}.biases`)와 가산 bias(`{prefix}.bias`)를 엄격히 구분한다.
pub enum LinearLayer {
    Quant {
        weight: MlxArray,
        scales: MlxArray,
        biases: Option<MlxArray>,
        linear_bias: Option<MlxArray>,
        group_size: i32,
        bits: i32,
    },
    Dense {
        weight_t: MlxArray,
        bias: Option<MlxArray>,
    },
}

impl LinearLayer {
    pub fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        q: Option<&QuantConfig>,
        s: &Stream,
    ) -> Result<Self> {
        let weight = weights
            .remove(&format!("{prefix}.weight"))
            .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.weight")))?;
        let linear_bias = weights.remove(&format!("{prefix}.bias"));

        if let Some(scales) = weights.remove(&format!("{prefix}.scales")) {
            let qc = q.ok_or_else(|| {
                MlxError::Model(format!(
                    "양자화 가중치({prefix}.scales)가 있으나 quantization 설정이 없습니다"
                ))
            })?;
            let biases = weights.remove(&format!("{prefix}.biases"));
            Ok(Self::Quant {
                weight,
                scales,
                biases,
                linear_bias,
                group_size: qc.group_size,
                bits: qc.bits,
            })
        } else {
            let weight_t = transpose_axes(&weight, &[1, 0], s)?;
            weight_t.eval()?;
            Ok(Self::Dense {
                weight_t,
                bias: linear_bias,
            })
        }
    }

    pub fn forward(&self, x: &MlxArray, s: &Stream) -> Result<MlxArray> {
        match self {
            Self::Quant {
                weight,
                scales,
                biases,
                linear_bias,
                group_size,
                bits,
            } => {
                let target = scales.dtype();
                let x_in = if x.dtype() == target {
                    x.clone()
                } else {
                    x.astype(target, s)?
                };
                let mut y = quantized_matmul_affine(
                    &x_in,
                    weight,
                    scales,
                    biases.as_ref(),
                    true,
                    *group_size,
                    *bits,
                    s,
                )?;
                if let Some(b) = linear_bias {
                    let b_cast = if b.dtype() == y.dtype() {
                        b.clone()
                    } else {
                        b.astype(y.dtype(), s)?
                    };
                    y = add(&y, &b_cast, s)?;
                }
                Ok(y)
            }
            Self::Dense { weight_t, bias } => {
                let mut y = matmul(x, weight_t, s)?;
                if let Some(b) = bias {
                    y = add(&y, b, s)?;
                }
                Ok(y)
            }
        }
    }
}

/// 양자화(affine) 또는 비양자화 Embedding 레이어 (`as_linear` 포함).
pub enum EmbeddingLayer {
    Quant {
        weight: MlxArray,
        scales: MlxArray,
        biases: Option<MlxArray>,
        group_size: i32,
        bits: i32,
    },
    Dense {
        weight: MlxArray,
        weight_t: MlxArray,
    },
}

impl EmbeddingLayer {
    pub fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        q: Option<&QuantConfig>,
        s: &Stream,
    ) -> Result<Self> {
        let weight = weights
            .remove(&format!("{prefix}.weight"))
            .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.weight")))?;
        if let Some(scales) = weights.remove(&format!("{prefix}.scales")) {
            let qc = q.ok_or_else(|| {
                MlxError::Model(format!(
                    "양자화 임베딩({prefix}.scales)이 있으나 quantization 설정이 없습니다"
                ))
            })?;
            let biases = weights.remove(&format!("{prefix}.biases"));
            Ok(Self::Quant {
                weight,
                scales,
                biases,
                group_size: qc.group_size,
                bits: qc.bits,
            })
        } else {
            let weight_t = transpose_axes(&weight, &[1, 0], s)?;
            weight_t.eval()?;
            Ok(Self::Dense { weight, weight_t })
        }
    }

    pub fn forward(&self, ids: &MlxArray, s: &Stream) -> Result<MlxArray> {
        match self {
            Self::Quant {
                weight,
                scales,
                biases,
                group_size,
                bits,
            } => {
                let w = take_axis(weight, ids, 0, s)?;
                let sc = take_axis(scales, ids, 0, s)?;
                let bi = match biases {
                    Some(b) => Some(take_axis(b, ids, 0, s)?),
                    None => None,
                };
                dequantize_affine(&w, &sc, bi.as_ref(), *group_size, *bits, s)
            }
            Self::Dense { weight, .. } => take_axis(weight, ids, 0, s),
        }
    }

    pub fn as_linear(&self, x: &MlxArray, s: &Stream) -> Result<MlxArray> {
        match self {
            Self::Quant {
                weight,
                scales,
                biases,
                group_size,
                bits,
            } => {
                let target = scales.dtype();
                let x_in = if x.dtype() == target {
                    x.clone()
                } else {
                    x.astype(target, s)?
                };
                quantized_matmul_affine(
                    &x_in,
                    weight,
                    scales,
                    biases.as_ref(),
                    true,
                    *group_size,
                    *bits,
                    s,
                )
            }
            Self::Dense { weight_t, .. } => matmul(x, weight_t, s),
        }
    }
}

/// 동적 확장 `KvCache` (`[B, n_kv_heads, T, head_dim]`, step=256).
pub struct KvCache {
    keys: Option<MlxArray>,
    values: Option<MlxArray>,
    pub offset: i32,
    step: i32,
}

impl KvCache {
    pub fn new() -> Self {
        Self::with_step(256)
    }

    pub fn with_step(step: i32) -> Self {
        Self {
            keys: None,
            values: None,
            offset: 0,
            step: step.max(1),
        }
    }

    pub fn update_and_fetch(
        &mut self,
        k: &MlxArray,
        v: &MlxArray,
        s: &Stream,
    ) -> Result<(MlxArray, MlxArray)> {
        let shape = k.shape();
        if shape.len() != 4 {
            return Err(MlxError::Runtime(format!(
                "KvCache expected 4D tensor, got {shape:?}"
            )));
        }
        let b = shape[0];
        let h_kv = shape[1];
        let l = shape[2];
        let d_k = shape[3];
        let d_v = v.shape().get(3).copied().unwrap_or(d_k);

        let prev = self.offset;
        let next = prev + l;

        let cap = self
            .keys
            .as_ref()
            .and_then(|arr| arr.shape().get(2).copied())
            .unwrap_or(0);

        if self.keys.is_none() || next > cap {
            let new_cap = ((next + self.step - 1) / self.step) * self.step;
            let k_pad = zeros(&[b, h_kv, new_cap - prev, d_k], k.dtype(), s)?;
            let v_pad = zeros(&[b, h_kv, new_cap - prev, d_v], v.dtype(), s)?;
            let (new_k, new_v) = if prev > 0 {
                let old_k = slice(
                    self.keys.as_ref().unwrap(),
                    &[0, 0, 0, 0],
                    &[b, h_kv, prev, d_k],
                    &[1, 1, 1, 1],
                    s,
                )?;
                let old_v = slice(
                    self.values.as_ref().unwrap(),
                    &[0, 0, 0, 0],
                    &[b, h_kv, prev, d_v],
                    &[1, 1, 1, 1],
                    s,
                )?;
                (
                    concatenate_axis(&[&old_k, &k_pad], 2, s)?,
                    concatenate_axis(&[&old_v, &v_pad], 2, s)?,
                )
            } else {
                (k_pad, v_pad)
            };
            self.keys = Some(new_k);
            self.values = Some(new_v);
        }

        let k_buf = self.keys.take().unwrap();
        let v_buf = self.values.take().unwrap();
        let updated_k = slice_update(
            &k_buf,
            k,
            &[0, 0, prev, 0],
            &[b, h_kv, next, d_k],
            &[1, 1, 1, 1],
            s,
        )?;
        let updated_v = slice_update(
            &v_buf,
            v,
            &[0, 0, prev, 0],
            &[b, h_kv, next, d_v],
            &[1, 1, 1, 1],
            s,
        )?;
        self.offset = next;
        let k_view = slice(&updated_k, &[0, 0, 0, 0], &[b, h_kv, next, d_k], &[1; 4], s)?;
        let v_view = slice(&updated_v, &[0, 0, 0, 0], &[b, h_kv, next, d_v], &[1; 4], s)?;
        self.keys = Some(updated_k);
        self.values = Some(updated_v);
        Ok((k_view, v_view))
    }
}

impl Default for KvCache {
    fn default() -> Self {
        Self::new()
    }
}

/// Qwen3 AudioEncoder CNN 출력 프레임 길이 (`qwen3_asr.py::_get_feat_extract_output_lengths` 1:1).
/// `input_len`이 100의 배수여도 Python 음수 floor division (`-1 // 2 == -1`)과 일치하도록 부호 있는 연산을 사용한다.
pub fn feat_extract_output_len(input_len: usize) -> usize {
    let il = input_len as isize;
    let leave = il % 100;
    let feat = (leave - 1).div_euclid(2) + 1;
    let mid = (feat - 1).div_euclid(2) + 1;
    let out = (mid - 1).div_euclid(2) + 1 + (il / 100) * 13;
    out.max(0) as usize
}

/// 사인·코사인 위치 임베딩 (`length x channels`, F32) 생성.
pub fn build_sinusoids(length: i32, channels: i32, max_timescale: f32, s: &Stream) -> Result<MlxArray> {
    if channels <= 0 || channels % 2 != 0 {
        return Err(MlxError::Model(format!(
            "SinusoidalPositionEmbedding은 짝수 channels 필요: {channels}"
        )));
    }
    let half = channels / 2;
    let inc = if half > 1 {
        max_timescale.ln() / ((half - 1) as f32)
    } else {
        0.0
    };
    let idx = arange(0.0, half as f64, 1.0, MlxDtype::Float32, s)?;
    let neg_inc = MlxArray::scalar_f32(-inc)?;
    let arg = multiply(&idx, &neg_inc, s)?;
    let inv = crate::mlx::exp(&arg, s)?;
    let pos = arange(0.0, length as f64, 1.0, MlxDtype::Float32, s)?;
    let pos_col = expand_dims_axes(&pos, &[1], s)?;
    let inv_row = expand_dims_axes(&inv, &[0], s)?;
    let scaled = multiply(&pos_col, &inv_row, s)?;
    let s_part = sin(&scaled, s)?;
    let c_part = cos(&scaled, s)?;
    let out = concatenate_axis(&[&s_part, &c_part], 1, s)?;
    out.eval()?;
    Ok(out)
}

struct Conv2dBias {
    weight: MlxArray,
    bias: MlxArray,
}

impl Conv2dBias {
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
        let y = conv2d(x, &self.weight, (2, 2), (1, 1), (1, 1), 1, s)?;
        add(&y, &self.bias, s)
    }
}

struct AudioAttention {
    q_proj: LinearLayer,
    k_proj: LinearLayer,
    v_proj: LinearLayer,
    out_proj: LinearLayer,
    num_heads: i32,
    head_dim: i32,
    scale_arr: MlxArray,
}

impl AudioAttention {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        cfg: &AudioEncoderConfig,
        s: &Stream,
    ) -> Result<Self> {
        let head_dim = cfg.d_model / cfg.encoder_attention_heads;
        let scale_f = (head_dim as f32).powf(-0.5);
        let scale_arr = MlxArray::scalar_f32(scale_f)?;
        scale_arr.eval()?;
        Ok(Self {
            q_proj: LinearLayer::take(weights, &format!("{prefix}.q_proj"), None, s)?,
            k_proj: LinearLayer::take(weights, &format!("{prefix}.k_proj"), None, s)?,
            v_proj: LinearLayer::take(weights, &format!("{prefix}.v_proj"), None, s)?,
            out_proj: LinearLayer::take(weights, &format!("{prefix}.out_proj"), None, s)?,
            num_heads: cfg.encoder_attention_heads,
            head_dim,
            scale_arr,
        })
    }

    fn forward(&self, x: &MlxArray, mask: Option<&MlxArray>, s: &Stream) -> Result<MlxArray> {
        let sh = x.shape();
        let b = sh[0];
        let seq_len = sh[1];
        let q_raw = self.q_proj.forward(x, s)?;
        let q = multiply(&q_raw, &self.scale_arr, s)?;
        let k = self.k_proj.forward(x, s)?;
        let v = self.v_proj.forward(x, s)?;

        let q = transpose_axes(
            &reshape(&q, &[b, seq_len, self.num_heads, self.head_dim], s)?,
            &[0, 2, 1, 3],
            s,
        )?;
        let k = transpose_axes(
            &reshape(&k, &[b, seq_len, self.num_heads, self.head_dim], s)?,
            &[0, 2, 1, 3],
            s,
        )?;
        let v = transpose_axes(
            &reshape(&v, &[b, seq_len, self.num_heads, self.head_dim], s)?,
            &[0, 2, 1, 3],
            s,
        )?;

        let attn = sdpa_masked(&q, &k, &v, 1.0, mask, false, s)?;
        let attn = transpose_axes(&attn, &[0, 2, 1, 3], s)?;
        let attn = reshape(&attn, &[b, seq_len, self.num_heads * self.head_dim], s)?;
        self.out_proj.forward(&attn, s)
    }
}

struct AudioEncoderLayer {
    self_attn: AudioAttention,
    self_attn_ln_w: MlxArray,
    self_attn_ln_b: MlxArray,
    fc1: LinearLayer,
    fc2: LinearLayer,
    final_ln_w: MlxArray,
    final_ln_b: MlxArray,
}

impl AudioEncoderLayer {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        layer_idx: usize,
        cfg: &AudioEncoderConfig,
        s: &Stream,
    ) -> Result<Self> {
        let p = format!("audio_tower.layers.{layer_idx}");
        Ok(Self {
            self_attn: AudioAttention::take(weights, &format!("{p}.self_attn"), cfg, s)?,
            self_attn_ln_w: weights
                .remove(&format!("{p}.self_attn_layer_norm.weight"))
                .ok_or_else(|| MlxError::Model(format!("가중치 누락: {p}.self_attn_layer_norm.weight")))?,
            self_attn_ln_b: weights
                .remove(&format!("{p}.self_attn_layer_norm.bias"))
                .ok_or_else(|| MlxError::Model(format!("가중치 누락: {p}.self_attn_layer_norm.bias")))?,
            fc1: LinearLayer::take(weights, &format!("{p}.fc1"), None, s)?,
            fc2: LinearLayer::take(weights, &format!("{p}.fc2"), None, s)?,
            final_ln_w: weights
                .remove(&format!("{p}.final_layer_norm.weight"))
                .ok_or_else(|| MlxError::Model(format!("가중치 누락: {p}.final_layer_norm.weight")))?,
            final_ln_b: weights
                .remove(&format!("{p}.final_layer_norm.bias"))
                .ok_or_else(|| MlxError::Model(format!("가중치 누락: {p}.final_layer_norm.bias")))?,
        })
    }

    fn forward(&self, x: &MlxArray, mask: Option<&MlxArray>, s: &Stream) -> Result<MlxArray> {
        let h1 = layer_norm(
            x,
            Some(&self.self_attn_ln_w),
            Some(&self.self_attn_ln_b),
            1e-5,
            s,
        )?;
        let attn = self.self_attn.forward(&h1, mask, s)?;
        let h = add(x, &attn, s)?;

        let h2 = layer_norm(&h, Some(&self.final_ln_w), Some(&self.final_ln_b), 1e-5, s)?;
        let ffn = self.fc2.forward(&gelu(&self.fc1.forward(&h2, s)?, s)?, s)?;
        add(&h, &ffn, s)
    }
}

/// Qwen3-ASR / ForcedAligner 공용 오디오 인코더 (`audio_tower`, Python `mlx-audio` 동일 Float32 정밀도).
pub struct AudioEncoder {
    cfg: AudioEncoderConfig,
    conv2d1: Conv2dBias,
    conv2d2: Conv2dBias,
    conv2d3: Conv2dBias,
    conv_out: LinearLayer,
    pos_emb: MlxArray,
    layers: Vec<AudioEncoderLayer>,
    ln_post_w: MlxArray,
    ln_post_b: MlxArray,
    proj1: LinearLayer,
    proj2: LinearLayer,
}

impl AudioEncoder {
    pub fn take(
        weights: &mut HashMap<String, MlxArray>,
        cfg: &AudioEncoderConfig,
        s: &Stream,
    ) -> Result<Self> {
        let conv2d1 = Conv2dBias::take(weights, "audio_tower.conv2d1")?;
        let conv2d2 = Conv2dBias::take(weights, "audio_tower.conv2d2")?;
        let conv2d3 = Conv2dBias::take(weights, "audio_tower.conv2d3")?;
        let conv_out = LinearLayer::take(weights, "audio_tower.conv_out", None, s)?;
        let pos_emb = build_sinusoids(cfg.max_source_positions, cfg.d_model, 10000.0, s)?;

        let mut layers = Vec::with_capacity(cfg.encoder_layers);
        for i in 0..cfg.encoder_layers {
            layers.push(AudioEncoderLayer::take(weights, i, cfg, s)?);
        }
        let ln_post_w = weights
            .remove("audio_tower.ln_post.weight")
            .ok_or_else(|| MlxError::Model("가중치 누락: audio_tower.ln_post.weight".into()))?;
        let ln_post_b = weights
            .remove("audio_tower.ln_post.bias")
            .ok_or_else(|| MlxError::Model("가중치 누락: audio_tower.ln_post.bias".into()))?;
        let proj1 = LinearLayer::take(weights, "audio_tower.proj1", None, s)?;
        let proj2 = LinearLayer::take(weights, "audio_tower.proj2", None, s)?;

        Ok(Self {
            cfg: cfg.clone(),
            conv2d1,
            conv2d2,
            conv2d3,
            conv_out,
            pos_emb,
            layers,
            ln_post_w,
            ln_post_b,
            proj1,
            proj2,
        })
    }

    pub fn forward(
        &self,
        mel_1_f_t: &[f32],
        n_mels: usize,
        n_frames: usize,
        s: &Stream,
    ) -> Result<MlxArray> {
        if n_frames == 0 || mel_1_f_t.is_empty() {
            return Err(MlxError::Model("빈 오디오 멜 스펙트로그램".into()));
        }
        let chunk_size = self.cfg.n_window * 2;
        let num_chunks = n_frames.div_ceil(chunk_size);
        let mut chunk_lens = Vec::with_capacity(num_chunks);
        for j in 0..num_chunks {
            if j == num_chunks - 1 {
                let rem = n_frames % chunk_size;
                chunk_lens.push(if rem == 0 { chunk_size } else { rem });
            } else {
                chunk_lens.push(chunk_size);
            }
        }
        let max_chunk_len = *chunk_lens.iter().max().unwrap();

        let mut packed = vec![0.0_f32; num_chunks * n_mels * max_chunk_len];
        let mut pos = 0usize;
        for (c_idx, &clen) in chunk_lens.iter().enumerate() {
            for m in 0..n_mels {
                let dst_off = (c_idx * n_mels + m) * max_chunk_len;
                let src_off = m * n_frames + pos;
                packed[dst_off..dst_off + clen].copy_from_slice(&mel_1_f_t[src_off..src_off + clen]);
            }
            pos += clen;
        }

        let x = MlxArray::from_f32(
            &packed,
            &[num_chunks as i32, n_mels as i32, max_chunk_len as i32, 1],
        )?;

        let x = gelu(&self.conv2d1.forward(&x, s)?, s)?;
        let x = gelu(&self.conv2d2.forward(&x, s)?, s)?;
        let x = gelu(&self.conv2d3.forward(&x, s)?, s)?;

        let sh = x.shape();
        let (b, f, t, c) = (sh[0], sh[1], sh[2], sh[3]);
        // [b, f, t, c] -> transpose(0, 2, 3, 1) -> [b, t, c, f] -> reshape [b, t, c * f]
        let x = transpose_axes(&x, &[0, 2, 3, 1], s)?;
        let x = reshape(&x, &[b, t, c * f], s)?;
        let x = self.conv_out.forward(&x, s)?;

        let pos_slice = slice(&self.pos_emb, &[0, 0], &[t, self.cfg.d_model], &[1, 1], s)?;
        let pos_b = expand_dims_axes(&pos_slice, &[0], s)?;
        let x = add(&x, &pos_b, s)?;

        let cnn_lens: Vec<usize> = chunk_lens.iter().map(|&l| feat_extract_output_len(l)).collect();
        let max_len_after_cnn = *cnn_lens.iter().max().unwrap_or(&1);

        let hidden = if num_chunks == 1 {
            let valid = cnn_lens[0] as i32;
            let s0 = slice(&x, &[0, 0, 0], &[1, valid, self.cfg.d_model], &[1, 1, 1], s)?;
            squeeze_axes(&s0, &[0], s)?
        } else {
            let mut parts = Vec::with_capacity(num_chunks);
            for (i, &valid_u) in cnn_lens.iter().enumerate() {
                let valid = valid_u as i32;
                let part = slice(
                    &x,
                    &[i as i32, 0, 0],
                    &[i as i32 + 1, valid, self.cfg.d_model],
                    &[1, 1, 1],
                    s,
                )?;
                parts.push(squeeze_axes(&part, &[0], s)?);
            }
            let refs: Vec<&MlxArray> = parts.iter().collect();
            concatenate_axis(&refs, 0, s)?
        };

        let seq_len = hidden.shape()[0] as usize;
        let window_aftercnn = max_len_after_cnn * (self.cfg.n_window_infer / (self.cfg.n_window * 2));
        let mask_opt = if window_aftercnn > 0 && seq_len > window_aftercnn {
            let mut mask_data = vec![-1e9_f32; seq_len * seq_len];
            let mut off = 0usize;
            while off < seq_len {
                let end = (off + window_aftercnn).min(seq_len);
                for r in off..end {
                    let row_off = r * seq_len;
                    mask_data[row_off + off..row_off + end].fill(0.0);
                }
                off = end;
            }
            Some(MlxArray::from_f32(
                &mask_data,
                &[1, 1, seq_len as i32, seq_len as i32],
            )?)
        } else {
            None
        };

        let mut h = expand_dims_axes(&hidden, &[0], s)?;
        for layer in &self.layers {
            h = layer.forward(&h, mask_opt.as_ref(), s)?;
        }
        let h = squeeze_axes(&h, &[0], s)?;
        let h = layer_norm(&h, Some(&self.ln_post_w), Some(&self.ln_post_b), 1e-5, s)?;
        let h = gelu(&self.proj1.forward(&h, s)?, s)?;
        self.proj2.forward(&h, s)
    }
}

struct TextAttention {
    q_proj: LinearLayer,
    k_proj: LinearLayer,
    v_proj: LinearLayer,
    o_proj: LinearLayer,
    q_norm: MlxArray,
    k_norm: MlxArray,
    n_heads: i32,
    n_kv_heads: i32,
    head_dim: i32,
    scale: f32,
    eps: f32,
    rope_theta: f32,
}

impl TextAttention {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        cfg: &TextConfig,
        q: Option<&QuantConfig>,
        s: &Stream,
    ) -> Result<Self> {
        let head_dim = cfg.resolved_head_dim();
        Ok(Self {
            q_proj: LinearLayer::take(weights, &format!("{prefix}.q_proj"), q, s)?,
            k_proj: LinearLayer::take(weights, &format!("{prefix}.k_proj"), q, s)?,
            v_proj: LinearLayer::take(weights, &format!("{prefix}.v_proj"), q, s)?,
            o_proj: LinearLayer::take(weights, &format!("{prefix}.o_proj"), q, s)?,
            q_norm: weights
                .remove(&format!("{prefix}.q_norm.weight"))
                .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.q_norm.weight")))?,
            k_norm: weights
                .remove(&format!("{prefix}.k_norm.weight"))
                .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.k_norm.weight")))?,
            n_heads: cfg.num_attention_heads,
            n_kv_heads: cfg.num_key_value_heads,
            head_dim,
            scale: (head_dim as f32).powf(-0.5),
            eps: cfg.rms_norm_eps,
            rope_theta: cfg.rope_theta,
        })
    }

    fn forward(
        &self,
        x: &MlxArray,
        cache: Option<&mut KvCache>,
        s: &Stream,
    ) -> Result<MlxArray> {
        let sh = x.shape();
        let b = sh[0];
        let seq_len = sh[1];

        let q = self.q_proj.forward(x, s)?;
        let k = self.k_proj.forward(x, s)?;
        let v = self.v_proj.forward(x, s)?;

        let q = reshape(&q, &[b, seq_len, self.n_heads, self.head_dim], s)?;
        let q = rms_norm(&q, Some(&self.q_norm), self.eps, s)?;
        let q = transpose_axes(&q, &[0, 2, 1, 3], s)?;

        let k = reshape(&k, &[b, seq_len, self.n_kv_heads, self.head_dim], s)?;
        let k = rms_norm(&k, Some(&self.k_norm), self.eps, s)?;
        let k = transpose_axes(&k, &[0, 2, 1, 3], s)?;

        let v = reshape(&v, &[b, seq_len, self.n_kv_heads, self.head_dim], s)?;
        let v = transpose_axes(&v, &[0, 2, 1, 3], s)?;

        let offset = cache.as_ref().map_or(0, |c| c.offset);
        let q = rope(&q, self.head_dim, false, self.rope_theta, 1.0, offset, s)?;
        let k = rope(&k, self.head_dim, false, self.rope_theta, 1.0, offset, s)?;

        let (k, v) = if let Some(c) = cache {
            c.update_and_fetch(&k, &v, s)?
        } else {
            (k, v)
        };

        let out = sdpa(&q, &k, &v, self.scale, seq_len > 1, s)?;
        let out = transpose_axes(&out, &[0, 2, 1, 3], s)?;
        let out = reshape(&out, &[b, seq_len, self.n_heads * self.head_dim], s)?;
        self.o_proj.forward(&out, s)
    }
}

struct TextMlp {
    gate_proj: LinearLayer,
    up_proj: LinearLayer,
    down_proj: LinearLayer,
}

impl TextMlp {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        q: Option<&QuantConfig>,
        s: &Stream,
    ) -> Result<Self> {
        Ok(Self {
            gate_proj: LinearLayer::take(weights, &format!("{prefix}.gate_proj"), q, s)?,
            up_proj: LinearLayer::take(weights, &format!("{prefix}.up_proj"), q, s)?,
            down_proj: LinearLayer::take(weights, &format!("{prefix}.down_proj"), q, s)?,
        })
    }

    fn forward(&self, x: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let gate = self.gate_proj.forward(x, s)?;
        let sig = sigmoid(&gate, s)?;
        let silu_gate = multiply(&gate, &sig, s)?;
        let up = self.up_proj.forward(x, s)?;
        let hidden = multiply(&silu_gate, &up, s)?;
        self.down_proj.forward(&hidden, s)
    }
}

struct TextDecoderLayer {
    self_attn: TextAttention,
    mlp: TextMlp,
    input_layernorm: MlxArray,
    post_attention_layernorm: MlxArray,
    eps: f32,
}

impl TextDecoderLayer {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        layer_idx: usize,
        cfg: &TextConfig,
        q: Option<&QuantConfig>,
        s: &Stream,
    ) -> Result<Self> {
        let p = format!("model.layers.{layer_idx}");
        Ok(Self {
            self_attn: TextAttention::take(weights, &format!("{p}.self_attn"), cfg, q, s)?,
            mlp: TextMlp::take(weights, &format!("{p}.mlp"), q, s)?,
            input_layernorm: weights
                .remove(&format!("{p}.input_layernorm.weight"))
                .ok_or_else(|| MlxError::Model(format!("가중치 누락: {p}.input_layernorm.weight")))?,
            post_attention_layernorm: weights
                .remove(&format!("{p}.post_attention_layernorm.weight"))
                .ok_or_else(|| {
                    MlxError::Model(format!("가중치 누락: {p}.post_attention_layernorm.weight"))
                })?,
            eps: cfg.rms_norm_eps,
        })
    }

    fn forward(
        &self,
        x: &MlxArray,
        cache: Option<&mut KvCache>,
        s: &Stream,
    ) -> Result<MlxArray> {
        let normed = rms_norm(x, Some(&self.input_layernorm), self.eps, s)?;
        let attn_out = self.self_attn.forward(&normed, cache, s)?;
        let h = add(x, &attn_out, s)?;
        let post = rms_norm(&h, Some(&self.post_attention_layernorm), self.eps, s)?;
        let mlp_out = self.mlp.forward(&post, s)?;
        add(&h, &mlp_out, s)
    }
}

/// Qwen3-ASR / ForcedAligner 공용 LLM 디코더 (`model`).
pub struct Qwen3TextModel {
    pub embed_tokens: EmbeddingLayer,
    layers: Vec<TextDecoderLayer>,
    norm: MlxArray,
    eps: f32,
}

impl Qwen3TextModel {
    pub fn take(
        weights: &mut HashMap<String, MlxArray>,
        cfg: &TextConfig,
        q: Option<&QuantConfig>,
        s: &Stream,
    ) -> Result<Self> {
        let embed_tokens = EmbeddingLayer::take(weights, "model.embed_tokens", q, s)?;
        let mut layers = Vec::with_capacity(cfg.num_hidden_layers);
        for i in 0..cfg.num_hidden_layers {
            layers.push(TextDecoderLayer::take(weights, i, cfg, q, s)?);
        }
        let norm = weights
            .remove("model.norm.weight")
            .ok_or_else(|| MlxError::Model("가중치 누락: model.norm.weight".into()))?;
        Ok(Self {
            embed_tokens,
            layers,
            norm,
            eps: cfg.rms_norm_eps,
        })
    }

    pub fn num_layers(&self) -> usize {
        self.layers.len()
    }

    pub fn forward_embeds(
        &self,
        inputs_embeds: &MlxArray,
        mut cache: Option<&mut [KvCache]>,
        s: &Stream,
    ) -> Result<MlxArray> {
        if let Some(ref c) = cache {
            if c.len() != self.layers.len() {
                return Err(MlxError::Runtime(format!(
                    "KvCache layer count {} != {}",
                    c.len(),
                    self.layers.len()
                )));
            }
        }
        let mut h = inputs_embeds.clone();
        for (i, layer) in self.layers.iter().enumerate() {
            let layer_cache = cache.as_deref_mut().map(|slice| &mut slice[i]);
            h = layer.forward(&h, layer_cache, s)?;
        }
        rms_norm(&h, Some(&self.norm), self.eps, s)
    }
}

/// `<|audio_pad|>` 토큰 자리에 오디오 인코더 특징을 끼워 넣는다 (`_build_inputs_embeds`).
pub fn merge_audio_embeds(
    text_embeds: &MlxArray,
    input_ids: &[u32],
    audio_token_id: u32,
    audio_features: &MlxArray,
    s: &Stream,
) -> Result<MlxArray> {
    let sh = text_embeds.shape();
    if sh.len() != 3 || sh[0] != 1 {
        return Err(MlxError::Runtime(format!(
            "merge_audio_embeds expects [1, L, H], got {sh:?}"
        )));
    }
    let seq_len = sh[1] as usize;
    let hidden_dim = sh[2];
    if seq_len != input_ids.len() {
        return Err(MlxError::Runtime(format!(
            "merge_audio_embeds seq_len mismatch: {seq_len} vs {}",
            input_ids.len()
        )));
    }

    let positions: Vec<usize> = input_ids
        .iter()
        .enumerate()
        .filter_map(|(i, &id)| (id == audio_token_id).then_some(i))
        .collect();
    if positions.is_empty() {
        return Ok(text_embeds.clone());
    }
    let n_audio = audio_features.shape()[0] as usize;
    let n_replace = positions.len().min(n_audio);
    if n_replace == 0 {
        return Ok(text_embeds.clone());
    }

    let af = if audio_features.dtype() == text_embeds.dtype() {
        audio_features.clone()
    } else {
        audio_features.astype(text_embeds.dtype(), s)?
    };

    let first = positions[0];
    let contiguous = positions[..n_replace]
        .iter()
        .enumerate()
        .all(|(k, &p)| p == first + k);
    if contiguous {
        let mut parts: Vec<MlxArray> = Vec::with_capacity(3);
        if first > 0 {
            parts.push(slice(
                text_embeds,
                &[0, 0, 0],
                &[1, first as i32, hidden_dim],
                &[1, 1, 1],
                s,
            )?);
        }
        let af_slice = slice(&af, &[0, 0], &[n_replace as i32, hidden_dim], &[1, 1], s)?;
        parts.push(expand_dims_axes(&af_slice, &[0], s)?);
        let after = first + n_replace;
        if after < seq_len {
            parts.push(slice(
                text_embeds,
                &[0, after as i32, 0],
                &[1, seq_len as i32, hidden_dim],
                &[1, 1, 1],
                s,
            )?);
        }
        let refs: Vec<&MlxArray> = parts.iter().collect();
        return concatenate_axis(&refs, 1, s);
    }

    let flat_txt = squeeze_axes(text_embeds, &[0], s)?;
    let mut rows: Vec<MlxArray> = Vec::with_capacity(seq_len);
    let mut a_idx = 0usize;
    for i in 0..seq_len {
        let src = if a_idx < n_replace && i == positions[a_idx] {
            let r = slice(&af, &[a_idx as i32, 0], &[a_idx as i32 + 1, hidden_dim], &[1, 1], s)?;
            a_idx += 1;
            squeeze_axes(&r, &[0], s)?
        } else {
            let r = slice(&flat_txt, &[i as i32, 0], &[i as i32 + 1, hidden_dim], &[1, 1], s)?;
            squeeze_axes(&r, &[0], s)?
        };
        rows.push(src);
    }
    let refs: Vec<&MlxArray> = rows.iter().collect();
    let stacked = stack_axis(&refs, 0, s)?;
    expand_dims_axes(&stacked, &[0], s)
}

/// HuggingFace/thinker safetensors 키 접두어(`thinker.`)와 미포맷 conv2d 4D 축을 정규화한다.
pub fn sanitize_qwen3_weights(
    weights: HashMap<String, MlxArray>,
    keep_lm_head: bool,
    s: &Stream,
) -> Result<HashMap<String, MlxArray>> {
    let is_formatted = !weights.keys().any(|k| k.starts_with("thinker."));
    let mut out = HashMap::with_capacity(weights.len());
    for (k, mut v) in weights {
        let clean = k.strip_prefix("thinker.").unwrap_or(&k);
        if !keep_lm_head && clean == "lm_head.weight" {
            continue;
        }
        if !is_formatted
            && clean.contains("conv2d")
            && clean.ends_with("weight")
            && v.ndim() == 4
        {
            v = transpose_axes(&v, &[0, 2, 3, 1], s)?;
            v.eval()?;
        }
        out.insert(clean.to_string(), v);
    }
    Ok(out)
}

/// SplitMix64 기반 경량 PRNG (temperature > 0 Gumbel-max 샘플링 전용).
pub struct Rng(u64);

static SEED_SEQ: AtomicU64 = AtomicU64::new(1);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    pub fn from_entropy() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x517C_C1B7_2722_0A95);
        let seq = SEED_SEQ.fetch_add(1, Ordering::Relaxed);
        Self::new(nanos ^ seq.wrapping_mul(0xD6E8_FEB8_6659_FD93))
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_gumbel(&mut self) -> f64 {
        let raw = ((self.next_u64() >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64));
        let u = raw.clamp(1e-12, 1.0 - 1e-12);
        -(-u.ln()).ln()
    }
}

/// `[V]` 또는 `[1, ..., V]` 마지막 축 로짓에서 다음 토큰 ID를 고른다.
pub fn sample_next_token(logits: &MlxArray, temperature: f32, rng: &mut Rng, s: &Stream) -> Result<u32> {
    if temperature <= 0.0 {
        let idx = argmax_axis(logits, -1, false, s)?;
        let id = idx.item_i32(s)?;
        return Ok(id.max(0) as u32);
    }
    let vals = logits.to_vec_f32(s)?;
    if vals.is_empty() {
        return Ok(0);
    }
    let inv_t = 1.0 / (temperature as f64);
    let mut best_idx = 0usize;
    let mut best_score = f64::NEG_INFINITY;
    for (i, &v) in vals.iter().enumerate() {
        let score = (v as f64) * inv_t + rng.next_gumbel();
        if score > best_score {
            best_score = score;
            best_idx = i;
        }
    }
    Ok(best_idx as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mlx;

    #[test]
    fn feat_extract_output_len_matches_python_floor_div_on_multiples_of_100() {
        assert_eq!(feat_extract_output_len(0), 0);
        assert_eq!(feat_extract_output_len(1), 1);
        assert_eq!(feat_extract_output_len(99), 13);
        assert_eq!(feat_extract_output_len(100), 13);
        assert_eq!(feat_extract_output_len(101), 14);
        assert_eq!(feat_extract_output_len(200), 26);
        assert_eq!(feat_extract_output_len(600), 78);
    }

    #[test]
    fn gpu_gelu_kv_cache_and_merge_audio_embeds_work_when_mlx_available() {
        if !mlx::is_available() {
            return;
        }
        let s = Stream::default_gpu().unwrap();

        // gelu 비교
        let x = MlxArray::from_f32(&[-1.0, 0.0, 1.0, 2.0], &[4]).unwrap();
        let g = gelu(&x, &s).unwrap().to_vec_f32(&s).unwrap();
        let expected = [-0.15865526_f32, 0.0, 0.8413447, 1.9544997];
        for (a, b) in g.iter().zip(expected.iter()) {
            assert!((a - b).abs() < 1e-4, "gelu {a} vs {b}");
        }

        // KvCache 2단계 갱신 + step 초과 확장(step=4)
        let mut cache = KvCache::with_step(4);
        let k0 = MlxArray::from_f32(&[1.0; 3 * 2], &[1, 1, 3, 2]).unwrap();
        let v0 = MlxArray::from_f32(&[2.0; 3 * 2], &[1, 1, 3, 2]).unwrap();
        let (ko, vo) = cache.update_and_fetch(&k0, &v0, &s).unwrap();
        assert_eq!(ko.shape(), vec![1, 1, 3, 2]);
        assert_eq!(vo.shape(), vec![1, 1, 3, 2]);
        let k1 = MlxArray::from_f32(&[3.0; 3 * 2], &[1, 1, 3, 2]).unwrap();
        let v1 = MlxArray::from_f32(&[4.0; 3 * 2], &[1, 1, 3, 2]).unwrap();
        let (ko2, _) = cache.update_and_fetch(&k1, &v1, &s).unwrap();
        assert_eq!(ko2.shape(), vec![1, 1, 6, 2]);
        let vec2 = ko2.to_vec_f32(&s).unwrap();
        assert_eq!(&vec2[0..6], &[1.0; 6]);
        assert_eq!(&vec2[6..12], &[3.0; 6]);

        // merge_audio_embeds
        let txt = MlxArray::from_f32(&[0.0; 10], &[1, 5, 2]).unwrap();
        let af = MlxArray::from_f32(&[9.0, 8.0, 7.0, 6.0], &[2, 2]).unwrap();
        let merged = merge_audio_embeds(&txt, &[1, 99, 99, 2, 3], 99, &af, &s).unwrap();
        assert_eq!(merged.shape(), vec![1, 5, 2]);
        let mv = merged.to_vec_f32(&s).unwrap();
        assert_eq!(mv, vec![0.0, 0.0, 9.0, 8.0, 7.0, 6.0, 0.0, 0.0, 0.0, 0.0]);
    }
}
