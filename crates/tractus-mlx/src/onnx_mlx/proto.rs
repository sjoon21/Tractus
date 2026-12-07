//! 최소 ONNX protobuf 파서 (`OnnxGraph`, `OnnxNode`, `AttrValue`).

use super::host_tensor::{DType, HostData, HostTensor};
use crate::error::{MlxError, Result};
use super::SUPPORTED_OPS;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone)]
pub enum AttrValue {
    Float(f32),
    Int(i64),
    String(String),
    Tensor(HostTensor),
    Floats(Vec<f32>),
    Ints(Vec<i64>),
}

#[derive(Debug, Clone)]
pub struct OnnxNode {
    pub op: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub attrs: HashMap<String, AttrValue>,
}

#[derive(Debug, Clone)]
pub struct OnnxGraph {
    pub nodes: Vec<OnnxNode>,
    pub weights: HashMap<String, HostTensor>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub meta: BTreeMap<String, String>,
}

fn read_varint(b: &[u8], i: &mut usize) -> Result<u64> {
    let mut shift = 0u32;
    let mut out = 0u64;
    loop {
        if *i >= b.len() {
            return Err(MlxError::Model("ONNX protobuf 예상치 못한 EOF".into()));
        }
        let byte = b[*i];
        *i += 1;
        out |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Ok(out);
        }
        shift += 7;
        if shift >= 64 {
            return Err(MlxError::Model("ONNX protobuf varint 오버플로".into()));
        }
    }
}

enum FieldValue<'a> {
    Varint(u64),
    Fixed32([u8; 4]),
    Fixed64,
    Bytes(&'a [u8]),
}

fn iter_fields<'a>(b: &'a [u8]) -> Result<Vec<(u32, FieldValue<'a>)>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        let key = read_varint(b, &mut i)?;
        let num = (key >> 3) as u32;
        let wt = (key & 7) as u8;
        match wt {
            0 => out.push((num, FieldValue::Varint(read_varint(b, &mut i)?))),
            1 => {
                let end = i
                    .checked_add(8)
                    .filter(|&e| e <= b.len())
                    .ok_or_else(|| MlxError::Model("ONNX protobuf fixed64 잘림".into()))?;
                out.push((num, FieldValue::Fixed64));
                i = end;
            }
            2 => {
                let len = read_varint(b, &mut i)? as usize;
                let end = i
                    .checked_add(len)
                    .filter(|&e| e <= b.len())
                    .ok_or_else(|| MlxError::Model("ONNX protobuf 길이 필드 잘림".into()))?;
                out.push((num, FieldValue::Bytes(&b[i..end])));
                i = end;
            }
            5 => {
                let end = i
                    .checked_add(4)
                    .filter(|&e| e <= b.len())
                    .ok_or_else(|| MlxError::Model("ONNX protobuf fixed32 잘림".into()))?;
                let mut arr = [0u8; 4];
                arr.copy_from_slice(&b[i..end]);
                out.push((num, FieldValue::Fixed32(arr)));
                i = end;
            }
            other => {
                return Err(MlxError::Model(format!(
                    "지원하지 않는 protobuf wire type {other}"
                )));
            }
        }
    }
    Ok(out)
}

fn decode_utf8(b: &[u8]) -> Result<String> {
    std::str::from_utf8(b)
        .map(str::to_string)
        .map_err(|e| MlxError::Model(format!("ONNX UTF-8 오류: {e}")))
}

fn read_ints(fv: &FieldValue<'_>, dst: &mut Vec<i64>) -> Result<()> {
    match fv {
        FieldValue::Varint(v) => dst.push(*v as i64),
        FieldValue::Bytes(b) => {
            let mut i = 0usize;
            while i < b.len() {
                dst.push(read_varint(b, &mut i)? as i64);
            }
        }
        _ => {}
    }
    Ok(())
}

fn read_floats(fv: &FieldValue<'_>, dst: &mut Vec<f32>) -> Result<()> {
    match fv {
        FieldValue::Fixed32(arr) => dst.push(f32::from_le_bytes(*arr)),
        FieldValue::Bytes(b) => {
            if b.len() % 4 != 0 {
                return Err(MlxError::Model("packed floats 길이 오류".into()));
            }
            for ch in b.as_chunks::<4>().0.iter() {
                dst.push(f32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]));
            }
        }
        _ => {}
    }
    Ok(())
}

fn parse_tensor(b: &[u8]) -> Result<(String, HostTensor)> {
    let mut dims_i64 = Vec::new();
    let mut data_type = 1i64;
    let mut name = String::new();
    let mut raw: Option<&[u8]> = None;
    let mut floats = Vec::new();
    let mut ints = Vec::new();

    for (num, fv) in iter_fields(b)? {
        match (num, &fv) {
            (1, _) => read_ints(&fv, &mut dims_i64)?,
            (2, FieldValue::Varint(v)) => data_type = *v as i64,
            (4, _) => read_floats(&fv, &mut floats)?,
            (5 | 7, _) => read_ints(&fv, &mut ints)?,
            (8, FieldValue::Bytes(bytes)) => name = decode_utf8(bytes)?,
            (9, FieldValue::Bytes(bytes)) => raw = Some(*bytes),
            (14, FieldValue::Varint(1)) => {
                return Err(MlxError::Model("ONNX external_data is not supported".into()));
            }
            _ => {}
        }
    }

    let dt = DType::from_onnx(data_type)?;
    let shape: Vec<usize> = dims_i64
        .iter()
        .map(|&d| {
            usize::try_from(d).map_err(|_| MlxError::Model(format!("음수 텐서 차원: {dims_i64:?}")))
        })
        .collect::<Result<_>>()?;

    let data = if let Some(rb) = raw {
        match dt {
            DType::F32 => {
                let mut v = Vec::with_capacity(rb.len() / 4);
                for ch in rb.as_chunks::<4>().0.iter() {
                    v.push(f32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]));
                }
                HostData::F32(v)
            }
            DType::F64 => {
                let mut v = Vec::with_capacity(rb.len() / 8);
                for ch in rb.as_chunks::<8>().0.iter() {
                    let mut a = [0u8; 8];
                    a.copy_from_slice(ch);
                    v.push(f64::from_le_bytes(a));
                }
                HostData::F64(v)
            }
            DType::I32 => {
                let mut v = Vec::with_capacity(rb.len() / 4);
                for ch in rb.as_chunks::<4>().0.iter() {
                    v.push(i32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]));
                }
                HostData::I32(v)
            }
            DType::I64 => {
                let mut v = Vec::with_capacity(rb.len() / 8);
                for ch in rb.as_chunks::<8>().0.iter() {
                    let mut a = [0u8; 8];
                    a.copy_from_slice(ch);
                    v.push(i64::from_le_bytes(a));
                }
                HostData::I64(v)
            }
            DType::Bool => HostData::Bool(rb.iter().map(|&x| x != 0).collect()),
        }
    } else {
        match dt {
            DType::F32 => HostData::F32(floats),
            DType::F64 => HostData::F64(floats.into_iter().map(f64::from).collect()),
            DType::I32 => HostData::I32(ints.into_iter().map(|x| x as i32).collect()),
            DType::I64 => HostData::I64(ints),
            DType::Bool => HostData::Bool(ints.into_iter().map(|x| x != 0).collect()),
        }
    };

    Ok((name, HostTensor { shape, data }))
}

fn parse_attr(b: &[u8]) -> Result<(String, AttrValue)> {
    let mut name = String::new();
    let mut scalar_val: Option<AttrValue> = None;
    let mut floats = Vec::new();
    let mut ints = Vec::new();

    for (num, fv) in iter_fields(b)? {
        match (num, &fv) {
            (1, FieldValue::Bytes(bytes)) => name = decode_utf8(bytes)?,
            (2, FieldValue::Fixed32(arr)) => {
                scalar_val = Some(AttrValue::Float(f32::from_le_bytes(*arr)));
            }
            (3, FieldValue::Varint(v)) => scalar_val = Some(AttrValue::Int(*v as i64)),
            (4, FieldValue::Bytes(bytes)) => scalar_val = Some(AttrValue::String(decode_utf8(bytes)?)),
            (5, FieldValue::Bytes(bytes)) => {
                let (_, t) = parse_tensor(bytes)?;
                scalar_val = Some(AttrValue::Tensor(t));
            }
            (7, _) => read_floats(&fv, &mut floats)?,
            (8, _) => read_ints(&fv, &mut ints)?,
            _ => {}
        }
    }
    let val = match scalar_val {
        Some(v) => v,
        None => {
            if !ints.is_empty() {
                AttrValue::Ints(ints)
            } else {
                AttrValue::Floats(floats)
            }
        }
    };
    Ok((name, val))
}

fn parse_node(b: &[u8]) -> Result<OnnxNode> {
    let mut node = OnnxNode {
        op: String::new(),
        inputs: Vec::new(),
        outputs: Vec::new(),
        attrs: HashMap::new(),
    };
    for (num, fv) in iter_fields(b)? {
        let FieldValue::Bytes(bytes) = fv else {
            continue;
        };
        match num {
            1 => node.inputs.push(decode_utf8(bytes)?),
            2 => node.outputs.push(decode_utf8(bytes)?),
            4 => node.op = decode_utf8(bytes)?,
            5 => {
                let (k, v) = parse_attr(bytes)?;
                node.attrs.insert(k, v);
            }
            _ => {}
        }
    }
    Ok(node)
}

fn parse_value_name(b: &[u8]) -> Result<String> {
    for (num, fv) in iter_fields(b)? {
        if num == 1 {
            if let FieldValue::Bytes(bytes) = fv {
                return decode_utf8(bytes);
            }
        }
    }
    Ok(String::new())
}

fn parse_string_entry(b: &[u8]) -> Result<(String, String)> {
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

pub fn parse_onnx_bytes(bytes: &[u8]) -> Result<OnnxGraph> {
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
    let gb = graph_bytes.ok_or_else(|| MlxError::Model("ONNX file has no graph".into()))?;

    let mut g = OnnxGraph {
        nodes: Vec::new(),
        weights: HashMap::new(),
        inputs: Vec::new(),
        outputs: Vec::new(),
        meta,
    };

    for (num, fv) in iter_fields(gb)? {
        let FieldValue::Bytes(b) = fv else {
            continue;
        };
        match num {
            1 => g.nodes.push(parse_node(b)?),
            5 => {
                let (k, t) = parse_tensor(b)?;
                g.weights.insert(k, t);
            }
            11 => g.inputs.push(parse_value_name(b)?),
            12 => g.outputs.push(parse_value_name(b)?),
            _ => {}
        }
    }
    g.inputs.retain(|name| !g.weights.contains_key(name));

    let supported: HashSet<&str> = SUPPORTED_OPS.iter().copied().collect();
    let mut unknown: Vec<String> = g
        .nodes
        .iter()
        .map(|n| n.op.as_str())
        .filter(|op| !supported.contains(op))
        .map(str::to_string)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    unknown.sort();
    if !unknown.is_empty() {
        return Err(MlxError::Model(format!(
            "unsupported ONNX ops: {}",
            unknown.join(", ")
        )));
    }
    Ok(g)
}

pub fn load_onnx(path: &Path) -> Result<OnnxGraph> {
    let bytes = fs::read(path)?;
    parse_onnx_bytes(&bytes)
}

