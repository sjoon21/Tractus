//! 3D-Speaker CAM++ 화자 임베딩 ONNX 추론 (`src/tractus/voices.py::VoiceEmbedder` 1:1 이식).
//! 모델 실행 전 ONNX protobuf 메타데이터(`feature_normalize_type`, `normalize_samples`, `sample_rate`, 단일 입력)를 검증한다.

use crate::runtime::{init_runtime, OnnxError};
use ort::session::Session;
use ort::value::TensorRef;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use tractus_core::fbank::{kaldi_fbank, NUM_MEL_BINS, SR as FBANK_SR};
use tractus_core::voices::{unit_vec, verify_model_file, VoiceEmbedder, VoiceError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnnxModelInfo {
    pub inputs: Vec<String>,
    pub meta: BTreeMap<String, String>,
}

fn read_varint(b: &[u8], i: &mut usize) -> Result<u64, OnnxError> {
    let mut shift = 0u32;
    let mut out = 0u64;
    loop {
        if *i >= b.len() {
            return Err(OnnxError::Config("unexpected EOF reading ONNX protobuf varint".to_string()));
        }
        let byte = b[*i];
        *i += 1;
        out |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Ok(out);
        }
        shift += 7;
        if shift >= 64 {
            return Err(OnnxError::Config("ONNX protobuf varint overflow".to_string()));
        }
    }
}

enum FieldValue<'a> {
    Varint,
    Bytes(&'a [u8]),
}

fn iter_fields<'a>(b: &'a [u8]) -> Result<Vec<(u32, FieldValue<'a>)>, OnnxError> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        let key = read_varint(b, &mut i)?;
        let num = (key >> 3) as u32;
        let wt = (key & 7) as u8;
        match wt {
            0 => {
                let _ = read_varint(b, &mut i)?;
                out.push((num, FieldValue::Varint));
            }
            1 => {
                let end = i
                    .checked_add(8)
                    .filter(|&e| e <= b.len())
                    .ok_or_else(|| OnnxError::Config("ONNX protobuf truncated fixed64".to_string()))?;
                out.push((num, FieldValue::Bytes(&b[i..end])));
                i = end;
            }
            2 => {
                let len = read_varint(b, &mut i)? as usize;
                let end = i
                    .checked_add(len)
                    .filter(|&e| e <= b.len())
                    .ok_or_else(|| OnnxError::Config("ONNX protobuf truncated length-delimited field".to_string()))?;
                out.push((num, FieldValue::Bytes(&b[i..end])));
                i = end;
            }
            5 => {
                let end = i
                    .checked_add(4)
                    .filter(|&e| e <= b.len())
                    .ok_or_else(|| OnnxError::Config("ONNX protobuf truncated fixed32".to_string()))?;
                out.push((num, FieldValue::Bytes(&b[i..end])));
                i = end;
            }
            other => {
                return Err(OnnxError::Config(format!("unsupported ONNX protobuf wire type {other}")));
            }
        }
    }
    Ok(out)
}

fn decode_utf8(b: &[u8]) -> Result<String, OnnxError> {
    std::str::from_utf8(b)
        .map(str::to_string)
        .map_err(|e| OnnxError::Config(format!("invalid UTF-8 in ONNX protobuf: {e}")))
}

fn parse_string_entry(b: &[u8]) -> Result<(String, String), OnnxError> {
    let mut k = String::new();
    let mut v = String::new();
    for (num, fv) in iter_fields(b)? {
        if let FieldValue::Bytes(bytes) = fv {
            if num == 1 {
                k = decode_utf8(bytes)?;
            } else if num == 2 {
                v = decode_utf8(bytes)?;
            }
        }
    }
    Ok((k, v))
}

fn parse_name_field(b: &[u8], target_num: u32) -> Result<Option<String>, OnnxError> {
    for (num, fv) in iter_fields(b)? {
        if num == target_num {
            if let FieldValue::Bytes(bytes) = fv {
                return Ok(Some(decode_utf8(bytes)?));
            }
        }
    }
    Ok(None)
}

/// ONNX 파일 바이트에서 그래프 입력(가중치 제외)과 메타데이터를 읽고 CAM++ 계약 여부를 검증한다.
pub fn parse_and_validate_onnx_bytes(bytes: &[u8]) -> Result<OnnxModelInfo, OnnxError> {
    let mut graph_bytes: Option<&[u8]> = None;
    let mut meta = BTreeMap::new();

    for (num, fv) in iter_fields(bytes)? {
        if let FieldValue::Bytes(b) = fv {
            if num == 7 {
                graph_bytes = Some(b);
            } else if num == 14 {
                let (k, v) = parse_string_entry(b)?;
                meta.insert(k, v);
            }
        }
    }

    let graph = graph_bytes.ok_or_else(|| OnnxError::Config("ONNX file has no graph".to_string()))?;
    let mut initializers = HashSet::new();
    let mut raw_inputs = Vec::new();
    for (num, fv) in iter_fields(graph)? {
        if let FieldValue::Bytes(b) = fv {
            if num == 5 {
                // TensorProto.name = field 8
                if let Some(name) = parse_name_field(b, 8)? {
                    initializers.insert(name);
                }
            } else if num == 11 {
                // ValueInfoProto.name = field 1
                if let Some(name) = parse_name_field(b, 1)? {
                    raw_inputs.push(name);
                }
            }
        }
    }

    let inputs: Vec<String> = raw_inputs
        .into_iter()
        .filter(|name| !initializers.contains(name))
        .collect();

    if meta.get("feature_normalize_type").map(String::as_str) != Some("global-mean")
        || meta.get("normalize_samples").map(String::as_str).unwrap_or("1") != "1"
        || meta
            .get("sample_rate")
            .map(String::as_str)
            .unwrap_or("16000")
            .parse::<usize>()
            .ok()
            != Some(FBANK_SR)
        || inputs.len() != 1
    {
        return Err(OnnxError::Config(format!(
            "unsupported CAM++ metadata/inputs (meta={meta:?}, inputs={inputs:?})"
        )));
    }

    Ok(OnnxModelInfo { inputs, meta })
}

pub fn read_onnx_info(model_path: &Path) -> Result<OnnxModelInfo, OnnxError> {
    let bytes = fs::read(model_path)?;
    parse_and_validate_onnx_bytes(&bytes)
}

pub struct CamppEmbedder {
    session: Mutex<Session>,
    input_name: String,
}

impl CamppEmbedder {
    pub fn load(model_path: &Path, dylib_path: Option<&Path>) -> Result<Self, OnnxError> {
        let info = read_onnx_info(model_path)?;
        let input_name = info
            .inputs
            .into_iter()
            .next()
            .ok_or_else(|| OnnxError::Config("missing CAM++ input".to_string()))?;
        let env = init_runtime(dylib_path)?;
        let session = Session::builder(env)?
            .with_intra_threads(4)?
            .commit_from_file(model_path)?;
        Ok(Self {
            session: Mutex::new(session),
            input_name,
        })
    }

    /// `$MODELS_DIR`에서 파일 존재·SHA-256 검증 뒤 CAM++ ONNX 세션을 연다.
    /// 파일이 없으면 `Ok(None)`, 파일/메타 검증 실패는 `VoiceError::InvalidModel`을 돌려준다.
    pub fn load_from_models_dir(
        models_dir: &Path,
        dylib_path: Option<&Path>,
    ) -> Result<Option<Self>, VoiceError> {
        let Some(path) = verify_model_file(models_dir)? else {
            return Ok(None);
        };
        Self::load(&path, dylib_path).map(Some).map_err(|e| match e {
            OnnxError::Config(msg) => VoiceError::InvalidModel(path, msg),
            other => VoiceError::EmbedFailed(other.to_string()),
        })
    }
}

impl VoiceEmbedder for CamppEmbedder {
    fn embed(&self, pcm: &[f32]) -> Result<Vec<f32>, VoiceError> {
        let (n_frames, feats) = kaldi_fbank(pcm);
        if n_frames == 0 {
            return Err(VoiceError::ClipTooShort);
        }
        let tensor = TensorRef::from_array_view(([1usize, n_frames, NUM_MEL_BINS], feats.as_slice()))
            .map_err(|e| VoiceError::EmbedFailed(e.to_string()))?;
        let mut session = self
            .session
            .lock()
            .map_err(|_| VoiceError::EmbedFailed("CAM++ session mutex poisoned".to_string()))?;
        let outputs = session
            .run(ort::inputs! { self.input_name.as_str() => tensor })
            .map_err(|e| VoiceError::EmbedFailed(e.to_string()))?;
        let (_, val) = outputs
            .into_iter()
            .next()
            .ok_or_else(|| VoiceError::EmbedFailed("CAM++ produced no output tensor".to_string()))?;
        let (_, slice) = val
            .try_extract_tensor::<f32>()
            .map_err(|e| VoiceError::EmbedFailed(e.to_string()))?;
        Ok(unit_vec(slice))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_varint(buf: &mut Vec<u8>, mut v: u64) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            buf.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn push_len_field(buf: &mut Vec<u8>, field: u32, data: &[u8]) {
        push_varint(buf, (u64::from(field) << 3) | 2);
        push_varint(buf, data.len() as u64);
        buf.extend_from_slice(data);
    }

    fn build_synthetic_onnx(inputs: &[&str], initializers: &[&str], meta: &[(&str, &str)]) -> Vec<u8> {
        let mut graph = Vec::new();
        for &init in initializers {
            let mut tp = Vec::new();
            push_len_field(&mut tp, 8, init.as_bytes());
            push_len_field(&mut graph, 5, &tp);
        }
        for &inp in inputs {
            let mut vi = Vec::new();
            push_len_field(&mut vi, 1, inp.as_bytes());
            push_len_field(&mut graph, 11, &vi);
        }
        let mut model = Vec::new();
        push_len_field(&mut model, 7, &graph);
        for &(k, v) in meta {
            let mut entry = Vec::new();
            push_len_field(&mut entry, 1, k.as_bytes());
            push_len_field(&mut entry, 2, v.as_bytes());
            push_len_field(&mut model, 14, &entry);
        }
        model
    }

    #[test]
    fn onnx_metadata_and_inputs_validation_matches_voices_contract() {
        let ok_bytes = build_synthetic_onnx(
            &["x", "w"],
            &["w"],
            &[
                ("feature_normalize_type", "global-mean"),
                ("normalize_samples", "1"),
                ("sample_rate", "16000"),
            ],
        );
        let info = parse_and_validate_onnx_bytes(&ok_bytes).expect("valid CAM++ proto");
        assert_eq!(info.inputs, vec!["x".to_string()]);
        assert_eq!(info.meta.get("sample_rate").map(String::as_str), Some("16000"));

        // 잘못된 정규화 방식 거부
        let bad_norm = build_synthetic_onnx(
            &["x"],
            &[],
            &[("feature_normalize_type", "none")],
        );
        assert!(matches!(parse_and_validate_onnx_bytes(&bad_norm), Err(OnnxError::Config(_))));

        // normalize_samples != 1 거부
        let bad_samples = build_synthetic_onnx(
            &["x"],
            &[],
            &[
                ("feature_normalize_type", "global-mean"),
                ("normalize_samples", "0"),
            ],
        );
        assert!(matches!(parse_and_validate_onnx_bytes(&bad_samples), Err(OnnxError::Config(_))));

        // sample_rate != 16000 거부
        let bad_sr = build_synthetic_onnx(
            &["x"],
            &[],
            &[
                ("feature_normalize_type", "global-mean"),
                ("sample_rate", "8000"),
            ],
        );
        assert!(matches!(parse_and_validate_onnx_bytes(&bad_sr), Err(OnnxError::Config(_))));

        // 입력 2개 거부
        let two_inputs = build_synthetic_onnx(
            &["x", "y"],
            &[],
            &[("feature_normalize_type", "global-mean")],
        );
        assert!(matches!(parse_and_validate_onnx_bytes(&two_inputs), Err(OnnxError::Config(_))));

        // 잘린 protobuf 거부
        assert!(matches!(parse_and_validate_onnx_bytes(&[0x3a, 0x10]), Err(OnnxError::Config(_))));
    }
}
