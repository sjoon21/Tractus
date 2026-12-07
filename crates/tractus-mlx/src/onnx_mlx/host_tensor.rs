//! CPU 모양·정수 텐서 연산(`HostTensor`, numpy 역할).

use crate::error::{MlxError, Result};
use crate::mlx::{MlxArray, MlxDtype, Stream};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DType {
    F32,
    F64,
    I32,
    I64,
    Bool,
}

impl DType {
    pub(super) fn from_onnx(code: i64) -> Result<Self> {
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

    pub(super) fn to_mlx(self) -> MlxDtype {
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
    pub(super) fn len(&self) -> usize {
        match self {
            Self::F32(v) => v.len(),
            Self::F64(v) => v.len(),
            Self::I32(v) => v.len(),
            Self::I64(v) => v.len(),
            Self::Bool(v) => v.len(),
        }
    }

    pub(super) fn dtype(&self) -> DType {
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

    pub(super) fn numel(&self) -> usize {
        self.data.len()
    }

    pub(super) fn as_i64_vec(&self) -> Vec<i64> {
        match &self.data {
            HostData::I64(v) => v.clone(),
            HostData::I32(v) => v.iter().map(|&x| i64::from(x)).collect(),
            HostData::F32(v) => v.iter().map(|&x| x as i64).collect(),
            HostData::F64(v) => v.iter().map(|&x| x as i64).collect(),
            HostData::Bool(v) => v.iter().map(|&x| i64::from(x)).collect(),
        }
    }

    pub(super) fn as_f64_vec(&self) -> Vec<f64> {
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

    pub(super) fn to_mlx(&self) -> Result<MlxArray> {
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

    pub(super) fn cast(&self, to: DType) -> Self {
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

    pub(super) fn reshape(&self, raw_shape: &[i64]) -> Result<Self> {
        let target = resolve_reshape(&self.shape, raw_shape)?;
        Ok(Self {
            shape: target,
            data: self.data.clone(),
        })
    }

    pub(super) fn transpose(&self, perm: &[i64]) -> Result<Self> {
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

    pub(super) fn expand(&self, target_raw: &[i64]) -> Result<Self> {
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

    pub(super) fn gather(&self, idx: &HostTensor, axis_raw: i64) -> Result<Self> {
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

    pub(super) fn slice_op(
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

pub(super) fn normalize_axis(axis: i64, rank: usize) -> Result<usize> {
    let r = rank as i64;
    let a = if axis < 0 { r + axis } else { axis };
    if a < 0 || a >= r {
        return Err(MlxError::Model(format!("축 {axis} 범위 초과 (rank={rank})")));
    }
    Ok(a as usize)
}

pub(super) fn broadcast_shapes(a: &[usize], b: &[usize]) -> Result<Vec<usize>> {
    let rank = a.len().max(b.len());
    let mut out = vec![1usize; rank];
    for (i, slot) in out.iter_mut().enumerate() {
        let da = a
            .len()
            .checked_sub(rank - i)
            .map_or(1, |idx| a[idx]);
        let db = b
            .len()
            .checked_sub(rank - i)
            .map_or(1, |idx| b[idx]);
        *slot = if da == db {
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
        for (ax, &stride) in out_strides.iter().enumerate() {
            let coord = rem.checked_div(stride).unwrap_or(0);
            rem %= stride.max(1);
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

pub(super) fn resolve_reshape(in_shape: &[usize], raw_shape: &[i64]) -> Result<Vec<usize>> {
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
        if known_prod == 0 || !total.is_multiple_of(known_prod) {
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

pub(super) struct AxisSlice {
    pub(super) start: i32,
    pub(super) stop: i32,
    pub(super) step: i32,
    out_len: usize,
}

pub(super) fn resolve_slice_specs(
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
pub(super) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
}

pub(super) fn host_binary(a: &HostTensor, b: &HostTensor, op: BinOp) -> Result<HostTensor> {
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

pub(super) fn host_equal(a: &HostTensor, b: &HostTensor) -> Result<HostTensor> {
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

pub(super) fn host_where(cond: &HostTensor, a: &HostTensor, b: &HostTensor) -> Result<HostTensor> {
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

pub(super) fn host_concat(xs: &[&HostTensor], axis_raw: i64) -> Result<HostTensor> {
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

pub(super) fn host_reduce(x: &HostTensor, axes_raw: Option<&[i64]>, keepdims: bool, prod: bool) -> Result<HostTensor> {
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
        for (ax, &stride) in src_strides.iter().enumerate() {
            let coord = rem / stride;
            rem %= stride;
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

