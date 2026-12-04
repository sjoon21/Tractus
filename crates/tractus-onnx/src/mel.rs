//! `WhisperFeatureExtractor(128 bins)` 호환 log-mel 스펙트로그램 (`src/tractus/asr_onnx.py::log_mel` 1:1 이식).

use rustfft::{num_complex::Complex, Fft, FftPlanner};
use std::f64::consts::PI;
use std::sync::{Arc, OnceLock};

pub const SR: usize = 16_000;
pub const N_FFT: usize = 400;
pub const HOP: usize = 160;
pub const N_MELS: usize = 128;
const N_FREQS: usize = N_FFT / 2 + 1;

fn hz_to_mel(f: f64) -> f64 {
    if f >= 1000.0 {
        15.0 + (f.max(1e-10) / 1000.0).ln() * (27.0 / 6.4_f64.ln())
    } else {
        3.0 * f / 200.0
    }
}

fn mel_to_hz(m: f64) -> f64 {
    if m >= 15.0 {
        1000.0 * ((6.4_f64.ln() / 27.0) * (m - 15.0)).exp()
    } else {
        200.0 * m / 3.0
    }
}

/// Slaney mel 삼각 필터 `[N_MELS, N_FREQS]` row-major (0–8kHz, Slaney 면적 정규화).
fn build_mel_filters() -> Vec<f64> {
    let f_max = (SR / 2) as f64;
    let fft: Vec<f64> = (0..N_FREQS)
        .map(|k| f_max * (k as f64) / ((N_FREQS - 1) as f64))
        .collect();

    let m_min = hz_to_mel(0.0);
    let m_max = hz_to_mel(8000.0);
    let n_edges = N_MELS + 2;
    let edges: Vec<f64> = (0..n_edges)
        .map(|i| mel_to_hz(m_min + (m_max - m_min) * (i as f64) / ((n_edges - 1) as f64)))
        .collect();

    let mut out = vec![0.0_f64; N_MELS * N_FREQS];
    for m in 0..N_MELS {
        let e0 = edges[m];
        let e1 = edges[m + 1];
        let e2 = edges[m + 2];
        let norm = 2.0 / (e2 - e0);
        let d_down = e1 - e0;
        let d_up = e2 - e1;
        for (k, &f) in fft.iter().enumerate() {
            let down = (f - e0) / d_down;
            let up = (e2 - f) / d_up;
            let tri = down.min(up).max(0.0);
            out[m * N_FREQS + k] = tri * norm;
        }
    }
    out
}

fn mel_filters() -> &'static [f64] {
    static FILTERS: OnceLock<Vec<f64>> = OnceLock::new();
    FILTERS.get_or_init(build_mel_filters)
}

fn hann_periodic() -> &'static [f64] {
    static WIN: OnceLock<Vec<f64>> = OnceLock::new();
    WIN.get_or_init(|| {
        (0..N_FFT)
            .map(|n| 0.5 * (1.0 - (2.0 * PI * (n as f64) / (N_FFT as f64)).cos()))
            .collect()
    })
}

fn fft_plan() -> &'static Arc<dyn Fft<f64>> {
    static PLAN: OnceLock<Arc<dyn Fft<f64>>> = OnceLock::new();
    PLAN.get_or_init(|| FftPlanner::<f64>::new().plan_fft_forward(N_FFT))
}

fn reflect_index(idx: isize, len: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    let period = ((len - 1) * 2) as isize;
    let mut r = idx.rem_euclid(period);
    if r >= len as isize {
        r = period - r;
    }
    r as usize
}

/// `[1, 128, T]` f32 (`WhisperFeatureExtractor(128 bins)` 동일: 30초로 채우지 않고 마지막 프레임 제외).
pub fn log_mel(pcm: &[f32]) -> ([usize; 3], Vec<f32>) {
    if pcm.is_empty() {
        return ([1, N_MELS, 0], Vec::new());
    }

    let pad = N_FFT / 2;
    let padded_len = pcm.len() + 2 * pad;
    let mut padded = Vec::with_capacity(padded_len);
    for i in -(pad as isize)..(pcm.len() as isize + pad as isize) {
        padded.push(pcm[reflect_index(i, pcm.len())] as f64);
    }

    let total_frames = ((padded_len - N_FFT) / HOP) + 1;
    let n_frames = total_frames.saturating_sub(1);
    if n_frames == 0 {
        return ([1, N_MELS, 0], Vec::new());
    }

    let filters = mel_filters();
    let window = hann_periodic();
    let plan = fft_plan();
    let mut fft_buf = vec![Complex::new(0.0_f64, 0.0); N_FFT];
    let mut power = [0.0_f64; N_FREQS];
    let mut spec = vec![0.0_f64; N_MELS * n_frames];
    let mut global_max = f64::NEG_INFINITY;

    for t in 0..n_frames {
        let start = t * HOP;
        for j in 0..N_FFT {
            fft_buf[j] = Complex::new(padded[start + j] * window[j], 0.0);
        }
        plan.process(&mut fft_buf);
        for k in 0..N_FREQS {
            power[k] = fft_buf[k].norm_sqr();
        }
        for m in 0..N_MELS {
            let row = &filters[m * N_FREQS..(m + 1) * N_FREQS];
            let mut acc = 0.0_f64;
            for k in 0..N_FREQS {
                acc += row[k] * power[k];
            }
            let log_v = acc.max(1e-10).log10();
            if log_v > global_max {
                global_max = log_v;
            }
            spec[m * n_frames + t] = log_v;
        }
    }

    let floor = global_max - 8.0;
    let out = spec
        .into_iter()
        .map(|v| ((v.max(floor) + 4.0) / 4.0) as f32)
        .collect();
    ([1, N_MELS, n_frames], out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct MelFixture {
        cases: Vec<MelCase>,
    }

    #[derive(Deserialize)]
    struct MelCase {
        name: String,
        len: usize,
        mode: usize,
        shape: [usize; 3],
        mel: Vec<f32>,
    }

    fn synth_mel_pcm(n: usize, mode: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = (i as f64) / 16000.0;
                let v = if mode == 0 {
                    0.25 * (2.0 * PI * 440.0 * t).sin()
                        + 0.15 * (2.0 * PI * 1760.0 * t).cos()
                        + 0.10 * (2.0 * PI * 3520.0 * t + 0.7).sin()
                } else {
                    0.20 * (2.0 * PI * 120.0 * t).sin()
                        + 0.15 * (2.0 * PI * 900.0 * t + 0.3).cos()
                        + 0.10 * (2.0 * PI * 5200.0 * t).sin()
                };
                v as f32
            })
            .collect()
    }

    #[test]
    fn matches_python_whisper_log_mel_parity_fixture() {
        let fixture: MelFixture =
            serde_json::from_str(include_str!("../../../tests/fixtures/parity/mel.json"))
                .expect("valid mel.json parity fixture");
        for case in &fixture.cases {
            let pcm = synth_mel_pcm(case.len, case.mode);
            let (shape, got) = log_mel(&pcm);
            assert_eq!(shape, case.shape, "shape mismatch in {}", case.name);
            assert_eq!(got.len(), case.mel.len(), "len mismatch in {}", case.name);
            let max_diff = got
                .iter()
                .zip(case.mel.iter())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0_f32, f32::max);
            assert!(
                max_diff < 1e-4,
                "mel parity max_diff={} in {} exceeded 1e-4",
                max_diff,
                case.name
            );
        }
    }
}
