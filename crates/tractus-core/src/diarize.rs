//! 화자 분리 후처리 · 청크 분할 · `tractus-diar`(FluidAudio) 래퍼 (`src/tractus/diarize.py` 1:1 이식).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

pub use crate::fs_compat::is_executable;
pub use crate::models_registry::{FLUID_DIR, FLUID_FILES, FLUID_REPO};

pub const SR: usize = 16_000;
pub const MAX_CHUNK_S: f64 = 30.0;
pub const MODEL_REPO: &str = "mlx-community/Nemotron-3-Diarization";
pub const MODEL_REVISION: &str = "59ed2dbfc1346dcea9d423c71306a3a2499c568f";
pub const MODEL_DIR: &str = "nemotron-3-diarization";
pub const MAX_SPEAKERS: usize = 8;
pub const NEMOTRON: &str = "nemotron";
pub const FLUID: &str = "fluid";
pub const FLUID_MIN_CLIP_S: f64 = 60.0;

pub const THRESHOLD: f32 = 0.5;
pub const MEDIAN_FRAMES: usize = 11;
pub const MIN_TURN_S: f64 = 1.0;
pub const FILL_GAP_S: f64 = 1.0;
pub const MIN_PIECE_S: f64 = 1.0;

pub const FLUID_TIMEOUT_BASE_S: f64 = 120.0;
pub const FLUID_TIMEOUT_RTF: f64 = 0.2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub start: f64,
    pub end: f64,
    pub speaker: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiarizationInfo {
    pub engine: String,
    pub model: String,
    pub revision: Option<String>,
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabeledChunk {
    pub start: usize,
    pub end: usize,
    pub speaker: Option<String>,
}

/// 화자 분리 백엔드 공통 인터페이스 (`NemotronDiarizerMlx` · `FluidDiarizer`).
pub trait DiarizerBackend {
    fn diarize(&mut self, pcm: &[f32], max_speakers: Option<usize>) -> Result<Vec<Turn>, String>;
    fn info(&self) -> DiarizationInfo;
}

pub fn nemotron_params(max_speakers: Option<usize>) -> Value {
    json!({
        "threshold": THRESHOLD,
        "median_frames": MEDIAN_FRAMES,
        "min_turn_s": MIN_TURN_S,
        "fill_gap_s": FILL_GAP_S,
        "min_piece_s": MIN_PIECE_S,
        "max_speakers": max_speakers,
    })
}

pub fn fluid_params(max_speakers: Option<usize>) -> Value {
    json!({
        "min_turn_s": MIN_TURN_S,
        "fill_gap_s": FILL_GAP_S,
        "min_piece_s": MIN_PIECE_S,
        "max_speakers": max_speakers,
    })
}

fn round_centisec(v: f64) -> f64 {
    let r = (v * 100.0).round_ties_even() / 100.0;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

fn round_sample(sec: f64) -> usize {
    (sec * (SR as f64)).round_ties_even().max(0.0) as usize
}

/// 같은 화자 turn 사이 무음이 `gap` 이하이면 잇고, 겹친 경우 앞 turn 끝을 줄이지 않는다.
pub fn fill_runs<K: Eq + Clone>(runs: &[(f64, f64, K)], gap: f64) -> Vec<(f64, f64, K)> {
    let mut out: Vec<(f64, f64, K)> = Vec::new();
    for (s, e, k) in runs {
        if let Some(last) = out.last_mut() {
            if last.2 == *k && *s - last.1 <= gap + 1e-9 {
                if *e > last.1 {
                    last.1 = *e;
                }
                continue;
            }
        }
        out.push((*s, *e, k.clone()));
    }
    out
}

/// 정렬된 run 목록에서 짧은 gap 메움 → `MIN_TURN_S` 미만 제거 → 다시 메움 후 처음 등장 순서대로 `S1`, `S2`, ... 라벨 부여.
pub fn tidy_runs<K: Eq + std::hash::Hash + Clone>(runs: &[(f64, f64, K)]) -> Vec<Turn> {
    let filled_once = fill_runs(runs, FILL_GAP_S);
    let long_enough: Vec<(f64, f64, K)> = filled_once
        .into_iter()
        .filter(|(s, e, _)| e - s >= MIN_TURN_S - 1e-9)
        .collect();
    let merged = fill_runs(&long_enough, FILL_GAP_S);

    let mut names: HashMap<K, String> = HashMap::new();
    let mut out = Vec::with_capacity(merged.len());
    for (s, e, k) in merged {
        let next_idx = names.len() + 1;
        let label = names.entry(k).or_insert_with(|| format!("S{next_idx}")).clone();
        out.push(Turn {
            start: round_centisec(s),
            end: round_centisec(e),
            speaker: label,
        });
    }
    out
}

/// 프레임별 화자 확률 `[n_frames, n_speakers]` row-major → 겹치지 않는 turn 목록.
pub fn smooth(
    probs: &[f32],
    n_frames: usize,
    n_speakers: usize,
    stride: f64,
    max_speakers: Option<usize>,
) -> Vec<Turn> {
    if n_frames == 0 || n_speakers == 0 || probs.len() < n_frames * n_speakers {
        return Vec::new();
    }

    let mut on = vec![false; n_frames];
    let mut lab = vec![0usize; n_frames];
    for t in 0..n_frames {
        let row = &probs[t * n_speakers..(t + 1) * n_speakers];
        let mut best_idx = 0usize;
        let mut best_val = row[0];
        for (k, &v) in row.iter().enumerate().skip(1) {
            if v > best_val {
                best_val = v;
                best_idx = k;
            }
        }
        on[t] = best_val > THRESHOLD;
        lab[t] = best_idx;
    }

    if let Some(ms) = max_speakers.filter(|&n| n > 0 && n < n_speakers) {
        let mut talk = vec![0usize; n_speakers];
        for t in 0..n_frames {
            if on[t] {
                talk[lab[t]] += 1;
            }
        }
        let mut order: Vec<usize> = (0..n_speakers).collect();
        order.sort_by_key(|&idx| Reverse(talk[idx]));
        let keep = &order[..ms];
        for t in 0..n_frames {
            let row = &probs[t * n_speakers..(t + 1) * n_speakers];
            let mut best_k = keep[0];
            let mut best_val = row[best_k];
            for &k in &keep[1..] {
                if row[k] > best_val {
                    best_val = row[k];
                    best_k = k;
                }
            }
            lab[t] = best_k;
        }
    }

    // 이진 median 창 k=11: [t-5 ..= t+5] 구간 합이 > 5인 첫 채널을 선택 (활성 채널 없음 = -1).
    let half = MEDIAN_FRAMES / 2;
    let mut frame = vec![-1_isize; n_frames];
    let mut prefix = vec![0_usize; (n_frames + 1) * n_speakers];
    for t in 0..n_frames {
        let prev_row = t * n_speakers;
        let next_row = (t + 1) * n_speakers;
        for k in 0..n_speakers {
            let inc = usize::from(on[t] && lab[t] == k);
            prefix[next_row + k] = prefix[prev_row + k] + inc;
        }
    }
    for (t, slot) in frame.iter_mut().enumerate().take(n_frames) {
        let lo = t.saturating_sub(half);
        let hi = (t + half + 1).min(n_frames);
        let lo_off = lo * n_speakers;
        let hi_off = hi * n_speakers;
        for k in 0..n_speakers {
            if prefix[hi_off + k] - prefix[lo_off + k] > half {
                *slot = k as isize;
                break;
            }
        }
    }

    let mut runs: Vec<(f64, f64, usize)> = Vec::new();
    let mut idx = 0usize;
    while idx < n_frames {
        let f = frame[idx];
        let mut end = idx + 1;
        while end < n_frames && frame[end] == f {
            end += 1;
        }
        if f >= 0 {
            runs.push(((idx as f64) * stride, (end as f64) * stride, f as usize));
        }
        idx = end;
    }
    tidy_runs(&runs)
}

/// VAD 청크(표본 단위)를 화자가 바뀌는 지점에서 나눈다 (`diarize.py::split_chunks`).
pub fn split_chunks(chunks: &[(usize, usize)], turns: &[Turn]) -> Vec<LabeledChunk> {
    let mut ts: Vec<(usize, usize, String)> = turns
        .iter()
        .map(|t| (round_sample(t.start), round_sample(t.end), t.speaker.clone()))
        .collect();
    ts.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));

    let n_min = round_sample(MIN_PIECE_S);
    let mut out = Vec::new();
    for &(s, e) in chunks {
        let inside: Vec<&(usize, usize, String)> =
            ts.iter().filter(|t| t.0 < e && t.1 > s).collect();
        if inside.is_empty() {
            out.push(LabeledChunk {
                start: s,
                end: e,
                speaker: None,
            });
            continue;
        }

        let mut pieces: Vec<(usize, usize, String)> = Vec::new();
        let mut start = s;
        let mut spk = inside[0].2.clone();
        for win in inside.windows(2) {
            let (a, b) = (win[0], win[1]);
            if b.2 != spk {
                let cut = ((a.1 + b.0) / 2).max(start).min(e);
                pieces.push((start, cut, spk));
                start = cut;
                spk = b.2.clone();
            }
        }
        pieces.push((start, e, spk));

        let mut merged: Vec<(usize, usize, String)> = Vec::new();
        for p in pieces {
            if let Some(last) = merged.last_mut() {
                if p.1 - p.0 < n_min || last.2 == p.2 {
                    last.1 = p.1;
                    continue;
                }
                if last.1 - last.0 < n_min {
                    last.1 = p.1;
                    last.2 = p.2;
                    continue;
                }
            }
            merged.push(p);
        }
        for (ps, pe, pspk) in merged {
            out.push(LabeledChunk {
                start: ps,
                end: pe,
                speaker: Some(pspk),
            });
        }
    }
    out
}

pub fn fluid_timeout(duration_s: f64) -> f64 {
    FLUID_TIMEOUT_BASE_S + FLUID_TIMEOUT_RTF * duration_s
}

pub fn fluid_models_ok(model_dir: &Path) -> bool {
    FLUID_FILES.iter().all(|f| model_dir.join(f).exists())
}

/// `TRACTUS_DIAR_BIN` → 번들 `bin/` → 저장소 `recorder/diar/.build/release/tractus-diar` 순서로 찾는다.
pub fn resolve_fluid_bin(
    env_override: Option<&Path>,
    bundle_bin_dir: Option<&Path>,
    repo_root: Option<&Path>,
) -> PathBuf {
    if let Some(p) = env_override.filter(|p| !p.as_os_str().is_empty()) {
        return p.to_path_buf();
    }
    let name = if cfg!(windows) {
        "tractus-diar.exe"
    } else {
        "tractus-diar"
    };
    let repo_rel = if cfg!(windows) {
        "recorder/diar/.build/release/tractus-diar.exe"
    } else {
        "recorder/diar/.build/release/tractus-diar"
    };

    let bundle = bundle_bin_dir.map(|d| d.join(name));
    let repo = repo_root.map(|r| r.join(repo_rel));
    if let Some(b) = bundle.as_ref().filter(|b| b.is_file()) {
        return b.clone();
    }
    if let Some(r) = repo.as_ref().filter(|r| r.is_file()) {
        return r.clone();
    }
    if let Some(root) = repo_root.filter(|r| r.join("recorder/Package.swift").is_file()) {
        return root.join(repo_rel);
    }
    bundle
        .or(repo)
        .unwrap_or_else(|| PathBuf::from(repo_rel))
}

/// 16kHz mono float32 (`[-1.0, 1.0]` 클립) → 16-bit PCM WAV 바이트.
pub fn encode_wav_16k_i16(pcm: &[f32]) -> Vec<u8> {
    let i16s: Vec<i16> = pcm
        .iter()
        .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0) as i16)
        .collect();
    crate::live::encode_mono_wav_i16(&i16s, SR as u32)
}

/// JSON Lines stdout에서 마지막 `result`와 `error` 이벤트를 뽑는다 (비-JSON 줄 무시).
pub fn parse_fluid_events(stdout: &str) -> (Option<Value>, Option<String>) {
    let mut result = None;
    let mut error = None;
    for line in stdout.lines() {
        let Ok(ev) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(kind) = ev.get("event").and_then(Value::as_str) else {
            continue;
        };
        if kind == "result" {
            result = Some(ev);
        } else if kind == "error" {
            error = Some(
                ev.get("message")
                    .and_then(|v| v.as_str().map(str::to_string).or_else(|| Some(v.to_string())))
                    .unwrap_or_else(|| "None".to_string()),
            );
        }
    }
    (result, error)
}

/// `result["turns"]` 배열을 `[start, end, speaker]` 목록으로 파싱·정렬하고 `end > start`만 남긴다.
pub fn parse_fluid_turns(raw: &Value) -> Result<Vec<(f64, f64, String)>, String> {
    let arr = raw.as_array().ok_or_else(|| {
        "tractus-diar 결과 형식이 잘못됐습니다: turns가 배열이 아닙니다".to_string()
    })?;
    let mut turns = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(tup) = item.as_array() else {
            return Err("tractus-diar 결과 형식이 잘못됐습니다: turn 항목이 배열이 아닙니다".to_string());
        };
        if tup.len() != 3 {
            return Err(format!(
                "tractus-diar 결과 형식이 잘못됐습니다: 길이 3이 아닌 turn ({})",
                tup.len()
            ));
        }
        let Some(s) = tup[0].as_f64().filter(|v| v.is_finite()) else {
            return Err(format!(
                "tractus-diar 결과 형식이 잘못됐습니다: 잘못된 시작 시각 {}",
                tup[0]
            ));
        };
        let Some(e) = tup[1].as_f64().filter(|v| v.is_finite()) else {
            return Err(format!(
                "tractus-diar 결과 형식이 잘못됐습니다: 잘못된 끝 시각 {}",
                tup[1]
            ));
        };
        let spk = match &tup[2] {
            Value::String(st) => st.clone(),
            Value::Null => "None".to_string(),
            other => other.to_string(),
        };
        if e > s {
            turns.push((s, e, spk));
        }
    }
    turns.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.cmp(&b.2))
    });
    Ok(turns)
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self, String> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| format!("임시 폴더 생성 실패: {e}"))?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Swift CoreML 오프라인 화자 분리 헬퍼(`tractus-diar`) 래퍼 (`diarize.py::FluidDiarizer`).
#[derive(Debug, Clone)]
pub struct FluidDiarizer {
    pub binary: PathBuf,
    pub model_dir: PathBuf,
    info: DiarizationInfo,
    pub timeout_base_s: f64,
    pub timeout_rtf: f64,
}

impl FluidDiarizer {
    pub fn new(binary: PathBuf, model_dir: PathBuf) -> Self {
        Self {
            binary,
            model_dir,
            info: DiarizationInfo {
                engine: FLUID.to_string(),
                model: FLUID_REPO.to_string(),
                revision: None,
                params: fluid_params(None),
            },
            timeout_base_s: FLUID_TIMEOUT_BASE_S,
            timeout_rtf: FLUID_TIMEOUT_RTF,
        }
    }

    fn timeout_for(&self, duration_s: f64) -> f64 {
        self.timeout_base_s + self.timeout_rtf * duration_s
    }
}

/// 헬퍼 바이너리와 CoreML 모델 폴더가 모두 준비돼 있을 때만 `FluidDiarizer`를 만든다.
pub fn load_fluid(binary: &Path, models_dir: &Path) -> Option<FluidDiarizer> {
    let model_dir = models_dir.join(FLUID_DIR);
    if !is_executable(binary) || !fluid_models_ok(&model_dir) {
        return None;
    }
    Some(FluidDiarizer::new(binary.to_path_buf(), model_dir))
}

impl DiarizerBackend for FluidDiarizer {
    fn info(&self) -> DiarizationInfo {
        self.info.clone()
    }

    fn diarize(&mut self, pcm: &[f32], max_speakers: Option<usize>) -> Result<Vec<Turn>, String> {
        let tmp = TempDirGuard::new("tractus-diar")?;
        let wav_path = tmp.path().join("audio.wav");
        fs::write(&wav_path, encode_wav_16k_i16(pcm))
            .map_err(|e| format!("tractus-diar 임시 WAV 쓰기 실패: {e}"))?;

        let mut cmd = Command::new(&self.binary);
        cmd.arg("run")
            .arg("--audio")
            .arg(&wav_path)
            .arg("--models")
            .arg(&self.model_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(n) = max_speakers.filter(|&n| n > 0) {
            cmd.arg("--max-speakers").arg(n.to_string());
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("tractus-diar 실행 실패: {e}"))?;
        let mut out_pipe = child
            .stdout
            .take()
            .ok_or_else(|| "tractus-diar stdout 파이프 오류".to_string())?;
        let mut err_pipe = child
            .stderr
            .take()
            .ok_or_else(|| "tractus-diar stderr 파이프 오류".to_string())?;

        let out_handle = thread::spawn(move || {
            let mut s = String::new();
            let _ = out_pipe.read_to_string(&mut s);
            s
        });
        let err_handle = thread::spawn(move || {
            let mut s = String::new();
            let _ = err_pipe.read_to_string(&mut s);
            s
        });

        let timeout_s = self.timeout_for((pcm.len() as f64) / (SR as f64));
        let deadline = Instant::now() + Duration::from_secs_f64(timeout_s.max(0.0));
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = out_handle.join();
                        let _ = err_handle.join();
                        return Err(format!("tractus-diar 시간 초과 ({timeout_s:.0}초)"));
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(format!("tractus-diar 대기 실패: {e}"));
                }
            }
        };

        let stdout = out_handle.join().unwrap_or_default();
        let stderr = err_handle.join().unwrap_or_default();
        let (result, error) = parse_fluid_events(&stdout);
        let code = status.code().unwrap_or(-1);
        if !status.success() || result.is_none() {
            let err_trimmed = stderr.trim();
            let err_tail = if err_trimmed.chars().count() > 500 {
                let skip = err_trimmed.chars().count() - 500;
                err_trimmed.chars().skip(skip).collect::<String>()
            } else {
                err_trimmed.to_string()
            };
            let detail = error
                .or_else(|| (!err_tail.is_empty()).then_some(err_tail))
                .unwrap_or_else(|| "결과 없음".to_string());
            return Err(format!("tractus-diar 실패 (종료 코드 {code}): {detail}"));
        }

        let res_obj = result.expect("checked Some");
        let empty = Value::Array(Vec::new());
        let turns = parse_fluid_turns(res_obj.get("turns").unwrap_or(&empty))?;
        let raw_model = res_obj
            .get("model")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(FLUID_REPO);
        let (model, revision) = match raw_model.split_once('@') {
            Some((m, r)) => (m.to_string(), (!r.is_empty()).then(|| r.to_string())),
            None => (raw_model.to_string(), None),
        };
        self.info = DiarizationInfo {
            engine: FLUID.to_string(),
            model,
            revision,
            params: fluid_params(max_speakers),
        };
        Ok(tidy_runs(&turns))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const STRIDE: f64 = 0.01;

    fn make_probs(runs: &[(usize, Option<usize>)], k: usize) -> Vec<f32> {
        let mut out = Vec::new();
        for &(n, ch) in runs {
            for _ in 0..n {
                let mut row = vec![0.05_f32; k];
                if let Some(c) = ch {
                    row[c] = 0.9;
                }
                out.extend_from_slice(&row);
            }
        }
        out
    }

    fn turn(start: f64, end: f64, speaker: &str) -> Turn {
        Turn {
            start,
            end,
            speaker: speaker.to_string(),
        }
    }

    #[test]
    fn smooth_labels_flicker_gaps_and_max_speakers() {
        let p1 = make_probs(&[(300, Some(3)), (300, Some(0))], 8);
        assert_eq!(
            smooth(&p1, 600, 8, STRIDE, None),
            vec![turn(0.0, 3.0, "S1"), turn(3.0, 6.0, "S2")]
        );

        let flicker = make_probs(&[(300, Some(0)), (4, Some(1)), (300, Some(0))], 8);
        assert_eq!(
            smooth(&flicker, 604, 8, STRIDE, None),
            vec![turn(0.0, 6.04, "S1")]
        );

        let short = make_probs(&[(300, Some(0)), (50, Some(1)), (300, Some(0))], 8);
        assert_eq!(
            smooth(&short, 650, 8, STRIDE, None),
            vec![turn(0.0, 6.5, "S1")]
        );

        let short_gap = make_probs(&[(300, Some(0)), (50, None), (300, Some(0))], 8);
        assert_eq!(
            smooth(&short_gap, 650, 8, STRIDE, None),
            vec![turn(0.0, 6.5, "S1")]
        );

        let long_gap = make_probs(&[(300, Some(0)), (200, None), (300, Some(0))], 8);
        assert_eq!(
            smooth(&long_gap, 800, 8, STRIDE, None),
            vec![turn(0.0, 3.0, "S1"), turn(5.0, 8.0, "S1")]
        );

        let silence = make_probs(&[(500, None)], 8);
        assert!(smooth(&silence, 500, 8, STRIDE, None).is_empty());
        assert!(smooth(&[], 0, 8, STRIDE, None).is_empty());

        let mut p = make_probs(&[(400, Some(0)), (200, Some(2)), (400, Some(1))], 8);
        for t in 400..600 {
            p[t * 8 + 1] = 0.3;
        }
        let all_spks: Vec<String> = smooth(&p, 1000, 8, STRIDE, None)
            .into_iter()
            .map(|t| t.speaker)
            .collect();
        assert_eq!(all_spks, vec!["S1", "S2", "S3"]);
        assert_eq!(
            smooth(&p, 1000, 8, STRIDE, Some(2)),
            vec![turn(0.0, 4.0, "S1"), turn(4.0, 10.0, "S2")]
        );
    }

    #[test]
    fn split_chunks_handles_empty_midpoints_merges_and_properties() {
        let chunks = [(0, 5 * SR), (6 * SR, 9 * SR)];
        assert_eq!(
            split_chunks(&chunks, &[]),
            vec![
                LabeledChunk {
                    start: 0,
                    end: 5 * SR,
                    speaker: None
                },
                LabeledChunk {
                    start: 6 * SR,
                    end: 9 * SR,
                    speaker: None
                },
            ]
        );

        assert_eq!(
            split_chunks(
                &[(0, 20 * SR)],
                &[turn(0.0, 8.0, "S1"), turn(9.0, 20.0, "S2")]
            ),
            vec![
                LabeledChunk {
                    start: 0,
                    end: 8 * SR + SR / 2,
                    speaker: Some("S1".to_string())
                },
                LabeledChunk {
                    start: 8 * SR + SR / 2,
                    end: 20 * SR,
                    speaker: Some("S2".to_string())
                },
            ]
        );

        assert_eq!(
            split_chunks(
                &[(0, 10 * SR)],
                &[turn(0.0, 0.5, "S1"), turn(0.5, 10.0, "S2")]
            ),
            vec![LabeledChunk {
                start: 0,
                end: 10 * SR,
                speaker: Some("S2".to_string())
            }]
        );
        assert_eq!(
            split_chunks(
                &[(0, 10 * SR)],
                &[turn(0.0, 9.6, "S1"), turn(9.6, 12.0, "S2")]
            ),
            vec![LabeledChunk {
                start: 0,
                end: 10 * SR,
                speaker: Some("S1".to_string())
            }]
        );
        assert_eq!(
            split_chunks(&[(0, SR / 2)], &[turn(0.0, 3.0, "S1")]),
            vec![LabeledChunk {
                start: 0,
                end: SR / 2,
                speaker: Some("S1".to_string())
            }]
        );
        assert_eq!(
            split_chunks(&[(0, 2 * SR), (30 * SR, 32 * SR)], &[turn(0.0, 3.0, "S1")]),
            vec![
                LabeledChunk {
                    start: 0,
                    end: 2 * SR,
                    speaker: Some("S1".to_string())
                },
                LabeledChunk {
                    start: 30 * SR,
                    end: 32 * SR,
                    speaker: None
                },
            ]
        );

        // 300회 무작위 속성 검증 (`test_split_properties_on_random_inputs` 동일).
        struct Rng(u64);
        impl Rng {
            fn next_u64(&mut self) -> u64 {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                self.0
            }
            fn range(&mut self, lo: usize, hi: usize) -> usize {
                lo + (self.next_u64() as usize) % (hi - lo + 1)
            }
            fn uniform(&mut self, lo: f64, hi: f64) -> f64 {
                let u = ((self.next_u64() >> 11) as f64) / ((1_u64 << 53) as f64);
                lo + (hi - lo) * u
            }
        }
        let mut rng = Rng(7);
        let max_samples = (MAX_CHUNK_S as usize) * SR;
        let min_piece_samples = (MIN_PIECE_S as usize) * SR;
        for _ in 0..300 {
            let mut rchunks = Vec::new();
            let mut t = 0usize;
            for _ in 0..rng.range(1, 8) {
                t += rng.range(1, 3 * SR);
                let n = rng.range(SR / 4, max_samples);
                rchunks.push((t, t + n));
                t += n;
            }
            let mut rturns = Vec::new();
            let mut x = 0.0;
            while x < (t as f64) / (SR as f64) {
                let d = rng.uniform(1.0, 15.0);
                let s_idx = rng.range(1, 3);
                rturns.push(Turn {
                    start: round_centisec(x),
                    end: round_centisec(x + d),
                    speaker: format!("S{s_idx}"),
                });
                let gap = match rng.range(0, 2) {
                    2 => rng.uniform(0.0, 2.0),
                    _ => 0.0,
                };
                x += d + gap;
            }
            let out = split_chunks(&rchunks, &rturns);
            let mut i = 0usize;
            for &(cs, ce) in &rchunks {
                let mut pos = cs;
                while i < out.len() && out[i].start < ce {
                    assert_eq!(out[i].start, pos);
                    assert!(out[i].end > out[i].start);
                    pos = out[i].end;
                    i += 1;
                }
                assert_eq!(pos, ce);
            }
            assert_eq!(i, out.len());
            assert!(out.iter().all(|c| c.end - c.start <= max_samples));
            let short_chunks: HashSet<(usize, usize)> = rchunks
                .iter()
                .copied()
                .filter(|&(s, e)| e - s < min_piece_samples)
                .collect();
            assert!(out
                .iter()
                .all(|c| c.end - c.start >= min_piece_samples || short_chunks.contains(&(c.start, c.end))));
            for win in out.windows(2) {
                if win[0].end == win[1].start {
                    assert_ne!(win[0].speaker, win[1].speaker);
                }
            }
        }
    }

    #[test]
    fn resolve_fluid_bin_and_helpers_work() {
        let dir = TempDirGuard::new("tractus-diar-test").unwrap();
        let root = dir.path();
        let bundle_dir = root.join("bin");
        let repo_root = root.join("repo");
        fs::create_dir_all(&bundle_dir).unwrap();
        fs::create_dir_all(repo_root.join("recorder")).unwrap();
        fs::write(repo_root.join("recorder/Package.swift"), "").unwrap();

        let p = resolve_fluid_bin(None, Some(&bundle_dir), Some(&repo_root));
        assert!(p.ends_with("recorder/diar/.build/release/tractus-diar")
            || p.ends_with("recorder/diar/.build/release/tractus-diar.exe"));

        let bin_name = if cfg!(windows) {
            "tractus-diar.exe"
        } else {
            "tractus-diar"
        };
        let bundled = bundle_dir.join(bin_name);
        fs::write(&bundled, "").unwrap();
        assert_eq!(
            resolve_fluid_bin(None, Some(&bundle_dir), Some(&repo_root)),
            bundled
        );

        let override_bin = root.join("mine-diar");
        assert_eq!(
            resolve_fluid_bin(Some(&override_bin), Some(&bundle_dir), Some(&repo_root)),
            override_bin
        );

        assert!((fluid_timeout(3600.0) - (120.0 + 720.0)).abs() < 1e-9);
    }

    #[cfg(unix)]
    #[test]
    fn fluid_diarizer_contract_matches_python() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempDirGuard::new("tractus-fluid-test").unwrap();
        let root = dir.path();
        let models_root = root.join("models");
        let model_dir = models_root.join(FLUID_DIR);
        for f in FLUID_FILES {
            fs::create_dir_all(model_dir.join(f)).unwrap();
        }

        let make_script = |name: &str, seen_name: &str, body: &str, code: i32, stderr: &str| {
            let bin_path = root.join(name);
            let seen_path = root.join(seen_name);
            let script = format!(
                "#!/usr/bin/env python3\nimport json, sys, wave\na = sys.argv[1:]\nwav_path = a[a.index('--audio') + 1]\nw = wave.open(wav_path)\njson.dump({{'argv': a, 'wav': [w.getframerate(), w.getnchannels(), w.getsampwidth(), w.getnframes()], 'wav_path': wav_path}}, open({seen_path:?}, 'w'))\n{body}\nsys.stderr.write({stderr:?})\nsys.exit({code})\n"
            );
            fs::write(&bin_path, script).unwrap();
            let mut perm = fs::metadata(&bin_path).unwrap().permissions();
            perm.set_mode(0o755);
            fs::set_permissions(&bin_path, perm).unwrap();
            bin_path
        };

        let ok_events = concat!(
            "{\"event\":\"progress\",\"done\":1,\"total\":2}\n",
            "{\"event\":\"result\",\"turns\":[[5.0,9.0,\"S1\"],[0.0,4.6,\"S3\"],[4.6,5.0,\"S2\"],[9.5,12.0,\"S1\"]],\"speakers\":3,\"engine\":\"fluid\",\"model\":\"FluidInference/speaker-diarization-coreml@abc123\"}\n"
        );
        let ok_bin = make_script(
            "ok-diar",
            "seen-ok.json",
            &format!("import sys\nsys.stdout.write({ok_events:?})\n"),
            0,
            "",
        );
        let pcm = vec![0.0_f32; 13 * SR];
        let mut fd = load_fluid(&ok_bin, &models_root).expect("load_fluid ok");
        let turns = fd.diarize(&pcm, Some(12)).unwrap();
        assert_eq!(turns, vec![turn(0.0, 4.6, "S1"), turn(5.0, 12.0, "S2")]);
        assert_eq!(fd.info().engine, "fluid");
        assert_eq!(fd.info().model, "FluidInference/speaker-diarization-coreml");
        assert_eq!(fd.info().revision.as_deref(), Some("abc123"));
        let seen: Value =
            serde_json::from_str(&fs::read_to_string(root.join("seen-ok.json")).unwrap()).unwrap();
        assert_eq!(seen["wav"], json!([SR, 1, 2, 13 * SR]));
        assert!(!Path::new(seen["wav_path"].as_str().unwrap()).exists());

        let err_bin = make_script(
            "err-diar",
            "seen-err.json",
            "import sys\nsys.stdout.write('{\"event\":\"error\",\"message\":\"모델이 없습니다\"}\\n')\n",
            2,
            "",
        );
        let mut err_fd = FluidDiarizer::new(err_bin, model_dir.clone());
        let err_msg = err_fd.diarize(&vec![0.0_f32; SR], None).unwrap_err();
        assert!(err_msg.contains("모델이 없습니다"), "{err_msg}");

        let crash_bin = make_script(
            "crash-diar",
            "seen-crash.json",
            "import sys\nsys.stdout.write('not json\\n')\n",
            1,
            "Fatal error: boom",
        );
        let mut crash_fd = FluidDiarizer::new(crash_bin, model_dir.clone());
        let crash_msg = crash_fd.diarize(&vec![0.0_f32; SR], None).unwrap_err();
        assert!(crash_msg.contains("boom"), "{crash_msg}");

        let bad_turns_bin = make_script(
            "bad-diar",
            "seen-bad.json",
            "import sys\nsys.stdout.write('{\"event\":\"result\",\"turns\":[[0.0,\"x\",\"S1\"]],\"speakers\":1}\\n')\n",
            0,
            "",
        );
        let mut bad_fd = FluidDiarizer::new(bad_turns_bin, model_dir.clone());
        let bad_msg = bad_fd.diarize(&vec![0.0_f32; SR], None).unwrap_err();
        assert!(bad_msg.contains("형식"), "{bad_msg}");

        let slow_bin = make_script(
            "slow-diar",
            "seen-slow.json",
            &format!("import sys, time\ntime.sleep(5)\nsys.stdout.write({ok_events:?})\n"),
            0,
            "",
        );
        let mut slow_fd = FluidDiarizer::new(slow_bin, model_dir);
        slow_fd.timeout_base_s = 0.25;
        slow_fd.timeout_rtf = 0.0;
        let to_msg = slow_fd.diarize(&vec![0.0_f32; SR], None).unwrap_err();
        assert!(to_msg.contains("시간 초과"), "{to_msg}");
    }
}
