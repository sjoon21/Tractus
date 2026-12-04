//! `WhisperFeatureExtractor` 호환 log-mel 스펙트로그램 (`src/tractus/asr_onnx.py::log_mel` 및 Whisper `audio.py` 공용).

use rustfft::{num_complex::Complex, Fft, FftPlanner};
use std::borrow::Cow;
use std::f64::consts::PI;
use std::sync::{Arc, OnceLock};

pub const SR: usize = 16_000;
pub const N_FFT: usize = 400;
pub const HOP: usize = 160;
pub const N_MELS: usize = 128;
pub const N_SAMPLES_30S: usize = 480_000;
pub const N_FRAMES_30S: usize = 3_000;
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

/// Slaney mel 삼각 필터 `[n_mels, n_fft / 2 + 1]` row-major (`0..sample_rate/2`, Slaney 면적 정규화).
fn build_slaney_mel_filters(sample_rate: usize, n_fft: usize, n_mels: usize) -> Vec<f64> {
    if n_mels == 0 || n_fft == 0 {
        return Vec::new();
    }
    let n_freqs = n_fft / 2 + 1;
    let f_max = (sample_rate / 2) as f64;
    let fft: Vec<f64> = (0..n_freqs)
        .map(|k| f_max * (k as f64) / ((n_freqs - 1).max(1) as f64))
        .collect();

    let m_min = hz_to_mel(0.0);
    let m_max = hz_to_mel(f_max);
    let n_edges = n_mels + 2;
    let edges: Vec<f64> = (0..n_edges)
        .map(|i| mel_to_hz(m_min + (m_max - m_min) * (i as f64) / ((n_edges - 1) as f64)))
        .collect();

    let mut out = vec![0.0_f64; n_mels * n_freqs];
    for m in 0..n_mels {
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
            out[m * n_freqs + k] = tri * norm;
        }
    }
    out
}

/// Slaney mel 삼각 필터 `[n_mels, N_FREQS]` row-major (0–8kHz, Slaney 면적 정규화).
fn build_mel_filters(n_mels: usize) -> Vec<f64> {
    build_slaney_mel_filters(SR, N_FFT, n_mels)
}

fn nemo_fft_plan(n_fft: usize) -> Arc<dyn Fft<f32>> {
    static PLAN_512: OnceLock<Arc<dyn Fft<f32>>> = OnceLock::new();
    if n_fft == 512 {
        Arc::clone(PLAN_512.get_or_init(|| FftPlanner::<f32>::new().plan_fft_forward(512)))
    } else {
        FftPlanner::<f32>::new().plan_fft_forward(n_fft)
    }
}

/// 대칭 Hann 창 (`mlx_audio.dsp.hanning(win_length, periodic=False)` 동일).
pub fn nemo_hann_window(win_length: usize) -> Vec<f32> {
    match win_length {
        0 => Vec::new(),
        1 => vec![1.0],
        n => {
            let denom = (n - 1) as f64;
            (0..n)
                .map(|i| (0.5 * (1.0 - (2.0 * PI * (i as f64) / denom).cos())) as f32)
                .collect()
        }
    }
}

/// NeMo용 `[n_mels, n_fft / 2 + 1]` Slaney mel 필터 (`f32`).
pub fn nemo_slaney_fb(sample_rate: usize, n_fft: usize, n_mels: usize) -> Vec<f32> {
    build_slaney_mel_filters(sample_rate, n_fft, n_mels)
        .into_iter()
        .map(|v| v as f32)
        .collect()
}

/// NeMo `MelFeatures` 스트리밍 STFT 파워 스펙트럼 `[count, n_fft / 2 + 1]` row-major (`f32`).
/// `valid_frames = total_samples / hop_length` 이후 프레임은 `0.0`을 유지한다.
#[allow(clippy::too_many_arguments)]
pub fn nemo_stft_power(
    audio: &[f32],
    start_frame: usize,
    count: usize,
    sample_offset: usize,
    total_samples: usize,
    n_fft: usize,
    hop_length: usize,
    preemphasis: f32,
    window: &[f32],
) -> Vec<f32> {
    if count == 0 || n_fft == 0 || hop_length == 0 {
        return Vec::new();
    }
    let n_freqs = n_fft / 2 + 1;
    let valid_frames = total_samples / hop_length;
    let mut padded_win = vec![0.0_f32; n_fft];
    let win_len = window.len();
    if win_len <= n_fft {
        let left = (n_fft - win_len) / 2;
        padded_win[left..left + win_len].copy_from_slice(window);
    } else {
        padded_win.copy_from_slice(&window[..n_fft]);
    }

    let plan = nemo_fft_plan(n_fft);
    let mut fft_buf = vec![Complex::new(0.0_f32, 0.0); n_fft];
    let mut out = vec![0.0_f32; count * n_freqs];

    let gather = |pos: isize| -> f32 {
        if audio.is_empty() || pos < 0 || (pos as usize) >= total_samples {
            return 0.0;
        }
        let local = pos - (sample_offset as isize);
        let idx = local.clamp(0, (audio.len() - 1) as isize) as usize;
        audio[idx]
    };

    for local_f in 0..count {
        let f = start_frame + local_f;
        if f >= valid_frames {
            continue;
        }
        let base_pos = (f * hop_length) as isize - (n_fft / 2) as isize;
        for k in 0..n_fft {
            let pos = base_pos + (k as isize);
            let sample = if pos >= 0 && (pos as usize) < total_samples {
                (gather(pos) - preemphasis * gather(pos - 1)) * padded_win[k]
            } else {
                0.0
            };
            fft_buf[k] = Complex::new(sample, 0.0);
        }
        plan.process(&mut fft_buf);
        let row = &mut out[local_f * n_freqs..(local_f + 1) * n_freqs];
        for (dst, c) in row.iter_mut().zip(fft_buf[..n_freqs].iter()) {
            *dst = c.norm_sqr();
        }
    }
    out
}

fn mel_filters(n_mels: usize) -> Cow<'static, [f64]> {
    static FILTERS_128: OnceLock<Vec<f64>> = OnceLock::new();
    static FILTERS_80: OnceLock<Vec<f64>> = OnceLock::new();
    match n_mels {
        128 => Cow::Borrowed(FILTERS_128.get_or_init(|| build_mel_filters(128))),
        80 => Cow::Borrowed(FILTERS_80.get_or_init(|| build_mel_filters(80))),
        other => Cow::Owned(build_mel_filters(other)),
    }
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

/// `[1, n_mels, T]` f32 (`WhisperFeatureExtractor` 동일: 마지막 프레임 제외).
pub fn log_mel_n(pcm: &[f32], n_mels: usize) -> ([usize; 3], Vec<f32>) {
    if pcm.is_empty() || n_mels == 0 {
        return ([1, n_mels, 0], Vec::new());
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
        return ([1, n_mels, 0], Vec::new());
    }

    let filters = mel_filters(n_mels);
    let window = hann_periodic();
    let plan = fft_plan();
    let mut fft_buf = vec![Complex::new(0.0_f64, 0.0); N_FFT];
    let mut power = [0.0_f64; N_FREQS];
    let mut spec = vec![0.0_f64; n_mels * n_frames];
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
        for m in 0..n_mels {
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
    ([1, n_mels, n_frames], out)
}

/// `[1, 128, T]` f32 (`WhisperFeatureExtractor(128 bins)` 동일: 30초로 채우지 않고 마지막 프레임 제외).
pub fn log_mel(pcm: &[f32]) -> ([usize; 3], Vec<f32>) {
    log_mel_n(pcm, N_MELS)
}

/// Whisper MLX Conv1d 입력 `[n_frames, n_mels]` row-major. 오른쪽에 `padding`개 0.0을 붙인 뒤 계산한다.
pub fn log_mel_whisper(pcm: &[f32], n_mels: usize, padding: usize) -> (usize, Vec<f32>) {
    let mut buf;
    let input = if padding > 0 {
        buf = Vec::with_capacity(pcm.len() + padding);
        buf.extend_from_slice(pcm);
        buf.resize(pcm.len() + padding, 0.0);
        buf.as_slice()
    } else {
        pcm
    };
    let ([_, bins, n_frames], feat) = log_mel_n(input, n_mels);
    let mut out = vec![0.0_f32; n_frames * bins];
    for t in 0..n_frames {
        for m in 0..bins {
            out[t * bins + m] = feat[m * n_frames + t];
        }
    }
    (n_frames, out)
}

/// `[total_frames, n_mels]`에서 `[start_frame .. start_frame + seg_frames]`를 잘라 `target_frames`에 맞춰 0 패딩/자른다.
pub fn pad_or_trim_mel_frames(
    frames: &[f32],
    n_mels: usize,
    start_frame: usize,
    seg_frames: usize,
    target_frames: usize,
) -> Vec<f32> {
    let mut out = vec![0.0_f32; target_frames * n_mels];
    if n_mels == 0 || target_frames == 0 {
        return out;
    }
    let total_frames = frames.len() / n_mels;
    if start_frame >= total_frames {
        return out;
    }
    let avail = (total_frames - start_frame).min(seg_frames).min(target_frames);
    let src_off = start_frame * n_mels;
    let copy_len = avail * n_mels;
    out[..copy_len].copy_from_slice(&frames[src_off..src_off + copy_len]);
    out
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

    #[test]
    fn supports_80_bins_and_whisper_transpose_pad() {
        let pcm = synth_mel_pcm(16_000, 0);
        let (shape, mel80) = log_mel_n(&pcm, 80);
        assert_eq!(shape, [1, 80, 100]);
        assert_eq!(mel80.len(), 80 * 100);
        assert!(mel80.iter().all(|v| v.is_finite()));

        let (n_frames, wh) = log_mel_whisper(&pcm, 80, N_SAMPLES_30S);
        assert_eq!(n_frames, 3100);
        assert_eq!(wh.len(), 3100 * 80);

        let padded = pad_or_trim_mel_frames(&wh, 80, 100, 50, N_FRAMES_30S);
        assert_eq!(padded.len(), N_FRAMES_30S * 80);
        assert_eq!(&padded[..50 * 80], &wh[100 * 80..150 * 80]);
        assert!(padded[50 * 80..].iter().all(|&v| v == 0.0));
    }

    #[test]
    fn nemo_helpers_match_boundaries_and_suffix_offset() {
        let w = nemo_hann_window(400);
        assert_eq!(w.len(), 400);
        assert!(w[0].abs() < 1e-6);
        assert!(w[399].abs() < 1e-6);
        assert!((w[200] - 1.0).abs() < 1e-4);

        let fb = nemo_slaney_fb(16_000, 512, 128);
        assert_eq!(fb.len(), 128 * 257);
        assert!(fb.iter().all(|v| v.is_finite() && *v >= 0.0));

        let pcm = synth_mel_pcm(3_200, 0);
        let hop = 160;
        let n_fft = 512;
        let valid_frames = pcm.len() / hop; // 20
        let full = nemo_stft_power(&pcm, 0, valid_frames + 4, 0, pcm.len(), n_fft, hop, 0.97, &w);
        assert_eq!(full.len(), (valid_frames + 4) * 257);
        assert!(full[valid_frames * 257..].iter().all(|&v| v == 0.0));

        let start_frame = 10;
        let keep_from = start_frame * hop - n_fft / 2 - 1;
        let suffix = nemo_stft_power(
            &pcm[keep_from..],
            start_frame,
            10,
            keep_from,
            pcm.len(),
            n_fft,
            hop,
            0.97,
            &w,
        );
        let diff = full[start_frame * 257..(start_frame + 10) * 257]
            .iter()
            .zip(suffix.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(diff < 1e-6, "suffix offset max diff={diff}");

        let impulse = vec![1.0_f32, 0.0, 0.0, 0.0, 0.0];
        let w4 = vec![1.0_f32; 4];
        let imp_pow = nemo_stft_power(&impulse, 0, 1, 0, 5, 4, 2, 0.97, &w4);
        assert!((imp_pow[0] - 0.03_f32.powi(2)).abs() < 1e-5);
    }
}
