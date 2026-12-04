//! MLX ASR 통합 로더 (`Qwen3-ASR` · `Whisper`, `sensevoice` 제외).

use crate::error::{MlxError, Result};
use crate::qwen3_asr::Qwen3AsrMlx;
use crate::whisper::WhisperMlx;
use serde::Deserialize;
use std::fs;
use std::path::Path;
use tractus_core::asr::{AsrBackend, AsrOutput, EngineFamily, Transcriber};

#[derive(Debug, Default, Deserialize)]
struct EngineConfigHead {
    #[serde(default)]
    model_type: Option<String>,
}

pub fn detect_engine_family(model_dir: &Path) -> Result<EngineFamily> {
    let cfg_path = model_dir.join("config.json");
    let kind = if cfg_path.is_file() {
        let raw = fs::read_to_string(&cfg_path)?;
        let parsed: EngineConfigHead = serde_json::from_str(&raw)?;
        parsed.model_type.unwrap_or_default()
    } else {
        String::new()
    };
    EngineFamily::from_model_type(&kind).map_err(MlxError::Model)
}

pub enum MlxAsrBackend {
    Qwen3(Qwen3AsrMlx),
    Whisper(WhisperMlx),
}

impl MlxAsrBackend {
    pub fn load(model_dir: &Path) -> Result<(Self, EngineFamily)> {
        let family = detect_engine_family(model_dir)?;
        let backend = match family {
            EngineFamily::Qwen3 => Self::Qwen3(Qwen3AsrMlx::load(model_dir)?),
            EngineFamily::Whisper => Self::Whisper(WhisperMlx::load(model_dir)?),
        };
        Ok((backend, family))
    }
}

impl AsrBackend for MlxAsrBackend {
    fn generate(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        hotwords: Option<&[String]>,
        max_tokens: usize,
        temperature: f32,
    ) -> std::result::Result<AsrOutput, String> {
        match self {
            Self::Qwen3(m) => m
                .generate(audio, language, hotwords, max_tokens, temperature)
                .map_err(|e| e.to_string()),
            Self::Whisper(m) => m
                .generate(audio, language, temperature)
                .map_err(|e| e.to_string()),
        }
    }
}

pub fn load_transcriber(model_dir: &Path) -> Result<Transcriber<MlxAsrBackend>> {
    let (backend, family) = MlxAsrBackend::load(model_dir)?;
    Ok(Transcriber::new(backend, family))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forced_aligner::ForcedAlignerMlx;
    use crate::mlx;
    use crate::qwen3_tokenizer::load_tokenizer;
    use serde_json::{json, Map, Value};
    use std::collections::BTreeMap;
    use std::time::{SystemTime, UNIX_EPOCH};
    use tractus_core::align::WordAligner;

    fn tmp_dir(tag: &str) -> std::path::PathBuf {
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tractus_asr_{tag}_{ns}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn byte_level_vocab(extra_start: u32) -> (Map<String, Value>, u32) {
        // GPT-2 ByteLevel 256바이트 유니코드 매핑
        let mut bs: Vec<u32> = (33..=126).chain(161..=172).chain(174..=255).collect();
        let mut cs = bs.clone();
        let mut n = 0u32;
        for b in 0..=255u32 {
            if !bs.contains(&b) {
                bs.push(b);
                cs.push(256 + n);
                n += 1;
            }
        }
        let mut map = Map::new();
        for (idx, code) in cs.into_iter().enumerate() {
            let ch = char::from_u32(code).unwrap();
            map.insert(ch.to_string(), json!(idx as u32));
        }
        let next = extra_start.max(256);
        (map, next)
    }

    fn write_bytelevel_tokenizer(dir: &Path, qwen_mode: bool, added: &[(&str, u32, bool)]) {
        let (vocab, _) = byte_level_vocab(256);
        let added_json: Vec<Value> = added
            .iter()
            .map(|&(content, id, special)| {
                json!({
                    "id": id,
                    "content": content,
                    "single_word": false,
                    "lstrip": false,
                    "rstrip": false,
                    "normalized": false,
                    "special": special,
                })
            })
            .collect();
        let pre = if qwen_mode {
            json!({
                "type": "Sequence",
                "pretokenizers": [
                    {
                        "type": "Split",
                        "pattern": { "Regex": r"\s+|\S+" },
                        "behavior": "Isolated",
                        "invert": false
                    },
                    {
                        "type": "ByteLevel",
                        "add_prefix_space": false,
                        "trim_offsets": true,
                        "use_regex": false
                    }
                ]
            })
        } else {
            json!({
                "type": "ByteLevel",
                "add_prefix_space": false,
                "trim_offsets": true,
                "use_regex": true
            })
        };
        let tok = json!({
            "version": "1.0",
            "truncation": null,
            "padding": null,
            "added_tokens": added_json,
            "normalizer": if qwen_mode { json!({"type": "NFC"}) } else { Value::Null },
            "pre_tokenizer": pre,
            "post_processor": {
                "type": "ByteLevel",
                "add_prefix_space": true,
                "trim_offsets": false,
                "use_regex": true
            },
            "decoder": {
                "type": "ByteLevel",
                "add_prefix_space": true,
                "trim_offsets": true,
                "use_regex": true
            },
            "model": {
                "type": "BPE",
                "dropout": null,
                "unk_token": null,
                "continuing_subword_prefix": "",
                "end_of_word_suffix": "",
                "fuse_unk": false,
                "byte_fallback": false,
                "ignore_merges": false,
                "vocab": vocab,
                "merges": []
            }
        });
        fs::write(dir.join("tokenizer.json"), serde_json::to_vec(&tok).unwrap()).unwrap();
    }

    fn write_safetensors_f32(path: &Path, tensors: &[(&str, Vec<usize>, Vec<f32>)]) {
        let mut header: BTreeMap<String, Value> = BTreeMap::new();
        let mut offset = 0usize;
        let mut body = Vec::new();
        for (name, shape, data) in tensors {
            let expected: usize = shape.iter().product();
            assert_eq!(expected, data.len(), "shape mismatch for {name}");
            let byte_len = data.len() * 4;
            header.insert(
                (*name).to_string(),
                json!({
                    "dtype": "F32",
                    "shape": shape,
                    "data_offsets": [offset, offset + byte_len],
                }),
            );
            offset += byte_len;
            for &v in data {
                body.extend_from_slice(&v.to_le_bytes());
            }
        }
        let header_bytes = serde_json::to_vec(&header).unwrap();
        let mut file_bytes = Vec::with_capacity(8 + header_bytes.len() + body.len());
        file_bytes.extend_from_slice(&(header_bytes.len() as u64).to_le_bytes());
        file_bytes.extend_from_slice(&header_bytes);
        file_bytes.extend_from_slice(&body);
        fs::write(path, file_bytes).unwrap();
    }

    fn ones(shape: &[usize], val: f32) -> Vec<f32> {
        vec![val; shape.iter().product()]
    }

    #[test]
    fn detects_only_qwen3_and_whisper_and_rejects_sensevoice() {
        let dir = tmp_dir("eng");
        assert_eq!(detect_engine_family(&dir).unwrap(), EngineFamily::Qwen3);
        fs::write(dir.join("config.json"), r#"{"model_type":"qwen3_asr"}"#).unwrap();
        assert_eq!(detect_engine_family(&dir).unwrap(), EngineFamily::Qwen3);
        fs::write(dir.join("config.json"), r#"{"model_type":"whisper"}"#).unwrap();
        assert_eq!(detect_engine_family(&dir).unwrap(), EngineFamily::Whisper);
        fs::write(dir.join("config.json"), r#"{"model_type":"sensevoice"}"#).unwrap();
        assert!(detect_engine_family(&dir).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    fn build_synthetic_qwen3_tensors(
        with_lm_head: bool,
        classify_num: usize,
        vocab: usize,
    ) -> Vec<(&'static str, Vec<usize>, Vec<f32>)> {
        let mut t = vec![
            ("audio_tower.conv2d1.weight", vec![4, 3, 3, 1], ones(&[4, 3, 3, 1], 0.01)),
            ("audio_tower.conv2d1.bias", vec![4], ones(&[4], 0.0)),
            ("audio_tower.conv2d2.weight", vec![4, 3, 3, 4], ones(&[4, 3, 3, 4], 0.01)),
            ("audio_tower.conv2d2.bias", vec![4], ones(&[4], 0.0)),
            ("audio_tower.conv2d3.weight", vec![4, 3, 3, 4], ones(&[4, 3, 3, 4], 0.01)),
            ("audio_tower.conv2d3.bias", vec![4], ones(&[4], 0.0)),
            ("audio_tower.conv_out.weight", vec![16, 64], ones(&[16, 64], 0.01)),
            ("audio_tower.layers.0.self_attn.q_proj.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("audio_tower.layers.0.self_attn.q_proj.bias", vec![16], ones(&[16], 0.0)),
            ("audio_tower.layers.0.self_attn.k_proj.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("audio_tower.layers.0.self_attn.k_proj.bias", vec![16], ones(&[16], 0.0)),
            ("audio_tower.layers.0.self_attn.v_proj.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("audio_tower.layers.0.self_attn.v_proj.bias", vec![16], ones(&[16], 0.0)),
            ("audio_tower.layers.0.self_attn.out_proj.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("audio_tower.layers.0.self_attn.out_proj.bias", vec![16], ones(&[16], 0.0)),
            ("audio_tower.layers.0.self_attn_layer_norm.weight", vec![16], ones(&[16], 1.0)),
            ("audio_tower.layers.0.self_attn_layer_norm.bias", vec![16], ones(&[16], 0.0)),
            ("audio_tower.layers.0.fc1.weight", vec![32, 16], ones(&[32, 16], 0.01)),
            ("audio_tower.layers.0.fc1.bias", vec![32], ones(&[32], 0.0)),
            ("audio_tower.layers.0.fc2.weight", vec![16, 32], ones(&[16, 32], 0.01)),
            ("audio_tower.layers.0.fc2.bias", vec![16], ones(&[16], 0.0)),
            ("audio_tower.layers.0.final_layer_norm.weight", vec![16], ones(&[16], 1.0)),
            ("audio_tower.layers.0.final_layer_norm.bias", vec![16], ones(&[16], 0.0)),
            ("audio_tower.ln_post.weight", vec![16], ones(&[16], 1.0)),
            ("audio_tower.ln_post.bias", vec![16], ones(&[16], 0.0)),
            ("audio_tower.proj1.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("audio_tower.proj1.bias", vec![16], ones(&[16], 0.0)),
            ("audio_tower.proj2.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("audio_tower.proj2.bias", vec![16], ones(&[16], 0.0)),
            ("model.embed_tokens.weight", vec![vocab, 16], ones(&[vocab, 16], 0.01)),
            ("model.layers.0.self_attn.q_proj.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("model.layers.0.self_attn.k_proj.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("model.layers.0.self_attn.v_proj.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("model.layers.0.self_attn.o_proj.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("model.layers.0.self_attn.q_norm.weight", vec![8], ones(&[8], 1.0)),
            ("model.layers.0.self_attn.k_norm.weight", vec![8], ones(&[8], 1.0)),
            ("model.layers.0.mlp.gate_proj.weight", vec![32, 16], ones(&[32, 16], 0.01)),
            ("model.layers.0.mlp.up_proj.weight", vec![32, 16], ones(&[32, 16], 0.01)),
            ("model.layers.0.mlp.down_proj.weight", vec![16, 32], ones(&[16, 32], 0.01)),
            ("model.layers.0.input_layernorm.weight", vec![16], ones(&[16], 1.0)),
            ("model.layers.0.post_attention_layernorm.weight", vec![16], ones(&[16], 1.0)),
            ("model.norm.weight", vec![16], ones(&[16], 1.0)),
        ];
        if with_lm_head {
            let mut head = vec![0.0_f32; classify_num * 16];
            // 첫 타임스탬프 bin(1)이 우세하도록 살짝 가중치 설정
            for c in 0..classify_num {
                head[c * 16] = if c == 2 { 1.0 } else { -0.5 };
            }
            t.push(("lm_head.weight", vec![classify_num, 16], head));
        }
        t
    }

    #[test]
    fn synthetic_qwen3_asr_and_forced_aligner_forward_smoke() {
        if !mlx::is_available() {
            return;
        }
        let dir = tmp_dir("synth_qwen3");
        let added = [
            ("<|endoftext|>", 256, true),
            ("<|im_start|>", 257, true),
            ("<|im_end|>", 258, true),
            ("<|audio_start|>", 259, true),
            ("<|audio_end|>", 260, true),
            ("<|audio_pad|>", 261, true),
            ("<asr_text>", 262, false),
            ("<timestamp>", 263, false),
        ];
        write_bytelevel_tokenizer(&dir, true, &added);

        let asr_cfg = json!({
            "model_type": "qwen3_asr",
            "eos_token_id": [258, 256],
            "thinker_config": {
                "audio_token_id": 261,
                "audio_config": {
                    "d_model": 16, "encoder_layers": 1, "encoder_attention_heads": 2,
                    "encoder_ffn_dim": 32, "downsample_hidden_size": 4, "max_source_positions": 1500,
                    "num_mel_bins": 128, "n_window": 50, "n_window_infer": 800, "output_dim": 16
                },
                "text_config": {
                    "hidden_size": 16, "num_hidden_layers": 1, "num_attention_heads": 2,
                    "num_key_value_heads": 2, "head_dim": 8, "rms_norm_eps": 1e-6,
                    "rope_theta": 1_000_000.0, "tie_word_embeddings": true
                }
            }
        });
        fs::write(dir.join("config.json"), serde_json::to_vec(&asr_cfg).unwrap()).unwrap();
        write_safetensors_f32(&dir.join("model.safetensors"), &build_synthetic_qwen3_tensors(false, 0, 264));

        let mut tr = load_transcriber(&dir).expect("load synthetic Qwen3AsrMlx");
        assert_eq!(tr.family, EngineFamily::Qwen3);
        let pcm = vec![0.01_f32; 16_000];
        let out = tr
            .backend
            .generate(&pcm, Some("Korean"), None, 3, 0.0)
            .expect("synthetic Qwen3 generate");
        assert!(out.generation_tokens <= 3);
        assert_eq!(out.language.as_deref(), Some("Korean"));

        // ForcedAligner 테스트
        let align_cfg = json!({
            "model_type": "qwen3_asr",
            "thinker_config": {
                "audio_token_id": 261,
                "timestamp_token_id": 263,
                "timestamp_segment_time": 80.0,
                "audio_config": {
                    "d_model": 16, "encoder_layers": 1, "encoder_attention_heads": 2,
                    "encoder_ffn_dim": 32, "downsample_hidden_size": 4, "max_source_positions": 1500,
                    "num_mel_bins": 128, "n_window": 50, "n_window_infer": 800, "output_dim": 16
                },
                "text_config": {
                    "hidden_size": 16, "num_hidden_layers": 1, "num_attention_heads": 2,
                    "num_key_value_heads": 2, "head_dim": 8, "rms_norm_eps": 1e-6,
                    "rope_theta": 1_000_000.0, "tie_word_embeddings": false
                }
            }
        });
        fs::write(dir.join("config.json"), serde_json::to_vec(&align_cfg).unwrap()).unwrap();
        write_safetensors_f32(&dir.join("model.safetensors"), &build_synthetic_qwen3_tensors(true, 10, 264));

        let mut aligner = ForcedAlignerMlx::load(&dir).expect("load synthetic ForcedAlignerMlx");
        let words = WordAligner::align(&mut aligner, &pcm, "hello world").expect("synthetic align");
        if let Some(ws) = words {
            assert_eq!(ws.len(), 2);
            assert_eq!(ws[0].text, "hello");
        }

        // tokenizer load_tokenizer 재검증
        assert!(load_tokenizer(&dir).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn synthetic_whisper_forward_smoke() {
        if !mlx::is_available() {
            return;
        }
        let dir = tmp_dir("synth_whisper");
        let mut added = vec![
            ("<|endoftext|>", 256, true),
            ("<|startoftranscript|>", 257, true),
            ("<|en|>", 258, true),
            ("<|ko|>", 259, true),
            ("<|transcribe|>", 260, true),
            ("<|translate|>", 261, true),
            ("<|notimestamps|>", 262, true),
            ("<|nospeech|>", 263, true),
        ];
        // timestamp tokens starting at 264
        let ts_strs: Vec<String> = (0..10).map(|i| format!("<|{:.2}|>", i as f64 * 0.02)).collect();
        for (i, s) in ts_strs.iter().enumerate() {
            added.push((s.as_str(), 264 + i as u32, true));
        }
        let n_vocab = 274usize;
        write_bytelevel_tokenizer(&dir, false, &added);

        let cfg = json!({
            "model_type": "whisper",
            "n_mels": 80,
            "n_audio_ctx": 1500,
            "n_audio_state": 16,
            "n_audio_head": 2,
            "n_audio_layer": 1,
            "n_vocab": n_vocab,
            "n_text_ctx": 16,
            "n_text_state": 16,
            "n_text_head": 2,
            "n_text_layer": 1
        });
        fs::write(dir.join("config.json"), serde_json::to_vec(&cfg).unwrap()).unwrap();

        let mut emb = vec![-0.1_f32; n_vocab * 16];
        // Make eot(256) strongly preferred so loop stops cleanly right away
        for c in 0..16 {
            emb[256 * 16 + c] = 5.0;
        }
        let tensors = vec![
            ("encoder.conv1.weight", vec![16, 3, 80], ones(&[16, 3, 80], 0.01)),
            ("encoder.conv1.bias", vec![16], ones(&[16], 0.0)),
            ("encoder.conv2.weight", vec![16, 3, 16], ones(&[16, 3, 16], 0.01)),
            ("encoder.conv2.bias", vec![16], ones(&[16], 0.0)),
            ("encoder.blocks.0.attn_ln.weight", vec![16], ones(&[16], 1.0)),
            ("encoder.blocks.0.attn_ln.bias", vec![16], ones(&[16], 0.0)),
            ("encoder.blocks.0.attn.query.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("encoder.blocks.0.attn.query.bias", vec![16], ones(&[16], 0.0)),
            ("encoder.blocks.0.attn.key.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("encoder.blocks.0.attn.value.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("encoder.blocks.0.attn.value.bias", vec![16], ones(&[16], 0.0)),
            ("encoder.blocks.0.attn.out.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("encoder.blocks.0.attn.out.bias", vec![16], ones(&[16], 0.0)),
            ("encoder.blocks.0.mlp_ln.weight", vec![16], ones(&[16], 1.0)),
            ("encoder.blocks.0.mlp_ln.bias", vec![16], ones(&[16], 0.0)),
            ("encoder.blocks.0.mlp1.weight", vec![64, 16], ones(&[64, 16], 0.01)),
            ("encoder.blocks.0.mlp1.bias", vec![64], ones(&[64], 0.0)),
            ("encoder.blocks.0.mlp2.weight", vec![16, 64], ones(&[16, 64], 0.01)),
            ("encoder.blocks.0.mlp2.bias", vec![16], ones(&[16], 0.0)),
            ("encoder.ln_post.weight", vec![16], ones(&[16], 1.0)),
            ("encoder.ln_post.bias", vec![16], ones(&[16], 0.0)),
            ("decoder.token_embedding.weight", vec![n_vocab, 16], emb),
            ("decoder.positional_embedding", vec![16, 16], ones(&[16, 16], 0.0)),
            ("decoder.blocks.0.attn_ln.weight", vec![16], ones(&[16], 1.0)),
            ("decoder.blocks.0.attn_ln.bias", vec![16], ones(&[16], 0.0)),
            ("decoder.blocks.0.attn.query.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("decoder.blocks.0.attn.query.bias", vec![16], ones(&[16], 0.0)),
            ("decoder.blocks.0.attn.key.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("decoder.blocks.0.attn.value.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("decoder.blocks.0.attn.value.bias", vec![16], ones(&[16], 0.0)),
            ("decoder.blocks.0.attn.out.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("decoder.blocks.0.attn.out.bias", vec![16], ones(&[16], 0.0)),
            ("decoder.blocks.0.cross_attn_ln.weight", vec![16], ones(&[16], 1.0)),
            ("decoder.blocks.0.cross_attn_ln.bias", vec![16], ones(&[16], 0.0)),
            ("decoder.blocks.0.cross_attn.query.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("decoder.blocks.0.cross_attn.query.bias", vec![16], ones(&[16], 0.0)),
            ("decoder.blocks.0.cross_attn.key.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("decoder.blocks.0.cross_attn.value.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("decoder.blocks.0.cross_attn.value.bias", vec![16], ones(&[16], 0.0)),
            ("decoder.blocks.0.cross_attn.out.weight", vec![16, 16], ones(&[16, 16], 0.01)),
            ("decoder.blocks.0.cross_attn.out.bias", vec![16], ones(&[16], 0.0)),
            ("decoder.blocks.0.mlp_ln.weight", vec![16], ones(&[16], 1.0)),
            ("decoder.blocks.0.mlp_ln.bias", vec![16], ones(&[16], 0.0)),
            ("decoder.blocks.0.mlp1.weight", vec![64, 16], ones(&[64, 16], 0.01)),
            ("decoder.blocks.0.mlp1.bias", vec![64], ones(&[64], 0.0)),
            ("decoder.blocks.0.mlp2.weight", vec![16, 64], ones(&[16, 64], 0.01)),
            ("decoder.blocks.0.mlp2.bias", vec![16], ones(&[16], 0.0)),
            ("decoder.ln.weight", vec![16], ones(&[16], 1.0)),
            ("decoder.ln.bias", vec![16], ones(&[16], 0.0)),
        ];
        write_safetensors_f32(&dir.join("model.safetensors"), &tensors);

        let mut tr = load_transcriber(&dir).expect("load synthetic WhisperMlx");
        assert_eq!(tr.family, EngineFamily::Whisper);
        let pcm = vec![0.01_f32; 16_000];
        let out = tr
            .backend
            .generate(&pcm, Some("ko"), None, 16, 0.0)
            .expect("synthetic Whisper generate");
        assert_eq!(out.language.as_deref(), Some("ko"));

        let _ = fs::remove_dir_all(&dir);
    }
}
