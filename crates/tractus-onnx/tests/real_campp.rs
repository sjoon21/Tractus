//! 실제 CAM++ ONNX 모델로 Python `voices.VoiceEmbedder`와의 코사인 유사도(≥ 0.9999)를 검증한다.
//! 실행: `cargo test --locked -p tractus-onnx --test real_campp -- --ignored --nocapture`

use std::path::{Path, PathBuf};
use std::process::Command;
use tractus_core::fbank::kaldi_fbank;
use tractus_core::voices::{unit_vec, VoiceEmbedder};
use tractus_onnx::campp::CamppEmbedder;

fn default_models_dir() -> PathBuf {
    if let Ok(p) = std::env::var("TRACTUS_MODELS_DIR") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    let home = std::env::var("HOME").expect("HOME set");
    PathBuf::from(home).join("Library/Application Support/dev.tractus.app/models")
}

fn read_wav_16k_mono_f32(path: &Path) -> Vec<f32> {
    let bytes = std::fs::read(path).expect("read wav");
    assert!(bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE");
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let data_start = pos + 8;
        let data_end = (data_start + size).min(bytes.len());
        if id == b"data" {
            return bytes[data_start..data_end]
                .as_chunks::<2>().0.iter()
                .map(|c| f32::from(i16::from_le_bytes([c[0], c[1]])) / 32768.0)
                .collect();
        }
        pos = data_start + ((size + 1) & !1);
    }
    panic!("WAV missing data chunk: {}", path.display());
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

#[test]
#[ignore = "requires local 3dspeaker-campplus-zh-en ONNX model, macOS say, and .venv python"]
fn real_campp_matches_python_voice_embedder_above_09999() {
    let models_dir = default_models_dir();
    let embedder = CamppEmbedder::load_from_models_dir(&models_dir, None)
        .expect("load CAM++")
        .expect("CAM++ model must be installed");

    let tmp = std::env::temp_dir().join(format!("tractus_real_campp_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let lines = [
        "안녕하세요. 오늘 회의는 다음 분기 예산 검토입니다. 먼저 인건비부터 보겠습니다.",
        "서버는 십일월에 교체합니다. 장비 비용은 지난 분기와 거의 같습니다.",
    ];
    let voices = ["Yuna", "Grandpa (한국어(한국))"];

    let mut wavs = Vec::new();
    let mut rust_embs = Vec::new();
    let mut rust_fbank_max_shape = Vec::new();

    for voice in voices {
        for line in lines {
            let wav = tmp.join(format!("{}.wav", wavs.len()));
            let status = Command::new("say")
                .args(["-v", voice, "-o"])
                .arg(&wav)
                .args(["--data-format=LEI16@16000", line])
                .status()
                .expect("run say");
            assert!(status.success(), "say failed for {voice}");
            let pcm = read_wav_16k_mono_f32(&wav);
            let t0 = std::time::Instant::now();
            let (frames, _) = kaldi_fbank(&pcm);
            let t_fb = t0.elapsed();
            let t1 = std::time::Instant::now();
            let emb = embedder.embed(&pcm).expect("rust embed");
            let t_emb = t1.elapsed();
            let norm: f32 = emb.iter().map(|x| x * x).sum::<f32>().sqrt();
            assert!((norm - 1.0).abs() < 1e-4, "norm={norm}");
            assert_eq!(emb.len(), 192);
            eprintln!(
                "clip {} ({voice}): samples={}, frames={frames}, fbank={:.2?}, campp_total={:.2?}",
                wavs.len(),
                pcm.len(),
                t_fb,
                t_emb
            );
            rust_fbank_max_shape.push(frames);
            rust_embs.push(emb);
            wavs.push(wav);
        }
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let py = root.join(".venv/bin/python");
    let py_script = r#"
import json, sys, wave, numpy as np
from pathlib import Path
from tractus import voices

model_dir = Path(sys.argv[1])
emb = voices.load_embedder(model_dir)
out = []
for p in sys.argv[2:]:
    with wave.open(p, "rb") as w:
        raw = w.readframes(w.getnframes())
    pcm = np.frombuffer(raw, dtype=np.int16).astype(np.float32) / 32768.0
    out.append(emb.embed(pcm).tolist())
print(json.dumps(out))
"#;
    let output = Command::new(&py)
        .arg("-c")
        .arg(py_script)
        .arg(&models_dir)
        .args(&wavs)
        .output()
        .expect("run python reference embedder");
    assert!(
        output.status.success(),
        "python failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let py_embs: Vec<Vec<f32>> =
        serde_json::from_slice(&output.stdout).expect("parse python embeddings");
    assert_eq!(py_embs.len(), rust_embs.len());

    let mut min_cos = f32::INFINITY;
    for (idx, (re, pe)) in rust_embs.iter().zip(py_embs.iter()).enumerate() {
        let pe_u = unit_vec(pe);
        let cos = dot(re, &pe_u);
        eprintln!("clip {idx}: rust vs python cosine = {cos:.8}");
        assert!(cos >= 0.9999, "clip {idx} cosine {cos} < 0.9999");
        min_cos = min_cos.min(cos);
    }

    // 동일 화자 쌍이 서로 다른 화자 쌍보다 높아야 한다
    let same = dot(&rust_embs[0], &rust_embs[1]).min(dot(&rust_embs[2], &rust_embs[3]));
    let diff = dot(&rust_embs[0], &rust_embs[2])
        .max(dot(&rust_embs[0], &rust_embs[3]))
        .max(dot(&rust_embs[1], &rust_embs[2]))
        .max(dot(&rust_embs[1], &rust_embs[3]));
    eprintln!("summary: min_cos_vs_py={min_cos:.8}, same_speaker={same:.4}, diff_speaker={diff:.4}");
    assert!(same > diff, "expected same ({same}) > diff ({diff})");

    let _ = std::fs::remove_dir_all(&tmp);
}
