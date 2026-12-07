//! Qwen3-ASR ONNX 추론 어댑터 (`src/tractus/asr_onnx.py` 1:1 이식).

use crate::mel::log_mel;
use crate::runtime::{init_runtime, OnnxError};
use half::f16;
use ort::session::{Session, SessionOutputs};
use ort::value::{DynValue, TensorRef};
use serde::Deserialize;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tokenizers::Tokenizer;
use tractus_core::asr::{
    build_prompt, pad_short, parse_language, AsrBackend, AsrOutput, EngineFamily,
};

pub const MARKER: &str = "decoder_step.int4.onnx";
pub const FILES: &[&str] = &[
    "encoder.int4.onnx",
    "decoder_init.int4.onnx",
    MARKER,
    "decoder_weights.int4.data",
    "embed_tokens.bin",
    "tokenizer.json",
    "config.json",
];

#[derive(Debug, Clone, PartialEq)]
pub struct TensorF32 {
    pub shape: Vec<usize>,
    pub data: Vec<f32>,
}

/// float16 임베딩 테이블 (`vocab_size × hidden_size`). 실운용에서는 필요한 행만 seek+read한다.
pub enum EmbedTable {
    File {
        file: File,
        vocab_size: usize,
        hidden_size: usize,
        scratch: Vec<u8>,
    },
    InMemory {
        data: Vec<f16>,
        vocab_size: usize,
        hidden_size: usize,
    },
}

impl EmbedTable {
    pub fn open(path: &Path, vocab_size: usize, hidden_size: usize) -> Result<Self, OnnxError> {
        let file = File::open(path)?;
        let expected_bytes = (vocab_size as u64)
            .checked_mul(hidden_size as u64)
            .and_then(|n| n.checked_mul(2))
            .ok_or_else(|| OnnxError::Config("embed_tokens.bin size overflow".to_string()))?;
        let actual_bytes = file.metadata()?.len();
        if actual_bytes != expected_bytes {
            return Err(OnnxError::Config(format!(
                "embed_tokens.bin size {} != expected {} ({vocab_size}x{hidden_size} f16)",
                actual_bytes, expected_bytes
            )));
        }
        Ok(Self::File {
            file,
            vocab_size,
            hidden_size,
            scratch: vec![0_u8; hidden_size * 2],
        })
    }

    pub fn in_memory(
        data: Vec<f16>,
        vocab_size: usize,
        hidden_size: usize,
    ) -> Result<Self, OnnxError> {
        if data.len() != vocab_size * hidden_size {
            return Err(OnnxError::Config(format!(
                "in-memory embed table length {} != {}",
                data.len(),
                vocab_size * hidden_size
            )));
        }
        Ok(Self::InMemory {
            data,
            vocab_size,
            hidden_size,
        })
    }

    pub fn hidden_size(&self) -> usize {
        match self {
            Self::File { hidden_size, .. } | Self::InMemory { hidden_size, .. } => *hidden_size,
        }
    }

    pub fn lookup(&mut self, token_id: usize) -> Result<Vec<f32>, OnnxError> {
        match self {
            Self::File {
                file,
                vocab_size,
                hidden_size,
                scratch,
            } => {
                if token_id >= *vocab_size {
                    return Err(OnnxError::Ort(format!(
                        "token id {token_id} out of range (vocab_size={vocab_size})"
                    )));
                }
                let offset = (token_id as u64) * (*hidden_size as u64) * 2;
                file.seek(SeekFrom::Start(offset))?;
                file.read_exact(scratch)?;
                Ok(scratch
                    .as_chunks::<2>().0.iter()
                    .map(|b| f16::from_le_bytes([b[0], b[1]]).to_f32())
                    .collect())
            }
            Self::InMemory {
                data,
                vocab_size,
                hidden_size,
            } => {
                if token_id >= *vocab_size {
                    return Err(OnnxError::Ort(format!(
                        "token id {token_id} out of range (vocab_size={vocab_size})"
                    )));
                }
                let start = token_id * *hidden_size;
                Ok(data[start..start + *hidden_size]
                    .iter()
                    .map(|v| v.to_f32())
                    .collect())
            }
        }
    }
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

/// 온도 `<= 0`이면 argmax, 아니면 `logits/T + Gumbel(0, 1)`의 argmax (`asr_onnx.pick` 동일).
pub fn pick_token(logits: &[f32], temperature: f32, rng: &mut Rng) -> usize {
    if logits.is_empty() {
        return 0;
    }
    if temperature <= 0.0 {
        let mut best_idx = 0usize;
        let mut best_val = f32::NEG_INFINITY;
        for (i, &v) in logits.iter().enumerate() {
            if v > best_val {
                best_val = v;
                best_idx = i;
            }
        }
        return best_idx;
    }
    let inv_t = 1.0 / (temperature as f64);
    let mut best_idx = 0usize;
    let mut best_val = f64::NEG_INFINITY;
    for (i, &v) in logits.iter().enumerate() {
        let score = (v as f64) * inv_t + rng.next_gumbel();
        if score > best_val {
            best_val = score;
            best_idx = i;
        }
    }
    best_idx
}

pub trait EncoderRunner {
    fn encode(&mut self, mel_shape: [usize; 3], mel_data: &[f32])
        -> Result<TensorF32, OnnxError>;
}

pub trait DecoderRunner {
    type Kv;

    fn init(
        &mut self,
        input_ids: &[i64],
        position_ids: &[i64],
        audio_features: &TensorF32,
        audio_offset: i64,
    ) -> Result<(Vec<f32>, Self::Kv), OnnxError>;

    fn step(
        &mut self,
        input_embeds: &[f32],
        position_id: i64,
        kv: Self::Kv,
    ) -> Result<(Vec<f32>, Self::Kv), OnnxError>;
}

pub trait TextTokenizer {
    fn encode_ids(&self, text: &str) -> Result<Vec<u32>, OnnxError>;
    fn decode_ids(&self, ids: &[u32]) -> Result<String, OnnxError>;
}

impl TextTokenizer for Tokenizer {
    fn encode_ids(&self, text: &str) -> Result<Vec<u32>, OnnxError> {
        let enc = self
            .encode(text, false)
            .map_err(|e| OnnxError::Tokenizer(e.to_string()))?;
        Ok(enc.get_ids().to_vec())
    }

    fn decode_ids(&self, ids: &[u32]) -> Result<String, OnnxError> {
        self.decode(ids, true)
            .map_err(|e| OnnxError::Tokenizer(e.to_string()))
    }
}

/// 프롬프트 prefill 뒤 자기회귀 디코딩을 수행한다 (`src/tractus/asr_onnx.py::decode` 1:1).
/// EOS 토큰은 반환에 포함하지 않고, `max_tokens`에 닿으면 정확히 `max_tokens`개를 반환한다.
#[allow(clippy::too_many_arguments)]
pub fn decode_loop<D: DecoderRunner>(
    dec: &mut D,
    emb: &mut EmbedTable,
    ids: &[u32],
    audio_features: &TensorF32,
    audio_offset: usize,
    eos_ids: &HashSet<u32>,
    max_tokens: usize,
    temperature: f32,
    rng: &mut Rng,
) -> Result<Vec<u32>, OnnxError> {
    let input_ids: Vec<i64> = ids.iter().map(|&id| id as i64).collect();
    let position_ids: Vec<i64> = (0..ids.len() as i64).collect();
    let (logits, mut kv) = dec.init(
        &input_ids,
        &position_ids,
        audio_features,
        audio_offset as i64,
    )?;

    let mut out = Vec::new();
    let mut pos = ids.len() as i64;
    let mut nxt = pick_token(&logits, temperature, rng) as u32;
    while !eos_ids.contains(&nxt) && out.len() < max_tokens {
        out.push(nxt);
        let embed = emb.lookup(nxt as usize)?;
        let (next_logits, next_kv) = dec.step(&embed, pos, kv)?;
        kv = next_kv;
        pos += 1;
        nxt = pick_token(&next_logits, temperature, rng) as u32;
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
pub fn generate_with<E: EncoderRunner, D: DecoderRunner, T: TextTokenizer>(
    enc: &mut E,
    dec: &mut D,
    tok: &T,
    emb: &mut EmbedTable,
    audio_pad_id: u32,
    eos_ids: &HashSet<u32>,
    audio: &[f32],
    language: Option<&str>,
    hotwords: Option<&[String]>,
    max_tokens: usize,
    temperature: f32,
    rng: &mut Rng,
) -> Result<AsrOutput, OnnxError> {
    let padded = pad_short(audio);
    let (mel_shape, mel_data) = log_mel(&padded);
    let af = enc.encode(mel_shape, &mel_data)?;
    if af.shape.len() != 3 {
        return Err(OnnxError::Ort(format!(
            "encoder audio_features rank {} != 3",
            af.shape.len()
        )));
    }
    let n_audio = af.shape[1];
    let hw_refs: Vec<&str> = hotwords
        .unwrap_or(&[])
        .iter()
        .map(String::as_str)
        .collect();
    let prompt = build_prompt(n_audio, language, &hw_refs);
    let ids = tok.encode_ids(&prompt)?;
    let audio_offset = ids
        .iter()
        .position(|&id| id == audio_pad_id)
        .ok_or_else(|| {
            OnnxError::Tokenizer("audio_pad_token_id not found in encoded prompt".to_string())
        })?;
    let out_ids = decode_loop(
        dec,
        emb,
        &ids,
        &af,
        audio_offset,
        eos_ids,
        max_tokens,
        temperature,
        rng,
    )?;
    let generation_tokens = out_ids.len();
    let decoded = tok.decode_ids(&out_ids)?;
    let (lang, text) = match language {
        Some(fixed) => (fixed.to_string(), decoded),
        None => parse_language(&decoded),
    };
    Ok(AsrOutput {
        text,
        language: Some(lang),
        generation_tokens,
    })
}

struct OrtEncoder {
    session: Session,
}

impl EncoderRunner for OrtEncoder {
    fn encode(
        &mut self,
        mel_shape: [usize; 3],
        mel_data: &[f32],
    ) -> Result<TensorF32, OnnxError> {
        let mel_t = TensorRef::from_array_view((mel_shape, mel_data))?;
        let outputs = self.session.run(ort::inputs! { "mel" => mel_t })?;
        let (shape, data) = outputs["audio_features"].try_extract_tensor::<f32>()?;
        Ok(TensorF32 {
            shape: shape.iter().map(|&d| d as usize).collect(),
            data: data.to_vec(),
        })
    }
}

struct OrtDecoder {
    init: Session,
    step: Session,
}

fn extract_decoder_outputs(
    outputs: SessionOutputs<'_>,
) -> Result<(Vec<f32>, (DynValue, DynValue)), OnnxError> {
    let mut iter = outputs.into_iter();
    let (_, logits_val) = iter
        .next()
        .ok_or_else(|| OnnxError::Ort("decoder output missing logits".to_string()))?;
    let last_logits = {
        let (shape, data) = logits_val.try_extract_tensor::<f32>()?;
        let vocab = *shape
            .last()
            .ok_or_else(|| OnnxError::Ort("decoder logits tensor has empty shape".to_string()))?
            as usize;
        if vocab == 0 || data.len() < vocab {
            return Err(OnnxError::Ort(format!(
                "invalid decoder logits shape {:?} (data len={})",
                &shape[..],
                data.len()
            )));
        }
        data[data.len() - vocab..].to_vec()
    };
    let (_, keys_val) = iter
        .next()
        .ok_or_else(|| OnnxError::Ort("decoder output missing present_keys".to_string()))?;
    let (_, vals_val) = iter
        .next()
        .ok_or_else(|| OnnxError::Ort("decoder output missing present_values".to_string()))?;
    Ok((last_logits, (keys_val, vals_val)))
}

impl DecoderRunner for OrtDecoder {
    type Kv = (DynValue, DynValue);

    fn init(
        &mut self,
        input_ids: &[i64],
        position_ids: &[i64],
        audio_features: &TensorF32,
        audio_offset: i64,
    ) -> Result<(Vec<f32>, Self::Kv), OnnxError> {
        let seq_len = input_ids.len();
        let ids_t = TensorRef::from_array_view(([1usize, seq_len], input_ids))?;
        let pos_t = TensorRef::from_array_view(([1usize, seq_len], position_ids))?;
        let af_t =
            TensorRef::from_array_view((audio_features.shape.as_slice(), audio_features.data.as_slice()))?;
        let off_slice = [audio_offset];
        let off_t = TensorRef::from_array_view(([1usize], &off_slice[..]))?;

        let outputs = self.init.run(ort::inputs! {
            "input_ids" => ids_t,
            "position_ids" => pos_t,
            "audio_features" => af_t,
            "audio_offset" => off_t,
        })?;
        extract_decoder_outputs(outputs)
    }

    fn step(
        &mut self,
        input_embeds: &[f32],
        position_id: i64,
        kv: Self::Kv,
    ) -> Result<(Vec<f32>, Self::Kv), OnnxError> {
        let (past_keys, past_values) = kv;
        let hidden = input_embeds.len();
        let embeds_t = TensorRef::from_array_view(([1usize, 1, hidden], input_embeds))?;
        let pos_slice = [position_id];
        let pos_t = TensorRef::from_array_view(([1usize, 1], &pos_slice[..]))?;

        let outputs = self.step.run(ort::inputs! {
            "input_embeds" => embeds_t,
            "position_ids" => pos_t,
            "past_keys" => past_keys,
            "past_values" => past_values,
        })?;
        extract_decoder_outputs(outputs)
    }
}

#[derive(Deserialize)]
struct ModelConfig {
    #[serde(default)]
    model_type: String,
    decoder: DecoderConfig,
    special_tokens: SpecialTokensConfig,
    #[serde(default)]
    embed_tokens_dtype: Option<String>,
}

#[derive(Deserialize)]
struct DecoderConfig {
    hidden_size: usize,
    vocab_size: usize,
}

#[derive(Deserialize)]
struct SpecialTokensConfig {
    eos_token_ids: Vec<u32>,
    audio_pad_token_id: u32,
}

pub struct OnnxQwen3Asr {
    enc: OrtEncoder,
    dec: OrtDecoder,
    tok: Tokenizer,
    emb: EmbedTable,
    audio_pad_id: u32,
    eos_ids: HashSet<u32>,
}

impl OnnxQwen3Asr {
    pub fn load(model_dir: &Path, dylib_path: Option<&Path>) -> Result<Self, OnnxError> {
        let missing: Vec<String> = FILES
            .iter()
            .filter(|&&name| !model_dir.join(name).is_file())
            .map(|&name| name.to_string())
            .collect();
        if !missing.is_empty() {
            return Err(OnnxError::MissingFiles {
                dir: model_dir.to_path_buf(),
                files: missing,
            });
        }

        let cfg_text = fs::read_to_string(model_dir.join("config.json"))?;
        let cfg: ModelConfig =
            serde_json::from_str(&cfg_text).map_err(|e| OnnxError::Config(e.to_string()))?;
        let family =
            EngineFamily::from_model_type(&cfg.model_type).map_err(OnnxError::Config)?;
        if family != EngineFamily::Qwen3 {
            return Err(OnnxError::Config(format!(
                "OnnxQwen3Asr only supports qwen3_asr, got {}",
                cfg.model_type
            )));
        }
        if let Some(dtype) = cfg.embed_tokens_dtype.as_deref() {
            if dtype != "float16" {
                return Err(OnnxError::Config(format!(
                    "unsupported embed_tokens_dtype={dtype} (expected float16)"
                )));
            }
        }

        let emb = EmbedTable::open(
            &model_dir.join("embed_tokens.bin"),
            cfg.decoder.vocab_size,
            cfg.decoder.hidden_size,
        )?;
        let tok = Tokenizer::from_file(model_dir.join("tokenizer.json"))
            .map_err(|e| OnnxError::Tokenizer(e.to_string()))?;

        let env = init_runtime(dylib_path)?;
        let enc_session = Session::builder(env)?.commit_from_file(model_dir.join("encoder.int4.onnx"))?;
        let init_session =
            Session::builder(env)?.commit_from_file(model_dir.join("decoder_init.int4.onnx"))?;
        let step_session = Session::builder(env)?.commit_from_file(model_dir.join(MARKER))?;

        Ok(Self {
            enc: OrtEncoder {
                session: enc_session,
            },
            dec: OrtDecoder {
                init: init_session,
                step: step_session,
            },
            tok,
            emb,
            audio_pad_id: cfg.special_tokens.audio_pad_token_id,
            eos_ids: cfg.special_tokens.eos_token_ids.into_iter().collect(),
        })
    }

    pub fn hidden_size(&self) -> usize {
        self.emb.hidden_size()
    }

    pub fn generate(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        hotwords: Option<&[String]>,
        max_tokens: usize,
        temperature: f32,
    ) -> Result<AsrOutput, OnnxError> {
        let mut rng = Rng::from_entropy();
        generate_with(
            &mut self.enc,
            &mut self.dec,
            &self.tok,
            &mut self.emb,
            self.audio_pad_id,
            &self.eos_ids,
            audio,
            language,
            hotwords,
            max_tokens,
            temperature,
            &mut rng,
        )
    }
}

impl AsrBackend for OnnxQwen3Asr {
    fn generate(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        hotwords: Option<&[String]>,
        max_tokens: usize,
        temperature: f32,
    ) -> Result<AsrOutput, String> {
        OnnxQwen3Asr::generate(self, audio, language, hotwords, max_tokens, temperature)
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use tractus_core::asr::{max_tokens_for, Transcriber};

    const TEST_V: usize = 12;
    const TEST_H: usize = 4;
    const TEST_PAD: u32 = 7;

    fn test_eos() -> HashSet<u32> {
        [10_u32, 11_u32].into_iter().collect()
    }

    fn one_hot(token: usize) -> Vec<f32> {
        let mut v = vec![0.0_f32; TEST_V];
        v[token] = 5.0;
        v
    }

    fn test_emb() -> EmbedTable {
        let data: Vec<f16> = (0..TEST_V * TEST_H)
            .map(|i| f16::from_f32(i as f32))
            .collect();
        EmbedTable::in_memory(data, TEST_V, TEST_H).unwrap()
    }

    struct InitFeed {
        input_ids: Vec<i64>,
        position_ids: Vec<i64>,
        audio_offset: i64,
    }

    struct StepFeed {
        input_embeds: Vec<f32>,
        position_id: i64,
        kv_len: usize,
    }

    struct FakeDecoder {
        first: usize,
        rest: VecDeque<usize>,
        init_feed: Option<InitFeed>,
        step_feeds: Vec<StepFeed>,
    }

    impl FakeDecoder {
        fn new(first: usize, rest: Vec<usize>) -> Self {
            Self {
                first,
                rest: rest.into(),
                init_feed: None,
                step_feeds: Vec::new(),
            }
        }
    }

    impl DecoderRunner for FakeDecoder {
        type Kv = usize;

        fn init(
            &mut self,
            input_ids: &[i64],
            position_ids: &[i64],
            _audio_features: &TensorF32,
            audio_offset: i64,
        ) -> Result<(Vec<f32>, Self::Kv), OnnxError> {
            let s = input_ids.len();
            self.init_feed = Some(InitFeed {
                input_ids: input_ids.to_vec(),
                position_ids: position_ids.to_vec(),
                audio_offset,
            });
            Ok((one_hot(self.first), s))
        }

        fn step(
            &mut self,
            input_embeds: &[f32],
            position_id: i64,
            kv: Self::Kv,
        ) -> Result<(Vec<f32>, Self::Kv), OnnxError> {
            self.step_feeds.push(StepFeed {
                input_embeds: input_embeds.to_vec(),
                position_id,
                kv_len: kv,
            });
            let tok = self.rest.pop_front().unwrap_or(3);
            Ok((one_hot(tok), kv + 1))
        }
    }

    struct FakeEncoder {
        n_audio: usize,
        mel_shape: Option<[usize; 3]>,
    }

    impl EncoderRunner for FakeEncoder {
        fn encode(
            &mut self,
            mel_shape: [usize; 3],
            _mel_data: &[f32],
        ) -> Result<TensorF32, OnnxError> {
            self.mel_shape = Some(mel_shape);
            Ok(TensorF32 {
                shape: vec![1, self.n_audio, TEST_H],
                data: vec![0.0_f32; self.n_audio * TEST_H],
            })
        }
    }

    struct FakeTokenizer {
        out_text: String,
        prompts: std::cell::RefCell<Vec<String>>,
    }

    impl FakeTokenizer {
        fn new(out_text: &str) -> Self {
            Self {
                out_text: out_text.to_string(),
                prompts: std::cell::RefCell::new(Vec::new()),
            }
        }
    }

    impl TextTokenizer for FakeTokenizer {
        fn encode_ids(&self, text: &str) -> Result<Vec<u32>, OnnxError> {
            self.prompts.borrow_mut().push(text.to_string());
            let mut ids = Vec::new();
            let mut rest = text;
            while !rest.is_empty() {
                if let Some(after_open) = rest.strip_prefix("<|") {
                    if let Some(end) = after_open.find("|>") {
                        let tag = &rest[..2 + end + 2];
                        ids.push(if tag == "<|audio_pad|>" { TEST_PAD } else { 1 });
                        rest = &after_open[end + 2..];
                        continue;
                    }
                }
                let ch = rest.chars().next().unwrap();
                ids.push(2);
                rest = &rest[ch.len_utf8()..];
            }
            Ok(ids)
        }

        fn decode_ids(&self, _ids: &[u32]) -> Result<String, OnnxError> {
            Ok(self.out_text.clone())
        }
    }

    #[test]
    fn decode_stops_at_eos_and_does_not_count_it() {
        let mut dec = FakeDecoder::new(4, vec![5, 6, 10]);
        let mut emb = test_emb();
        let ids = [1, 2, TEST_PAD, TEST_PAD, 3];
        let af = TensorF32 {
            shape: vec![1, 2, TEST_H],
            data: vec![0.0; 2 * TEST_H],
        };
        let mut rng = Rng::new(0);
        let out = decode_loop(
            &mut dec,
            &mut emb,
            &ids,
            &af,
            2,
            &test_eos(),
            50,
            0.0,
            &mut rng,
        )
        .unwrap();
        assert_eq!(out, vec![4, 5, 6]);
        let init = dec.init_feed.as_ref().unwrap();
        assert_eq!(init.position_ids, vec![0, 1, 2, 3, 4]);
        assert_eq!(init.audio_offset, 2);
        assert_eq!(dec.step_feeds.len(), 3);
        assert_eq!(
            dec.step_feeds
                .iter()
                .map(|f| f.position_id)
                .collect::<Vec<_>>(),
            vec![5, 6, 7]
        );
        assert_eq!(
            dec.step_feeds[1].input_embeds,
            emb.lookup(5).unwrap()
        );
        assert_eq!(dec.step_feeds[2].kv_len, 7);
    }

    #[test]
    fn decode_stops_at_max_tokens_and_eos_first_is_empty() {
        let mut emb = test_emb();
        let ids = [1, 2, TEST_PAD, 3];
        let af = TensorF32 {
            shape: vec![1, 1, TEST_H],
            data: vec![0.0; TEST_H],
        };
        let mut rng = Rng::new(0);

        let mut capped = FakeDecoder::new(4, vec![4; 100]);
        let out = decode_loop(
            &mut capped,
            &mut emb,
            &ids,
            &af,
            2,
            &test_eos(),
            8,
            0.0,
            &mut rng,
        )
        .unwrap();
        assert_eq!(out, vec![4; 8]);
        assert_eq!(capped.step_feeds.len(), 8);

        let mut eos_first = FakeDecoder::new(11, vec![]);
        let out2 = decode_loop(
            &mut eos_first,
            &mut emb,
            &ids,
            &af,
            2,
            &test_eos(),
            50,
            0.0,
            &mut rng,
        )
        .unwrap();
        assert!(out2.is_empty());
        assert!(eos_first.step_feeds.is_empty());
    }

    #[test]
    fn pick_token_is_argmax_at_zero_and_gumbel_samples_softmax() {
        let logits = [0.0_f32, 2.0, 1.0];
        let mut zero_rng = Rng::new(0);
        assert_eq!(pick_token(&logits, 0.0, &mut zero_rng), 1);

        let draws1: Vec<usize> = (0..400)
            .map(|i| pick_token(&logits, 0.3, &mut Rng::new(i)))
            .collect();
        let draws2: Vec<usize> = (0..400)
            .map(|i| pick_token(&logits, 0.3, &mut Rng::new(i)))
            .collect();
        assert_eq!(draws1, draws2);

        let e: Vec<f64> = logits.iter().map(|&v| ((v as f64) / 0.3).exp()).collect();
        let sum: f64 = e.iter().sum();
        let p1 = e[1] / sum;
        let p2 = e[2] / sum;
        let f1 = draws1.iter().filter(|&&t| t == 1).count() as f64 / 400.0;
        let f2 = draws1.iter().filter(|&&t| t == 2).count() as f64 / 400.0;
        assert!((f1 - p1).abs() < 0.06, "f1={f1} p1={p1}");
        assert!((f2 - p2).abs() < 0.06, "f2={f2} p2={p2}");
    }

    #[test]
    fn generate_auto_detect_and_fixed_language_via_fake_runners() {
        let mut enc = FakeEncoder {
            n_audio: 3,
            mel_shape: None,
        };
        let mut dec = FakeDecoder::new(4, vec![5, 6, 10]);
        let tok = FakeTokenizer::new("language Korean<asr_text>안녕하세요");
        let mut emb = test_emb();
        let hw = vec!["WTO".to_string()];
        let mut rng = Rng::new(0);

        let out = generate_with(
            &mut enc,
            &mut dec,
            &tok,
            &mut emb,
            TEST_PAD,
            &test_eos(),
            &vec![0.0_f32; 8000],
            None,
            Some(&hw),
            40,
            0.0,
            &mut rng,
        )
        .unwrap();

        assert_eq!(out.text, "안녕하세요");
        assert_eq!(out.language.as_deref(), Some("Korean"));
        assert_eq!(out.generation_tokens, 3);
        assert_eq!(enc.mel_shape, Some([1, 128, 100]));
        let prompt = &tok.prompts.borrow()[0];
        assert_eq!(prompt, &build_prompt(3, None, &["WTO"]));
        let init = dec.init_feed.as_ref().unwrap();
        let pad_count = init
            .input_ids
            .iter()
            .filter(|&&x| x == TEST_PAD as i64)
            .count();
        assert_eq!(pad_count, 3);
        assert_eq!(
            init.input_ids
                .iter()
                .position(|&x| x == TEST_PAD as i64)
                .unwrap() as i64,
            init.audio_offset
        );

        let mut dec2 = FakeDecoder::new(4, vec![11]);
        let tok2 = FakeTokenizer::new("안녕하세요");
        let out2 = generate_with(
            &mut enc,
            &mut dec2,
            &tok2,
            &mut emb,
            TEST_PAD,
            &test_eos(),
            &vec![0.0_f32; 32000],
            Some("Korean"),
            None,
            40,
            0.0,
            &mut rng,
        )
        .unwrap();
        assert_eq!(out2.text, "안녕하세요");
        assert_eq!(out2.language.as_deref(), Some("Korean"));
        assert_eq!(out2.generation_tokens, 1);
        assert!(tok2.prompts.borrow()[0].ends_with("assistant\nlanguage Korean<asr_text>"));
    }

    struct FakeBackendForTranscriber {
        calls: usize,
    }

    impl AsrBackend for FakeBackendForTranscriber {
        fn generate(
            &mut self,
            audio: &[f32],
            language: Option<&str>,
            hotwords: Option<&[String]>,
            max_tokens: usize,
            _temperature: f32,
        ) -> Result<AsrOutput, String> {
            self.calls += 1;
            let mut enc = FakeEncoder {
                n_audio: 3,
                mel_shape: None,
            };
            let mut dec = FakeDecoder::new(4, vec![4; 200]);
            let tok = FakeTokenizer::new("language Korean<asr_text>안녕하세요 안녕하세요 안녕하세요 안녕하세요");
            let mut emb = test_emb();
            let mut rng = Rng::new(0);
            generate_with(
                &mut enc,
                &mut dec,
                &tok,
                &mut emb,
                TEST_PAD,
                &test_eos(),
                audio,
                language,
                hotwords,
                max_tokens,
                0.0,
                &mut rng,
            )
            .map_err(|e| e.to_string())
        }
    }

    #[test]
    fn transcriber_shared_safety_nets_collapse_looped_onnx_output() {
        let backend = FakeBackendForTranscriber { calls: 0 };
        let mut tr = Transcriber::new(backend, EngineFamily::Qwen3);
        let seg = tr.transcribe(&vec![0.0_f32; 16_000], None, None).unwrap();
        assert_eq!(max_tokens_for(1.0), 48);
        assert_eq!(tr.backend.calls, 2);
        assert!(seg.repaired);
        assert_eq!(seg.text, "안녕하세요");
        assert_eq!(seg.lang.as_deref(), Some("ko"));
    }

    #[test]
    fn load_reports_missing_files_before_runtime_init() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tractus_asr_missing_{uniq}"));
        fs::create_dir_all(&dir).unwrap();
        for &name in FILES {
            if name != "encoder.int4.onnx" && name != "embed_tokens.bin" {
                fs::write(dir.join(name), b"").unwrap();
            }
        }
        let err = match OnnxQwen3Asr::load(&dir, None) {
            Ok(_) => panic!("expected MissingFiles"),
            Err(e) => e,
        };
        let _ = fs::remove_dir_all(&dir);
        match err {
            OnnxError::MissingFiles { files, .. } => {
                assert_eq!(files, vec!["encoder.int4.onnx", "embed_tokens.bin"]);
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn embed_table_file_reads_le_f16_rows() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("tractus_emb_{uniq}.bin"));
        let mut bytes = Vec::new();
        for tok in 0..4usize {
            for h in 0..3usize {
                let val = f16::from_f32((tok * 10 + h) as f32 * 0.5);
                bytes.extend_from_slice(&val.to_le_bytes());
            }
        }
        fs::write(&path, &bytes).unwrap();
        let mut table = EmbedTable::open(&path, 4, 3).unwrap();
        assert_eq!(table.lookup(2).unwrap(), vec![10.0, 10.5, 11.0]);
        assert_eq!(table.lookup(0).unwrap(), vec![0.0, 0.5, 1.0]);
        assert!(table.lookup(4).is_err());
        let _ = fs::remove_file(&path);
    }
}
