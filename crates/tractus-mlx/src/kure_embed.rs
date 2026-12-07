//! `nlpai-lab/KURE-v3` (`voyagar/KURE-v3-mlx-8bit`, affine 8-bit `group_size=64`) 로컬 MLX 임베딩.
//!
//! `Ministral3Model` 양방향 어텐션(`is_causal=false`) + non-pad Mean Pooling + Matryoshka 1024차원 슬라이싱 + L2 정규화.

use crate::error::{MlxError, Result};
use crate::mlx::{
    self, add, dequantize_affine, divide, l2_norm_last_keepdims, load_safetensors, maximum,
    multiply, quantized_matmul_affine, reshape, rms_norm, rope, sdpa_masked, sigmoid, slice,
    sum_axes, take_axis, transpose_axes, MlxArray, Stream,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tokenizers::Tokenizer;

pub const MODEL_REPO: &str = "voyagar/KURE-v3-mlx-8bit";
pub const MODEL_REVISION: &str = "0e2a5e7c81982073c5c6274442d6e1e64eb9fda8";
pub const MODEL_DIR: &str = "kure-v3-mlx-8bit";
pub const DIM: usize = 1024;
pub const FULL_DIM: usize = 2048;
pub const BATCH_SIZE: usize = 8;
pub const MAX_TOKENS: usize = 1024;
pub const QUERY_PREFIX: &str = "query: ";
pub const DOCUMENT_PREFIX: &str = "passage: ";
pub const MODEL_ID: &str = "voyagar/KURE-v3-mlx-8bit@0e2a5e7c/8bit/1024";
const DEFAULT_PAD_ID: u32 = 11;
const DEFAULT_ROPE_THETA: f32 = 1_000_000.0;

pub fn format_query(text: &str) -> String {
    format!("{QUERY_PREFIX}{text}")
}

pub fn format_document(text: &str) -> String {
    format!("{DOCUMENT_PREFIX}{text}")
}

pub fn prepare_token_ids(mut ids: Vec<u32>, max_tokens: usize, pad_id: u32) -> Vec<u32> {
    if max_tokens == 0 {
        return Vec::new();
    }
    if ids.len() > max_tokens {
        ids.truncate(max_tokens);
    }
    if ids.is_empty() {
        ids.push(pad_id);
    }
    ids
}

#[derive(Debug, Deserialize)]
struct QuantConfig {
    group_size: i32,
    bits: i32,
}

#[derive(Debug, Default, Deserialize)]
struct RopeParameters {
    #[serde(default = "default_rope_theta")]
    rope_theta: f32,
}

fn default_rope_theta() -> f32 {
    DEFAULT_ROPE_THETA
}

fn default_pad_id() -> u32 {
    DEFAULT_PAD_ID
}

#[derive(Debug, Deserialize)]
struct Ministral3Config {
    hidden_size: i32,
    num_hidden_layers: usize,
    num_attention_heads: i32,
    num_key_value_heads: i32,
    head_dim: i32,
    rms_norm_eps: f32,
    #[serde(default)]
    rope_theta: Option<f32>,
    #[serde(default)]
    rope_parameters: Option<RopeParameters>,
    #[serde(default = "default_pad_id")]
    pad_token_id: u32,
    quantization: QuantConfig,
}

impl Ministral3Config {
    fn effective_rope_theta(&self) -> f32 {
        self.rope_parameters
            .as_ref()
            .map(|p| p.rope_theta)
            .or(self.rope_theta)
            .unwrap_or(DEFAULT_ROPE_THETA)
    }
}

struct QuantLinear {
    weight: MlxArray,
    scales: MlxArray,
    biases: Option<MlxArray>,
    group_size: i32,
    bits: i32,
}

impl QuantLinear {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        q: &QuantConfig,
    ) -> Result<Self> {
        let weight = weights
            .remove(&format!("{prefix}.weight"))
            .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.weight")))?;
        let scales = weights
            .remove(&format!("{prefix}.scales"))
            .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.scales")))?;
        let biases = weights.remove(&format!("{prefix}.biases"));
        Ok(Self {
            weight,
            scales,
            biases,
            group_size: q.group_size,
            bits: q.bits,
        })
    }

    fn forward(&self, x: &MlxArray, s: &Stream) -> Result<MlxArray> {
        quantized_matmul_affine(
            x,
            &self.weight,
            &self.scales,
            self.biases.as_ref(),
            true,
            self.group_size,
            self.bits,
            s,
        )
    }
}

struct QuantEmbedding {
    weight: MlxArray,
    scales: MlxArray,
    biases: Option<MlxArray>,
    group_size: i32,
    bits: i32,
}

impl QuantEmbedding {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        q: &QuantConfig,
    ) -> Result<Self> {
        let weight = weights
            .remove(&format!("{prefix}.weight"))
            .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.weight")))?;
        let scales = weights
            .remove(&format!("{prefix}.scales"))
            .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.scales")))?;
        let biases = weights.remove(&format!("{prefix}.biases"));
        Ok(Self {
            weight,
            scales,
            biases,
            group_size: q.group_size,
            bits: q.bits,
        })
    }

    fn forward(&self, ids: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let w = take_axis(&self.weight, ids, 0, s)?;
        let sc = take_axis(&self.scales, ids, 0, s)?;
        let bi = match &self.biases {
            Some(b) => Some(take_axis(b, ids, 0, s)?),
            None => None,
        };
        dequantize_affine(&w, &sc, bi.as_ref(), self.group_size, self.bits, s)
    }
}

struct Attention {
    q_proj: QuantLinear,
    k_proj: QuantLinear,
    v_proj: QuantLinear,
    o_proj: QuantLinear,
    n_heads: i32,
    n_kv_heads: i32,
    head_dim: i32,
    scale: f32,
    rope_theta: f32,
}

impl Attention {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        cfg: &Ministral3Config,
    ) -> Result<Self> {
        Ok(Self {
            q_proj: QuantLinear::take(weights, &format!("{prefix}.q_proj"), &cfg.quantization)?,
            k_proj: QuantLinear::take(weights, &format!("{prefix}.k_proj"), &cfg.quantization)?,
            v_proj: QuantLinear::take(weights, &format!("{prefix}.v_proj"), &cfg.quantization)?,
            o_proj: QuantLinear::take(weights, &format!("{prefix}.o_proj"), &cfg.quantization)?,
            n_heads: cfg.num_attention_heads,
            n_kv_heads: cfg.num_key_value_heads,
            head_dim: cfg.head_dim,
            scale: (cfg.head_dim as f32).powf(-0.5),
            rope_theta: cfg.effective_rope_theta(),
        })
    }

    fn forward(
        &self,
        x: &MlxArray,
        batch: i32,
        seq_len: i32,
        attn_mask: Option<&MlxArray>,
        s: &Stream,
    ) -> Result<MlxArray> {
        let q = self.q_proj.forward(x, s)?;
        let k = self.k_proj.forward(x, s)?;
        let v = self.v_proj.forward(x, s)?;

        let q = reshape(&q, &[batch, seq_len, self.n_heads, self.head_dim], s)?;
        let q = transpose_axes(&q, &[0, 2, 1, 3], s)?;
        let q = rope(&q, self.head_dim, false, self.rope_theta, 1.0, 0, s)?;

        let k = reshape(&k, &[batch, seq_len, self.n_kv_heads, self.head_dim], s)?;
        let k = transpose_axes(&k, &[0, 2, 1, 3], s)?;
        let k = rope(&k, self.head_dim, false, self.rope_theta, 1.0, 0, s)?;

        let v = reshape(&v, &[batch, seq_len, self.n_kv_heads, self.head_dim], s)?;
        let v = transpose_axes(&v, &[0, 2, 1, 3], s)?;

        // KURE-v3는 양방향(is_causal=false) 인코더: 패딩이 있을 때만 bool 마스크를 넘긴다.
        let out = sdpa_masked(&q, &k, &v, self.scale, attn_mask, false, s)?;
        let out = transpose_axes(&out, &[0, 2, 1, 3], s)?;
        let out = reshape(&out, &[batch, seq_len, self.n_heads * self.head_dim], s)?;
        self.o_proj.forward(&out, s)
    }
}

struct Mlp {
    gate_proj: QuantLinear,
    down_proj: QuantLinear,
    up_proj: QuantLinear,
}

impl Mlp {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        cfg: &Ministral3Config,
    ) -> Result<Self> {
        Ok(Self {
            gate_proj: QuantLinear::take(
                weights,
                &format!("{prefix}.gate_proj"),
                &cfg.quantization,
            )?,
            down_proj: QuantLinear::take(
                weights,
                &format!("{prefix}.down_proj"),
                &cfg.quantization,
            )?,
            up_proj: QuantLinear::take(weights, &format!("{prefix}.up_proj"), &cfg.quantization)?,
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

struct TransformerBlock {
    self_attn: Attention,
    mlp: Mlp,
    input_layernorm: MlxArray,
    post_attention_layernorm: MlxArray,
    eps: f32,
}

impl TransformerBlock {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        layer_idx: usize,
        cfg: &Ministral3Config,
    ) -> Result<Self> {
        let p = format!("layers.{layer_idx}");
        Ok(Self {
            self_attn: Attention::take(weights, &format!("{p}.self_attn"), cfg)?,
            mlp: Mlp::take(weights, &format!("{p}.mlp"), cfg)?,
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
        batch: i32,
        seq_len: i32,
        attn_mask: Option<&MlxArray>,
        s: &Stream,
    ) -> Result<MlxArray> {
        let normed = rms_norm(x, Some(&self.input_layernorm), self.eps, s)?;
        let attn_out = self.self_attn.forward(&normed, batch, seq_len, attn_mask, s)?;
        let h = add(x, &attn_out, s)?;
        let post_normed = rms_norm(&h, Some(&self.post_attention_layernorm), self.eps, s)?;
        let mlp_out = self.mlp.forward(&post_normed, s)?;
        add(&h, &mlp_out, s)
    }
}

pub struct KureEmbedMlx {
    stream: Stream,
    cfg: Ministral3Config,
    tokenizer: Tokenizer,
    embed_tokens: QuantEmbedding,
    layers: Vec<TransformerBlock>,
    norm: MlxArray,
}

impl KureEmbedMlx {
    pub fn load(model_dir: &Path) -> Result<Self> {
        let cfg_raw = fs::read_to_string(model_dir.join("config.json"))?;
        let cfg: Ministral3Config = serde_json::from_str(&cfg_raw)?;
        if (cfg.hidden_size as usize) < DIM {
            return Err(MlxError::Model(format!(
                "KURE-v3 hidden_size({})가 출력 차원({DIM})보다 작습니다",
                cfg.hidden_size
            )));
        }
        let tokenizer = Tokenizer::from_file(model_dir.join("tokenizer.json"))
            .map_err(|e| MlxError::Model(format!("토크나이저 로드 실패: {e}")))?;

        let cpu = Stream::default_cpu()?;
        let stream = Stream::default_gpu()?;
        let mut weights = load_safetensors(&model_dir.join("model.safetensors"), &cpu)?;

        let embed_tokens = QuantEmbedding::take(&mut weights, "embed_tokens", &cfg.quantization)?;
        let mut layers = Vec::with_capacity(cfg.num_hidden_layers);
        for i in 0..cfg.num_hidden_layers {
            layers.push(TransformerBlock::take(&mut weights, i, &cfg)?);
        }
        let norm = weights
            .remove("norm.weight")
            .ok_or_else(|| MlxError::Model("가중치 누락: norm.weight".into()))?;

        Ok(Self {
            stream,
            cfg,
            tokenizer,
            embed_tokens,
            layers,
            norm,
        })
    }

    pub fn embed(&self, texts: &[&str], is_query: bool) -> Result<Vec<Vec<f32>>> {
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
                    .map_err(|e| MlxError::Model(format!("토큰화 실패: {e}")))?;
                batch_ids.push(prepare_token_ids(
                    enc.get_ids().to_vec(),
                    MAX_TOKENS,
                    self.cfg.pad_token_id,
                ));
            }
            let flat = self.embed_ids_batch(&batch_ids)?;
            for (pos, &orig_idx) in chunk.iter().enumerate() {
                out[orig_idx] = flat[pos * DIM..(pos + 1) * DIM].to_vec();
            }
        }
        Ok(out)
    }

    fn embed_ids_batch(&self, seqs: &[Vec<u32>]) -> Result<Vec<f32>> {
        let batch = seqs.len();
        let width = seqs.iter().map(Vec::len).max().unwrap_or(1);
        let pad_i32 = self.cfg.pad_token_id as i32;
        let has_pad = seqs.iter().any(|ids| ids.len() < width);

        let mut flat_ids = vec![pad_i32; batch * width];
        let mut valid_bool = vec![false; batch * width];
        let mut valid_f32 = vec![0.0_f32; batch * width];
        let mut counts = Vec::with_capacity(batch);

        for (row, ids) in seqs.iter().enumerate() {
            let base = row * width;
            for (col, &tok) in ids.iter().enumerate() {
                flat_ids[base + col] = tok as i32;
                valid_bool[base + col] = true;
                valid_f32[base + col] = 1.0;
            }
            counts.push(ids.len().max(1) as f32);
        }

        let b_i32 = batch as i32;
        let w_i32 = width as i32;
        let s = &self.stream;
        let ids_arr = MlxArray::from_i32(&flat_ids, &[b_i32, w_i32])?;
        let attn_mask = if has_pad {
            Some(MlxArray::from_bool(&valid_bool, &[b_i32, 1, 1, w_i32])?)
        } else {
            None
        };

        let mut h = self.embed_tokens.forward(&ids_arr, s)?;
        for layer in &self.layers {
            h = layer.forward(&h, b_i32, w_i32, attn_mask.as_ref(), s)?;
        }
        let hidden = rms_norm(&h, Some(&self.norm), self.cfg.rms_norm_eps, s)?;
        let hidden_f32 = hidden.astype_f32(s)?;
        let mask_arr = MlxArray::from_f32(&valid_f32, &[b_i32, w_i32, 1])?;
        let masked = multiply(&hidden_f32, &mask_arr, s)?;
        let summed = sum_axes(&masked, &[1], false, s)?;
        let denom = MlxArray::from_f32(&counts, &[b_i32, 1])?;
        let pooled = divide(&summed, &denom, s)?;

        // Matryoshka 1024차원 슬라이싱 후 L2 재정규화
        let sliced = slice(&pooled, &[0, 0], &[b_i32, DIM as i32], &[1, 1], s)?;
        let eps = MlxArray::scalar_f32(1e-12)?;
        let norms = maximum(&l2_norm_last_keepdims(&sliced, s)?, &eps, s)?;
        let unit = divide(&sliced, &norms, s)?;
        unit.to_vec_f32(s)
    }
}

/// 처음 `embed()` 호출 시에만 가중치를 올리는 지연 로더.
pub struct LazyKureMlxEmbedder {
    model_dir: PathBuf,
    inner: Option<KureEmbedMlx>,
}

impl LazyKureMlxEmbedder {
    pub fn new(model_dir: PathBuf) -> Self {
        Self {
            model_dir,
            inner: None,
        }
    }

    pub fn from_models_dir(models_dir: &Path) -> Self {
        Self::new(models_dir.join(MODEL_DIR))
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
        let _ = mlx::clear_cache();
    }

    pub fn embed(&mut self, texts: &[&str], is_query: bool) -> Result<Vec<Vec<f32>>> {
        if self.inner.is_none() {
            self.inner = Some(KureEmbedMlx::load(&self.model_dir)?);
        }
        self.inner.as_ref().unwrap().embed(texts, is_query)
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
    fn prepare_token_ids_truncates_and_guards_empty() {
        assert_eq!(prepare_token_ids(vec![], 1024, 11), vec![11]);
        assert_eq!(prepare_token_ids(vec![1, 2, 3], 1024, 11), vec![1, 2, 3]);
        assert_eq!(prepare_token_ids(vec![1, 2, 3, 4], 3, 11), vec![1, 2, 3]);
    }

    #[test]
    fn lazy_embedder_metadata_does_not_load_weights() {
        let emb = LazyKureMlxEmbedder::new(PathBuf::from("/nonexistent/kure-v3"));
        assert!(!emb.is_loaded());
        assert_eq!(emb.model_id(), MODEL_ID);
        assert_eq!(emb.dim(), DIM);
    }
}
