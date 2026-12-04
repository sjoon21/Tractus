//! Silero VAD v6 MLX 추론 (`mlx_audio.vad.models.silero_vad` · `src/tractus/vad.py` 1:1 이식).
//!
//! `silero-vad-v6/model.safetensors`의 `vad_16k.*` 가중치 14개를 `dlopen` `mlx-c`로 실행하고,
//! 발화 구간 추출·청크 병합은 `tractus_core::vad::{timestamps, merge}`를 재사용한다.

use crate::error::{MlxError, Result};
use crate::mlx::{
    self, add, addmm, conv1d, expand_dims_axes, load_safetensors, mean_axes, multiply, relu,
    reshape, sigmoid, split, sqrt, squeeze_axes, stack_axis, tanh, transpose_axes, MlxArray,
    Stream,
};
use std::collections::HashMap;
use std::path::Path;
pub use tractus_core::vad::{
    merge, timestamps, CHUNK as WINDOW_SAMPLES, CONTEXT as CONTEXT_SAMPLES, MAX_CHUNK_S,
    MIN_SILENCE_MS, MIN_SPEECH_MS, PAD_MS, SR as SAMPLE_RATE, THRESHOLD,
};

pub const MODEL_DIR: &str = "silero-vad-v6";
pub const REFLECT_PAD: usize = 64;
const STFT_CUTOFF: i32 = 129;

/// 우측 반사 패딩 (`_reflect_pad_right(x, 64)` 1:1).
/// `input.len() > pad`일 때 끝에서 2번째 표본부터 역순으로 `pad`개를 뒤에 붙인다.
pub fn reflect_pad_right(input: &[f32], pad: usize) -> Result<Vec<f32>> {
    if pad == 0 {
        return Ok(input.to_vec());
    }
    let n = input.len();
    if n <= pad {
        return Err(MlxError::Model(format!(
            "Silero VAD reflect padding({pad})에는 {pad}개보다 많은 표본이 필요합니다 (got {n})"
        )));
    }
    let mut out = Vec::with_capacity(n + pad);
    out.extend_from_slice(input);
    for i in 0..pad {
        out.push(input[n - 2 - i]);
    }
    Ok(out)
}

struct Conv1d {
    weight: MlxArray,
    bias: MlxArray,
    stride: i32,
    padding: i32,
}

impl Conv1d {
    fn take(
        weights: &mut HashMap<String, MlxArray>,
        prefix: &str,
        stride: i32,
        padding: i32,
    ) -> Result<Self> {
        let weight = weights
            .remove(&format!("{prefix}.weight"))
            .ok_or_else(|| MlxError::Model(format!("Silero VAD 가중치 누락: {prefix}.weight")))?;
        let bias = weights
            .remove(&format!("{prefix}.bias"))
            .ok_or_else(|| MlxError::Model(format!("Silero VAD 가중치 누락: {prefix}.bias")))?;
        Ok(Self {
            weight,
            bias,
            stride,
            padding,
        })
    }

    fn forward(&self, x: &MlxArray, s: &Stream) -> Result<MlxArray> {
        let y = conv1d(x, &self.weight, self.stride, self.padding, 1, 1, s)?;
        add(&y, &self.bias, s)
    }
}

struct LstmLayer {
    wx_t: MlxArray,
    wh_t: MlxArray,
    bias: MlxArray,
}

impl LstmLayer {
    fn take(weights: &mut HashMap<String, MlxArray>, prefix: &str, s: &Stream) -> Result<Self> {
        let wx = weights
            .remove(&format!("{prefix}.Wx"))
            .ok_or_else(|| MlxError::Model(format!("Silero VAD 가중치 누락: {prefix}.Wx")))?;
        let wh = weights
            .remove(&format!("{prefix}.Wh"))
            .ok_or_else(|| MlxError::Model(format!("Silero VAD 가중치 누락: {prefix}.Wh")))?;
        let bias = weights
            .remove(&format!("{prefix}.bias"))
            .ok_or_else(|| MlxError::Model(format!("Silero VAD 가중치 누락: {prefix}.bias")))?;
        let wx_t = transpose_axes(&wx, &[1, 0], s)?;
        let wh_t = transpose_axes(&wh, &[1, 0], s)?;
        MlxArray::eval_many(&[&wx_t, &wh_t])?;
        Ok(Self { wx_t, wh_t, bias })
    }

    fn forward(
        &self,
        x: &MlxArray,
        hidden: Option<&MlxArray>,
        cell: Option<&MlxArray>,
        s: &Stream,
    ) -> Result<(MlxArray, MlxArray, MlxArray)> {
        let proj = addmm(&self.bias, x, &self.wx_t, 1.0, 1.0, s)?;
        let shape = proj.shape();
        if shape.len() != 3 {
            return Err(MlxError::Runtime(format!(
                "Silero VAD LSTM 입력 차원 오류: {:?}",
                shape
            )));
        }
        let (batch, seq_len, feat) = (shape[0], shape[1], shape[2]);

        let mut h_opt = hidden.cloned();
        let mut c_opt = cell.cloned();
        let mut h_seq = Vec::with_capacity(seq_len as usize);

        for t in 0..seq_len {
            let mut ifgo = if seq_len == 1 {
                reshape(&proj, &[batch, feat], s)?
            } else {
                let sliced = mlx::slice(&proj, &[0, t, 0], &[batch, t + 1, feat], &[1, 1, 1], s)?;
                squeeze_axes(&sliced, &[1], s)?
            };
            if let Some(ref h_prev) = h_opt {
                ifgo = addmm(&ifgo, h_prev, &self.wh_t, 1.0, 1.0, s)?;
            }
            let gates = split(&ifgo, 4, -1, s)?;
            let i = sigmoid(&gates[0], s)?;
            let f = sigmoid(&gates[1], s)?;
            let g = tanh(&gates[2], s)?;
            let o = sigmoid(&gates[3], s)?;

            let ig = multiply(&i, &g, s)?;
            let c_new = match c_opt {
                Some(ref c_prev) => {
                    let fc = multiply(&f, c_prev, s)?;
                    add(&fc, &ig, s)?
                }
                None => ig,
            };
            let h_new = multiply(&o, &tanh(&c_new, s)?, s)?;
            h_seq.push(h_new.clone());
            h_opt = Some(h_new);
            c_opt = Some(c_new);
        }

        let hidden_out = h_opt.ok_or_else(|| MlxError::Runtime("Silero VAD LSTM seq_len == 0".into()))?;
        let cell_out = c_opt.ok_or_else(|| MlxError::Runtime("Silero VAD LSTM seq_len == 0".into()))?;
        let hidden_seq = if h_seq.len() == 1 {
            expand_dims_axes(&h_seq[0], &[1], s)?
        } else {
            let refs: Vec<&MlxArray> = h_seq.iter().collect();
            stack_axis(&refs, 1, s)?
        };
        Ok((hidden_seq, hidden_out, cell_out))
    }
}

pub struct SileroVadMlx {
    stream: Stream,
    stft_weight: MlxArray,
    conv1: Conv1d,
    conv2: Conv1d,
    conv3: Conv1d,
    conv4: Conv1d,
    lstm: LstmLayer,
    final_conv: Conv1d,
    context: [f32; CONTEXT_SAMPLES],
    h: Option<MlxArray>,
    c: Option<MlxArray>,
}

impl SileroVadMlx {
    pub fn load(model_dir: &Path) -> Result<Self> {
        let weights_path = model_dir.join("model.safetensors");
        if !weights_path.is_file() {
            return Err(MlxError::Model(format!(
                "Silero VAD 모델 파일 없음: {}",
                weights_path.display()
            )));
        }
        let cpu = Stream::default_cpu()?;
        let stream = Stream::default_gpu()?;
        let mut weights = load_safetensors(&weights_path, &cpu)?;

        let stft_weight = weights
            .remove("vad_16k.stft_conv.weight")
            .ok_or_else(|| MlxError::Model("Silero VAD 가중치 누락: vad_16k.stft_conv.weight".into()))?;
        let conv1 = Conv1d::take(&mut weights, "vad_16k.conv1", 1, 1)?;
        let conv2 = Conv1d::take(&mut weights, "vad_16k.conv2", 2, 1)?;
        let conv3 = Conv1d::take(&mut weights, "vad_16k.conv3", 2, 1)?;
        let conv4 = Conv1d::take(&mut weights, "vad_16k.conv4", 1, 1)?;
        let lstm = LstmLayer::take(&mut weights, "vad_16k.lstm", &stream)?;
        let final_conv = Conv1d::take(&mut weights, "vad_16k.final_conv", 1, 0)?;

        Ok(Self {
            stream,
            stft_weight,
            conv1,
            conv2,
            conv3,
            conv4,
            lstm,
            final_conv,
            context: [0.0_f32; CONTEXT_SAMPLES],
            h: None,
            c: None,
        })
    }

    pub fn reset(&mut self) {
        self.context = [0.0_f32; CONTEXT_SAMPLES];
        self.h = None;
        self.c = None;
    }

    pub fn prob_window(&mut self, chunk_512: &[f32]) -> Result<f32> {
        if chunk_512.len() != WINDOW_SAMPLES {
            return Err(MlxError::Model(format!(
                "VAD 창 길이 {} != {WINDOW_SAMPLES}",
                chunk_512.len()
            )));
        }
        let mut window = Vec::with_capacity(CONTEXT_SAMPLES + WINDOW_SAMPLES);
        window.extend_from_slice(&self.context);
        window.extend_from_slice(chunk_512);
        let padded = reflect_pad_right(&window, REFLECT_PAD)?;
        let pad_len = padded.len() as i32;

        let s = &self.stream;
        let x = MlxArray::from_f32(&padded, &[1, pad_len, 1])?;
        let stft = conv1d(&x, &self.stft_weight, 128, 0, 1, 1, s)?;
        let stft_shape = stft.shape();
        if stft_shape.get(2).copied().unwrap_or(0) != STFT_CUTOFF * 2 {
            return Err(MlxError::Runtime(format!(
                "Silero VAD STFT 출력 차원 오류: {:?}",
                stft_shape
            )));
        }
        let parts = split(&stft, 2, -1, s)?;
        let real = &parts[0];
        let imag = &parts[1];
        let power = add(&multiply(real, real, s)?, &multiply(imag, imag, s)?, s)?;
        let mag = sqrt(&power, s)?;

        let x = relu(&self.conv1.forward(&mag, s)?, s)?;
        let x = relu(&self.conv2.forward(&x, s)?, s)?;
        let x = relu(&self.conv3.forward(&x, s)?, s)?;
        let x = relu(&self.conv4.forward(&x, s)?, s)?;

        let (hidden_seq, h_new, c_new) =
            self.lstm.forward(&x, self.h.as_ref(), self.c.as_ref(), s)?;
        let x = relu(&hidden_seq, s)?;
        let x = sigmoid(&self.final_conv.forward(&x, s)?, s)?;
        let x = squeeze_axes(&x, &[-1], s)?;
        let prob_arr = mean_axes(&x, &[1], true, s)?;

        MlxArray::eval_many(&[&prob_arr, &h_new, &c_new])?;
        let prob = prob_arr.item_f32(s)?;

        self.context
            .copy_from_slice(&chunk_512[WINDOW_SAMPLES - CONTEXT_SAMPLES..]);
        self.h = Some(h_new);
        self.c = Some(c_new);
        Ok(prob)
    }

    pub fn probabilities(&mut self, audio_16k: &[f32]) -> Result<Vec<f32>> {
        self.reset();
        if audio_16k.is_empty() {
            return Ok(Vec::new());
        }
        let rem = audio_16k.len() % WINDOW_SAMPLES;
        let n_chunks = audio_16k.len() / WINDOW_SAMPLES + usize::from(rem != 0);
        let mut probs = Vec::with_capacity(n_chunks);
        for chunk in audio_16k.chunks(WINDOW_SAMPLES) {
            if chunk.len() == WINDOW_SAMPLES {
                probs.push(self.prob_window(chunk)?);
            } else {
                let mut padded = [0.0_f32; WINDOW_SAMPLES];
                padded[..chunk.len()].copy_from_slice(chunk);
                probs.push(self.prob_window(&padded)?);
            }
        }
        Ok(probs)
    }

    pub fn speech_timestamps(&mut self, audio_16k: &[f32]) -> Result<Vec<(usize, usize)>> {
        let probs = self.probabilities(audio_16k)?;
        Ok(timestamps(&probs, audio_16k.len()))
    }

    pub fn find_chunks(&mut self, audio_16k: &[f32], max_s: f64) -> Result<Vec<(usize, usize)>> {
        let speech = self.speech_timestamps(audio_16k)?;
        Ok(merge(&speech, max_s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflect_pad_right_matches_silero_reference() {
        let x = vec![10.0, 20.0, 30.0, 40.0, 50.0];
        let got = reflect_pad_right(&x, 3).unwrap();
        assert_eq!(got, vec![10.0, 20.0, 30.0, 40.0, 50.0, 40.0, 30.0, 20.0]);
    }

    #[test]
    fn reflect_pad_right_rejects_short_input() {
        let x = vec![1.0_f32; 64];
        assert!(reflect_pad_right(&x, 64).is_err());
    }
}
