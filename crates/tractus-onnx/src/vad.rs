//! Silero VAD ONNX 어댑터 (`src/tractus/vad_onnx.py` 1:1 이식).

use crate::runtime::{init_runtime, OnnxError};
use ort::session::Session;
use ort::value::TensorRef;
use std::path::Path;
pub use tractus_core::vad::{
    merge, timestamps, CHUNK, CONTEXT, MAX_CHUNK_S, MIN_SILENCE_MS, MIN_SPEECH_MS, PAD_MS, SR,
    THRESHOLD,
};

pub const MARKER: &str = "silero_vad_16k_op15.onnx";
const STATE_LEN: usize = 2 * 1 * 128;
const WINDOW_LEN: usize = CONTEXT + CHUNK;
static SR_SCALAR: [i64; 1] = [SR as i64];

/// 단일 VAD 창(`[1, 576]`, `state [2, 1, 128]`) 추론 추상화 — 가짜 세션 단위 테스트용.
pub trait VadRunner {
    fn run_step(&mut self, input: &[f32], state: &[f32]) -> Result<(f32, Vec<f32>), OnnxError>;
}

/// 512표본 창마다 앞 창의 마지막 64표본 문맥과 state를 이어 받아 발화 확률을 구한다.
pub fn probabilities_with<R: VadRunner>(
    audio: &[f32],
    runner: &mut R,
) -> Result<Vec<f32>, OnnxError> {
    if audio.is_empty() {
        return Ok(Vec::new());
    }
    let rem = audio.len() % CHUNK;
    let tail_pad = if rem == 0 { 0 } else { CHUNK - rem };
    let mut padded = Vec::with_capacity(CONTEXT + audio.len() + tail_pad);
    padded.resize(CONTEXT, 0.0_f32);
    padded.extend_from_slice(audio);
    padded.resize(padded.len() + tail_pad, 0.0_f32);

    let mut state = vec![0.0_f32; STATE_LEN];
    let mut out = Vec::with_capacity((padded.len() - CONTEXT) / CHUNK);
    let mut pos = CONTEXT;
    while pos < padded.len() {
        let window = &padded[pos - CONTEXT..pos + CHUNK];
        let (prob, next_state) = runner.run_step(window, &state)?;
        if next_state.len() != STATE_LEN {
            return Err(OnnxError::Ort(format!(
                "unexpected Silero VAD stateN length: {} (expected {STATE_LEN})",
                next_state.len()
            )));
        }
        out.push(prob);
        state = next_state;
        pos += CHUNK;
    }
    Ok(out)
}

pub struct SileroVadOnnx {
    session: Session,
}

impl SileroVadOnnx {
    pub fn load(model_dir: &Path, dylib_path: Option<&Path>) -> Result<Self, OnnxError> {
        let model_path = model_dir.join(MARKER);
        if !model_path.is_file() {
            return Err(OnnxError::MissingFiles {
                dir: model_dir.to_path_buf(),
                files: vec![MARKER.to_string()],
            });
        }
        let env = init_runtime(dylib_path)?;
        let session = Session::builder(env)?
            .with_intra_threads(1)?
            .with_inter_threads(1)?
            .commit_from_file(&model_path)?;
        Ok(Self { session })
    }

    pub fn probabilities(&mut self, audio: &[f32]) -> Result<Vec<f32>, OnnxError> {
        probabilities_with(audio, self)
    }

    pub fn speech_timestamps(&mut self, audio: &[f32]) -> Result<Vec<(usize, usize)>, OnnxError> {
        let probs = self.probabilities(audio)?;
        Ok(timestamps(&probs, audio.len()))
    }

    pub fn find_chunks(&mut self, audio: &[f32]) -> Result<Vec<(usize, usize)>, OnnxError> {
        let speech = self.speech_timestamps(audio)?;
        Ok(merge(&speech, MAX_CHUNK_S))
    }
}

impl VadRunner for SileroVadOnnx {
    fn run_step(&mut self, input: &[f32], state: &[f32]) -> Result<(f32, Vec<f32>), OnnxError> {
        if input.len() != WINDOW_LEN {
            return Err(OnnxError::InvalidInput(format!(
                "VAD window length {} != {WINDOW_LEN}",
                input.len()
            )));
        }
        if state.len() != STATE_LEN {
            return Err(OnnxError::InvalidInput(format!(
                "VAD state length {} != {STATE_LEN}",
                state.len()
            )));
        }
        let input_t = TensorRef::from_array_view(([1usize, WINDOW_LEN], input))?;
        let state_t = TensorRef::from_array_view(([2usize, 1, 128], state))?;
        let sr_t = TensorRef::from_array_view(((), &SR_SCALAR[..]))?;

        let outputs = self.session.run(ort::inputs! {
            "input" => input_t,
            "state" => state_t,
            "sr" => sr_t,
        })?;
        let (_, prob_data) = outputs["output"].try_extract_tensor::<f32>()?;
        let prob = *prob_data
            .first()
            .ok_or_else(|| OnnxError::Ort("VAD output tensor is empty".to_string()))?;
        let (_, state_data) = outputs["stateN"].try_extract_tensor::<f32>()?;
        Ok((prob, state_data.to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct FakeVadRunner {
        calls: Vec<(Vec<f32>, Vec<f32>)>,
    }

    impl FakeVadRunner {
        fn new() -> Self {
            Self { calls: Vec::new() }
        }
    }

    impl VadRunner for FakeVadRunner {
        fn run_step(&mut self, input: &[f32], state: &[f32]) -> Result<(f32, Vec<f32>), OnnxError> {
            assert_eq!(input.len(), CONTEXT + CHUNK);
            assert_eq!(state.len(), STATE_LEN);
            self.calls.push((input.to_vec(), state.to_vec()));
            let prob = *input.last().unwrap();
            let next_state: Vec<f32> = state.iter().map(|&v| v + 1.0).collect();
            Ok((prob, next_state))
        }
    }

    #[test]
    fn windows_carry_64_samples_of_context_and_the_state() {
        let audio: Vec<f32> = (1..=1200).map(|i| i as f32).collect();
        let mut runner = FakeVadRunner::new();
        let probs = probabilities_with(&audio, &mut runner).unwrap();
        assert_eq!(runner.calls.len(), 3);

        let (first, first_state) = &runner.calls[0];
        let (second, second_state) = &runner.calls[1];
        let (third, third_state) = &runner.calls[2];

        assert_eq!(&first[..CONTEXT], vec![0.0_f32; CONTEXT].as_slice());
        assert_eq!(&first[CONTEXT..], &audio[..512]);
        assert_eq!(&second[..CONTEXT], &audio[512 - CONTEXT..512]);
        assert_eq!(&second[CONTEXT..], &audio[512..1024]);
        assert_eq!(&third[..CONTEXT], &audio[1024 - CONTEXT..1024]);
        assert_eq!(&third[CONTEXT..CONTEXT + 176], &audio[1024..]);
        assert!(third[CONTEXT + 176..].iter().all(|&v| v == 0.0));

        assert_eq!(first_state[0], 0.0);
        assert_eq!(second_state[0], 1.0);
        assert_eq!(third_state[0], 2.0);
        assert_eq!(probs, vec![512.0, 1024.0, 0.0]);
    }

    #[test]
    fn empty_audio_has_no_windows() {
        let mut runner = FakeVadRunner::new();
        let probs = probabilities_with(&[], &mut runner).unwrap();
        assert!(probs.is_empty());
        assert!(runner.calls.is_empty());
    }

    #[test]
    fn load_reports_missing_marker_before_initializing_runtime() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tractus_vad_missing_{uniq}"));
        fs::create_dir_all(&dir).unwrap();
        let err = match SileroVadOnnx::load(&dir, None) {
            Ok(_) => panic!("expected MissingFiles error"),
            Err(e) => e,
        };
        let _ = fs::remove_dir_all(&dir);
        match err {
            OnnxError::MissingFiles { files, .. } => assert_eq!(files, vec![MARKER]),
            other => panic!("unexpected error: {other:?}"),
        }
    }
}
