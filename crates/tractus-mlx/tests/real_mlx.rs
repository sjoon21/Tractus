//! 실제 macOS MLX 모델 1:1 동등성 검증 (`#[ignore]`):
//! 1. Silero VAD v6 (`silero-vad-v6`) vs `tractus.vad` / `mlx_audio.vad`
//! 2. Qwen3-Embedding-0.6B-8bit (`qwen3-embedding-0.6b-8bit`) vs `tractus.embed` + 해제 후 active memory == 0
//! 3. CAM++ ONNX-on-MLX (`3dspeaker-campplus-zh-en`) vs `tractus.voices` (Python `onnx_mlx`)
//!
//! 실행: `cargo test --locked -p tractus-mlx --test real_mlx -- --ignored --nocapture`

#[cfg(target_os = "macos")]
mod mac {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::Mutex;
    use tractus_core::voices::{unit_vec, VoiceEmbedder};
    use tractus_mlx::onnx_mlx::CamppMlxEmbedder;
    use tractus_mlx::qwen3_embed::{LazyMlxEmbedder, Qwen3EmbedMlx, MODEL_DIR as EMBED_DIR};
    use tractus_mlx::silero_vad::{SileroVadMlx, MAX_CHUNK_S, MODEL_DIR as VAD_DIR};
    use tractus_mlx::{active_memory_bytes, cache_memory_bytes, clear_cache, peak_memory_bytes, CACHE_LIMIT_BYTES};

    static MLX_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn repo_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf()
    }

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

    fn write_wav_16k_mono_f32(path: &Path, samples: &[f32]) {
        let data_bytes = (samples.len() * 2) as u32;
        let riff_size = 36 + data_bytes;
        let mut buf = Vec::with_capacity(44 + data_bytes as usize);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&riff_size.to_le_bytes());
        buf.extend_from_slice(b"WAVEfmt ");
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&16000u32.to_le_bytes());
        buf.extend_from_slice(&32000u32.to_le_bytes());
        buf.extend_from_slice(&2u16.to_le_bytes());
        buf.extend_from_slice(&16u16.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_bytes.to_le_bytes());
        for &s in samples {
            let q = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            buf.extend_from_slice(&q.to_le_bytes());
        }
        std::fs::write(path, buf).expect("write wav");
    }

    fn say_wav(voice: &str, text: &str, path: &Path) -> Vec<f32> {
        let status = Command::new("/usr/bin/say")
            .args(["-v", voice, "-o"])
            .arg(path)
            .args(["--data-format=LEI16@16000", text])
            .status()
            .expect("run /usr/bin/say");
        assert!(status.success(), "say failed for {voice}");
        read_wav_16k_mono_f32(path)
    }

    fn dot(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
    }

    #[test]
    #[ignore = "requires local silero-vad-v6 MLX model, /usr/bin/say, and .venv python"]
    fn real_silero_vad_matches_python() {
        let _guard = MLX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let models_dir = default_models_dir();
        let vad_dir = models_dir.join(VAD_DIR);
        let mut vad = SileroVadMlx::load(&vad_dir).expect("load SileroVadMlx");

        let tmp = std::env::temp_dir().join(format!("tractus_real_vad_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let p1 = say_wav("Yuna", "안녕하세요. 오늘 회의는 다음 분기 예산 검토입니다.", &tmp.join("p1.wav"));
        let p2 = say_wav("Yuna", "잠시 멈춘 뒤 서버 교체 일정을 계속 확인하겠습니다.", &tmp.join("p2.wav"));

        let mut pcm = Vec::new();
        pcm.extend_from_slice(&vec![0.0_f32; 8000]);
        pcm.extend_from_slice(&p1);
        pcm.extend_from_slice(&vec![0.0_f32; 24000]);
        pcm.extend_from_slice(&p2);
        pcm.extend_from_slice(&vec![0.0_f32; 4000]);
        let combined = tmp.join("combined.wav");
        write_wav_16k_mono_f32(&combined, &pcm);

        let t0 = std::time::Instant::now();
        let rust_probs = vad.probabilities(&pcm).expect("rust vad probs");
        let rust_speech = vad.speech_timestamps(&pcm).expect("rust speech");
        let rust_chunks = vad.find_chunks(&pcm, MAX_CHUNK_S).expect("rust chunks");
        let rust_elapsed = t0.elapsed();

        let py = repo_root().join(".venv/bin/python");
        let py_script = r#"
import json, sys, wave, numpy as np
from pathlib import Path
from mlx_audio.vad.utils import load
from tractus import vad as tvad

vad_dir = Path(sys.argv[1])
wav_path = Path(sys.argv[2])
with wave.open(str(wav_path), "rb") as w:
    raw = w.readframes(w.getnframes())
pcm = np.frombuffer(raw, dtype=np.int16).astype(np.float32) / 32768.0
model = load(str(vad_dir))
probs = model.predict_proba(pcm, sample_rate=16000)
speech = [(t["start"], t["end"]) for t in model.get_speech_timestamps(pcm, sample_rate=16000)]
chunks = tvad.find_chunks(pcm, vad_dir)
print(json.dumps({"probs": np.asarray(probs).tolist(), "speech": speech, "chunks": chunks}))
"#;
        let output = Command::new(&py)
            .arg("-c")
            .arg(py_script)
            .arg(&vad_dir)
            .arg(&combined)
            .output()
            .expect("run python vad");
        assert!(
            output.status.success(),
            "python vad failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        #[derive(serde::Deserialize)]
        struct PyVad {
            probs: Vec<f32>,
            speech: Vec<(usize, usize)>,
            chunks: Vec<(usize, usize)>,
        }
        let py_res: PyVad = serde_json::from_slice(&output.stdout).expect("parse py vad json");
        assert_eq!(rust_probs.len(), py_res.probs.len());
        let max_diff = rust_probs
            .iter()
            .zip(py_res.probs.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        eprintln!(
            "Silero VAD ({} windows, {:.2}s audio): rust={rust_elapsed:.2?}, max_prob_diff={max_diff:.6e}, speech={rust_speech:?}",
            rust_probs.len(),
            pcm.len() as f64 / 16000.0,
        );
        assert!(max_diff < 1e-4, "max_prob_diff={max_diff}");
        assert_eq!(rust_speech, py_res.speech, "speech boundary mismatch");
        assert_eq!(rust_chunks, py_res.chunks, "chunk boundary mismatch");

        drop(vad);
        clear_cache().unwrap();
        assert_eq!(active_memory_bytes().unwrap(), 0);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 길이가 제각각인 배치를 여러 번 돌려도 MLX 버퍼 캐시가 상한을 넘지 않는다 (상한이 없을 때 앱 색인 한 번에 11GB가 남았다)
    #[test]
    #[ignore = "requires local qwen3-embedding-0.6b-8bit MLX model"]
    fn real_qwen3_embed_keeps_mlx_cache_under_limit() {
        let _guard = MLX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut emb = LazyMlxEmbedder::new(default_models_dir().join(EMBED_DIR));
        let texts: Vec<String> = (1..=96).map(|n| "회의 예산과 배포 일정을 다시 정리합니다. ".repeat(n % 24 + 1)).collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        for _ in 0..3 {
            emb.embed(&refs, false).unwrap();
            let cache = cache_memory_bytes().unwrap();
            // MLX는 넘친 캐시를 다음 할당 때 줄이므로 버퍼 하나만큼은 잠깐 넘을 수 있다
            assert!(cache <= CACHE_LIMIT_BYTES + CACHE_LIMIT_BYTES / 4, "MLX cache {cache} B > limit {CACHE_LIMIT_BYTES} B");
        }
        emb.unload();
    }

    #[test]
    #[ignore = "requires local qwen3-embedding-0.6b-8bit MLX model and .venv python"]
    fn real_qwen3_embed_matches_python_and_releases_memory() {
        let _guard = MLX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let models_dir = default_models_dir();
        let embed_dir = models_dir.join(EMBED_DIR);

        clear_cache().unwrap();
        let base_active = active_memory_bytes().unwrap();

        let passages = [
            "다음 분기 쿠버네티스 배포 일정은 금요일 오후 두 시에 확정합니다.",
            "서버 교체 예산은 지난 분기와 동일하게 책정하되 SSD 용량만 두 배로 늘립니다.",
            "The quarterly budget review covers infrastructure upgrades and staffing costs.",
            "",
        ];
        let queries = [
            "배포 일정이 언제인가요?",
            "quarterly budget infrastructure",
        ];

        let mut lazy = LazyMlxEmbedder::new(embed_dir.clone());
        assert!(!lazy.is_loaded());
        let _id = lazy.model_id();
        assert!(!lazy.is_loaded());

        let t0 = std::time::Instant::now();
        let rust_p = lazy.embed(&passages, false).expect("rust passages");
        assert!(lazy.is_loaded());
        let rust_q = lazy.embed(&queries, true).expect("rust queries");
        let rust_elapsed = t0.elapsed();

        for (i, v) in rust_p.iter().chain(rust_q.iter()).enumerate() {
            assert_eq!(v.len(), 1024);
            let norm = dot(v, v).sqrt();
            assert!((norm - 1.0).abs() < 1e-4, "vec {i} norm={norm}");
        }

        let active_loaded = active_memory_bytes().unwrap();
        let peak_loaded = peak_memory_bytes().unwrap();
        lazy.unload();
        drop(lazy);
        clear_cache().unwrap();
        let active_after = active_memory_bytes().unwrap();
        eprintln!(
            "Qwen3-Embedding memory: base={base_active}, loaded={active_loaded}, peak={peak_loaded}, after_drop={active_after}, elapsed={rust_elapsed:.2?}"
        );
        assert_eq!(active_after, 0, "active memory leaked: {active_after} bytes");

        // Compare directly loaded model as well against Python tractus.embed
        let direct = Qwen3EmbedMlx::load(&embed_dir).expect("load direct");
        let direct_p = direct.embed(&passages, false).unwrap();
        assert_eq!(direct_p, rust_p);
        drop(direct);
        clear_cache().unwrap();
        assert_eq!(active_memory_bytes().unwrap(), 0);

        let py = repo_root().join(".venv/bin/python");
        let py_script = r#"
import json, sys
from pathlib import Path
from tractus.embed import Embedder

req = json.loads(sys.argv[2])
emb = Embedder(Path(sys.argv[1]))
out = {
    "passages": emb.embed(req["passages"], is_query=False).tolist(),
    "queries": emb.embed(req["queries"], is_query=True).tolist(),
}
print(json.dumps(out))
"#;
        let payload = serde_json::json!({
            "passages": passages,
            "queries": queries,
        });
        let output = Command::new(&py)
            .arg("-c")
            .arg(py_script)
            .arg(&embed_dir)
            .arg(payload.to_string())
            .output()
            .expect("run python embedder");
        assert!(
            output.status.success(),
            "python embedder failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        #[derive(serde::Deserialize)]
        struct PyEmb {
            passages: Vec<Vec<f32>>,
            queries: Vec<Vec<f32>>,
        }
        let py_res: PyEmb = serde_json::from_slice(&output.stdout).expect("parse py emb json");
        for (i, (r, p)) in rust_p
            .iter()
            .chain(rust_q.iter())
            .zip(py_res.passages.iter().chain(py_res.queries.iter()))
            .enumerate()
        {
            let cos = dot(r, &unit_vec(p));
            eprintln!("Qwen3-Embedding vec {i}: rust vs python cosine = {cos:.8}");
            assert!(cos >= 0.9999, "vec {i} cosine {cos} < 0.9999");
        }
    }

    #[test]
    #[ignore = "requires local 3dspeaker-campplus-zh-en model, /usr/bin/say, and .venv python"]
    fn real_campp_mlx_matches_python() {
        let _guard = MLX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let models_dir = default_models_dir();
        let embedder = CamppMlxEmbedder::load_from_models_dir(&models_dir)
            .expect("load CAM++ MLX")
            .expect("CAM++ model must be installed");

        let tmp = std::env::temp_dir().join(format!("tractus_real_campp_mlx_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let lines = [
            "안녕하세요. 오늘 회의는 다음 분기 예산 검토입니다. 먼저 인건비부터 보겠습니다.",
            "서버는 십일월에 교체합니다. 장비 비용은 지난 분기와 거의 같습니다.",
        ];
        let voices = ["Yuna", "Grandpa (한국어(한국))"];

        let mut wavs = Vec::new();
        let mut rust_embs = Vec::new();
        for voice in voices {
            for line in lines {
                let wav = tmp.join(format!("{}.wav", wavs.len()));
                let pcm = say_wav(voice, line, &wav);
                let t0 = std::time::Instant::now();
                let emb = embedder.embed(&pcm).expect("rust campp mlx embed");
                eprintln!("clip {} ({voice}): rust campp_mlx={:.2?}", wavs.len(), t0.elapsed());
                let norm = dot(&emb, &emb).sqrt();
                assert!((norm - 1.0).abs() < 1e-4, "norm={norm}");
                assert_eq!(emb.len(), 192);
                rust_embs.push(emb);
                wavs.push(wav);
            }
        }
        drop(embedder);
        clear_cache().unwrap();
        assert_eq!(active_memory_bytes().unwrap(), 0);

        let py = repo_root().join(".venv/bin/python");
        let py_script = r#"
import json, sys, wave, numpy as np
from pathlib import Path
from tractus import voices

emb = voices.load_embedder(Path(sys.argv[1]))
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
            .expect("run python campp");
        assert!(
            output.status.success(),
            "python campp failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let py_embs: Vec<Vec<f32>> = serde_json::from_slice(&output.stdout).unwrap();
        for (i, (r, p)) in rust_embs.iter().zip(py_embs.iter()).enumerate() {
            let cos = dot(r, &unit_vec(p));
            eprintln!("CAM++ MLX clip {i}: rust vs python cosine = {cos:.8}");
            assert!(cos >= 0.9999, "clip {i} cosine {cos} < 0.9999");
        }
        let same = dot(&rust_embs[0], &rust_embs[1]).min(dot(&rust_embs[2], &rust_embs[3]));
        let diff = dot(&rust_embs[0], &rust_embs[2])
            .max(dot(&rust_embs[0], &rust_embs[3]))
            .max(dot(&rust_embs[1], &rust_embs[2]))
            .max(dot(&rust_embs[1], &rust_embs[3]));
        eprintln!("CAM++ MLX same_speaker_min={same:.4}, diff_speaker_max={diff:.4}");
        assert!(same > diff, "same ({same}) <= diff ({diff})");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    #[ignore = "requires local kure-v3-mlx-8bit MLX model"]
    fn real_kure_v3_embed_matches_reference_and_releases_memory() {
        use tractus_mlx::kure_embed::{LazyKureMlxEmbedder, DIM, MODEL_DIR as KURE_DIR};

        let _guard = MLX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let embed_dir = std::env::var_os("TRACTUS_KURE_MLX_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| default_models_dir().join(KURE_DIR));

        clear_cache().unwrap();
        let query = "섭취량에 따라 체중 증가를 유발하는 호르몬은 무엇인가요?";
        let passages = [
            "글루카곤 유사 펩타이드-1(GLP-1)은 식사 후 장에서 분비되는 인크레틴 호르몬으로, 인슐린 분비를 촉진하고 식욕을 억제하여 체중 조절에 중요한 역할을 합니다.",
            "대한민국의 수도는 서울이며, 한강을 중심으로 강남과 강북으로 나뉩니다.",
            "양자 컴퓨터는 큐비트의 중첩과 얽힘 현상을 이용해 기존 컴퓨터보다 특정 연산을 훨씬 빠르게 수행합니다.",
        ];

        let mut lazy = LazyKureMlxEmbedder::new(embed_dir);
        assert!(!lazy.is_loaded());
        let q = lazy.embed(&[query], true).expect("kure query");
        assert!(lazy.is_loaded());
        let p_batch = lazy.embed(&passages, false).expect("kure passages batch");
        let p_single = lazy.embed(&[passages[1]], false).expect("kure passage single");

        assert_eq!(q[0].len(), DIM);
        let scores: Vec<f32> = p_batch.iter().map(|v| dot(&q[0], v)).collect();
        let batch_cos = dot(&p_batch[1], &p_single[0]);
        eprintln!("KURE-v3 MLX scores (1024d): {scores:?}, batch_cos={batch_cos:.6}");
        assert!(scores[0] > 0.30 && scores[0] > scores[1] + 0.25 && scores[0] > scores[2] + 0.25, "scores={scores:?}");
        assert!(scores[1].abs() < 0.10 && scores[2].abs() < 0.10, "scores={scores:?}");
        assert!(batch_cos >= 0.9995, "batch_cos={batch_cos}");

        lazy.unload();
        drop(lazy);
        clear_cache().unwrap();
        let active_after = active_memory_bytes().unwrap();
        assert_eq!(active_after, 0, "KURE-v3 active memory leaked: {active_after}");
    }
}
