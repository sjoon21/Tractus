//! 최소 ONNX protobuf 로더 및 `mlx-c` 26-op 실행기.
//!
//! macOS에서 `onnxruntime` 동적 라이브러리 없이 `3D-Speaker CAM++` 화자 임베딩 ONNX 그래프를 실행한다.
//! 모양(Shape·Gather·Concat·Slice·Equal·Where…) 연산은 CPU(`HostTensor`)에서 계산하고,
//! 실수 텐서(`Conv`·`BatchNormalization`·`AveragePool` 등)는 `mlx-c`로 실행한다.

mod campp;
mod host_tensor;
mod proto;
mod runner;

pub use campp::CamppMlxEmbedder;
pub use host_tensor::{DType, HostData, HostTensor};
pub use proto::{load_onnx, parse_onnx_bytes, AttrValue, OnnxGraph, OnnxNode};
pub use runner::run_graph;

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


#[cfg(test)]
mod tests {
    use super::*;
    use crate::mlx::Stream;
    use std::collections::HashMap;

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
        let mut r = [0.0_f32; 3 * 10];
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
