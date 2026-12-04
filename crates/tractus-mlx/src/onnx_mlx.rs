//! 최소 ONNX protobuf 로더 및 `mlx-c` 26-op 실행기 (`src/tractus/onnx_mlx.py` 1:1 이식).
//!
//! macOS에서 `onnxruntime` 동적 라이브러리 없이 `3D-Speaker CAM++` 화자 임베딩 ONNX 그래프를 실행한다.
//! 모양(Shape·Gather·Concat·Slice·Equal·Where…) 연산은 CPU(`HostTensor`)에서 계산하고,
//! 실수 텐서(`Conv`·`BatchNormalization`·`AveragePool` 등)는 `mlx-c`로 실행한다.

use crate::error::{MlxError, Result};
use crate::mlx::{
    add, broadcast_to, concatenate_axis, conv1d, conv2d, divide, equal, mean_axes, mean_axis,
    multiply, prod_axes, relu, reshape, rsqrt, sigmoid, slice, sqrt, squeeze_axes, stack_axis,
    subtract, take_axis, transpose_axes, where_op, MlxArray, MlxDtype, Stream,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use tractus_core::fbank::{kaldi_fbank, NUM_MEL_BINS, SR as FBANK_SR};
use tractus_core::voices::{unit_vec, verify_model_file, VoiceEmbedder, VoiceError};

pub const SUPPORTED_OPS: &[&str] = &[
    "Constant",
    "Shape",
    "Gather",
    "Unsqueeze",
    "Squeeze",
    "Concat",
    "Reshape",
    "Transpose",
    "ConstantOfShape",
    "Equal",
    "Where",
    "Expand",
    "Slice",
    "Cast",
    "Add",
    "Sub",
    "Mul",
    "Div",
    "Relu",
    "Sigmoid",
    "Sqrt",
    "ReduceMean",
    "ReduceProd",
    "Conv",
    "BatchNormalization",
    "AveragePool",
];

// ── 순수 Rust HostTensor (numpy 역할) ──────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DType {
    F32,
    F64,
    I32,
    I64,
    Bool,
}

impl DType {
    fn from_onnx(code: i64) -> Result<Self> {
        match code {
            1 => Ok(Self::F32),
            6 => Ok(Self::I32),
            7 => Ok(Self::I64),
            9 => Ok(Self::Bool),
            11 => Ok(Self::F64),
            other => Err(MlxError::Model(format!(
                "지원하지 않는 ONNX 텐서 data_type {other}"
            ))),
        }
    }

    fn to_mlx(self) -> MlxDtype {
        match self {
            Self::F32 => MlxDtype::Float32,
            Self::F64 => MlxDtype::Float64,
            Self::I32 => MlxDtype::Int32,
            Self::I64 => MlxDtype::Int64,
            Self::Bool => MlxDtype::Bool,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum HostData {
    F32(Vec<f32>),
    F64(Vec<f64>),
    I32(Vec<i32>),
    I64(Vec<i64>),
    Bool(Vec<bool>),
}

impl HostData {
    fn len(&self) -> usize {
        match self {
            Self::F32(v) => v.len(),
            Self::F64(v) => v.len(),
            Self::I32(v) => v.len(),
            Self::I64(v) => v.len(),
            Self::Bool(v) => v.len(),
        }
    }

    fn dtype(&self) -> DType {
        match self {
            Self::F32(_) => DType::F32,
            Self::F64(_) => DType::F64,
            Self::I32(_) => DType::I32,
            Self::I64(_) => DType::I64,
            Self::Bool(_) => DType::Bool,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HostTensor {
    pub shape: Vec<usize>,
    pub data: HostData,
}

impl HostTensor {
    pub fn from_f32(shape: Vec<usize>, v: Vec<f32>) -> Result<Self> {
        let expected: usize = shape.iter().product();
        if v.len() != expected {
            return Err(MlxError::Model(format!(
                "텐서 요소 수 불일치: shape={shape:?}, len={}",
                v.len()
            )));
        }
        Ok(Self {
            shape,
            data: HostData::F32(v),
        })
    }

    pub fn from_i64(shape: Vec<usize>, v: Vec<i64>) -> Result<Self> {
        let expected: usize = shape.iter().product();
        if v.len() != expected {
            return Err(MlxError::Model(format!(
                "텐서 요소 수 불일치: shape={shape:?}, len={}",
                v.len()
            )));
        }
        Ok(Self {
            shape,
            data: HostData::I64(v),
        })
    }

    fn numel(&self) -> usize {
        self.data.len()
    }

    fn as_i64_vec(&self) -> Vec<i64> {
        match &self.data {
            HostData::I64(v) => v.clone(),
            HostData::I32(v) => v.iter().map(|&x| i64::from(x)).collect(),
            HostData::F32(v) => v.iter().map(|&x| x as i64).collect(),
            HostData::F64(v) => v.iter().map(|&x| x as i64).collect(),
            HostData::Bool(v) => v.iter().map(|&x| i64::from(x)).collect(),
        }
    }

    fn as_f64_vec(&self) -> Vec<f64> {
        match &self.data {
            HostData::F32(v) => v.iter().map(|&x| f64::from(x)).collect(),
            HostData::F64(v) => v.clone(),
            HostData::I32(v) => v.iter().map(|&x| f64::from(x)).collect(),
            HostData::I64(v) => v.iter().map(|&x| x as f64).collect(),
            HostData::Bool(v) => v.iter().map(|&x| if x { 1.0 } else { 0.0 }).collect(),
        }
    }

    pub fn to_f32_vec(&self) -> Vec<f32> {
        match &self.data {
            HostData::F32(v) => v.clone(),
            HostData::F64(v) => v.iter().map(|&x| x as f32).collect(),
            HostData::I32(v) => v.iter().map(|&x| x as f32).collect(),
            HostData::I64(v) => v.iter().map(|&x| x as f32).collect(),
            HostData::Bool(v) => v.iter().map(|&x| if x { 1.0 } else { 0.0 }).collect(),
        }
    }

    fn to_mlx(&self) -> Result<MlxArray> {
        let shape_i32: Vec<i32> = self.shape.iter().map(|&d| d as i32).collect();
        match &self.data {
            HostData::F32(v) => MlxArray::from_f32(v, &shape_i32),
            HostData::F64(v) => {
                let f: Vec<f32> = v.iter().map(|&x| x as f32).collect();
                MlxArray::from_f32(&f, &shape_i32)
            }
            HostData::I32(v) => MlxArray::from_i32(v, &shape_i32),
            HostData::I64(v) => MlxArray::from_i64(v, &shape_i32),
            HostData::Bool(v) => {
                let b: Vec<i32> = v.iter().map(|&x| i32::from(x)).collect();
                let s = Stream::default_cpu()?;
                let arr = MlxArray::from_i32(&b, &shape_i32)?;
                arr.astype(MlxDtype::Bool, &s)
            }
        }
    }

    fn cast(&self, to: DType) -> Self {
        let data = match to {
            DType::F32 => HostData::F32(self.to_f32_vec()),
            DType::F64 => HostData::F64(self.as_f64_vec()),
            DType::I32 => HostData::I32(self.as_i64_vec().into_iter().map(|x| x as i32).collect()),
            DType::I64 => HostData::I64(self.as_i64_vec()),
            DType::Bool => {
                let b = match &self.data {
                    HostData::Bool(v) => v.clone(),
                    HostData::I32(v) => v.iter().map(|&x| x != 0).collect(),
                    HostData::I64(v) => v.iter().map(|&x| x != 0).collect(),
                    HostData::F32(v) => v.iter().map(|&x| x != 0.0).collect(),
                    HostData::F64(v) => v.iter().map(|&x| x != 0.0).collect(),
                };
                HostData::Bool(b)
            }
        };
        Self {
            shape: self.shape.clone(),
            data,
        }
    }

    fn reshape(&self, raw_shape: &[i64]) -> Result<Self> {
        let target = resolve_reshape(&self.shape, raw_shape)?;
        Ok(Self {
            shape: target,
            data: self.data.clone(),
        })
    }

    fn transpose(&self, perm: &[i64]) -> Result<Self> {
        let rank = self.shape.len();
        if perm.len() != rank {
            return Err(MlxError::Model(format!(
                "Transpose perm 길이 불일치: perm={perm:?}, shape={:?}",
                self.shape
            )));
        }
        let norm_perm: Vec<usize> = perm
            .iter()
            .map(|&a| normalize_axis(a, rank))
            .collect::<Result<_>>()?;
        let new_shape: Vec<usize> = norm_perm.iter().map(|&a| self.shape[a]).collect();
        let old_strides = strides_of(&self.shape);
        let new_strides = strides_of(&new_shape);
        let n = self.numel();
        let mut perm_src_strides = vec![0usize; rank];
        for (new_ax, &old_ax) in norm_perm.iter().enumerate() {
            perm_src_strides[new_ax] = old_strides[old_ax];
        }
        let mut idx_map = Vec::with_capacity(n);
        for flat in 0..n {
            let mut rem = flat;
            let mut src_idx = 0usize;
            for ax in 0..rank {
                let coord = if new_shape[ax] == 0 {
                    0
                } else {
                    rem / new_strides[ax]
                };
                rem %= new_strides[ax].max(1);
                src_idx += coord * perm_src_strides[ax];
            }
            idx_map.push(src_idx);
        }
        Ok(Self {
            shape: new_shape,
            data: gather_flat_indices(&self.data, &idx_map),
        })
    }

    fn expand(&self, target_raw: &[i64]) -> Result<Self> {
        let target_u: Vec<usize> = target_raw
            .iter()
            .map(|&d| {
                usize::try_from(d).map_err(|_| {
                    MlxError::Model(format!("Expand 음수 차원: {target_raw:?}"))
                })
            })
            .collect::<Result<_>>()?;
        let out_shape = broadcast_shapes(&self.shape, &target_u)?;
        let idx_map = broadcast_index_map(&self.shape, &out_shape);
        Ok(Self {
            shape: out_shape,
            data: gather_flat_indices(&self.data, &idx_map),
        })
    }

    fn gather(&self, idx: &HostTensor, axis_raw: i64) -> Result<Self> {
        let rank = self.shape.len();
        let axis = normalize_axis(axis_raw, rank)?;
        let dim = self.shape[axis] as i64;
        let idx_vals = idx.as_i64_vec();
        let norm_idx: Vec<usize> = idx_vals
            .iter()
            .map(|&v| {
                let nv = if v < 0 { dim + v } else { v };
                if nv < 0 || nv >= dim {
                    Err(MlxError::Model(format!("Gather 인덱스 범위 초과: {v} vs {dim}")))
                } else {
                    Ok(nv as usize)
                }
            })
            .collect::<Result<_>>()?;

        let mut out_shape = Vec::with_capacity(rank - 1 + idx.shape.len());
        out_shape.extend_from_slice(&self.shape[..axis]);
        out_shape.extend_from_slice(&idx.shape);
        out_shape.extend_from_slice(&self.shape[axis + 1..]);

        let outer: usize = self.shape[..axis].iter().product();
        let inner: usize = self.shape[axis + 1..].iter().product();
        let mut flat_indices = Vec::with_capacity(outer * norm_idx.len() * inner);
        for o in 0..outer {
            for &ix in &norm_idx {
                let base = (o * self.shape[axis] + ix) * inner;
                for j in 0..inner {
                    flat_indices.push(base + j);
                }
            }
        }
        Ok(Self {
            shape: out_shape,
            data: gather_flat_indices(&self.data, &flat_indices),
        })
    }

    fn slice_op(
        &self,
        starts: &[i64],
        ends: &[i64],
        axes: Option<&[i64]>,
        steps: Option<&[i64]>,
    ) -> Result<Self> {
        let specs = resolve_slice_specs(&self.shape, starts, ends, axes, steps)?;
        let out_shape: Vec<usize> = specs.iter().map(|s| s.out_len).collect();
        let total: usize = out_shape.iter().product();
        let rank = self.shape.len();
        let src_strides = strides_of(&self.shape);
        let out_strides = strides_of(&out_shape);
        let mut map = Vec::with_capacity(total);
        for flat in 0..total {
            let mut rem = flat;
            let mut src_idx = 0usize;
            for ax in 0..rank {
                let coord = rem / out_strides[ax];
                rem %= out_strides[ax];
                let src_coord = (specs[ax].start as isize + (coord as isize) * specs[ax].step as isize) as usize;
                src_idx += src_coord * src_strides[ax];
            }
            map.push(src_idx);
        }
        Ok(Self {
            shape: out_shape,
            data: gather_flat_indices(&self.data, &map),
        })
    }
}

fn gather_flat_indices(data: &HostData, indices: &[usize]) -> HostData {
    match data {
        HostData::F32(v) => HostData::F32(indices.iter().map(|&i| v[i]).collect()),
        HostData::F64(v) => HostData::F64(indices.iter().map(|&i| v[i]).collect()),
        HostData::I32(v) => HostData::I32(indices.iter().map(|&i| v[i]).collect()),
        HostData::I64(v) => HostData::I64(indices.iter().map(|&i| v[i]).collect()),
        HostData::Bool(v) => HostData::Bool(indices.iter().map(|&i| v[i]).collect()),
    }
}

fn strides_of(shape: &[usize]) -> Vec<usize> {
    let mut out = vec![1usize; shape.len()];
    let mut acc = 1usize;
    for i in (0..shape.len()).rev() {
        out[i] = acc;
        acc = acc.saturating_mul(shape[i]);
    }
    out
}

fn normalize_axis(axis: i64, rank: usize) -> Result<usize> {
    let r = rank as i64;
    let a = if axis < 0 { r + axis } else { axis };
    if a < 0 || a >= r {
        return Err(MlxError::Model(format!("축 {axis} 범위 초과 (rank={rank})")));
    }
    Ok(a as usize)
}

fn broadcast_shapes(a: &[usize], b: &[usize]) -> Result<Vec<usize>> {
    let rank = a.len().max(b.len());
    let mut out = vec![1usize; rank];
    for i in 0..rank {
        let da = a
            .len()
            .checked_sub(rank - i)
            .map_or(1, |idx| a[idx]);
        let db = b
            .len()
            .checked_sub(rank - i)
            .map_or(1, |idx| b[idx]);
        out[i] = if da == db {
            da
        } else if da == 1 {
            db
        } else if db == 1 {
            da
        } else {
            return Err(MlxError::Model(format!(
                "브로드캐스트 모양 불일치: {a:?} vs {b:?}"
            )));
        };
    }
    Ok(out)
}

fn broadcast_index_map(src_shape: &[usize], out_shape: &[usize]) -> Vec<usize> {
    let total: usize = out_shape.iter().product();
    let out_strides = strides_of(out_shape);
    let src_strides = strides_of(src_shape);
    let pad = out_shape.len() - src_shape.len();
    let mut map = Vec::with_capacity(total);
    for flat in 0..total {
        let mut rem = flat;
        let mut s_idx = 0usize;
        for ax in 0..out_shape.len() {
            let coord = if out_strides[ax] == 0 {
                0
            } else {
                rem / out_strides[ax]
            };
            rem %= out_strides[ax].max(1);
            if ax >= pad {
                let sax = ax - pad;
                let s_coord = if src_shape[sax] == 1 { 0 } else { coord };
                s_idx += s_coord * src_strides[sax];
            }
        }
        map.push(s_idx);
    }
    map
}

fn resolve_reshape(in_shape: &[usize], raw_shape: &[i64]) -> Result<Vec<usize>> {
    let total: usize = in_shape.iter().product();
    let mut out = Vec::with_capacity(raw_shape.len());
    let mut neg_idx: Option<usize> = None;
    let mut known_prod = 1usize;

    for (i, &d) in raw_shape.iter().enumerate() {
        if d == -1 {
            if neg_idx.is_some() {
                return Err(MlxError::Model(format!(
                    "Reshape에 -1이 2개 이상입니다: {raw_shape:?}"
                )));
            }
            neg_idx = Some(i);
            out.push(1);
        } else {
            let dim = if d == 0 {
                *in_shape.get(i).ok_or_else(|| {
                    MlxError::Model(format!("Reshape 0 차원 범위 초과: {in_shape:?} -> {raw_shape:?}"))
                })?
            } else if d > 0 {
                d as usize
            } else {
                return Err(MlxError::Model(format!("잘못된 Reshape 차원: {raw_shape:?}")));
            };
            known_prod = known_prod
                .checked_mul(dim)
                .ok_or_else(|| MlxError::Model("Reshape 크기 오버플로".into()))?;
            out.push(dim);
        }
    }
    if let Some(ix) = neg_idx {
        if known_prod == 0 || total % known_prod != 0 {
            return Err(MlxError::Model(format!(
                "Reshape 불가능: {in_shape:?} -> {raw_shape:?}"
            )));
        }
        out[ix] = total / known_prod;
    } else if known_prod != total {
        return Err(MlxError::Model(format!(
            "Reshape 요소 수 불일치: {in_shape:?} -> {raw_shape:?}"
        )));
    }
    Ok(out)
}

struct AxisSlice {
    start: i32,
    stop: i32,
    step: i32,
    out_len: usize,
}

fn resolve_slice_specs(
    shape: &[usize],
    starts: &[i64],
    ends: &[i64],
    axes: Option<&[i64]>,
    steps: Option<&[i64]>,
) -> Result<Vec<AxisSlice>> {
    let rank = shape.len();
    let mut specs: Vec<AxisSlice> = shape
        .iter()
        .map(|&d| AxisSlice {
            start: 0,
            stop: d as i32,
            step: 1,
            out_len: d,
        })
        .collect();
    let default_axes: Vec<i64> = (0..starts.len() as i64).collect();
    let axes = axes.unwrap_or(&default_axes);
    let default_steps = vec![1i64; starts.len()];
    let steps = steps.unwrap_or(&default_steps);

    let big: i64 = 1i64 << 62;
    for idx in 0..starts.len() {
        let ax = normalize_axis(axes[idx], rank)?;
        let dim = shape[ax] as i64;
        let st = steps[idx];
        if st == 0 {
            return Err(MlxError::Model("Slice step 0".into()));
        }
        let mut s = starts[idx];
        let mut e = ends[idx];
        if st > 0 {
            if s < 0 {
                s = (dim + s).max(0);
            } else {
                s = s.min(dim);
            }
            if e >= big {
                e = dim;
            } else if e < 0 {
                e = (dim + e).max(0);
            } else {
                e = e.min(dim);
            }
            let out_len = if e <= s {
                0
            } else {
                ((e - s + st - 1) / st) as usize
            };
            specs[ax] = AxisSlice {
                start: s as i32,
                stop: e.max(s) as i32,
                step: st as i32,
                out_len,
            };
        } else {
            if s < 0 {
                s = (dim + s).max(-1);
            } else {
                s = s.min(dim - 1);
            }
            let stop_neg = e <= -big;
            if stop_neg {
                e = -dim - 1;
            } else if e < 0 {
                e = (dim + e).max(-1);
            } else {
                e = e.min(dim - 1);
            }
            let step_abs = -st;
            let out_len = if s <= e {
                0
            } else {
                ((s - e + step_abs - 1) / step_abs) as usize
            };
            specs[ax] = AxisSlice {
                start: s as i32,
                stop: e as i32,
                step: st as i32,
                out_len,
            };
        }
    }
    Ok(specs)
}

#[derive(Debug, Clone, Copy)]
enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
}

fn host_binary(a: &HostTensor, b: &HostTensor, op: BinOp) -> Result<HostTensor> {
    let out_shape = broadcast_shapes(&a.shape, &b.shape)?;
    let map_a = broadcast_index_map(&a.shape, &out_shape);
    let map_b = broadcast_index_map(&b.shape, &out_shape);

    let float_mode = matches!(op, BinOp::Div)
        || matches!(
            (&a.data, &b.data),
            (HostData::F32(_) | HostData::F64(_), _) | (_, HostData::F32(_) | HostData::F64(_))
        );
    let use_f64 = matches!((&a.data, &b.data), (HostData::F64(_), _) | (_, HostData::F64(_)))
        || (matches!(op, BinOp::Div)
            && !matches!(&a.data, HostData::F32(_))
            && !matches!(&b.data, HostData::F32(_)));

    let data = if float_mode && use_f64 {
        let va = a.as_f64_vec();
        let vb = b.as_f64_vec();
        let res: Vec<f64> = map_a
            .iter()
            .zip(&map_b)
            .map(|(&ia, &ib)| match op {
                BinOp::Add => va[ia] + vb[ib],
                BinOp::Sub => va[ia] - vb[ib],
                BinOp::Mul => va[ia] * vb[ib],
                BinOp::Div => va[ia] / vb[ib],
            })
            .collect();
        HostData::F64(res)
    } else if float_mode {
        let va = a.to_f32_vec();
        let vb = b.to_f32_vec();
        let res: Vec<f32> = map_a
            .iter()
            .zip(&map_b)
            .map(|(&ia, &ib)| match op {
                BinOp::Add => va[ia] + vb[ib],
                BinOp::Sub => va[ia] - vb[ib],
                BinOp::Mul => va[ia] * vb[ib],
                BinOp::Div => va[ia] / vb[ib],
            })
            .collect();
        HostData::F32(res)
    } else {
        let va = a.as_i64_vec();
        let vb = b.as_i64_vec();
        let res: Vec<i64> = map_a
            .iter()
            .zip(&map_b)
            .map(|(&ia, &ib)| match op {
                BinOp::Add => va[ia] + vb[ib],
                BinOp::Sub => va[ia] - vb[ib],
                BinOp::Mul => va[ia] * vb[ib],
                BinOp::Div => unreachable!(),
            })
            .collect();
        if matches!((&a.data, &b.data), (HostData::I32(_), HostData::I32(_))) {
            HostData::I32(res.into_iter().map(|x| x as i32).collect())
        } else {
            HostData::I64(res)
        }
    };
    Ok(HostTensor {
        shape: out_shape,
        data,
    })
}

fn host_equal(a: &HostTensor, b: &HostTensor) -> Result<HostTensor> {
    let out_shape = broadcast_shapes(&a.shape, &b.shape)?;
    let map_a = broadcast_index_map(&a.shape, &out_shape);
    let map_b = broadcast_index_map(&b.shape, &out_shape);
    let res = match (&a.data, &b.data) {
        (HostData::I64(va), HostData::I64(vb)) => {
            map_a.iter().zip(&map_b).map(|(&ia, &ib)| va[ia] == vb[ib]).collect()
        }
        (HostData::F32(_), _) | (_, HostData::F32(_)) | (HostData::F64(_), _) | (_, HostData::F64(_)) => {
            let va = a.as_f64_vec();
            let vb = b.as_f64_vec();
            map_a.iter().zip(&map_b).map(|(&ia, &ib)| va[ia] == vb[ib]).collect()
        }
        _ => {
            let va = a.as_i64_vec();
            let vb = b.as_i64_vec();
            map_a.iter().zip(&map_b).map(|(&ia, &ib)| va[ia] == vb[ib]).collect()
        }
    };
    Ok(HostTensor {
        shape: out_shape,
        data: HostData::Bool(res),
    })
}

fn host_where(cond: &HostTensor, a: &HostTensor, b: &HostTensor) -> Result<HostTensor> {
    let ab_shape = broadcast_shapes(&a.shape, &b.shape)?;
    let out_shape = broadcast_shapes(&cond.shape, &ab_shape)?;
    let mc = broadcast_index_map(&cond.shape, &out_shape);
    let ma = broadcast_index_map(&a.shape, &out_shape);
    let mb = broadcast_index_map(&b.shape, &out_shape);
    let cb = cond.cast(DType::Bool);
    let HostData::Bool(vc) = cb.data else {
        unreachable!();
    };
    let data = if matches!(
        (&a.data, &b.data),
        (HostData::F32(_) | HostData::F64(_), _) | (_, HostData::F32(_) | HostData::F64(_))
    ) {
        let va = a.to_f32_vec();
        let vb = b.to_f32_vec();
        HostData::F32(
            mc.iter()
                .zip(&ma)
                .zip(&mb)
                .map(|((&ic, &ia), &ib)| if vc[ic] { va[ia] } else { vb[ib] })
                .collect(),
        )
    } else {
        let va = a.as_i64_vec();
        let vb = b.as_i64_vec();
        HostData::I64(
            mc.iter()
                .zip(&ma)
                .zip(&mb)
                .map(|((&ic, &ia), &ib)| if vc[ic] { va[ia] } else { vb[ib] })
                .collect(),
        )
    };
    Ok(HostTensor {
        shape: out_shape,
        data,
    })
}

fn host_concat(xs: &[&HostTensor], axis_raw: i64) -> Result<HostTensor> {
    let first = xs
        .first()
        .ok_or_else(|| MlxError::Model("빈 Concat 입력".into()))?;
    let rank = first.shape.len();
    let axis = normalize_axis(axis_raw, rank)?;
    let mut out_shape = first.shape.clone();
    out_shape[axis] = xs.iter().map(|x| x.shape[axis]).sum();
    let outer: usize = first.shape[..axis].iter().product();
    let inner: usize = first.shape[axis + 1..].iter().product();

    let is_float = xs
        .iter()
        .any(|x| matches!(x.data.dtype(), DType::F32 | DType::F64));
    let data = if is_float {
        let vecs: Vec<Vec<f32>> = xs.iter().map(|x| x.to_f32_vec()).collect();
        let mut out = Vec::with_capacity(out_shape.iter().product());
        for o in 0..outer {
            for (k, x) in xs.iter().enumerate() {
                let chunk = x.shape[axis] * inner;
                out.extend_from_slice(&vecs[k][o * chunk..(o + 1) * chunk]);
            }
        }
        HostData::F32(out)
    } else {
        let vecs: Vec<Vec<i64>> = xs.iter().map(|x| x.as_i64_vec()).collect();
        let mut out = Vec::with_capacity(out_shape.iter().product());
        for o in 0..outer {
            for (k, x) in xs.iter().enumerate() {
                let chunk = x.shape[axis] * inner;
                out.extend_from_slice(&vecs[k][o * chunk..(o + 1) * chunk]);
            }
        }
        HostData::I64(out)
    };
    Ok(HostTensor {
        shape: out_shape,
        data,
    })
}

fn host_reduce(x: &HostTensor, axes_raw: Option<&[i64]>, keepdims: bool, prod: bool) -> Result<HostTensor> {
    let rank = x.shape.len();
    let mut reduce_axes: Vec<usize> = match axes_raw {
        Some(ax) if !ax.is_empty() => ax
            .iter()
            .map(|&a| normalize_axis(a, rank))
            .collect::<Result<_>>()?,
        _ => (0..rank).collect(),
    };
    reduce_axes.sort_unstable();
    reduce_axes.dedup();
    let reduce_set: HashSet<usize> = reduce_axes.iter().copied().collect();

    let mut out_shape = Vec::new();
    for (i, &d) in x.shape.iter().enumerate() {
        if reduce_set.contains(&i) {
            if keepdims {
                out_shape.push(1);
            }
        } else {
            out_shape.push(d);
        }
    }

    let kept_axes: Vec<usize> = (0..rank).filter(|i| !reduce_set.contains(i)).collect();
    let src_strides = strides_of(&x.shape);
    let mut kept_dim_idx = Vec::with_capacity(x.numel());
    let mut out_strides_kept = vec![1usize; kept_axes.len()];
    let mut acc = 1usize;
    for k in (0..kept_axes.len()).rev() {
        out_strides_kept[k] = acc;
        acc *= x.shape[kept_axes[k]];
    }
    let out_len = acc;

    for flat in 0..x.numel() {
        let mut rem = flat;
        let mut o_idx = 0usize;
        let mut k_pos = 0usize;
        for ax in 0..rank {
            let coord = rem / src_strides[ax];
            rem %= src_strides[ax];
            if !reduce_set.contains(&ax) {
                o_idx += coord * out_strides_kept[k_pos];
                k_pos += 1;
            }
        }
        kept_dim_idx.push(o_idx);
    }

    let reduce_count: usize = reduce_axes.iter().map(|&ax| x.shape[ax]).product::<usize>().max(1);
    let data = if prod && !matches!(x.data.dtype(), DType::F32 | DType::F64) {
        let mut res = vec![1i64; out_len];
        for (flat, &v) in x.as_i64_vec().iter().enumerate() {
            res[kept_dim_idx[flat]] *= v;
        }
        HostData::I64(res)
    } else {
        let mut res = vec![if prod { 1.0_f32 } else { 0.0_f32 }; out_len];
        for (flat, &v) in x.to_f32_vec().iter().enumerate() {
            let slot = kept_dim_idx[flat];
            if prod {
                res[slot] *= v;
            } else {
                res[slot] += v;
            }
        }
        if !prod {
            let denom = reduce_count as f32;
            for v in &mut res {
                *v /= denom;
            }
        }
        HostData::F32(res)
    };

    Ok(HostTensor {
        shape: out_shape,
        data,
    })
}

// ── ONNX protobuf 파서 ────────────────────────────────────────────────────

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
            for ch in b.chunks_exact(4) {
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
                for ch in rb.chunks_exact(4) {
                    v.push(f32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]));
                }
                HostData::F32(v)
            }
            DType::F64 => {
                let mut v = Vec::with_capacity(rb.len() / 8);
                for ch in rb.chunks_exact(8) {
                    let mut a = [0u8; 8];
                    a.copy_from_slice(ch);
                    v.push(f64::from_le_bytes(a));
                }
                HostData::F64(v)
            }
            DType::I32 => {
                let mut v = Vec::with_capacity(rb.len() / 4);
                for ch in rb.chunks_exact(4) {
                    v.push(i32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]));
                }
                HostData::I32(v)
            }
            DType::I64 => {
                let mut v = Vec::with_capacity(rb.len() / 8);
                for ch in rb.chunks_exact(8) {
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

// ── MLX 실행기 ────────────────────────────────────────────────────────────

enum Val {
    None,
    Host(HostTensor),
    Mlx(MlxArray),
}

impl Val {
    fn as_shape_i32(&self) -> Result<Vec<i32>> {
        match self {
            Self::Host(h) => Ok(h.shape.iter().map(|&d| d as i32).collect()),
            Self::Mlx(m) => Ok(m.shape()),
            Self::None => Err(MlxError::Model("None 값에서 shape을 읽을 수 없습니다".into())),
        }
    }

    fn as_shape_usize(&self) -> Result<Vec<usize>> {
        Ok(self.as_shape_i32()?.into_iter().map(|d| d as usize).collect())
    }

    fn is_host(&self) -> bool {
        matches!(self, Self::Host(_))
    }

    fn as_host(&self) -> Result<&HostTensor> {
        match self {
            Self::Host(h) => Ok(h),
            _ => Err(MlxError::Model("예상한 Host 텐서가 아닙니다".into())),
        }
    }

    fn to_mlx(&self) -> Result<MlxArray> {
        match self {
            Self::Mlx(m) => Ok(m.clone()),
            Self::Host(h) => h.to_mlx(),
            Self::None => Err(MlxError::Model("None을 MLX 텐서로 바꿀 수 없습니다".into())),
        }
    }
}

fn attr_int(n: &OnnxNode, key: &str) -> Option<i64> {
    match n.attrs.get(key)? {
        AttrValue::Int(v) => Some(*v),
        _ => None,
    }
}

fn attr_float(n: &OnnxNode, key: &str) -> Option<f32> {
    match n.attrs.get(key)? {
        AttrValue::Float(v) => Some(*v),
        AttrValue::Int(v) => Some(*v as f32),
        _ => None,
    }
}

fn attr_ints<'a>(n: &'a OnnxNode, key: &str) -> Option<&'a [i64]> {
    match n.attrs.get(key)? {
        AttrValue::Ints(v) => Some(v.as_slice()),
        _ => None,
    }
}

fn get_in<'a>(vals: &'a HashMap<String, Val>, name: &str) -> Result<&'a Val> {
    if name.is_empty() {
        return Ok(&Val::None);
    }
    vals.get(name)
        .ok_or_else(|| MlxError::Model(format!("ONNX 그래프 값 누락: {name}")))
}

fn eval_node(n: &OnnxNode, ins: &[&Val], s: &Stream) -> Result<Val> {
    match n.op.as_str() {
        "Constant" => match n.attrs.get("value") {
            Some(AttrValue::Tensor(t)) => Ok(Val::Host(t.clone())),
            _ => Err(MlxError::Model("Constant 노드에 value 텐서가 없습니다".into())),
        },
        "Shape" => {
            let sh = ins[0].as_shape_i32()?;
            let i64s: Vec<i64> = sh.iter().map(|&d| i64::from(d)).collect();
            let n = i64s.len();
            Ok(Val::Host(HostTensor::from_i64(vec![n], i64s)?))
        }
        "Gather" => {
            let axis = attr_int(n, "axis").unwrap_or(0);
            if ins[0].is_host() && ins[1].is_host() {
                return Ok(Val::Host(ins[0].as_host()?.gather(ins[1].as_host()?, axis)?));
            }
            let x = ins[0].to_mlx()?;
            let idx_h = ins[1].as_host()?;
            let sh = x.shape();
            let norm_ax = normalize_axis(axis, sh.len())? as i32;
            let dim = i64::from(sh[norm_ax as usize]);
            let norm_idx: Vec<i32> = idx_h
                .as_i64_vec()
                .into_iter()
                .map(|v| (if v < 0 { dim + v } else { v }) as i32)
                .collect();
            let idx_shape: Vec<i32> = idx_h.shape.iter().map(|&d| d as i32).collect();
            let idx_arr = MlxArray::from_i32(&norm_idx, &idx_shape)?;
            Ok(Val::Mlx(take_axis(&x, &idx_arr, norm_ax, s)?))
        }
        "Unsqueeze" => {
            let axes_storage: Vec<i64>;
            let axes: &[i64] = if ins.len() > 1 && !matches!(ins[1], Val::None) {
                axes_storage = ins[1].as_host()?.as_i64_vec();
                &axes_storage
            } else {
                attr_ints(n, "axes").ok_or_else(|| MlxError::Model("Unsqueeze axes 누락".into()))?
            };
            let mut shape = ins[0].as_shape_usize()?;
            let out_rank = shape.len() + axes.len();
            let mut sorted: Vec<usize> = axes
                .iter()
                .map(|&a| normalize_axis(a, out_rank))
                .collect::<Result<_>>()?;
            sorted.sort_unstable();
            for ax in sorted {
                shape.insert(ax, 1);
            }
            match ins[0] {
                Val::Host(h) => Ok(Val::Host(HostTensor {
                    shape,
                    data: h.data.clone(),
                })),
                Val::Mlx(m) => {
                    let sh_i32: Vec<i32> = shape.iter().map(|&d| d as i32).collect();
                    Ok(Val::Mlx(reshape(m, &sh_i32, s)?))
                }
                Val::None => Err(MlxError::Model("Unsqueeze 입력 None".into())),
            }
        }
        "Squeeze" => {
            let shape = ins[0].as_shape_usize()?;
            let axes_storage: Vec<i64>;
            let norm_axes: Vec<usize> = if ins.len() > 1 && !matches!(ins[1], Val::None) {
                axes_storage = ins[1].as_host()?.as_i64_vec();
                axes_storage
                    .iter()
                    .map(|&a| normalize_axis(a, shape.len()))
                    .collect::<Result<_>>()?
            } else if let Some(ax) = attr_ints(n, "axes") {
                ax.iter()
                    .map(|&a| normalize_axis(a, shape.len()))
                    .collect::<Result<_>>()?
            } else {
                shape
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &d)| (d == 1).then_some(i))
                    .collect()
            };
            let drop: HashSet<usize> = norm_axes.iter().copied().collect();
            let new_shape: Vec<usize> = shape
                .iter()
                .enumerate()
                .filter_map(|(i, &d)| (!drop.contains(&i)).then_some(d))
                .collect();
            match ins[0] {
                Val::Host(h) => Ok(Val::Host(HostTensor {
                    shape: new_shape,
                    data: h.data.clone(),
                })),
                Val::Mlx(m) => {
                    let ax_i32: Vec<i32> = norm_axes.iter().map(|&a| a as i32).collect();
                    Ok(Val::Mlx(squeeze_axes(m, &ax_i32, s)?))
                }
                Val::None => Err(MlxError::Model("Squeeze 입력 None".into())),
            }
        }
        "Concat" => {
            let axis = attr_int(n, "axis").ok_or_else(|| MlxError::Model("Concat axis 누락".into()))?;
            if ins.iter().all(|v| v.is_host()) {
                let hosts: Vec<&HostTensor> =
                    ins.iter().map(|v| v.as_host()).collect::<Result<_>>()?;
                return Ok(Val::Host(host_concat(&hosts, axis)?));
            }
            let rank = ins[0].as_shape_usize()?.len();
            let norm_ax = normalize_axis(axis, rank)? as i32;
            let arrs: Vec<MlxArray> = ins.iter().map(|v| v.to_mlx()).collect::<Result<_>>()?;
            let refs: Vec<&MlxArray> = arrs.iter().collect();
            Ok(Val::Mlx(concatenate_axis(&refs, norm_ax, s)?))
        }
        "Reshape" => {
            let raw_shape = ins[1].as_host()?.as_i64_vec();
            match ins[0] {
                Val::Host(h) => Ok(Val::Host(h.reshape(&raw_shape)?)),
                Val::Mlx(m) => {
                    let in_sh: Vec<usize> = m.shape().into_iter().map(|d| d as usize).collect();
                    let out_sh = resolve_reshape(&in_sh, &raw_shape)?;
                    let sh_i32: Vec<i32> = out_sh.iter().map(|&d| d as i32).collect();
                    Ok(Val::Mlx(reshape(m, &sh_i32, s)?))
                }
                Val::None => Err(MlxError::Model("Reshape 입력 None".into())),
            }
        }
        "Transpose" => {
            let rank = ins[0].as_shape_usize()?.len();
            let perm_default: Vec<i64> = (0..rank as i64).rev().collect();
            let perm = attr_ints(n, "perm").unwrap_or(&perm_default);
            match ins[0] {
                Val::Host(h) => Ok(Val::Host(h.transpose(perm)?)),
                Val::Mlx(m) => {
                    let perm_i32: Vec<i32> = perm
                        .iter()
                        .map(|&p| normalize_axis(p, rank).map(|a| a as i32))
                        .collect::<Result<_>>()?;
                    Ok(Val::Mlx(transpose_axes(m, &perm_i32, s)?))
                }
                Val::None => Err(MlxError::Model("Transpose 입력 None".into())),
            }
        }
        "ConstantOfShape" => {
            let shape_i64 = ins[0].as_host()?.as_i64_vec();
            let shape: Vec<usize> = shape_i64
                .iter()
                .map(|&d| {
                    usize::try_from(d).map_err(|_| {
                        MlxError::Model(format!("ConstantOfShape 음수 차원: {shape_i64:?}"))
                    })
                })
                .collect::<Result<_>>()?;
            let n_el: usize = shape.iter().product();
            let data = match n.attrs.get("value") {
                Some(AttrValue::Tensor(t)) => match &t.data {
                    HostData::F32(v) => HostData::F32(vec![v[0]; n_el]),
                    HostData::F64(v) => HostData::F64(vec![v[0]; n_el]),
                    HostData::I32(v) => HostData::I32(vec![v[0]; n_el]),
                    HostData::I64(v) => HostData::I64(vec![v[0]; n_el]),
                    HostData::Bool(v) => HostData::Bool(vec![v[0]; n_el]),
                },
                _ => HostData::F32(vec![0.0_f32; n_el]),
            };
            Ok(Val::Host(HostTensor { shape, data }))
        }
        "Equal" => {
            if ins[0].is_host() && ins[1].is_host() {
                return Ok(Val::Host(host_equal(ins[0].as_host()?, ins[1].as_host()?)?));
            }
            Ok(Val::Mlx(equal(&ins[0].to_mlx()?, &ins[1].to_mlx()?, s)?))
        }
        "Where" => {
            if ins[0].is_host() && ins[1].is_host() && ins[2].is_host() {
                return Ok(Val::Host(host_where(
                    ins[0].as_host()?,
                    ins[1].as_host()?,
                    ins[2].as_host()?,
                )?));
            }
            Ok(Val::Mlx(where_op(
                &ins[0].to_mlx()?,
                &ins[1].to_mlx()?,
                &ins[2].to_mlx()?,
                s,
            )?))
        }
        "Expand" => {
            let target_raw = ins[1].as_host()?.as_i64_vec();
            match ins[0] {
                Val::Host(h) => Ok(Val::Host(h.expand(&target_raw)?)),
                Val::Mlx(m) => {
                    let cur: Vec<usize> = m.shape().into_iter().map(|d| d as usize).collect();
                    let target_u: Vec<usize> = target_raw
                        .iter()
                        .map(|&d| usize::try_from(d).map_err(|_| MlxError::Model("Expand 음수 차원".into())))
                        .collect::<Result<_>>()?;
                    let out = broadcast_shapes(&cur, &target_u)?;
                    let out_i32: Vec<i32> = out.iter().map(|&d| d as i32).collect();
                    Ok(Val::Mlx(broadcast_to(m, &out_i32, s)?))
                }
                Val::None => Err(MlxError::Model("Expand 입력 None".into())),
            }
        }
        "Slice" => {
            let starts = ins[1].as_host()?.as_i64_vec();
            let ends = ins[2].as_host()?.as_i64_vec();
            let axes = if ins.len() > 3 && !matches!(ins[3], Val::None) {
                Some(ins[3].as_host()?.as_i64_vec())
            } else {
                None
            };
            let steps = if ins.len() > 4 && !matches!(ins[4], Val::None) {
                Some(ins[4].as_host()?.as_i64_vec())
            } else {
                None
            };
            match ins[0] {
                Val::Host(h) => Ok(Val::Host(h.slice_op(
                    &starts,
                    &ends,
                    axes.as_deref(),
                    steps.as_deref(),
                )?)),
                Val::Mlx(m) => {
                    let sh: Vec<usize> = m.shape().into_iter().map(|d| d as usize).collect();
                    let specs =
                        resolve_slice_specs(&sh, &starts, &ends, axes.as_deref(), steps.as_deref())?;
                    let st: Vec<i32> = specs.iter().map(|x| x.start).collect();
                    let sp: Vec<i32> = specs.iter().map(|x| x.stop).collect();
                    let sr: Vec<i32> = specs.iter().map(|x| x.step).collect();
                    Ok(Val::Mlx(slice(m, &st, &sp, &sr, s)?))
                }
                Val::None => Err(MlxError::Model("Slice 입력 None".into())),
            }
        }
        "Cast" => {
            let to = DType::from_onnx(attr_int(n, "to").ok_or_else(|| MlxError::Model("Cast to 누락".into()))?)?;
            match ins[0] {
                Val::Host(h) => Ok(Val::Host(h.cast(to))),
                Val::Mlx(m) => Ok(Val::Mlx(m.astype(to.to_mlx(), s)?)),
                Val::None => Err(MlxError::Model("Cast 입력 None".into())),
            }
        }
        "Add" => binary_val(ins[0], ins[1], BinOp::Add, s),
        "Sub" => binary_val(ins[0], ins[1], BinOp::Sub, s),
        "Mul" => binary_val(ins[0], ins[1], BinOp::Mul, s),
        "Div" => binary_val(ins[0], ins[1], BinOp::Div, s),
        "Relu" => match ins[0] {
            Val::Host(h) => {
                let v: Vec<f32> = h.to_f32_vec().into_iter().map(|x| x.max(0.0)).collect();
                Ok(Val::Host(HostTensor::from_f32(h.shape.clone(), v)?))
            }
            Val::Mlx(m) => Ok(Val::Mlx(relu(m, s)?)),
            Val::None => Err(MlxError::Model("Relu 입력 None".into())),
        },
        "Sigmoid" => match ins[0] {
            Val::Host(h) => {
                let v: Vec<f32> = h
                    .to_f32_vec()
                    .into_iter()
                    .map(|x| 1.0 / (1.0 + (-x).exp()))
                    .collect();
                Ok(Val::Host(HostTensor::from_f32(h.shape.clone(), v)?))
            }
            Val::Mlx(m) => Ok(Val::Mlx(sigmoid(m, s)?)),
            Val::None => Err(MlxError::Model("Sigmoid 입력 None".into())),
        },
        "Sqrt" => match ins[0] {
            Val::Host(h) => {
                let v: Vec<f32> = h.to_f32_vec().into_iter().map(f32::sqrt).collect();
                Ok(Val::Host(HostTensor::from_f32(h.shape.clone(), v)?))
            }
            Val::Mlx(m) => Ok(Val::Mlx(sqrt(m, s)?)),
            Val::None => Err(MlxError::Model("Sqrt 입력 None".into())),
        },
        "ReduceMean" => reduce_val(n, ins, false, s),
        "ReduceProd" => reduce_val(n, ins, true, s),
        "Conv" => conv_val(n, ins, s),
        "BatchNormalization" => batchnorm_val(n, ins, s),
        "AveragePool" => avgpool_val(n, ins, s),
        other => Err(MlxError::Model(format!("unsupported ONNX op: {other}"))),
    }
}

fn binary_val(a: &Val, b: &Val, op: BinOp, s: &Stream) -> Result<Val> {
    if a.is_host() && b.is_host() {
        return Ok(Val::Host(host_binary(a.as_host()?, b.as_host()?, op)?));
    }
    let ma = a.to_mlx()?;
    let mb = b.to_mlx()?;
    let res = match op {
        BinOp::Add => add(&ma, &mb, s)?,
        BinOp::Sub => subtract(&ma, &mb, s)?,
        BinOp::Mul => multiply(&ma, &mb, s)?,
        BinOp::Div => divide(&ma, &mb, s)?,
    };
    Ok(Val::Mlx(res))
}

fn reduce_val(n: &OnnxNode, ins: &[&Val], prod: bool, s: &Stream) -> Result<Val> {
    let axes_storage: Vec<i64>;
    let axes: Option<&[i64]> = if ins.len() > 1 && !matches!(ins[1], Val::None) {
        axes_storage = ins[1].as_host()?.as_i64_vec();
        Some(&axes_storage)
    } else {
        attr_ints(n, "axes")
    };
    let keepdims = attr_int(n, "keepdims").unwrap_or(1) != 0;
    match ins[0] {
        Val::Host(h) => Ok(Val::Host(host_reduce(h, axes, keepdims, prod)?)),
        Val::Mlx(m) => {
            let rank = m.ndim();
            let ax_i32: Vec<i32> = match axes {
                Some(ax) if !ax.is_empty() => ax
                    .iter()
                    .map(|&a| normalize_axis(a, rank).map(|u| u as i32))
                    .collect::<Result<_>>()?,
                _ => (0..rank as i32).collect(),
            };
            let out = if prod {
                prod_axes(m, &ax_i32, keepdims, s)?
            } else {
                mean_axes(m, &ax_i32, keepdims, s)?
            };
            Ok(Val::Mlx(out))
        }
        Val::None => Err(MlxError::Model("Reduce 입력 None".into())),
    }
}

fn conv_val(n: &OnnxNode, ins: &[&Val], s: &Stream) -> Result<Val> {
    let kshape = attr_ints(n, "kernel_shape")
        .ok_or_else(|| MlxError::Model("Conv kernel_shape 누락".into()))?;
    let k = kshape.len();
    if k != 1 && k != 2 {
        return Err(MlxError::Model(format!("Conv 차원 {k} 미지원")));
    }
    let default_pads = vec![0i64; 2 * k];
    let pads = attr_ints(n, "pads").unwrap_or(&default_pads);
    if pads.len() != 2 * k || pads[..k] != pads[k..] || attr_int(n, "group").unwrap_or(1) != 1 {
        return Err(MlxError::Model(
            "Conv with asymmetric pads or group != 1 is not supported".into(),
        ));
    }
    let default_unit = vec![1i64; k];
    let strides = attr_ints(n, "strides").unwrap_or(&default_unit);
    let dil = attr_ints(n, "dilations").unwrap_or(&default_unit);

    let x = ins[0].to_mlx()?;
    let w = ins[1].to_mlx()?;
    let y = if k == 1 {
        let xt = transpose_axes(&x, &[0, 2, 1], s)?;
        let wt = transpose_axes(&w, &[0, 2, 1], s)?;
        let conv_out = conv1d(
            &xt,
            &wt,
            strides[0] as i32,
            pads[0] as i32,
            dil[0] as i32,
            1,
            s,
        )?;
        transpose_axes(&conv_out, &[0, 2, 1], s)?
    } else {
        let xt = transpose_axes(&x, &[0, 2, 3, 1], s)?;
        let wt = transpose_axes(&w, &[0, 2, 3, 1], s)?;
        let conv_out = conv2d(
            &xt,
            &wt,
            (strides[0] as i32, strides[1] as i32),
            (pads[0] as i32, pads[1] as i32),
            (dil[0] as i32, dil[1] as i32),
            1,
            s,
        )?;
        transpose_axes(&conv_out, &[0, 3, 1, 2], s)?
    };
    if ins.len() > 2 && !matches!(ins[2], Val::None) {
        let b = ins[2].to_mlx()?;
        let mut b_shape = vec![1i32; 2 + k];
        b_shape[1] = -1;
        let br = reshape(&b, &b_shape, s)?;
        Ok(Val::Mlx(add(&y, &br, s)?))
    } else {
        Ok(Val::Mlx(y))
    }
}

fn batchnorm_val(n: &OnnxNode, ins: &[&Val], s: &Stream) -> Result<Val> {
    let x = ins[0].to_mlx()?;
    let ndim = x.ndim();
    let mut b_shape = vec![1i32; ndim];
    b_shape[1] = -1;
    let scale = reshape(&ins[1].to_mlx()?, &b_shape, s)?;
    let bias = reshape(&ins[2].to_mlx()?, &b_shape, s)?;
    let mean = reshape(&ins[3].to_mlx()?, &b_shape, s)?;
    let var = reshape(&ins[4].to_mlx()?, &b_shape, s)?;
    let eps = MlxArray::scalar_f32(attr_float(n, "epsilon").unwrap_or(1e-5))?;

    let centered = subtract(&x, &mean, s)?;
    let inv_std = rsqrt(&add(&var, &eps, s)?, s)?;
    let normed = multiply(&multiply(&centered, &inv_std, s)?, &scale, s)?;
    Ok(Val::Mlx(add(&normed, &bias, s)?))
}

fn avgpool_val(n: &OnnxNode, ins: &[&Val], s: &Stream) -> Result<Val> {
    let kshape = attr_ints(n, "kernel_shape")
        .ok_or_else(|| MlxError::Model("AveragePool kernel_shape 누락".into()))?;
    let strides = attr_ints(n, "strides").unwrap_or(kshape);
    let pads = attr_ints(n, "pads").unwrap_or(&[]);
    let x = ins[0].to_mlx()?;
    let sh = x.shape();
    if kshape.len() != 1 || pads.iter().any(|&p| p != 0) || sh.len() != 3 {
        return Err(MlxError::Model(
            "AveragePool supports 1-D without pads only".into(),
        ));
    }
    let k = kshape[0];
    let st = strides[0];
    let length = i64::from(sh[2]);
    let mut count = if attr_int(n, "ceil_mode").unwrap_or(0) != 0 {
        -(-(length - k)).div_euclid(st) + 1
    } else {
        (length - k).div_euclid(st) + 1
    };
    if attr_int(n, "ceil_mode").unwrap_or(0) != 0 && (count - 1) * st >= length {
        count -= 1;
    }
    if count < 1 {
        return Err(MlxError::Model(
            "AveragePool input is shorter than the window".into(),
        ));
    }
    let (batch, channels) = (sh[0], sh[1]);
    let mut pooled = Vec::with_capacity(count as usize);
    for i in 0..count {
        let start = (i * st) as i32;
        let stop = (i * st + k).min(length) as i32;
        let win = slice(&x, &[0, 0, start], &[batch, channels, stop], &[1, 1, 1], s)?;
        pooled.push(mean_axis(&win, 2, false, s)?);
    }
    let refs: Vec<&MlxArray> = pooled.iter().collect();
    Ok(Val::Mlx(stack_axis(&refs, 2, s)?))
}

pub fn run_graph(
    g: &OnnxGraph,
    preloaded_mlx: Option<&HashMap<String, MlxArray>>,
    feeds: &HashMap<&str, HostTensor>,
    s: &Stream,
) -> Result<Vec<HostTensor>> {
    let mut vals: HashMap<String, Val> = HashMap::with_capacity(g.weights.len() + g.nodes.len());
    for (k, w) in &g.weights {
        if let Some(m) = preloaded_mlx.and_then(|pm| pm.get(k)) {
            vals.insert(k.clone(), Val::Mlx(m.clone()));
        } else {
            vals.insert(k.clone(), Val::Host(w.clone()));
        }
    }
    for (&k, t) in feeds {
        vals.insert(k.to_string(), Val::Mlx(t.to_mlx()?));
    }
    for n in &g.nodes {
        let out_val = {
            let mut in_refs = Vec::with_capacity(n.inputs.len());
            for name in &n.inputs {
                in_refs.push(get_in(&vals, name)?);
            }
            eval_node(n, &in_refs, s)?
        };
        if let Some(out_name) = n.outputs.first() {
            vals.insert(out_name.clone(), out_val);
        }
    }

    let mut out = Vec::with_capacity(g.outputs.len());
    for name in &g.outputs {
        match get_in(&vals, name)? {
            Val::Host(h) => out.push(h.clone()),
            Val::Mlx(m) => {
                let shape: Vec<usize> = m.shape().into_iter().map(|d| d as usize).collect();
                let data = m.to_vec_f32(s)?;
                out.push(HostTensor::from_f32(shape, data)?);
            }
            Val::None => return Err(MlxError::Model("그래프 출력이 비어 있습니다".into())),
        }
    }
    Ok(out)
}

// ── CAM++ VoiceEmbedder (ONNX-on-MLX) ─────────────────────────────────────

struct CamppInner {
    stream: Stream,
    graph: OnnxGraph,
    mlx_weights: HashMap<String, MlxArray>,
    input_name: String,
}

pub struct CamppMlxEmbedder {
    inner: Mutex<CamppInner>,
}

impl CamppMlxEmbedder {
    pub fn load(model_path: &Path) -> Result<Self> {
        let graph = load_onnx(model_path)?;
        let meta = &graph.meta;
        if meta.get("feature_normalize_type").map(String::as_str) != Some("global-mean")
            || meta.get("normalize_samples").map(String::as_str).unwrap_or("1") != "1"
            || meta
                .get("sample_rate")
                .map(String::as_str)
                .unwrap_or("16000")
                .parse::<usize>()
                .ok()
                != Some(FBANK_SR)
            || graph.inputs.len() != 1
        {
            return Err(MlxError::Model(format!(
                "unsupported CAM++ metadata/inputs (meta={meta:?}, inputs={:?})",
                graph.inputs
            )));
        }

        let stream = Stream::default_gpu()?;
        let mut mlx_weights = HashMap::new();
        for (name, tensor) in &graph.weights {
            if matches!(tensor.data.dtype(), DType::F32 | DType::F64) {
                mlx_weights.insert(name.clone(), tensor.to_mlx()?);
            }
        }
        let input_name = graph.inputs[0].clone();
        Ok(Self {
            inner: Mutex::new(CamppInner {
                stream,
                graph,
                mlx_weights,
                input_name,
            }),
        })
    }

    pub fn load_from_models_dir(
        models_dir: &Path,
    ) -> std::result::Result<Option<Self>, VoiceError> {
        let Some(path) = verify_model_file(models_dir)? else {
            return Ok(None);
        };
        Self::load(&path)
            .map(Some)
            .map_err(|e| match e {
                MlxError::Model(msg) => VoiceError::InvalidModel(path, msg),
                other => VoiceError::EmbedFailed(other.to_string()),
            })
    }
}

impl VoiceEmbedder for CamppMlxEmbedder {
    fn embed(&self, pcm: &[f32]) -> std::result::Result<Vec<f32>, VoiceError> {
        let (n_frames, feats) = kaldi_fbank(pcm);
        if n_frames == 0 {
            return Err(VoiceError::ClipTooShort);
        }
        let guard = self
            .inner
            .lock()
            .map_err(|_| VoiceError::EmbedFailed("CAM++ MLX mutex poisoned".into()))?;
        let input = HostTensor::from_f32(vec![1, n_frames, NUM_MEL_BINS], feats)
            .map_err(|e| VoiceError::EmbedFailed(e.to_string()))?;
        let mut feeds = HashMap::new();
        feeds.insert(guard.input_name.as_str(), input);
        let outs = run_graph(&guard.graph, Some(&guard.mlx_weights), &feeds, &guard.stream)
            .map_err(|e| VoiceError::EmbedFailed(e.to_string()))?;
        let first = outs
            .into_iter()
            .next()
            .ok_or_else(|| VoiceError::EmbedFailed("CAM++ 출력 텐서가 없습니다".into()))?;
        Ok(unit_vec(&first.to_f32_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vint(mut n: u64) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let b = (n & 0x7f) as u8;
            n >>= 7;
            if n != 0 {
                out.push(b | 0x80);
            } else {
                out.push(b);
                return out;
            }
        }
    }

    fn f_bytes(num: u32, data: &[u8]) -> Vec<u8> {
        let mut out = vint(u64::from((num << 3) | 2));
        out.extend(vint(data.len() as u64));
        out.extend_from_slice(data);
        out
    }

    fn f_int(num: u32, v: i64) -> Vec<u8> {
        let mut out = vint(u64::from(num << 3));
        out.extend(vint(v as u64));
        out
    }

    fn f_float(num: u32, v: f32) -> Vec<u8> {
        let mut out = vint(u64::from((num << 3) | 5));
        out.extend_from_slice(&v.to_le_bytes());
        out
    }

    fn pb_tensor_f32(name: &str, shape: &[i64], data: &[f32]) -> Vec<u8> {
        let mut out = Vec::new();
        for &d in shape {
            out.extend(f_int(1, d));
        }
        out.extend(f_int(2, 1));
        out.extend(f_bytes(8, name.as_bytes()));
        let mut raw = Vec::with_capacity(data.len() * 4);
        for &x in data {
            raw.extend_from_slice(&x.to_le_bytes());
        }
        out.extend(f_bytes(9, &raw));
        out
    }

    fn pb_tensor_i64(name: &str, shape: &[i64], data: &[i64]) -> Vec<u8> {
        let mut out = Vec::new();
        for &d in shape {
            out.extend(f_int(1, d));
        }
        out.extend(f_int(2, 7));
        out.extend(f_bytes(8, name.as_bytes()));
        let mut raw = Vec::with_capacity(data.len() * 8);
        for &x in data {
            raw.extend_from_slice(&x.to_le_bytes());
        }
        out.extend(f_bytes(9, &raw));
        out
    }

    fn pb_attr_ints(name: &str, xs: &[i64]) -> Vec<u8> {
        let mut out = f_bytes(1, name.as_bytes());
        for &x in xs {
            out.extend(f_int(8, x));
        }
        out.extend(f_int(20, 7));
        out
    }

    fn pb_attr_int(name: &str, x: i64) -> Vec<u8> {
        let mut out = f_bytes(1, name.as_bytes());
        out.extend(f_int(3, x));
        out.extend(f_int(20, 2));
        out
    }

    fn pb_attr_float(name: &str, x: f32) -> Vec<u8> {
        let mut out = f_bytes(1, name.as_bytes());
        out.extend(f_float(2, x));
        out.extend(f_int(20, 1));
        out
    }

    fn pb_node(op: &str, ins: &[&str], outs: &[&str], attrs: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        for i in ins {
            out.extend(f_bytes(1, i.as_bytes()));
        }
        for o in outs {
            out.extend(f_bytes(2, o.as_bytes()));
        }
        out.extend(f_bytes(4, op.as_bytes()));
        for a in attrs {
            out.extend(f_bytes(5, a));
        }
        out
    }

    fn pb_model(
        nodes: &[Vec<u8>],
        f32_weights: &[(&str, &[i64], &[f32])],
        i64_weights: &[(&str, &[i64], &[i64])],
        meta: &[(&str, &str)],
    ) -> Vec<u8> {
        let mut g = Vec::new();
        for n in nodes {
            g.extend(f_bytes(1, n));
        }
        for &(k, sh, d) in f32_weights {
            g.extend(f_bytes(5, &pb_tensor_f32(k, sh, d)));
        }
        for &(k, sh, d) in i64_weights {
            g.extend(f_bytes(5, &pb_tensor_i64(k, sh, d)));
        }
        g.extend(f_bytes(11, &f_bytes(1, b"x")));
        g.extend(f_bytes(12, &f_bytes(1, b"y")));

        let mut m = f_bytes(7, &g);
        for &(k, v) in meta {
            let mut kv = f_bytes(1, k.as_bytes());
            kv.extend(f_bytes(2, v.as_bytes()));
            m.extend(f_bytes(14, &kv));
        }
        m
    }

    #[test]
    fn refuses_unknown_op_before_running() {
        let bytes = pb_model(&[pb_node("LSTM", &["x"], &["y"], &[])], &[], &[], &[]);
        let err = parse_onnx_bytes(&bytes).unwrap_err();
        assert!(err.to_string().contains("LSTM"), "got: {err}");
    }

    #[test]
    fn host_shape_ops_and_negative_reshape_work() {
        let bytes = pb_model(
            &[
                pb_node("Shape", &["x"], &["s"], &[]),
                pb_node("Reshape", &["x", "shape"], &["y"], &[]),
            ],
            &[],
            &[("shape", &[2], &[0, -1])],
            &[("sample_rate", "16000")],
        );
        let g = parse_onnx_bytes(&bytes).unwrap();
        assert_eq!(g.inputs, vec!["x"]);
        assert_eq!(g.outputs, vec!["y"]);
        assert_eq!(g.meta.get("sample_rate").map(String::as_str), Some("16000"));

        let x = HostTensor::from_f32(vec![2, 3, 4], vec![1.0; 24]).unwrap();
        assert_eq!(x.reshape(&[0, -1]).unwrap().shape, vec![2, 12]);
        let sh = HostTensor::from_i64(vec![3], vec![2, 3, 4]).unwrap();
        let g0 = sh.gather(&HostTensor::from_i64(vec![], vec![-1]).unwrap(), 0).unwrap();
        assert_eq!(g0.shape, Vec::<usize>::new());
        assert_eq!(g0.as_i64_vec(), vec![4]);
    }

    #[test]
    fn small_conv_bn_relu_avgpool_matches_cpu_reference() {
        if !crate::mlx::is_available() {
            return;
        }
        // Deterministic weights matching test_onnx_mlx.py::test_small_graph_matches_numpy structure
        let mut w = vec![0.0_f32; 3 * 4 * 3];
        for (i, val) in w.iter_mut().enumerate() {
            *val = ((i as f32 * 0.37).sin()) * 0.5;
        }
        let b = [0.1_f32, -0.2, 0.3];
        let scale = [1.0_f32, 2.0, 0.5];
        let bias = [0.1_f32, -0.2, 0.3];
        let mean = [0.2_f32, -0.1, 0.0];
        let var = [1.0_f32, 4.0, 0.25];

        let nodes = vec![
            pb_node(
                "Conv",
                &["x", "w", "b"],
                &["c"],
                &[
                    pb_attr_ints("kernel_shape", &[3]),
                    pb_attr_ints("pads", &[1, 1]),
                    pb_attr_ints("strides", &[1]),
                    pb_attr_ints("dilations", &[1]),
                    pb_attr_int("group", 1),
                ],
            ),
            pb_node(
                "BatchNormalization",
                &["c", "scale", "bias", "mean", "var"],
                &["n"],
                &[pb_attr_float("epsilon", 1e-5)],
            ),
            pb_node("Relu", &["n"], &["r"], &[]),
            pb_node(
                "AveragePool",
                &["r"],
                &["p"],
                &[
                    pb_attr_ints("kernel_shape", &[4]),
                    pb_attr_ints("strides", &[4]),
                    pb_attr_int("ceil_mode", 1),
                    pb_attr_ints("pads", &[0, 0]),
                ],
            ),
            pb_node(
                "ReduceMean",
                &["p"],
                &["y"],
                &[pb_attr_ints("axes", &[-1]), pb_attr_int("keepdims", 0)],
            ),
        ];
        let bytes = pb_model(
            &nodes,
            &[
                ("w", &[3, 4, 3], &w),
                ("b", &[3], &b),
                ("scale", &[3], &scale),
                ("bias", &[3], &bias),
                ("mean", &[3], &mean),
                ("var", &[3], &var),
            ],
            &[],
            &[],
        );
        let g = parse_onnx_bytes(&bytes).unwrap();
        let mut x = vec![0.0_f32; 4 * 10];
        for (i, v) in x.iter_mut().enumerate() {
            *v = (i as f32 * 0.23).cos();
        }
        let xt = HostTensor::from_f32(vec![1, 4, 10], x.clone()).unwrap();
        let mut feeds = HashMap::new();
        feeds.insert("x", xt);
        let stream = Stream::default_gpu().unwrap();
        let got = run_graph(&g, None, &feeds, &stream).unwrap()[0].to_f32_vec();

        // CPU reference with explicit last-short-window AveragePool divisor (= 2)
        let mut r = vec![0.0_f32; 3 * 10];
        for o in 0..3 {
            for t in 0..10 {
                let mut acc = b[o];
                for c in 0..4 {
                    for k in 0..3 {
                        let ti = t as isize + k as isize - 1;
                        if (0..10).contains(&ti) {
                            acc += w[(o * 4 + c) * 3 + k] * x[c * 10 + ti as usize];
                        }
                    }
                }
                let bn = (acc - mean[o]) / (var[o] + 1e-5_f32).sqrt() * scale[o] + bias[o];
                r[o * 10 + t] = bn.max(0.0);
            }
        }
        for o in 0..3 {
            let p0: f32 = r[o * 10..o * 10 + 4].iter().sum::<f32>() / 4.0;
            let p1: f32 = r[o * 10 + 4..o * 10 + 8].iter().sum::<f32>() / 4.0;
            let p2: f32 = r[o * 10 + 8..o * 10 + 10].iter().sum::<f32>() / 2.0;
            let want = (p0 + p1 + p2) / 3.0;
            assert!((got[o] - want).abs() < 1e-5, "channel {o}: got={} want={want}", got[o]);
        }
    }
}
