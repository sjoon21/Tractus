//! 실제 macOS MLX ASR · ForcedAligner · Live 1:1 동등성 검증 (`#[ignore]`):
//! 1. `Qwen3-ASR 1.7B-ko-8bit` (`qwen3-asr-1.7b-ko-8bit`) vs `tractus.asr.Transcriber` + `0B` 메모리 해제
//! 2. `Qwen3-ForcedAligner-0.6B-8bit` (`qwen3-forcedaligner-0.6b-8bit`) 토큰 ID · 단어 타임스탬프 vs `tractus.align` + `0B`
//! 3. `Live` E2E (`WavTail` + `Mixer` + `Resampler` + `Segmenter` + `SileroVadMlx` + `Qwen3AsrMlx`) + `0B`
//! 4. `Whisper` (`buzzasr-korean-mlx-8bit` 설치 시) vs `tractus.asr.Transcriber` + `0B`
//!
//! 실행: `cargo test --locked -p tractus-mlx --test real_asr_mlx -- --ignored --nocapture`

#[cfg(target_os = "macos")]
mod mac {
    use serde::Deserialize;
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::Mutex;
    use std::time::Instant;
    use tractus_core::align::Word;
    use tractus_core::live::{encode_wav_48k_i16, CutKind, Live, LiveEvent, LiveMessages, Mixer, WavTail};
    use tractus_mlx::asr::load_transcriber;
    use tractus_mlx::forced_aligner::{ForcedAlignerMlx, MODEL_DIR as ALIGN_DIR};
    use tractus_mlx::qwen3_tokenizer::load_tokenizer;
    use tractus_mlx::silero_vad::{SileroVadMlx, MODEL_DIR as VAD_DIR};
    use tractus_mlx::{active_memory_bytes, clear_cache, peak_memory_bytes};

    static MLX_TEST_LOCK: Mutex<()> = Mutex::new(());
    const QWEN3_KO_DIR: &str = "qwen3-asr-1.7b-ko-8bit";
    const WHISPER_KO_DIR: &str = "buzzasr-korean-mlx-8bit";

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

    fn say_wav(voice: &str, rate: u32, text: &str, path: &Path) {
        let status = Command::new("/usr/bin/say")
            .args(["-v", voice, "-o"])
            .arg(path)
            .args([&format!("--data-format=LEI16@{rate}"), text])
            .status()
            .expect("run /usr/bin/say");
        assert!(status.success(), "say failed for {voice}");
    }

    #[derive(Deserialize)]
    struct PySeg {
        text: String,
        lang: Option<String>,
    }

    fn run_python_transcribe(model_dir: &Path, wav: &Path, lang: Option<&str>, hotwords: Option<&str>) -> PySeg {
        let root = repo_root();
        let py = root.join(".venv/bin/python3");
        let lang_arg = match lang {
            Some(l) => format!("\"{l}\""),
            None => "None".to_string(),
        };
        let hw_arg = match hotwords {
            Some(hw) => format!("{hw:?}.split(',')"),
            None => "None".to_string(),
        };
        let script = [
            "import json, wave, numpy as np",
            "from pathlib import Path",
            "from tractus.asr import Transcriber",
            &format!("with wave.open(r'{}', 'rb') as w:", wav.display()),
            "    pcm = np.frombuffer(w.readframes(w.getnframes()), dtype='<i2').astype(np.float32) / 32768.0",
            &format!("tr = Transcriber.load(Path(r'{}'))", model_dir.display()),
            &format!("seg = tr.transcribe(pcm, language={lang_arg}, hotwords={hw_arg})"),
            "print(json.dumps({'text': seg.text, 'lang': seg.lang}, ensure_ascii=False))",
        ]
        .join("\n");
        let out = Command::new(&py)
            .env("PYTHONPATH", root.join("src"))
            .args(["-c", &script])
            .output()
            .expect("run .venv/bin/python3");
        assert!(
            out.status.success(),
            "python transcribe failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        serde_json::from_str(stdout.trim()).expect("parse python seg JSON")
    }

    fn run_python_align(model_dir: &Path, wav: &Path, text: &str) -> Vec<Word> {
        let root = repo_root();
        let py = root.join(".venv/bin/python3");
        let text_json = serde_json::to_string(text).unwrap();
        let script = [
            "import json, wave, numpy as np",
            "from mlx_audio.stt.utils import load",
            "from tractus.align import Aligner",
            &format!("with wave.open(r'{}', 'rb') as w:", wav.display()),
            "    pcm = np.frombuffer(w.readframes(w.getnframes()), dtype='<i2').astype(np.float32) / 32768.0",
            &format!("al = Aligner(load(r'{}'))", model_dir.display()),
            &format!("words = al.align(pcm, {text_json})"),
            "print(json.dumps(words or [], ensure_ascii=False))",
        ]
        .join("\n");
        let out = Command::new(&py)
            .env("PYTHONPATH", root.join("src"))
            .args(["-c", &script])
            .output()
            .expect("run .venv/bin/python3");
        assert!(
            out.status.success(),
            "python align failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        serde_json::from_str(stdout.trim()).expect("parse python align JSON")
    }

    #[test]
    #[ignore = "requires local qwen3-asr-1.7b-ko-8bit MLX model, /usr/bin/say, and .venv python"]
    fn qwen3_asr_real_korean_matches_python() {
        let _guard = MLX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let model_dir = default_models_dir().join(QWEN3_KO_DIR);
        assert!(model_dir.join("model.safetensors").is_file(), "missing {}", model_dir.display());

        let tmp = std::env::temp_dir().join(format!("tractus_real_qwen3_asr_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let wav = tmp.join("ko.wav");
        say_wav("Yuna", 16000, "안녕하세요. 오늘 트랙투스 회의에서는 API 성능과 일정을 확인합니다.", &wav);
        let pcm = read_wav_16k_mono_f32(&wav);
        let hw = vec!["Tractus".to_string(), "API".to_string()];

        let py_auto = run_python_transcribe(&model_dir, &wav, None, Some("Tractus,API"));
        let py_ko = run_python_transcribe(&model_dir, &wav, Some("ko"), Some("Tractus,API"));

        let t_load = Instant::now();
        let mut tr = load_transcriber(&model_dir).expect("load Qwen3AsrMlx");
        let load_s = t_load.elapsed().as_secs_f64();

        let t_auto = Instant::now();
        let rs_auto = tr.transcribe(&pcm, None, Some(&hw)).expect("rust auto");
        let auto_s = t_auto.elapsed().as_secs_f64();

        let t_ko = Instant::now();
        let rs_ko = tr.transcribe(&pcm, Some("ko"), Some(&hw)).expect("rust ko");
        let ko_s = t_ko.elapsed().as_secs_f64();

        eprintln!(
            "[Qwen3-ASR 1.7B-ko-8bit] load={load_s:.2}s auto={auto_s:.2}s ko={ko_s:.2}s peak={:?}",
            peak_memory_bytes()
        );
        eprintln!("  py_auto=({:?}) {}", py_auto.lang, py_auto.text);
        eprintln!("  rs_auto=({:?}) {}", rs_auto.lang, rs_auto.text);
        eprintln!("  py_ko  =({:?}) {}", py_ko.lang, py_ko.text);
        eprintln!("  rs_ko  =({:?}) {}", rs_ko.lang, rs_ko.text);

        assert_eq!(rs_auto.lang, py_auto.lang, "auto language mismatch");
        assert_eq!(rs_auto.text, py_auto.text, "auto text mismatch");
        assert_eq!(rs_ko.lang, Some("ko".to_string()));
        assert_eq!(rs_ko.text, py_ko.text, "fixed ko text mismatch");

        drop(tr);
        clear_cache().unwrap();
        let leaked = active_memory_bytes().unwrap();
        assert_eq!(leaked, 0, "Qwen3AsrMlx leaked {leaked}B");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    #[ignore = "requires local qwen3-forcedaligner-0.6b-8bit MLX model, /usr/bin/say, and .venv python"]
    fn qwen3_forced_aligner_real_matches_python() {
        let _guard = MLX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let align_dir = default_models_dir().join(ALIGN_DIR);
        assert!(align_dir.join("model.safetensors").is_file(), "missing {}", align_dir.display());

        // tokenizer.json 없이 vocab.json + merges.txt + tokenizer_config.json 조립 골든 토큰 검증
        let tok = load_tokenizer(&align_dir).expect("load ForcedAligner tokenizer");
        let sample = "<|audio_start|><|audio_pad|><|audio_pad|><|audio_end|>안녕하세요<timestamp><timestamp>테스트<timestamp><timestamp>API<timestamp><timestamp>";
        let enc = tok.encode(sample, false).expect("encode golden sample");
        assert_eq!(
            enc.get_ids(),
            &[
                151669, 151676, 151676, 151670, 126246, 144370, 91145, 151705, 151705, 130229,
                53189, 151705, 151705, 7082, 151705, 151705
            ]
        );
        drop(tok);

        let tmp = std::env::temp_dir().join(format!("tractus_real_align_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let wav = tmp.join("align.wav");
        let text = "안녕하세요 오늘 회의는 다음 분기 예산 검토입니다";
        say_wav("Yuna", 16000, "안녕하세요. 오늘 회의는 다음 분기 예산 검토입니다.", &wav);
        let pcm = read_wav_16k_mono_f32(&wav);

        let py_words = run_python_align(&align_dir, &wav, text);
        assert!(!py_words.is_empty(), "python aligner returned empty");

        let mut aligner = ForcedAlignerMlx::load(&align_dir).expect("load ForcedAlignerMlx");
        let t0 = Instant::now();
        let rs_words = aligner.align(&pcm, text).expect("rust align").expect("words");
        let elapsed = t0.elapsed().as_secs_f64();

        eprintln!(
            "[ForcedAligner 0.6B-8bit] elapsed={elapsed:.3}s words={} peak={:?}",
            rs_words.len(),
            peak_memory_bytes()
        );
        assert_eq!(rs_words.len(), py_words.len(), "word count mismatch");
        for (rw, pw) in rs_words.iter().zip(py_words.iter()) {
            assert_eq!(rw.text, pw.text, "word text mismatch");
            let ds = (rw.start - pw.start).abs();
            let de = (rw.end - pw.end).abs();
            eprintln!("  {}: rs=[{:.3}, {:.3}] py=[{:.3}, {:.3}]", rw.text, rw.start, rw.end, pw.start, pw.end);
            assert!(ds <= 0.081, "start diff {ds} > 0.08s for {}", rw.text);
            assert!(de <= 0.081, "end diff {de} > 0.08s for {}", rw.text);
        }

        drop(aligner);
        clear_cache().unwrap();
        let leaked = active_memory_bytes().unwrap();
        assert_eq!(leaked, 0, "ForcedAlignerMlx leaked {leaked}B");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    #[ignore = "requires local silero-vad-v6 and qwen3-asr-1.7b-ko-8bit MLX models and /usr/bin/say"]
    fn live_streaming_e2e_with_real_vad_and_asr() {
        let _guard = MLX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let models_dir = default_models_dir();
        let vad_dir = models_dir.join(VAD_DIR);
        let asr_dir = if models_dir.join("qwen3-asr-0.6b-8bit/model.safetensors").is_file() {
            models_dir.join("qwen3-asr-0.6b-8bit")
        } else {
            models_dir.join(QWEN3_KO_DIR)
        };

        let tmp = std::env::temp_dir().join(format!("tractus_real_live_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let speech48 = tmp.join("speech48.wav");
        say_wav("Yuna", 48000, "실시간 자막 스트리밍 테스트를 지금 진행합니다.", &speech48);
        let mic = tmp.join("mic.wav");
        std::fs::copy(&speech48, &mic).unwrap();
        // 헤더의 chunk 크기를 건드리지 않고 실제 트랙처럼 뒤에 무음 0.8s를 점진 append
        let silence = vec![0_i16; 48000];
        let sil_wav = encode_wav_48k_i16(&silence);
        let sil_pcm_bytes = &sil_wav[44..];

        let mut vad = SileroVadMlx::load(&vad_dir).expect("load SileroVadMlx");
        let mut tr = load_transcriber(&asr_dir).expect("load ASR backend");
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
                None,
            );
            assert!(lv.step().unwrap());
            let mut f = OpenOptions::new().append(true).open(&mic).unwrap();
            f.write_all(sil_pcm_bytes).unwrap();
            assert!(lv.step().unwrap());
            lv.finish().unwrap();
            eprintln!("[Live E2E] stats={:?}", lv.stats());
        }

        let finals: Vec<&LiveEvent> = events
            .iter()
            .filter(|e| matches!(e, LiveEvent::Live { kind: CutKind::Final, .. }))
            .collect();
        eprintln!("[Live E2E] finals={finals:?}");
        assert!(!finals.is_empty(), "expected at least one final live utterance");
        if let LiveEvent::Live { start, end, text, .. } = finals[0] {
            assert!(*end > *start);
            assert!(!text.trim().is_empty());
        }

        drop(tr);
        drop(vad);
        clear_cache().unwrap();
        let leaked = active_memory_bytes().unwrap();
        assert_eq!(leaked, 0, "Live E2E leaked {leaked}B");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    #[ignore = "checks optional buzzasr-korean-mlx-8bit Whisper parity if installed"]
    fn whisper_real_if_installed() {
        let _guard = MLX_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let whisper_dir = default_models_dir().join(WHISPER_KO_DIR);
        if !whisper_dir.join("model.safetensors").is_file() {
            eprintln!(
                "[Whisper] skipping real-model parity: {} not installed",
                whisper_dir.display()
            );
            return;
        }

        let tmp = std::env::temp_dir().join(format!("tractus_real_whisper_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let wav = tmp.join("ko.wav");
        say_wav("Yuna", 16000, "안녕하세요. 위스퍼 모델 테스트입니다.", &wav);
        let pcm = read_wav_16k_mono_f32(&wav);

        let py = run_python_transcribe(&whisper_dir, &wav, Some("ko"), None);
        let mut tr = load_transcriber(&whisper_dir).expect("load WhisperMlx");
        let rs = tr.transcribe(&pcm, Some("ko"), None).expect("rust whisper");
        eprintln!("[Whisper] py={:?} rs={:?}", py.text, rs.text);
        assert_eq!(rs.text, py.text);

        drop(tr);
        clear_cache().unwrap();
        assert_eq!(active_memory_bytes().unwrap(), 0);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
