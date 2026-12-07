//! 실제 macOS `Nemotron-3-Diarization` MLX · 실시간 `NemotronSpeakerTrack` · `tractus-diar` 1:1 동등성 검증 (`#[ignore]`):
//! 1. `NemotronDiarizerMlx` (Offline) vs `tractus.diarize.Diarizer` (2화자 교대 대화) + `0B` 메모리 해제
//! 2. `NemotronDiarizerMlx` (`Low` 스트리밍 + FIFO 넘침 + AOSC 압축) vs Python `set_streaming_config("low")` + `0B` 메모리 해제
//! 3. `Live` E2E (`SileroVadMlx` + `Qwen3AsrMlx` + `NemotronSpeakerTrack`) -> `Final.speaker == Some("S1")` + `0B` 메모리 해제
//! 4. `FluidDiarizer` 실제 `tractus-diar` 바이너리 오프라인 계약 (깨진 모델 시 받지 않고 종료 코드 1)
//!
//! 실행: `cargo test --locked -p tractus-mlx --test real_diarize_mlx -- --ignored --nocapture`

#[cfg(target_os = "macos")]
mod mac {
    use serde::Deserialize;
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::Mutex;
    use std::time::Instant;
    use tractus_core::diarize::{
        encode_wav_16k_i16, DiarizerBackend, FluidDiarizer, Turn, FLUID_FILES, MODEL_DIR as DIAR_DIR,
        SR,
    };
    use tractus_core::live::{encode_wav_48k_i16, CutKind, Live, LiveEvent, LiveMessages, Mixer, WavTail};
    use tractus_mlx::asr::load_transcriber;
    use tractus_mlx::nemotron::{NemotronDiarizerMlx, NemotronSpeakerTrack, StreamingPreset};
    use tractus_mlx::silero_vad::{SileroVadMlx, MODEL_DIR as VAD_DIR};
    use tractus_mlx::{active_memory_bytes, clear_cache, peak_memory_bytes};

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

    fn read_wav_mono_f32(path: &Path) -> Vec<f32> {
        let bytes = fs::read(path).expect("read wav");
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

    fn say_wav(voice: &str, rate: u32, text: &str, path: &Path) {
        let status = Command::new("/usr/bin/say")
            .args(["-v", voice, "-o"])
            .arg(path)
            .args([&format!("--data-format=LEI16@{rate}"), text])
            .status()
            .expect("run /usr/bin/say");
        assert!(status.success(), "say failed for {voice}");
    }

    fn build_two_speaker_dialogue(tmp: &Path, repeat_rounds: usize) -> (PathBuf, Vec<f32>) {
        let y1 = tmp.join("yuna_1.wav");
        let g1 = tmp.join("grandpa_1.wav");
        say_wav(
            "Yuna",
            16_000,
            "안녕하세요. 오늘 트랙투스 주간 회의에서는 새 화자 분리 엔진 일정을 확인합니다.",
            &y1,
        );
        say_wav(
            "Grandpa (한국어(한국))",
            16_000,
            "네, 반갑습니다. 지난주 배포 후 안정성 지표와 메모리 사용량을 바로 공유하겠습니다.",
            &g1,
        );
        let p_y = read_wav_mono_f32(&y1);
        let p_g = read_wav_mono_f32(&g1);
        let gap = vec![0.0_f32; SR / 2]; // 0.5초 무음
        let mut pcm = Vec::new();
        for _ in 0..repeat_rounds {
            pcm.extend_from_slice(&p_y);
            pcm.extend_from_slice(&gap);
            pcm.extend_from_slice(&p_g);
            pcm.extend_from_slice(&gap);
        }
        let wav = tmp.join(format!("dialogue_{repeat_rounds}.wav"));
        fs::write(&wav, encode_wav_16k_i16(&pcm)).unwrap();
        (wav, pcm)
    }

    #[derive(Deserialize)]
    struct PyDiarizeOut {
        n_frames: usize,
        n_speakers: usize,
        probs: Vec<f32>,
        turns: Vec<Turn>,
    }

    fn run_python_nemotron(model_dir: &Path, wav: &Path, preset: Option<&str>) -> PyDiarizeOut {
        let root = repo_root();
        let py = root.join(".venv/bin/python3");
        let preset_call = match preset {
            Some(name) => format!("d.model.set_streaming_config({name:?})"),
            None => "pass".to_string(),
        };
        let script = [
            "import json, wave, numpy as np",
            "from pathlib import Path",
            "from tractus.diarize import Diarizer, smooth",
            &format!("with wave.open(r'{}', 'rb') as w:", wav.display()),
            "    pcm = np.frombuffer(w.readframes(w.getnframes()), dtype='<i2').astype(np.float32) / 32768.0",
            &format!("d = Diarizer(Path(r'{}'))", model_dir.display()),
            &preset_call,
            "res = d.model.generate(pcm)",
            "probs = np.asarray(res.speaker_probs, dtype=np.float32)",
            "turns = [{'start': s, 'end': e, 'speaker': k} for s, e, k in smooth(probs, d.stride)]",
            "print(json.dumps({'n_frames': int(probs.shape[0]), 'n_speakers': int(probs.shape[1]), 'probs': probs.reshape(-1).tolist(), 'turns': turns}))",
        ]
        .join("\n");
        let out = Command::new(&py)
            .env("PYTHONPATH", root.join("src"))
            .args(["-c", &script])
            .output()
            .expect("run .venv/bin/python3");
        assert!(
            out.status.success(),
            "python nemotron failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("parse python nemotron JSON")
    }

    #[test]
    #[ignore = "requires local nemotron-3-diarization MLX model, /usr/bin/say, and .venv python"]
    fn nemotron_real_two_speakers_matches_python() {
        let _guard = MLX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let diar_dir = default_models_dir().join(DIAR_DIR);
        assert!(
            diar_dir.join("model.safetensors").is_file(),
            "missing {}",
            diar_dir.display()
        );

        let tmp = std::env::temp_dir().join(format!("tractus_real_nemo_2spk_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let (wav, pcm) = build_two_speaker_dialogue(&tmp, 2); // 약 15~20초 교대 대화
        let py = run_python_nemotron(&diar_dir, &wav, None);

        clear_cache().unwrap();
        let base_mem = active_memory_bytes().unwrap();

        let t_load = Instant::now();
        let mut rs = NemotronDiarizerMlx::load(&diar_dir).expect("load NemotronDiarizerMlx");
        let load_s = t_load.elapsed().as_secs_f64();

        let t_run = Instant::now();
        let (rs_nf, rs_probs) = rs.generate_probs(&pcm).expect("rust generate_probs");
        let rs_turns = rs.diarize(&pcm, None).expect("rust diarize");
        let run_s = t_run.elapsed().as_secs_f64();

        assert_eq!(rs_nf, py.n_frames, "frame count mismatch");
        assert_eq!(rs.config.num_speakers, py.n_speakers);
        assert_eq!(rs_probs.len(), py.probs.len());

        let (sum_diff, max_diff) = rs_probs
            .iter()
            .zip(py.probs.iter())
            .fold((0.0_f64, 0.0_f32), |(sum, mx), (&a, &b)| {
                let d = (a - b).abs();
                (sum + f64::from(d), mx.max(d))
            });
        let mean_diff = sum_diff / (rs_probs.len().max(1) as f64);
        eprintln!(
            "[Nemotron Offline] audio={:.2}s load={load_s:.2}s run={run_s:.2}s frames={rs_nf} mean_diff={mean_diff:.6} max_diff={max_diff:.6} peak={:?}",
            (pcm.len() as f64) / (SR as f64),
            peak_memory_bytes()
        );
        eprintln!("  py_turns={:?}", py.turns);
        eprintln!("  rs_turns={rs_turns:?}");

        assert!(mean_diff < 5e-3, "mean abs diff {mean_diff} >= 5e-3");
        assert_eq!(rs_turns.len(), py.turns.len(), "turn count mismatch");
        for (rt, pt) in rs_turns.iter().zip(py.turns.iter()) {
            assert_eq!(rt.speaker, pt.speaker, "speaker label mismatch");
            assert!((rt.start - pt.start).abs() <= 0.10, "start diff: rs={rt:?} py={pt:?}");
            assert!((rt.end - pt.end).abs() <= 0.10, "end diff: rs={rt:?} py={pt:?}");
        }

        drop(rs);
        clear_cache().unwrap();
        assert_eq!(active_memory_bytes().unwrap(), base_mem, "Nemotron memory leaked");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    #[ignore = "requires local nemotron-3-diarization MLX model, /usr/bin/say, and .venv python"]
    fn nemotron_real_low_streaming_aosc_matches_python() {
        let _guard = MLX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let diar_dir = default_models_dir().join(DIAR_DIR);
        assert!(diar_dir.join("model.safetensors").is_file());

        let tmp = std::env::temp_dir().join(format!("tractus_real_nemo_aosc_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        // Low 프리셋: fifo=264, spkcache=264, update_period=222 => 45초+ 대화에서 AOSC 압축 반드시 발동
        let (wav, pcm) = build_two_speaker_dialogue(&tmp, 5);
        assert!(pcm.len() / SR >= 40, "audio too short for AOSC overflow");
        let py = run_python_nemotron(&diar_dir, &wav, Some("low"));

        clear_cache().unwrap();
        let base_mem = active_memory_bytes().unwrap();

        let mut rs = NemotronDiarizerMlx::load(&diar_dir).expect("load NemotronDiarizerMlx");
        rs.set_streaming_config(StreamingPreset::Low);
        let t0 = Instant::now();
        let (rs_nf, rs_probs) = rs.generate_probs(&pcm).expect("rust low generate_probs");
        let rs_turns = rs.diarize(&pcm, None).expect("rust low diarize");
        let elapsed = t0.elapsed().as_secs_f64();

        assert_eq!(rs_nf, py.n_frames, "low frame count mismatch");
        assert_eq!(rs_probs.len(), py.probs.len());

        let (sum_diff, max_diff) = rs_probs
            .iter()
            .zip(py.probs.iter())
            .fold((0.0_f64, 0.0_f32), |(sum, mx), (&a, &b)| {
                let d = (a - b).abs();
                (sum + f64::from(d), mx.max(d))
            });
        let mean_diff = sum_diff / (rs_probs.len().max(1) as f64);
        eprintln!(
            "[Nemotron Low+AOSC] audio={:.2}s elapsed={elapsed:.2}s frames={rs_nf} mean_diff={mean_diff:.6} max_diff={max_diff:.6}",
            (pcm.len() as f64) / (SR as f64)
        );
        eprintln!("  py_turns={:?}", py.turns);
        eprintln!("  rs_turns={rs_turns:?}");

        assert!(mean_diff < 1e-2, "low mean abs diff {mean_diff} >= 1e-2");
        assert_eq!(rs_turns.len(), py.turns.len(), "low turn count mismatch");
        for (rt, pt) in rs_turns.iter().zip(py.turns.iter()) {
            assert_eq!(rt.speaker, pt.speaker, "low speaker label mismatch");
            assert!((rt.start - pt.start).abs() <= 0.15, "low start diff: rs={rt:?} py={pt:?}");
            assert!((rt.end - pt.end).abs() <= 0.15, "low end diff: rs={rt:?} py={pt:?}");
        }

        drop(rs);
        clear_cache().unwrap();
        assert_eq!(active_memory_bytes().unwrap(), base_mem, "Nemotron AOSC leaked");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    #[ignore = "requires local silero-vad-v6, qwen3-asr, and nemotron-3-diarization MLX models"]
    fn live_streaming_e2e_with_real_vad_asr_and_nemotron_speakers() {
        let _guard = MLX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let models_dir = default_models_dir();
        let vad_dir = models_dir.join(VAD_DIR);
        let diar_dir = models_dir.join(DIAR_DIR);
        let asr_dir = if models_dir.join("qwen3-asr-0.6b-8bit/model.safetensors").is_file() {
            models_dir.join("qwen3-asr-0.6b-8bit")
        } else {
            models_dir.join("qwen3-asr-1.7b-ko-8bit")
        };

        let tmp = std::env::temp_dir().join(format!("tractus_real_live_diar_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let speech48 = tmp.join("speech48.wav");
        say_wav(
            "Yuna",
            48_000,
            "안녕하세요. 실시간 자막과 화자 분리를 함께 테스트합니다. 트랙투스 회의 기록을 시작합니다.",
            &speech48,
        );
        let mic = tmp.join("mic.wav");
        fs::copy(&speech48, &mic).unwrap();
        let silence = vec![0_i16; 96_000]; // 2.0초 48kHz 무음 (Low 1.04s 룩어헤드 + 발화 종료 충분 확보)
        let sil_wav = encode_wav_48k_i16(&silence);
        let sil_pcm_bytes = &sil_wav[44..];

        clear_cache().unwrap();
        let base_mem = active_memory_bytes().unwrap();

        let mut vad = SileroVadMlx::load(&vad_dir).expect("load SileroVadMlx");
        let mut tr = load_transcriber(&asr_dir).expect("load ASR backend");
        let tracker = NemotronSpeakerTrack::load(&diar_dir).expect("load NemotronSpeakerTrack");
        let mut events: Vec<LiveEvent> = Vec::new();
        let clock_start = Instant::now();

        {
            let mixer = Mixer::new(vec![WavTail::new(mic.clone())]);
            let mut lv = Live::new(
                mixer,
                |frame| vad.prob_window(frame).map_err(|e| e.to_string()),
                |pcm| tr.transcribe(pcm, Some("ko"), None).map(|s| s.text),
                |ev| events.push(ev),
                || clock_start.elapsed().as_secs_f64(),
                LiveMessages::korean(),
                Some(Box::new(tracker)),
            );
            assert!(lv.step().unwrap());
            let mut f = OpenOptions::new().append(true).open(&mic).unwrap();
            f.write_all(sil_pcm_bytes).unwrap();
            assert!(lv.step().unwrap());
            lv.finish().unwrap();
            eprintln!("[Live+Nemotron E2E] stats={:?}", lv.stats());
        }

        let finals: Vec<&LiveEvent> = events
            .iter()
            .filter(|e| matches!(e, LiveEvent::Live { kind: CutKind::Final, .. }))
            .collect();
        eprintln!("[Live+Nemotron E2E] finals={finals:?}");
        assert!(!finals.is_empty(), "expected at least one final live utterance");
        let has_s1 = finals.iter().any(|ev| {
            matches!(
                ev,
                LiveEvent::Live {
                    speaker: Some(spk),
                    text,
                    ..
                } if spk == "S1" && !text.trim().is_empty()
            )
        });
        assert!(has_s1, "expected speaker S1 on Final utterance: {finals:?}");

        drop(tr);
        drop(vad);
        clear_cache().unwrap();
        assert_eq!(active_memory_bytes().unwrap(), base_mem, "Live+Nemotron leaked");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    #[ignore = "requires local recorder/diar/.build/release/tractus-diar binary"]
    fn fluid_real_helper_contract_on_broken_models() {
        let bin = repo_root().join("recorder/diar/.build/release/tractus-diar");
        if !bin.is_file() {
            eprintln!("[Fluid] skipping: missing {}", bin.display());
            return;
        }
        let tmp = std::env::temp_dir().join(format!("tractus_real_fluid_contract_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let model_dir = tmp.join("models/speaker-diarization");
        for f in FLUID_FILES {
            fs::create_dir_all(model_dir.join(f)).unwrap();
        }
        let collect_tree = |root: &Path| -> Vec<PathBuf> {
            let mut items = Vec::new();
            for entry in fs::read_dir(root).unwrap() {
                let p = entry.unwrap().path();
                items.push(p.strip_prefix(root).unwrap().to_path_buf());
            }
            items.sort();
            items
        };
        let before = collect_tree(&model_dir);

        let mut fd = FluidDiarizer::new(bin, model_dir.clone());
        let err = fd.diarize(&vec![0.0_f32; SR], Some(12)).unwrap_err();
        eprintln!("[Fluid broken contract] err={err}");
        assert!(err.contains("종료 코드 1"), "unexpected error: {err}");
        assert!(err.contains("download"), "missing download hint: {err}");
        assert_eq!(collect_tree(&model_dir), before);
        let _ = fs::remove_dir_all(&tmp);
    }
}
