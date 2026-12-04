//! HuggingFace `tokenizer.json` 로더 + `vocab.json`/`merges.txt` 폴백 조립기 (`Qwen3-ForcedAligner` 등).

use crate::error::{MlxError, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use tokenizers::Tokenizer;

#[derive(Debug, Deserialize)]
struct AddedTokenEntry {
    content: String,
    #[serde(default)]
    single_word: bool,
    #[serde(default)]
    lstrip: bool,
    #[serde(default)]
    rstrip: bool,
    #[serde(default)]
    normalized: bool,
    #[serde(default)]
    special: bool,
}

#[derive(Debug, Default, Deserialize)]
struct PartialTokenizerConfig {
    #[serde(default)]
    added_tokens_decoder: BTreeMap<String, AddedTokenEntry>,
}

/// `tokenizer.json`이 있으면 바로 읽고, 없으면 `vocab.json` + `merges.txt` + `tokenizer_config.json`에서 조립한다.
pub fn load_tokenizer(model_dir: &Path) -> Result<Tokenizer> {
    let tok_json = model_dir.join("tokenizer.json");
    if tok_json.is_file() {
        return Tokenizer::from_file(&tok_json)
            .map_err(|e| MlxError::Model(format!("토크나이저 로드 실패 ({}): {e}", tok_json.display())));
    }

    let vocab_path = model_dir.join("vocab.json");
    let merges_path = model_dir.join("merges.txt");
    if !vocab_path.is_file() || !merges_path.is_file() {
        return Err(MlxError::Model(format!(
            "토크나이저 파일 없음 (tokenizer.json 또는 vocab.json + merges.txt): {}",
            model_dir.display()
        )));
    }

    let vocab_raw = fs::read_to_string(&vocab_path)?;
    let vocab: Value = serde_json::from_str(&vocab_raw)?;

    let merges_raw = fs::read_to_string(&merges_path)?;
    let mut merges: Vec<Vec<String>> = Vec::new();
    for line in merges_raw.lines() {
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.is_empty() || trimmed.starts_with("#version:") {
            continue;
        }
        if let Some((a, b)) = trimmed.split_once(' ') {
            merges.push(vec![a.to_string(), b.to_string()]);
        }
    }

    let mut added_pairs: Vec<(u32, Value)> = Vec::new();
    let tok_cfg_path = model_dir.join("tokenizer_config.json");
    if tok_cfg_path.is_file() {
        let raw = fs::read_to_string(&tok_cfg_path)?;
        let cfg: PartialTokenizerConfig = serde_json::from_str(&raw)?;
        for (id_str, info) in cfg.added_tokens_decoder {
            if let Ok(id) = id_str.parse::<u32>() {
                added_pairs.push((
                    id,
                    json!({
                        "id": id,
                        "content": info.content,
                        "single_word": info.single_word,
                        "lstrip": info.lstrip,
                        "rstrip": info.rstrip,
                        "normalized": info.normalized,
                        "special": info.special,
                    }),
                ));
            }
        }
    }
    if added_pairs.is_empty() {
        let added_path = model_dir.join("added_tokens.json");
        if added_path.is_file() {
            let raw = fs::read_to_string(&added_path)?;
            let map: BTreeMap<String, u32> = serde_json::from_str(&raw)?;
            for (content, id) in map {
                added_pairs.push((
                    id,
                    json!({
                        "id": id,
                        "content": content,
                        "single_word": false,
                        "lstrip": false,
                        "rstrip": false,
                        "normalized": false,
                        "special": true,
                    }),
                ));
            }
        }
    }
    added_pairs.sort_by_key(|(id, _)| *id);
    let added_tokens: Vec<Value> = added_pairs.into_iter().map(|(_, v)| v).collect();

    let is_qwen3 = added_tokens.iter().any(|v| {
        matches!(
            v.get("content").and_then(Value::as_str),
            Some("<|im_start|>" | "<|audio_pad|>")
        )
    });

    let built = if is_qwen3 {
        json!({
            "version": "1.0",
            "truncation": null,
            "padding": null,
            "added_tokens": added_tokens,
            "normalizer": { "type": "NFC" },
            "pre_tokenizer": {
                "type": "Sequence",
                "pretokenizers": [
                    {
                        "type": "Split",
                        "pattern": {
                            "Regex": r"[^\r\n\p{L}\p{N}]?[\p{Lu}\p{Lt}\p{Lm}\p{Lo}\p{M}]*[\p{Ll}\p{Lm}\p{Lo}\p{M}]+|[^\r\n\p{L}\p{N}]?[\p{Lu}\p{Lt}\p{Lm}\p{Lo}\p{M}]+[\p{Ll}\p{Lm}\p{Lo}\p{M}]*|\p{N}| ?[^\s\p{L}\p{N}]+[\r\n/]*|\s*[\r\n]+|\s+(?!\S)|\s+"
                        },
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
            },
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
                "merges": merges
            }
        })
    } else {
        json!({
            "version": "1.0",
            "truncation": null,
            "padding": null,
            "added_tokens": added_tokens,
            "normalizer": null,
            "pre_tokenizer": {
                "type": "ByteLevel",
                "add_prefix_space": false,
                "trim_offsets": true,
                "use_regex": true
            },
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
                "merges": merges
            }
        })
    };

    let bytes = serde_json::to_vec(&built)?;
    Tokenizer::from_bytes(&bytes)
        .map_err(|e| MlxError::Model(format!("BPE 토크나이저 조립 실패: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn builds_qwen3_tokenizer_from_vocab_merges_and_config() {
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tractus_tok_{ns}"));
        fs::create_dir_all(&dir).unwrap();

        fs::write(
            dir.join("vocab.json"),
            r#"{"h":0,"e":1,"l":2,"o":3,"Ġ":4,"w":5,"r":6,"d":7,"he":8,"ll":9,"llo":10,"helo":11}"#,
        )
        .unwrap();
        fs::write(
            dir.join("merges.txt"),
            "#version: 0.2\nh e\nl l\nll o\n",
        )
        .unwrap();
        fs::write(
            dir.join("tokenizer_config.json"),
            r#"{
              "added_tokens_decoder": {
                "12": {"content": "<|im_start|>", "special": true},
                "13": {"content": "<|audio_pad|>", "special": true},
                "14": {"content": "<timestamp>", "special": false}
              }
            }"#,
        )
        .unwrap();

        let tok = load_tokenizer(&dir).expect("load synthesized tokenizer");
        assert_eq!(tok.token_to_id("<|im_start|>"), Some(12));
        assert_eq!(tok.token_to_id("<|audio_pad|>"), Some(13));
        assert_eq!(tok.token_to_id("<timestamp>"), Some(14));

        let enc = tok.encode("<|im_start|><|audio_pad|>hello<timestamp>", false).unwrap();
        let ids = enc.get_ids();
        assert_eq!(ids[0], 12);
        assert_eq!(ids[1], 13);
        assert_eq!(*ids.last().unwrap(), 14);

        let _ = fs::remove_dir_all(&dir);
    }
}
