//! 플랫폼별 로컬 ML 백엔드 어댑터 (macOS: `tractus-mlx`, 그 외: `tractus-onnx`).

#[cfg(target_os = "macos")]
mod imp {
    use super::super::*;
    use std::io::{self, BufRead};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use tractus_core::align::align_segments;
    use tractus_core::asr::{AsrBackend, AsrOutput, Transcriber};
    use tractus_core::audio::SR;
    use tractus_core::diarize::{split_chunks, DiarizerBackend, Turn, FLUID_MIN_CLIP_S};
    use tractus_core::live::{
        self, find_tracks, CutKind, Live, LiveEvent, LiveMessages, Mixer, SpeakerTracker, WavTail,
        POLL_S,
    };
    use tractus_core::models_registry::{FLUID_DIR, STANDARD_MIN_MEMORY};
    use tractus_core::voices::VoiceEmbedder;
    use tractus_mlx::asr::MlxAsrBackend;
    use tractus_mlx::forced_aligner::ForcedAlignerMlx;
    use tractus_mlx::nemotron::{NemotronDiarizerMlx, NemotronSpeakerTrack};
    use tractus_mlx::onnx_mlx::CamppMlxEmbedder;
    use tractus_mlx::silero_vad::SileroVadMlx;

    pub type PlatformAsr = MlxAsrBackend;
    pub type PlatformVoiceEmbedder = CamppMlxEmbedder;

    pub fn load_voice_embedder(models_dir: &Path) -> Result<PlatformVoiceEmbedder, String> {
        CamppMlxEmbedder::load_from_models_dir(models_dir)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "화자 목소리 모델이 없습니다".to_string())
    }

    pub fn load_voice_embedder_trait(emb: &PlatformVoiceEmbedder) -> &dyn VoiceEmbedder {
        emb
    }

    pub fn run_vad(vad_dir: &Path, pcm: &[f32], max_s: f64) -> Result<Vec<(usize, usize)>, String> {
        let mut vad = SileroVadMlx::load(vad_dir).map_err(|e| e.to_string())?;
        vad.find_chunks(pcm, max_s).map_err(|e| e.to_string())
    }

    pub fn load_asr(model_dir: &Path) -> Result<Transcriber<PlatformAsr>, String> {
        tractus_mlx::asr::load_transcriber(model_dir).map_err(|e| e.to_string())
    }

    pub fn run_diarize(
        env: &ResolvedEnv,
        raw_chunks: &[(usize, usize)],
        pcm: &[f32],
        mode: &str,
        max_speakers: Option<usize>,
        events: bool,
    ) -> Result<DiarizeOutcome, CliErr> {
        let doc = env.doctor_env();
        let dur = pcm.len() as f64 / SR as f64;
        let fluid_dir = env.models_dir.join(FLUID_DIR);
        let fluid_ok = doc.diar_bin.is_file() && diarize::fluid_models_ok(&fluid_dir);
        let nem_dir = env.models_dir.join(diarize::MODEL_DIR);
        let nem_ok = find_model(
            "diarizer",
            &env.models_dir,
            Platform::current(),
            &model_words(env.lang_en),
        )
        .is_some_and(|m| usable(&m, &env.models_dir, doc.diar_bin_opt()));

        let run_fluid = |bin: &Path| -> Result<(Vec<Turn>, Value), String> {
            let mut f = diarize::load_fluid(bin, &fluid_dir)
                .ok_or_else(|| "Fluid 화자 분리 모델을 불러오지 못했습니다".to_string())?;
            let turns = f.diarize(pcm, max_speakers)?;
            let info = serde_json::to_value(f.info()).map_err(|e| e.to_string())?;
            Ok((turns, info))
        };

        let run_nemotron = || -> Result<(Vec<Turn>, Value), String> {
            let mut n = NemotronDiarizerMlx::load(&nem_dir).map_err(|e| e.to_string())?;
            let turns = n.diarize(pcm, max_speakers)?;
            let info = serde_json::to_value(n.info()).map_err(|e| e.to_string())?;
            Ok((turns, info))
        };

        let warn = |code: &str, message: &str| {
            emit_event(events, json!({"event": "warn", "code": code, "message": message}));
            eprintln!("{message}");
        };

        let picked: Option<(Vec<Turn>, Value)> = match mode {
            "fluid" => {
                if dur < FLUID_MIN_CLIP_S {
                    warn(
                        "fluid_short_clip",
                        msg(
                            env.lang_en,
                            "짧은 녹음(60초 미만)이라 Fluid 화자 구분이 정확하지 않을 수 있습니다.",
                            "Short recording (<60s): Fluid diarization may be less accurate.",
                        ),
                    );
                }
                if !fluid_ok {
                    return Err((
                        "Fluid 화자 분리 모델이나 실행 파일이 없습니다".to_string(),
                        "model_missing",
                        2,
                    ));
                }
                Some(run_fluid(&doc.diar_bin).map_err(|e| (e, "diarize_failed", 1))?)
            }
            "nemotron" => {
                if !nem_ok {
                    return Err((
                        "Nemotron 화자 분리 모델이 없습니다".to_string(),
                        "model_missing",
                        2,
                    ));
                }
                Some(run_nemotron().map_err(|e| (e, "diarize_failed", 1))?)
            }
            _ => {
                if fluid_ok && dur >= FLUID_MIN_CLIP_S {
                    match run_fluid(&doc.diar_bin) {
                        Ok(res) => Some(res),
                        Err(err) => {
                            warn(
                                "diarizer_failed",
                                &format!("Fluid 화자 구분 실패, Nemotron으로 전환합니다: {err}"),
                            );
                            if nem_ok {
                                run_nemotron().ok()
                            } else {
                                None
                            }
                        }
                    }
                } else if nem_ok {
                    match run_nemotron() {
                        Ok(res) => Some(res),
                        Err(err) => {
                            warn("diarizer_failed", &format!("화자 구분 실패, 화자 없이 계속합니다: {err}"));
                            None
                        }
                    }
                } else {
                    None
                }
            }
        };

        Ok(match picked {
            Some((turns, info)) => (split_chunks(raw_chunks, &turns), Some(info)),
            None => (
                raw_chunks
                    .iter()
                    .map(|&(s, e)| diarize::LabeledChunk {
                        start: s,
                        end: e,
                        speaker: None,
                    })
                    .collect(),
                None,
            ),
        })
    }

    pub fn align_if_installed(
        models_dir: &Path,
        pcm: &[f32],
        segs: &[Value],
        events: bool,
    ) -> Result<Option<AlignOutcome>, String> {
        let Some(mut aligner) =
            ForcedAlignerMlx::load_optional(models_dir).map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        emit_event(events, json!({ "event": "stage", "stage": "align" }));
        let res = align_segments(&mut aligner, pcm, segs, None, |done, total| {
            emit_event(
                events,
                json!({"event":"progress","stage":"align","done":done,"total":total}),
            );
        })?;
        Ok(Some(res))
    }

    pub fn align_required(
        env: &ResolvedEnv,
        pcm: &[f32],
        segs: &[Value],
        events: bool,
    ) -> Result<AlignOutcome, CliErr> {
        let mw = model_words(env.lang_en);
        let m = find_model("aligner", &env.models_dir, Platform::current(), &mw).ok_or_else(|| {
            (
                "단어 정렬 모델 정보가 없습니다".to_string(),
                "model_missing",
                2,
            )
        })?;
        if !usable(&m, &env.models_dir, None) {
            return Err((
                "단어 정렬 모델이 설치되지 않았습니다 (`tractus models download aligner`)"
                    .to_string(),
                "model_missing",
                2,
            ));
        }
        let dir = env.models_dir.join(&m.local_dir);
        let mut aligner = ForcedAlignerMlx::load(&dir)
            .map_err(|e| (e.to_string(), "model_load_failed", 1))?;
        emit_event(events, json!({ "event": "stage", "stage": "align" }));
        align_segments(&mut aligner, pcm, segs, None, |done, total| {
            emit_event(
                events,
                json!({"event":"progress","stage":"align","done":done,"total":total}),
            );
        })
        .map_err(|e| (e, "align_failed", 1))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run_live_backend(
        env: &ResolvedEnv,
        rec_dir: &Path,
        engine_arg: Option<&str>,
        language: &str,
        hotwords: &[String],
        speakers_flag: bool,
        force: bool,
        events: bool,
    ) -> i32 {
        let doc = env.doctor_env();
        if !force && doc.memory() < STANDARD_MIN_MEMORY {
            return fail_cli(
                events,
                msg(
                    env.lang_en,
                    "실시간 변환은 메모리 16GB 이상이 필요합니다 (무시하려면 --force).",
                    "Live captions require at least 16GB RAM (pass --force to override).",
                ),
                Some("memory"),
                None,
                None,
                1,
            );
        }

        let mw = model_words(env.lang_en);
        let asr_id = match engine_arg {
            None | Some("lite") => "asr-lite",
            Some("std") => "asr-std",
            Some(other) => {
                return fail_cli(
                    events,
                    &format!("알 수 없는 실시간 엔진: {other} (lite | std)"),
                    Some("bad_input"),
                    None,
                    None,
                    2,
                );
            }
        };

        let Some(vad_spec) = find_model("vad", &env.models_dir, Platform::current(), &mw) else {
            return fail_cli(events, "VAD 모델 정보 없음", Some("model_missing"), Some("vad"), None, 2);
        };
        if !usable(&vad_spec, &env.models_dir, None) {
            let hint = model_hint(env, "vad");
            return fail_cli(
                events,
                "VAD 모델이 없습니다 (`tractus models download vad`)",
                Some("model_missing"),
                Some("vad"),
                Some(&hint),
                2,
            );
        }
        let Some(asr_spec) = find_model(asr_id, &env.models_dir, Platform::current(), &mw) else {
            return fail_cli(events, "ASR 모델 정보 없음", Some("model_missing"), Some(asr_id), None, 2);
        };
        if !usable(&asr_spec, &env.models_dir, None) {
            let hint = model_hint(env, asr_id);
            return fail_cli(
                events,
                &format!("실시간 변환 모델이 없습니다: {asr_id}"),
                Some("model_missing"),
                Some(asr_id),
                Some(&hint),
                2,
            );
        }

        emit_event(events, json!({ "event": "stage", "stage": "live_load" }));
        let mut vad = match SileroVadMlx::load(&env.models_dir.join(&vad_spec.local_dir)) {
            Ok(v) => v,
            Err(e) => return fail_cli(events, &e.to_string(), Some("model_load_failed"), None, None, 1),
        };
        let mut transcriber = match tractus_mlx::asr::load_transcriber(
            &env.models_dir.join(&asr_spec.local_dir),
        ) {
            Ok(t) => t,
            Err(e) => return fail_cli(events, &e.to_string(), Some("model_load_failed"), None, None, 1),
        };

        let spk_tracker: Option<Box<dyn SpeakerTracker>> = if speakers_flag {
            match NemotronSpeakerTrack::load_optional(&env.models_dir) {
                Ok(Some(t)) => Some(Box::new(t)),
                Ok(None) => None,
                Err(e) => {
                    emit_event(
                        events,
                        json!({"event":"warn","code":"diarizer_failed","message":e.to_string()}),
                    );
                    None
                }
            }
        } else {
            None
        };

        let stop = Arc::new(AtomicBool::new(false));
        let prev_sig = unix_sig::install();
        let track_paths = match find_tracks(rec_dir, &stop, live::POLL_S * 40.0) {
            Ok(p) => p,
            Err(e) => {
                unix_sig::restore(prev_sig);
                return fail_cli(events, &e.to_string(), Some("recording_missing"), None, None, 2);
            }
        };
        let tails: Vec<WavTail> = track_paths.into_iter().map(WavTail::new).collect();
        let mixer = Mixer::new(tails);

        let lang_opt: Option<String> = (language != "auto").then(|| language.to_string());
        let hw_owned: Vec<String> = hotwords.to_vec();
        let msgs = if env.lang_en {
            LiveMessages {
                diarizer_failed_prefix: "Live diarization failed; continuing without speakers: "
                    .to_string(),
                live_lagging:
                    "Live captions fell behind and skipped some audio; full recording is unaffected."
                        .to_string(),
            }
        } else {
            LiveMessages::korean()
        };

        let t0 = Instant::now();
        let clock = || t0.elapsed().as_secs_f64();

        let stdin_stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let stdin = io::stdin();
            let mut line = String::new();
            let mut locked = stdin.lock();
            loop {
                line.clear();
                match locked.read_line(&mut line) {
                    Ok(0) => {
                        stdin_stop.store(true, Ordering::SeqCst);
                        break;
                    }
                    Ok(_) => {
                        if line.trim().eq_ignore_ascii_case("stop") {
                            stdin_stop.store(true, Ordering::SeqCst);
                            break;
                        }
                    }
                    Err(_) => {
                        stdin_stop.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            }
        });

        let mut engine = Live::new(
            mixer,
            move |frame| vad.prob_window(frame).map_err(|e| e.to_string()),
            move |pcm_cut| {
                let hw = (!hw_owned.is_empty()).then_some(hw_owned.as_slice());
                let seg = transcriber.transcribe(pcm_cut, lang_opt.as_deref(), hw)?;
                Ok(seg.text)
            },
            move |ev| match ev {
                LiveEvent::Live {
                    kind,
                    id,
                    start,
                    end,
                    text,
                    speaker,
                } => {
                    if events {
                        emit_json_line(&json!({
                            "event": "live",
                            "kind": match kind { CutKind::Partial => "partial", CutKind::Final => "final" },
                            "id": id,
                            "start": start,
                            "end": end,
                            "text": text,
                            "speaker": speaker,
                        }));
                    } else if kind == CutKind::Final {
                        let mm = (start.max(0.0) as u64) / 60;
                        let ss = (start.max(0.0) as u64) % 60;
                        let who = speaker
                            .as_deref()
                            .map(|s| format!("{s}: "))
                            .unwrap_or_default();
                        println!("[{mm:02}:{ss:02}] {who}{text}");
                    }
                }
                LiveEvent::Warning { code, message } => {
                    if events {
                        emit_json_line(&json!({
                            "event": "warn",
                            "code": code,
                            "message": message,
                        }));
                    } else {
                        eprintln!("{message}");
                    }
                }
            },
            clock,
            msgs,
            spk_tracker,
        );

        emit_event(events, json!({ "event": "stage", "stage": "live" }));

        loop {
            if unix_sig::interrupted() || stop.load(Ordering::SeqCst) {
                break;
            }
            match engine.step() {
                Ok(true) => {}
                Ok(false) => {
                    if unix_sig::interrupted() || stop.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_secs_f64(POLL_S));
                }
                Err(e) => {
                    unix_sig::restore(prev_sig);
                    return fail_cli(events, &e, Some("live_failed"), None, None, 1);
                }
            }
        }

        if let Err(e) = engine.finish() {
            unix_sig::restore(prev_sig);
            return fail_cli(events, &e, Some("live_failed"), None, None, 1);
        }
        engine.mixer.close();
        let stats = engine.stats();
        unix_sig::restore(prev_sig);
        emit_event(events, json!({ "event": "done", "stats": stats }));
        0
    }

    #[allow(dead_code)]
    fn _ensure_backend_trait<T: AsrBackend>() {}
    #[allow(dead_code)]
    fn _ensure_output(_o: AsrOutput) {}
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::super::*;
    use tractus_core::asr::Transcriber;
    use tractus_core::voices::VoiceEmbedder;
    use tractus_onnx::campp::CamppEmbedder;
    use tractus_onnx::qwen3_asr::OnnxQwen3Asr;
    use tractus_onnx::vad::SileroVadOnnx;

    pub type PlatformAsr = OnnxQwen3Asr;
    pub type PlatformVoiceEmbedder = CamppEmbedder;

    pub fn load_voice_embedder(models_dir: &Path) -> Result<PlatformVoiceEmbedder, String> {
        CamppEmbedder::load_from_models_dir(models_dir, None)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "화자 목소리 모델이 없습니다".to_string())
    }

    pub fn load_voice_embedder_trait(emb: &PlatformVoiceEmbedder) -> &dyn VoiceEmbedder {
        emb
    }

    pub fn run_vad(vad_dir: &Path, pcm: &[f32], _max_s: f64) -> Result<Vec<(usize, usize)>, String> {
        let mut vad = SileroVadOnnx::load(vad_dir, None).map_err(|e| e.to_string())?;
        vad.find_chunks(pcm).map_err(|e| e.to_string())
    }

    pub fn load_asr(model_dir: &Path) -> Result<Transcriber<PlatformAsr>, String> {
        let backend = OnnxQwen3Asr::load(model_dir, None).map_err(|e| e.to_string())?;
        Ok(Transcriber::new(backend, tractus_core::asr::EngineFamily::Qwen3))
    }

    pub fn run_diarize(
        _env: &ResolvedEnv,
        raw_chunks: &[(usize, usize)],
        _pcm: &[f32],
        _mode: &str,
        _max_speakers: Option<usize>,
        _events: bool,
    ) -> Result<(Vec<diarize::LabeledChunk>, Option<Value>), (String, &'static str, i32)> {
        let out = raw_chunks
            .iter()
            .map(|&(s, e)| diarize::LabeledChunk {
                start: s,
                end: e,
                speaker: None,
            })
            .collect();
        Ok((out, None))
    }

    pub fn align_if_installed(
        _models_dir: &Path,
        _pcm: &[f32],
        _segs: &[Value],
        _events: bool,
    ) -> Result<Option<(Vec<Value>, usize, usize, usize)>, String> {
        Ok(None)
    }

    pub fn align_required(
        _env: &ResolvedEnv,
        _pcm: &[f32],
        _segs: &[Value],
        _events: bool,
    ) -> Result<(Vec<Value>, usize, usize, usize), (String, &'static str, i32)> {
        Err((
            "단어 정렬은 macOS에서만 지원합니다".to_string(),
            "platform",
            2,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run_live_backend(
        _env: &ResolvedEnv,
        _rec_dir: &Path,
        _engine_arg: Option<&str>,
        _language: &str,
        _hotwords: &[String],
        _speakers_flag: bool,
        _force: bool,
        events: bool,
    ) -> i32 {
        fail_cli(
            events,
            "실시간 변환은 macOS에서만 지원합니다",
            Some("platform"),
            None,
            None,
            2,
        )
    }

}

pub(super) use imp::*;
