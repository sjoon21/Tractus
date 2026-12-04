//! `Qwen3-Embedding-0.6B-8bit` (affine 8bit, group_size=64) 로컬 임베딩 (`src/tractus/embed.py` 1:1 이식).
//!
//! 오른쪽 패딩(`eos = 151643`, `<|endoftext|>`) + 인과 SDPA + 마지막 EOS 토큰 풀링 + L2 정규화.

use crate::error::{MlxError, Result};
use crate::mlx::{
    self, add, dequantize_affine, divide, l2_norm_last_keepdims, load_safetensors, multiply,
    quantized_matmul_affine, reshape, rms_norm, rope, sdpa, sigmoid, take_axis, transpose_axes,
    MlxArray, Stream,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tokenizers::Tokenizer;

pub const MODEL_REPO: &str = "mlx-community/Qwen3-Embedding-0.6B-8bit";
pub const MODEL_REVISION: &str = "407ad2329cd30702720aafe83f74a1ba30fdfbca";
pub const MODEL_DIR: &str = "qwen3-embedding-0.6b-8bit";
pub const DIM: usize = 1024;
pub const BATCH_SIZE: usize = 16;
pub const MAX_TOKENS: usize = 1024;
pub const QUERY_TASK: &str = "Given a web search query, retrieve relevant passages that answer the query";
pub const MODEL_ID: &str =
    "mlx-community/Qwen3-Embedding-0.6B-8bit@407ad232/8bit/1024/Given a web search q";
const DEFAULT_EOS_ID: u32 = 151_643;

/// `embed.py::_ids` 1:1 이식: 비어 있거나 마지막 토큰이 `eos`가 아니면 `max_tokens - 1`로 자르고 `eos`를 붙인다.
pub fn finalize_token_ids(mut ids: Vec<u32>, max_tokens: usize, eos: u32) -> Vec<u32> {
    if ids.len() > max_tokens {
        ids.truncate(max_tokens);
    }
    if ids.last().copied() == Some(eos) {
        return ids;
    }
    if max_tokens == 0 {
        return Vec::new();
    }
    if ids.len() >= max_tokens {
        ids.truncate(max_tokens - 1);
    }
    ids.push(eos);
    ids
}

/// `embed.py` 질의 지시문 접두어.
pub fn format_query(text: &str) -> String {
    format!("Instruct: {QUERY_TASK}\nQuery:{text}")
}

#[derive(Debug, Deserialize)]
struct QuantConfig {
    group_size: i32,
    bits: i32,
}

#[derive(Debug, Deserialize)]
struct Qwen3Config {
    hidden_size: i32,
    num_hidden_layers: usize,
    num_attention_heads: i32,
    num_key_value_heads: i32,
    head_dim: i32,
    rms_norm_eps: f32,
    rope_theta: f32,
    #[serde(default = "default_eos")]
    eos_token_id: u32,
    quantization: QuantConfig,
}

fn default_eos() -> u32 {
    DEFAULT_EOS_ID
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
    q_norm: MlxArray,
    k_norm: MlxArray,
    n_heads: i32,
    n_kv_heads: i32,
    head_dim: i32,
    scale: f32,
    eps: f32,
    rope_theta: f32,
}

impl Attention {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        cfg: &Qwen3Config,
    ) -> Result<Self> {
        Ok(Self {
            q_proj: QuantLinear::take(weights, &format!("{prefix}.q_proj"), &cfg.quantization)?,
            k_proj: QuantLinear::take(weights, &format!("{prefix}.k_proj"), &cfg.quantization)?,
            v_proj: QuantLinear::take(weights, &format!("{prefix}.v_proj"), &cfg.quantization)?,
            o_proj: QuantLinear::take(weights, &format!("{prefix}.o_proj"), &cfg.quantization)?,
            q_norm: weights
                .remove(&format!("{prefix}.q_norm.weight"))
                .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.q_norm.weight")))?,
            k_norm: weights
                .remove(&format!("{prefix}.k_norm.weight"))
                .ok_or_else(|| MlxError::Model(format!("가중치 누락: {prefix}.k_norm.weight")))?,
            n_heads: cfg.num_attention_heads,
            n_kv_heads: cfg.num_key_value_heads,
            head_dim: cfg.head_dim,
            scale: (cfg.head_dim as f32).powf(-0.5),
            eps: cfg.rms_norm_eps,
            rope_theta: cfg.rope_theta,
        })
    }

    fn forward(&self, x: &MlxArray, batch: i32, seq_len: i32, s: &Stream) -> Result<MlxArray> {
        let q = self.q_proj.forward(x, s)?;
        let k = self.k_proj.forward(x, s)?;
        let v = self.v_proj.forward(x, s)?;

        let q = reshape(&q, &[batch, seq_len, self.n_heads, self.head_dim], s)?;
        let q = rms_norm(&q, Some(&self.q_norm), self.eps, s)?;
        let q = transpose_axes(&q, &[0, 2, 1, 3], s)?;
        let q = rope(&q, self.head_dim, false, self.rope_theta, 1.0, 0, s)?;

        let k = reshape(&k, &[batch, seq_len, self.n_kv_heads, self.head_dim], s)?;
        let k = rms_norm(&k, Some(&self.k_norm), self.eps, s)?;
        let k = transpose_axes(&k, &[0, 2, 1, 3], s)?;
        let k = rope(&k, self.head_dim, false, self.rope_theta, 1.0, 0, s)?;

        let v = reshape(&v, &[batch, seq_len, self.n_kv_heads, self.head_dim], s)?;
        let v = transpose_axes(&v, &[0, 2, 1, 3], s)?;

        let out = sdpa(&q, &k, &v, self.scale, seq_len > 1, s)?;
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
        cfg: &Qwen3Config,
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
        cfg: &Qwen3Config,
    ) -> Result<Self> {
        let p = format!("model.layers.{layer_idx}");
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

    fn forward(&self, x: &MlxArray, batch: i32, seq_len: i32, s: &Stream) -> Result<MlxArray> {
        let normed = rms_norm(x, Some(&self.input_layernorm), self.eps, s)?;
        let attn_out = self.self_attn.forward(&normed, batch, seq_len, s)?;
        let h = add(x, &attn_out, s)?;
        let post_normed = rms_norm(&h, Some(&self.post_attention_layernorm), self.eps, s)?;
        let mlp_out = self.mlp.forward(&post_normed, s)?;
        add(&h, &mlp_out, s)
    }
}

pub struct Qwen3EmbedMlx {
    stream: Stream,
    cfg: Qwen3Config,
    tokenizer: Tokenizer,
    eos_id: u32,
    embed_tokens: QuantEmbedding,
    layers: Vec<TransformerBlock>,
    norm: MlxArray,
}

impl Qwen3EmbedMlx {
    pub fn load(model_dir: &Path) -> Result<Self> {
        let cfg_raw = fs::read_to_string(model_dir.join("config.json"))?;
        let cfg: Qwen3Config = serde_json::from_str(&cfg_raw)?;
        let tokenizer = Tokenizer::from_file(model_dir.join("tokenizer.json"))
            .map_err(|e| MlxError::Model(format!("토크나이저 로드 실패: {e}")))?;
        let eos_id = tokenizer
            .token_to_id("<|endoftext|>")
            .unwrap_or(cfg.eos_token_id);

        let cpu = Stream::default_cpu()?;
        let stream = Stream::default_gpu()?;
        let mut weights = load_safetensors(&model_dir.join("model.safetensors"), &cpu)?;

        let embed_tokens =
            QuantEmbedding::take(&mut weights, "model.embed_tokens", &cfg.quantization)?;
        let mut layers = Vec::with_capacity(cfg.num_hidden_layers);
        for i in 0..cfg.num_hidden_layers {
            layers.push(TransformerBlock::take(&mut weights, i, &cfg)?);
        }
        let norm = weights
            .remove("model.norm.weight")
            .ok_or_else(|| MlxError::Model("가중치 누락: model.norm.weight".into()))?;

        Ok(Self {
            stream,
            cfg,
            tokenizer,
            eos_id,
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
                    (*t).to_string()
                }
            })
            .collect();
        let mut order: Vec<usize> = (0..owned.len()).collect();
        order.sort_by_key(|&i| owned[i].chars().count());

        let dim = self.cfg.hidden_size as usize;
        let mut out = vec![Vec::new(); owned.len()];
        for chunk in order.chunks(BATCH_SIZE) {
            let mut batch_ids = Vec::with_capacity(chunk.len());
            for &idx in chunk {
                let enc = self
                    .tokenizer
                    .encode(owned[idx].as_str(), true)
                    .map_err(|e| MlxError::Model(format!("토큰화 실패: {e}")))?;
                batch_ids.push(finalize_token_ids(
                    enc.get_ids().to_vec(),
                    MAX_TOKENS,
                    self.eos_id,
                ));
            }
            let flat = self.embed_ids_batch(&batch_ids)?;
            for (pos, &orig_idx) in chunk.iter().enumerate() {
                out[orig_idx] = flat[pos * dim..(pos + 1) * dim].to_vec();
            }
        }
        Ok(out)
    }

    fn embed_ids_batch(&self, seqs: &[Vec<u32>]) -> Result<Vec<f32>> {
        let batch = seqs.len();
        let width = seqs.iter().map(Vec::len).max().unwrap_or(1);
        let eos_i32 = self.eos_id as i32;
        let mut flat_ids = vec![eos_i32; batch * width];
        let mut flat_positions = Vec::with_capacity(batch);

        for (row, ids) in seqs.iter().enumerate() {
            let base = row * width;
            for (col, &tok) in ids.iter().enumerate() {
                flat_ids[base + col] = tok as i32;
            }
            flat_positions.push((base + ids.len() - 1) as i32);
        }

        let b_i32 = batch as i32;
        let w_i32 = width as i32;
        let s = &self.stream;
        let ids_arr = MlxArray::from_i32(&flat_ids, &[b_i32, w_i32])?;
        let mut h = self.embed_tokens.forward(&ids_arr, s)?;
        for layer in &self.layers {
            h = layer.forward(&h, b_i32, w_i32, s)?;
        }
        let hidden = rms_norm(&h, Some(&self.norm), self.cfg.rms_norm_eps, s)?;
        let flat_hidden = reshape(&hidden, &[b_i32 * w_i32, self.cfg.hidden_size], s)?;
        let flat_idx = MlxArray::from_i32(&flat_positions, &[b_i32])?;
        let pooled = take_axis(&flat_hidden, &flat_idx, 0, s)?;
        let pooled_f32 = pooled.astype_f32(s)?;
        let norms = l2_norm_last_keepdims(&pooled_f32, s)?;
        let unit = divide(&pooled_f32, &norms, s)?;
        unit.to_vec_f32(s)
    }
}

/// 처음 `embed()` 호출 시에만 가중치를 올리는 지연 로더 (`embed.py::LazyEmbedder` 1:1).
pub struct LazyMlxEmbedder {
    model_dir: PathBuf,
    inner: Option<Qwen3EmbedMlx>,
}

impl LazyMlxEmbedder {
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
            self.inner = Some(Qwen3EmbedMlx::load(&self.model_dir)?);
        }
        self.inner.as_ref().unwrap().embed(texts, is_query)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finalize_token_ids_matches_python_rules() {
        let eos = 151_643;
        assert_eq!(finalize_token_ids(vec![], 1024, eos), vec![eos]);
        assert_eq!(finalize_token_ids(vec![10, 20], 1024, eos), vec![10, 20, eos]);
        assert_eq!(finalize_token_ids(vec![10, eos], 1024, eos), vec![10, eos]);
        assert_eq!(finalize_token_ids(vec![1, 2, 3, 4], 3, eos), vec![1, 2, eos]);
        assert_eq!(finalize_token_ids(vec![1, 2, eos, 4], 3, eos), vec![1, 2, eos]);
    }

    #[test]
    fn format_query_matches_model_card_prompt() {
        assert_eq!(
            format_query("예산 회의"),
            "Instruct: Given a web search query, retrieve relevant passages that answer the query\nQuery:예산 회의"
        );
    }

    #[test]
    fn lazy_embedder_metadata_does_not_load_weights() {
        let emb = LazyMlxEmbedder::new(PathBuf::from("/nonexistent/model"));
        assert!(!emb.is_loaded());
        assert_eq!(emb.model_id(), MODEL_ID);
        assert_eq!(emb.dim(), DIM);
    }
}
