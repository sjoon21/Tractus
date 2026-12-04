//! Kaldi 호환 80차원 Mel filterbank 특징 추출 (`src/tractus/voices.py::fbank` 1:1 이식).
//! 16 kHz mono float32(`[-1, 1]`) -> 25ms 창, 10ms 이동, Povey 창, Pre-emphasis 0.97, DC 제거,
//! `snip_edges=false`, Kaldi Mel 20Hz~7600Hz, 전역 평균 차감.

use rustfft::{num_complex::Complex, Fft, FftPlanner};
use std::f64::consts::PI;
use std::sync::{Arc, OnceLock};

pub const SR: usize = 16_000;
pub const NUM_MEL_BINS: usize = 80;
const WINDOW_SIZE: usize = 400; // 25ms * 16kHz
const WINDOW_SHIFT: usize = 160; // 10ms * 16kHz
const PADDED_SIZE: usize = 512; // round_to_power_of_two = true
const NUM_FFT_BINS: usize = PADDED_SIZE / 2; // 256 (0..255, k*31.25Hz)
const PREEMPH: f64 = 0.97;
const LOW_FREQ: f64 = 20.0;
const HIGH_FREQ: f64 = (SR as f64) / 2.0 - 400.0; // high_freq = -400.0 -> 7600Hz

fn kaldi_mel(freq_hz: f64) -> f64 {
    1127.0 * (1.0 + freq_hz / 700.0).ln()
}

fn povey_window() -> &'static [f64] {
    static WIN: OnceLock<Vec<f64>> = OnceLock::new();
    WIN.get_or_init(|| {
        let a = 2.0 * PI / ((WINDOW_SIZE - 1) as f64);
        (0..WINDOW_SIZE)
            .map(|i| (0.5 - 0.5 * (a * (i as f64)).cos()).powf(0.85))
            .collect()
    })
}

fn mel_bins() -> &'static [f64] {
    static BINS: OnceLock<Vec<f64>> = OnceLock::new();
    BINS.get_or_init(|| {
        let low_mel = kaldi_mel(LOW_FREQ);
        let high_mel = kaldi_mel(HIGH_FREQ);
        let delta = (high_mel - low_mel) / ((NUM_MEL_BINS + 1) as f64);
        let fft_bin_width = (SR as f64) / (PADDED_SIZE as f64);
        let mut bins = vec![0.0_f64; NUM_MEL_BINS * NUM_FFT_BINS];
        for b in 0..NUM_MEL_BINS {
            let left = low_mel + (b as f64) * delta;
            let center = low_mel + ((b + 1) as f64) * delta;
            let right = low_mel + ((b + 2) as f64) * delta;
            let row = &mut bins[b * NUM_FFT_BINS..(b + 1) * NUM_FFT_BINS];
            for (k, slot) in row.iter_mut().enumerate() {
                let m = kaldi_mel(fft_bin_width * (k as f64));
                if m > left && m < right {
                    *slot = if m <= center {
                        (m - left) / (center - left)
                    } else {
                        (right - m) / (right - center)
                    };
                }
            }
        }
        bins
    })
}

fn fft_plan() -> &'static Arc<dyn Fft<f64>> {
    static PLAN: OnceLock<Arc<dyn Fft<f64>>> = OnceLock::new();
    PLAN.get_or_init(|| FftPlanner::<f64>::new().plan_fft_forward(PADDED_SIZE))
}

#[inline]
fn reflect_index(mut idx: isize, len: usize) -> usize {
    let n = len as isize;
    while idx < 0 || idx >= n {
        if idx < 0 {
            idx = -idx - 1;
        } else {
            idx = 2 * n - 1 - idx;
        }
    }
    idx as usize
}

/// `[T, 80]` row-major f32 Kaldi fbank (전역 평균 차감 포함).
/// 입력이 빈 슬라이스이거나 첫 프레임 중심을 채울 만큼 길지 않으면 `(0, Vec::new())`.
pub fn kaldi_fbank(pcm: &[f32]) -> (usize, Vec<f32>) {
    if pcm.is_empty() {
        return (0, Vec::new());
    }
    let num_frames = (pcm.len() + WINDOW_SHIFT / 2) / WINDOW_SHIFT;
    if num_frames == 0 {
        return (0, Vec::new());
    }

    let window = povey_window();
    let bins = mel_bins();
    let plan = fft_plan();
    let eps = f32::EPSILON as f64;

    let mut out = vec![0.0_f32; num_frames * NUM_MEL_BINS];
    let mut sum = [0.0_f64; NUM_MEL_BINS];
    let mut frame = [0.0_f64; WINDOW_SIZE];
    let mut fft_buf = vec![Complex::new(0.0_f64, 0.0); PADDED_SIZE];
    let mut power = [0.0_f64; NUM_FFT_BINS];

    for f in 0..num_frames {
        let start =
            (f as isize) * (WINDOW_SHIFT as isize) + (WINDOW_SHIFT as isize) / 2 - (WINDOW_SIZE as isize) / 2;
        let mut dc_sum = 0.0_f64;
        for j in 0..WINDOW_SIZE {
            let s = pcm[reflect_index(start + (j as isize), pcm.len())] as f64;
            frame[j] = s;
            dc_sum += s;
        }
        let mean = dc_sum / (WINDOW_SIZE as f64);
        for v in &mut frame {
            *v -= mean;
        }
        for j in (1..WINDOW_SIZE).rev() {
            frame[j] -= PREEMPH * frame[j - 1];
        }
        frame[0] -= PREEMPH * frame[0];

        for j in 0..WINDOW_SIZE {
            fft_buf[j] = Complex::new(frame[j] * window[j], 0.0);
        }
        for slot in &mut fft_buf[WINDOW_SIZE..PADDED_SIZE] {
            *slot = Complex::new(0.0, 0.0);
        }
        plan.process(&mut fft_buf);

        for k in 0..NUM_FFT_BINS {
            power[k] = fft_buf[k].norm_sqr();
        }

        let out_row = &mut out[f * NUM_MEL_BINS..(f + 1) * NUM_MEL_BINS];
        for b in 0..NUM_MEL_BINS {
            let bin_row = &bins[b * NUM_FFT_BINS..(b + 1) * NUM_FFT_BINS];
            let mut acc = 0.0_f64;
            for k in 0..NUM_FFT_BINS {
                acc += bin_row[k] * power[k];
            }
            let log_e = acc.max(eps).ln() as f32;
            out_row[b] = log_e;
            sum[b] += log_e as f64;
        }
    }

    let nf = num_frames as f64;
    let mut means = [0.0_f32; NUM_MEL_BINS];
    for b in 0..NUM_MEL_BINS {
        means[b] = (sum[b] / nf) as f32;
    }
    for f in 0..num_frames {
        let row = &mut out[f * NUM_MEL_BINS..(f + 1) * NUM_MEL_BINS];
        for b in 0..NUM_MEL_BINS {
            row[b] -= means[b];
        }
    }

    (num_frames, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_short_inputs_match_kaldi_frame_count() {
        assert_eq!(kaldi_fbank(&[]), (0, Vec::new()));
        assert_eq!(kaldi_fbank(&[0.1; 79]), (0, Vec::new()));

        let (frames, feat) = kaldi_fbank(&[0.1; 80]);
        assert_eq!(frames, 1);
        assert_eq!(feat.len(), NUM_MEL_BINS);
        assert!(feat.iter().all(|v| v.abs() < 1e-6));

        let pcm: Vec<f32> = (0..SR)
            .map(|i| (0.25 * (2.0 * PI * 440.0 * (i as f64) / (SR as f64)).sin()) as f32)
            .collect();
        let (frames_1s, feat_1s) = kaldi_fbank(&pcm);
        assert_eq!(frames_1s, 100);
        assert_eq!(feat_1s.len(), 100 * NUM_MEL_BINS);
        for b in 0..NUM_MEL_BINS {
            let col_mean: f32 = (0..frames_1s).map(|t| feat_1s[t * NUM_MEL_BINS + b]).sum::<f32>()
                / (frames_1s as f32);
            assert!(col_mean.abs() < 1e-4, "bin {b} mean {col_mean}");
        }
    }
}
