//! Silero VAD 발화 구간 변환(`vad_onnx.timestamps`)과 청크 묶기(`vad.merge`).

pub const SR: usize = 16_000;
pub const CHUNK: usize = 512;
pub const CONTEXT: usize = 64;
pub const THRESHOLD: f32 = 0.5;
pub const MIN_SPEECH_MS: usize = 250;
pub const MIN_SILENCE_MS: usize = 100;
pub const PAD_MS: usize = 30;
pub const MAX_CHUNK_S: f64 = 30.0;

/// 확률열 → 발화 구간 `(start_sample, end_sample)` (`src/tractus/vad_onnx.py::timestamps` 1:1 이식).
/// 임계값 0.5, 내려갈 때 0.35, 최소 발화 250ms, 최소 무음 100ms, 앞뒤 30ms 덧붙임(겹치면 합침).
pub fn timestamps(probs: &[f32], audio_len: usize) -> Vec<(usize, usize)> {
    let min_speech = SR * MIN_SPEECH_MS / 1000;
    let min_silence = SR * MIN_SILENCE_MS / 1000;
    let pad = SR * PAD_MS / 1000;
    let neg = (THRESHOLD - 0.15_f32).max(0.01);

    let mut speeches: Vec<(usize, usize)> = Vec::new();
    let mut triggered = false;
    let mut start = 0usize;
    let mut temp_end = 0usize;

    for (idx, &p) in probs.iter().enumerate() {
        let at = idx * CHUNK;
        if p >= THRESHOLD {
            if !triggered {
                triggered = true;
                start = at;
            }
            temp_end = 0;
            continue;
        }
        if triggered && p < neg {
            if temp_end == 0 {
                temp_end = at;
            }
            if at - temp_end >= min_silence {
                if temp_end - start >= min_speech {
                    speeches.push((start, temp_end));
                }
                triggered = false;
                temp_end = 0;
            }
        }
    }

    if triggered {
        let end = audio_len.min(probs.len() * CHUNK);
        if end - start >= min_speech {
            speeches.push((start, end));
        }
    }

    let mut padded: Vec<(usize, usize)> = Vec::new();
    for (s0, e0) in speeches {
        let s = s0.saturating_sub(pad);
        let e = audio_len.min(e0 + pad);
        if let Some(last) = padded.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        padded.push((s, e));
    }
    padded
}

/// 발화 구간을 `max_s` 이하 청크로 묶는다 (`src/tractus/vad.py::merge` 1:1 이식).
/// `max_s`보다 긴 단일 발화는 `max_s` 단위로 자른다.
pub fn merge(speech: &[(usize, usize)], max_s: f64) -> Vec<(usize, usize)> {
    let max_n = (max_s * SR as f64) as usize;
    let mut chunks: Vec<(usize, usize)> = Vec::new();
    for &(mut s, e) in speech {
        while e - s > max_n {
            chunks.push((s, s + max_n));
            s += max_n;
        }
        if let Some(last) = chunks.last_mut() {
            if e - last.0 <= max_n {
                last.1 = e;
                continue;
            }
        }
        chunks.push((s, e));
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: usize = 16;

    fn probs_for(spans: &[(usize, usize, f32)], n: usize) -> Vec<f32> {
        let mut out = vec![0.0_f32; n];
        for &(a, b, p) in spans {
            out[a..b].fill(p);
        }
        out
    }

    #[test]
    fn speech_needs_threshold_and_ends_after_min_silence_with_padding() {
        let got = timestamps(&probs_for(&[(10, 30, 0.9)], 60), 60 * CHUNK);
        assert_eq!(got, vec![(10 * CHUNK - 30 * MS, 30 * CHUNK + 30 * MS)]);
        assert!(timestamps(&probs_for(&[(10, 30, 0.49)], 60), 60 * CHUNK).is_empty());
    }

    #[test]
    fn short_speech_is_dropped_and_short_gaps_are_bridged() {
        assert!(timestamps(&probs_for(&[(10, 17, 0.9)], 60), 60 * CHUNK).is_empty());
        assert_eq!(
            timestamps(&probs_for(&[(10, 20, 0.9), (23, 35, 0.9)], 80), 80 * CHUNK),
            vec![(10 * CHUNK - 480, 35 * CHUNK + 480)]
        );
        assert_eq!(
            timestamps(&probs_for(&[(10, 20, 0.9), (20, 40, 0.4)], 80), 80 * CHUNK),
            vec![(10 * CHUNK - 480, 40 * CHUNK + 480)]
        );
    }

    #[test]
    fn speech_until_the_end_is_cut_at_audio_length() {
        let audio_len = 30 * CHUNK - 100;
        assert_eq!(
            timestamps(&probs_for(&[(5, 30, 0.9)], 30), audio_len),
            vec![(5 * CHUNK - 480, audio_len)]
        );
        assert_eq!(
            timestamps(&probs_for(&[(0, 30, 0.9)], 30), audio_len),
            vec![(0, audio_len)]
        );
    }

    #[test]
    fn merge_respects_max_duration() {
        assert_eq!(
            merge(&[(0, 16_000), (20_000, 30_000)], MAX_CHUNK_S),
            vec![(0, 30_000)]
        );
        assert_eq!(
            merge(&[(0, 1_000_000)], MAX_CHUNK_S),
            vec![(0, 480_000), (480_000, 960_000), (960_000, 1_000_000)]
        );
    }
}
