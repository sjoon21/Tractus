//! ONNX 그래프 26-op `mlx-c` 실행기 (`run_graph`).

use super::host_tensor::{
    broadcast_shapes, host_binary, host_concat, host_equal, host_reduce, host_where, normalize_axis, resolve_reshape,
    resolve_slice_specs, BinOp, DType, HostData, HostTensor,
};
use super::proto::{AttrValue, OnnxGraph, OnnxNode};
use crate::error::{MlxError, Result};
use crate::mlx::{
    add, broadcast_to, concatenate_axis, conv1d, conv2d, divide, equal, mean_axes, mean_axis,
    multiply, prod_axes, relu, reshape, rsqrt, sigmoid, slice, sqrt, squeeze_axes, stack_axis,
    subtract, take_axis, transpose_axes, where_op, MlxArray, Stream,
};
use std::collections::{HashMap, HashSet};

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

