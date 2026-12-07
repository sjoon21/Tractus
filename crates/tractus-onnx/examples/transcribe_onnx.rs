//! 실모델 E2E 검증용 CLI 예제: 16kHz 모노 PCM16 WAV를 읽고 VAD + Qwen3-ASR ONNX 추론 결과를 JSON으로 출력한다.

use serde::Serialize;
use std::env;
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::process;
use std::time::Instant;
use tractus_core::asr::{EngineFamily, Transcriber};
use tractus_onnx::qwen3_asr::OnnxQwen3Asr;
use tractus_onnx::vad::SileroVadOnnx;

#[derive(Serialize)]
struct OutSegment {
    start_s: f64,
    end_s: f64,
    text: String,
    lang: Option<String>,
    repaired: bool,
}

#[derive(Serialize)]
struct OutReport {
    audio_s: f64,
    vad_chunks: Vec<(usize, usize)>,
    segments: Vec<OutSegment>,
    load_ms: f64,
    vad_ms: f64,
    asr_ms: f64,
    rtf: f64,
}

fn read_wav_pcm16_16k_mono(path: &PathBuf) -> Result<Vec<f32>, String> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|e| format!("failed to open {}: {e}", path.display()))?
        .read_to_end(&mut bytes)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".to_string());
    }

    let mut pos = 12usize;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut fmt_seen = false;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start.saturating_add(size).min(bytes.len());
        let payload = &bytes[payload_start..payload_end];
        if id == b"fmt " && payload.len() >= 16 {
            let audio_format = u16::from_le_bytes(payload[0..2].try_into().unwrap());
            channels = u16::from_le_bytes(payload[2..4].try_into().unwrap());
            sample_rate = u32::from_le_bytes(payload[4..8].try_into().unwrap());
            bits_per_sample = u16::from_le_bytes(payload[14..16].try_into().unwrap());
            if audio_format != 1 {
                return Err(format!("unsupported WAV format={audio_format} (expected PCM=1)"));
            }
            fmt_seen = true;
        } else if id == b"data" {
            data_slice = Some(payload);
            break;
        }
        pos = payload_start + size + (size & 1);
    }

    if !fmt_seen {
        return Err("missing fmt chunk".to_string());
    }
    if channels != 1 || sample_rate != 16_000 || bits_per_sample != 16 {
        return Err(format!(
            "unsupported WAV spec: ch={channels}, sr={sample_rate}, bits={bits_per_sample} (expected 1ch 16000Hz 16bit)"
        ));
    }
    let raw = data_slice.ok_or_else(|| "missing data chunk".to_string())?;
    Ok(raw
        .as_chunks::<2>().0.iter()
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect())
}

fn next_arg(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn run() -> Result<(), String> {
    let mut asr_dir: Option<PathBuf> = None;
    let mut vad_dir: Option<PathBuf> = None;
    let mut wav_path: Option<PathBuf> = None;
    let mut ort_lib: Option<PathBuf> = None;
    let mut language: Option<String> = None;
    let mut hotwords: Option<Vec<String>> = None;

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--asr-dir" => asr_dir = Some(PathBuf::from(next_arg(&mut args, "--asr-dir")?)),
            "--vad-dir" => vad_dir = Some(PathBuf::from(next_arg(&mut args, "--vad-dir")?)),
            "--wav" => wav_path = Some(PathBuf::from(next_arg(&mut args, "--wav")?)),
            "--ort-lib" => ort_lib = Some(PathBuf::from(next_arg(&mut args, "--ort-lib")?)),
            "--language" => language = Some(next_arg(&mut args, "--language")?),
            "--hotwords" => {
                let raw = next_arg(&mut args, "--hotwords")?;
                let terms: Vec<String> = raw
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if !terms.is_empty() {
                    hotwords = Some(terms);
                }
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    let asr_dir = asr_dir.ok_or("--asr-dir is required")?;
    let wav_path = wav_path.ok_or("--wav is required")?;
    let pcm = read_wav_pcm16_16k_mono(&wav_path)?;
    let audio_s = pcm.len() as f64 / 16_000.0;

    let load_t0 = Instant::now();
    let mut vad = match vad_dir.as_deref() {
        Some(dir) => Some(SileroVadOnnx::load(dir, ort_lib.as_deref()).map_err(|e| e.to_string())?),
        None => None,
    };
    let asr = OnnxQwen3Asr::load(&asr_dir, ort_lib.as_deref()).map_err(|e| e.to_string())?;
    let load_ms = load_t0.elapsed().as_secs_f64() * 1000.0;

    let vad_t0 = Instant::now();
    let vad_chunks = match vad.as_mut() {
        Some(v) => v.find_chunks(&pcm).map_err(|e| e.to_string())?,
        None => vec![(0, pcm.len())],
    };
    let vad_ms = if vad.is_some() {
        vad_t0.elapsed().as_secs_f64() * 1000.0
    } else {
        0.0
    };

    let mut tr = Transcriber::new(asr, EngineFamily::Qwen3);
    let asr_t0 = Instant::now();
    let mut segments = Vec::with_capacity(vad_chunks.len());
    for &(s, e) in &vad_chunks {
        let seg = tr.transcribe(&pcm[s..e], language.as_deref(), hotwords.as_deref())?;
        segments.push(OutSegment {
            start_s: s as f64 / 16_000.0,
            end_s: e as f64 / 16_000.0,
            text: seg.text,
            lang: seg.lang,
            repaired: seg.repaired,
        });
    }
    let asr_ms = asr_t0.elapsed().as_secs_f64() * 1000.0;
    let rtf = if audio_s > 0.0 {
        (asr_ms / 1000.0) / audio_s
    } else {
        0.0
    };

    let report = OutReport {
        audio_s,
        vad_chunks,
        segments,
        load_ms,
        vad_ms,
        asr_ms,
        rtf,
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("transcribe_onnx: {err}");
        process::exit(1);
    }
}
