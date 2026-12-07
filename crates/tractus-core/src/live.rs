//! 실시간 자막 엔진 (`src/tractus/live.py` 1:1 이식).
//!
//! 흐름: `WavTail`(트랙별) -> `Mixer`(표본 위치 합산·클립) -> `Resampler`(48k -> 16k 97탭 FIR)
//! -> `Segmenter`(512표본 VAD 상태기, 0.5초 무음 확정, 8초 상한, 3초·0.19초 미리보기)
//! -> `Live`(ASR 캐시·지연 스킵·정지 예산·선택 화자 추적).

use crate::align::round2;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::f64::consts::PI;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub const REC_SR: usize = 48_000;
pub const SR: usize = 16_000;
pub const FACTOR: usize = REC_SR / SR;
pub const FRAME: usize = 512;

pub const THRESHOLD: f32 = 0.5;
pub const NEG_THRESHOLD: f32 = 0.35;
pub const SILENCE_FRAMES: usize = 16;
pub const MAX_FRAMES: usize = 250;
pub const CUT_SEARCH_FRAMES: usize = 31;
pub const PARTIAL_FRAMES: usize = 94;
pub const PREROLL_FRAMES: usize = 6;
pub const TAIL_FRAMES: usize = 6;
pub const MIN_SPEECH_FRAMES: usize = 8;

pub const STALL_S: f64 = 1.0;
pub const PARTIAL_LAG_S: f64 = 1.0;
pub const MAX_LAG_S: f64 = 10.0;
pub const STOP_BUDGET_S: f64 = 1.0;
pub const WAIT_S: f64 = 5.0;
pub const POLL_S: f64 = 0.05;
pub const TAPS: usize = 97;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveError {
    InvalidWav(String),
    NoTracks(PathBuf),
    Io(String),
}

impl fmt::Display for LiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWav(msg) => write!(f, "{msg}"),
            Self::NoTracks(p) => write!(f, "recording tracks not found in {}", p.display()),
            Self::Io(msg) => write!(f, "live audio I/O error: {msg}"),
        }
    }
}

impl std::error::Error for LiveError {}

impl From<io::Error> for LiveError {
    fn from(err: io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

/// 97탭 Hamming windowed-sinc 저역 필터 (`live.py::_FIR`).
fn fir_coeffs() -> &'static [f32; TAPS] {
    static FIR: OnceLock<[f32; TAPS]> = OnceLock::new();
    FIR.get_or_init(|| {
        let mut raw = [0.0_f32; TAPS];
        let mid = (TAPS - 1) as f64 / 2.0;
        let denom = (TAPS - 1) as f64;
        let mut sum = 0.0_f32;
        for (i, slot) in raw.iter_mut().enumerate() {
            let n = (i as f64) - mid;
            let x = 2.0 * 7000.0 / (REC_SR as f64) * n;
            let sinc = if x.abs() < 1e-12 {
                1.0
            } else {
                (PI * x).sin() / (PI * x)
            };
            let hamming = 0.54 - 0.46 * (2.0 * PI * (i as f64) / denom).cos();
            let v = (sinc * hamming) as f32;
            *slot = v;
            sum += v;
        }
        for slot in &mut raw {
            *slot /= sum;
        }
        raw
    })
}

/// WAV 헤더에서 `data` 청크 시작 바이트 오프셋. 헤더가 덜 쓰였으면 `Ok(None)`, 형식이 다르면 `Err`.
pub fn data_offset(head: &[u8]) -> Result<Option<usize>, LiveError> {
    if head.len() < 12 {
        return Ok(None);
    }
    if &head[..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return Err(LiveError::InvalidWav("not a WAVE RIFF file".to_string()));
    }
    let mut pos = 12usize;
    let mut fmt_ok = false;
    while pos + 8 <= head.len() {
        let cid = &head[pos..pos + 4];
        let size = u32::from_le_bytes([head[pos + 4], head[pos + 5], head[pos + 6], head[pos + 7]])
            as usize;
        if cid == b"data" {
            if !fmt_ok {
                return Err(LiveError::InvalidWav(
                    "WAV fmt chunk appears after data chunk".to_string(),
                ));
            }
            return Ok(Some(pos + 8));
        }
        if cid == b"fmt " {
            if pos + 24 > head.len() {
                return Ok(None);
            }
            let fmt = u16::from_le_bytes([head[pos + 8], head[pos + 9]]);
            let ch = u16::from_le_bytes([head[pos + 10], head[pos + 11]]);
            let sr = u32::from_le_bytes([
                head[pos + 12],
                head[pos + 13],
                head[pos + 14],
                head[pos + 15],
            ]);
            let bits = u16::from_le_bytes([head[pos + 22], head[pos + 23]]);
            if (fmt, ch, sr, bits) != (1, 1, REC_SR as u32, 16) {
                return Err(LiveError::InvalidWav(format!(
                    "expected 48kHz mono 16-bit PCM WAV (got fmt={fmt}, ch={ch}, sr={sr}, bits={bits})"
                )));
            }
            fmt_ok = true;
        }
        pos = pos
            .saturating_add(8)
            .saturating_add(size)
            .saturating_add(size & 1);
    }
    Ok(None)
}

/// 녹음 중 커지는 WAV 파일을 꼬리부터 읽는다 (`live.py::WavTail`).
pub struct WavTail {
    pub path: PathBuf,
    file: Option<File>,
    data: Option<usize>,
}

impl WavTail {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            file: None,
            data: None,
        }
    }

    fn ready(&mut self) -> Result<bool, LiveError> {
        if self.file.is_none() {
            match File::open(&self.path) {
                Ok(f) => self.file = Some(f),
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
                Err(e) => return Err(e.into()),
            }
        }
        if self.data.is_none() {
            let f = self.file.as_mut().unwrap();
            f.seek(SeekFrom::Start(0))?;
            let mut head = Vec::with_capacity(4096);
            f.take(4096).read_to_end(&mut head)?;
            self.data = data_offset(&head)?;
        }
        Ok(self.data.is_some())
    }

    pub fn frames(&mut self) -> Result<usize, LiveError> {
        if !self.ready()? {
            return Ok(0);
        }
        let data = self.data.unwrap();
        let file_len = self.file.as_ref().unwrap().metadata()?.len() as usize;
        Ok(file_len.saturating_sub(data) / 2)
    }

    pub fn read(&mut self, start: usize, n: usize) -> Result<Vec<i16>, LiveError> {
        if n == 0 || !self.ready()? {
            return Ok(Vec::new());
        }
        let data = self.data.unwrap();
        let f = self.file.as_mut().unwrap();
        f.seek(SeekFrom::Start((data + 2 * start) as u64))?;
        let mut buf = Vec::with_capacity(2 * n);
        f.take((2 * n) as u64).read_to_end(&mut buf)?;
        Ok(buf
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect())
    }

    pub fn close(&mut self) {
        self.file = None;
    }
}

/// 여러 트랙을 같은 48k 표본 위치로 합산·클립한다 (`live.py::Mixer`).
pub struct Mixer {
    pub tails: Vec<WavTail>,
    pub pos: usize,
}

impl Mixer {
    pub fn new(tails: Vec<WavTail>) -> Self {
        Self { tails, pos: 0 }
    }

    pub fn pending(&mut self) -> Result<usize, LiveError> {
        let mut max_f = 0usize;
        for t in &mut self.tails {
            max_f = max_f.max(t.frames()?);
        }
        Ok(max_f.saturating_sub(self.pos))
    }

    pub fn read(&mut self) -> Result<Vec<f32>, LiveError> {
        if self.tails.is_empty() {
            return Ok(Vec::new());
        }
        let mut avail = Vec::with_capacity(self.tails.len());
        for t in &mut self.tails {
            avail.push(t.frames()?.saturating_sub(self.pos));
        }
        let min_a = *avail.iter().min().unwrap_or(&0);
        let max_a = *avail.iter().max().unwrap_or(&0);
        let mut n = min_a;
        if ((max_a - min_a) as f64) > STALL_S * (REC_SR as f64) {
            n = max_a;
        }
        if n == 0 {
            return Ok(Vec::new());
        }
        let mut acc = vec![0.0_f32; n];
        for t in &mut self.tails {
            let x = t.read(self.pos, n)?;
            for (dst, &sample) in acc.iter_mut().zip(x.iter()) {
                *dst += (sample as f32) / 32768.0;
            }
        }
        self.pos += n;
        for v in &mut acc {
            *v = v.clamp(-1.0, 1.0);
        }
        Ok(acc)
    }

    pub fn skip(&mut self) -> Result<(), LiveError> {
        let pend = self.pending()?;
        self.pos += pend;
        self.pos -= self.pos % FACTOR;
        Ok(())
    }

    pub fn close(&mut self) {
        for t in &mut self.tails {
            t.close();
        }
    }
}

/// 상태 있는 48k -> 16k 스트리밍 데시메이터 (`live.py::Resampler`).
pub struct Resampler {
    buf: Vec<f32>,
}

impl Default for Resampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Resampler {
    pub fn new() -> Self {
        Self {
            buf: vec![0.0_f32; TAPS - 1],
        }
    }

    pub fn process(&mut self, x: &[f32]) -> Vec<f32> {
        let mut combined = Vec::with_capacity(self.buf.len() + x.len());
        combined.extend_from_slice(&self.buf);
        combined.extend_from_slice(x);
        if combined.len() < TAPS {
            self.buf = combined;
            return Vec::new();
        }
        let fir = fir_coeffs();
        let valid_len = combined.len() - TAPS + 1;
        let out_len = valid_len.div_ceil(FACTOR);
        let mut y = Vec::with_capacity(out_len);
        let mut pos = 0usize;
        while pos < valid_len {
            let win = &combined[pos..pos + TAPS];
            let mut acc = 0.0_f32;
            for k in 0..TAPS {
                acc += win[k] * fir[TAPS - 1 - k];
            }
            y.push(acc);
            pos += FACTOR;
        }
        self.buf = combined[y.len() * FACTOR..].to_vec();
        y
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CutKind {
    Partial,
    Final,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    pub kind: CutKind,
    pub uid: usize,
    pub start: usize,
    pub audio: Vec<f32>,
}

impl Cut {
    pub fn end(&self) -> usize {
        self.start + self.audio.len()
    }
}

/// 512표본 VAD 창 기반 발화 분할 상태기 (`live.py::Segmenter`).
pub struct Segmenter<F> {
    prob: F,
    t: usize,
    n: usize,
    rest: Vec<f32>,
    active: bool,
    buf: Vec<Vec<f32>>,
    pre: VecDeque<Vec<f32>>,
    pub uid: Option<usize>,
    start: usize,
    speech: usize,
    silence: usize,
    since: usize,
}

impl<F> Segmenter<F>
where
    F: FnMut(&[f32]) -> Result<f32, String>,
{
    pub fn new(prob: F) -> Self {
        Self {
            prob,
            t: 0,
            n: 0,
            rest: Vec::new(),
            active: false,
            buf: Vec::new(),
            pre: VecDeque::with_capacity(PREROLL_FRAMES),
            uid: None,
            start: 0,
            speech: 0,
            silence: 0,
            since: 0,
        }
    }

    fn idle(&mut self) {
        self.active = false;
        self.buf.clear();
        self.pre.clear();
        self.uid = None;
        self.start = 0;
        self.speech = 0;
        self.silence = 0;
        self.since = 0;
    }

    pub fn push(&mut self, x: &[f32]) -> Result<Vec<Cut>, String> {
        let mut combined = std::mem::take(&mut self.rest);
        combined.extend_from_slice(x);
        let n = (combined.len() / FRAME) * FRAME;
        self.rest = combined[n..].to_vec();
        let mut out = Vec::new();
        for chunk in combined[..n].as_chunks::<FRAME>().0 {
            out.extend(self.step_frame(chunk)?);
        }
        Ok(out)
    }

    fn step_frame(&mut self, f: &[f32]) -> Result<Vec<Cut>, String> {
        let p = (self.prob)(f)?;
        let at = self.t;
        self.t += FRAME;
        if !self.active {
            if p < THRESHOLD {
                if self.pre.len() == PREROLL_FRAMES {
                    self.pre.pop_front();
                }
                self.pre.push_back(f.to_vec());
                return Ok(Vec::new());
            }
            self.active = true;
            let pre_len = self.pre.len();
            self.buf = self.pre.drain(..).collect();
            self.buf.push(f.to_vec());
            self.start = at - pre_len * FRAME;
            self.speech = 1;
            self.silence = 0;
            self.since = self.buf.len();
            return Ok(Vec::new());
        }

        self.buf.push(f.to_vec());
        self.since += 1;
        if p >= THRESHOLD {
            self.speech += 1;
            self.silence = 0;
        } else if self.silence > 0 || p < NEG_THRESHOLD {
            self.silence += 1;
        }

        if self.silence >= SILENCE_FRAMES {
            return Ok(self.end_segment());
        }
        if self.silence == TAIL_FRAMES && self.speech >= MIN_SPEECH_FRAMES {
            self.since = 0;
            let frames = self.buf.clone();
            return Ok(vec![self.make_cut(CutKind::Partial, &frames)]);
        }
        if self.buf.len() >= MAX_FRAMES {
            return Ok(if self.silence >= TAIL_FRAMES {
                self.end_segment()
            } else {
                self.cap_segment()
            });
        }
        if self.since >= PARTIAL_FRAMES && self.silence == 0 {
            self.since = 0;
            let frames = self.buf.clone();
            return Ok(vec![self.make_cut(CutKind::Partial, &frames)]);
        }
        Ok(Vec::new())
    }

    fn make_cut(&mut self, kind: CutKind, frames: &[Vec<f32>]) -> Cut {
        if self.uid.is_none() {
            self.n += 1;
            self.uid = Some(self.n);
        }
        let mut audio = Vec::with_capacity(frames.len() * FRAME);
        for f in frames {
            audio.extend_from_slice(f);
        }
        Cut {
            kind,
            uid: self.uid.unwrap(),
            start: self.start,
            audio,
        }
    }

    fn trimmed_frames(&self) -> &[Vec<f32>] {
        let keep_end = self.buf.len() - self.silence + self.silence.min(TAIL_FRAMES);
        &self.buf[..keep_end]
    }

    fn end_segment(&mut self) -> Vec<Cut> {
        let out = if self.speech >= MIN_SPEECH_FRAMES || self.uid.is_some() {
            let trimmed = self.trimmed_frames().to_vec();
            vec![self.make_cut(CutKind::Final, &trimmed)]
        } else {
            Vec::new()
        };
        let tail_start = self.buf.len().saturating_sub(PREROLL_FRAMES);
        let tail: Vec<Vec<f32>> = self.buf[tail_start..].to_vec();
        self.idle();
        for f in tail {
            self.pre.push_back(f);
        }
        out
    }

    fn cap_segment(&mut self) -> Vec<Cut> {
        let w_start = self.buf.len().saturating_sub(CUT_SEARCH_FRAMES);
        let mut best_rel = 0usize;
        let mut best_energy = f64::INFINITY;
        for (idx, frame) in self.buf[w_start..].iter().enumerate() {
            let mean_sq = frame.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>()
                / (frame.len().max(1) as f64);
            if mean_sq < best_energy {
                best_energy = mean_sq;
                best_rel = idx;
            }
        }
        let k = w_start + best_rel;
        let head = self.buf[..k].to_vec();
        let rest = self.buf[k..].to_vec();
        let cut = self.make_cut(CutKind::Final, &head);
        self.start += k * FRAME;
        self.uid = None;
        self.since = rest.len();
        self.speech = rest.len().saturating_sub(self.silence);
        self.buf = rest;
        vec![cut]
    }

    pub fn flush(&mut self) -> Option<Cut> {
        if !self.active || (self.speech < MIN_SPEECH_FRAMES && self.uid.is_none()) {
            self.idle();
            return None;
        }
        let trimmed = self.trimmed_frames().to_vec();
        let cut = self.make_cut(CutKind::Final, &trimmed);
        self.idle();
        Some(cut)
    }

    pub fn reset(&mut self, t: usize) {
        self.idle();
        self.t = t;
        self.rest.clear();
    }
}

pub trait SpeakerTracker {
    fn feed(&mut self, y: &[f32]) -> Result<(), String>;
    fn label(&mut self, start: f64, end: f64) -> Option<String>;
    fn reset(&mut self, t: f64);
}

/// 프레임별 화자 확률 버퍼 (`live.py::SpeakerTrack` 공통 버퍼부).
pub struct SpeakerTrackBuffer {
    pub n_speakers: usize,
    probs: Vec<Vec<f32>>,
    base: usize,
    names: HashMap<usize, String>,
}

impl SpeakerTrackBuffer {
    pub const STRIDE: f64 = 0.01;
    pub const KEEP: usize = 12_000;

    pub fn new(n_speakers: usize) -> Self {
        Self {
            n_speakers,
            probs: Vec::new(),
            base: 0,
            names: HashMap::new(),
        }
    }

    pub fn push_frames(&mut self, frames: impl IntoIterator<Item = Vec<f32>>) {
        for frame in frames {
            if frame.len() == self.n_speakers {
                self.probs.push(frame);
            }
        }
        if self.probs.len() > Self::KEEP {
            let drop_n = self.probs.len() - Self::KEEP;
            self.probs.drain(..drop_n);
            self.base += drop_n;
        }
    }

    pub fn label(&mut self, start: f64, end: f64) -> Option<String> {
        let i0_raw = ((start / Self::STRIDE) as isize) - (self.base as isize);
        let i1_raw = ((end / Self::STRIDE) as isize) - (self.base as isize);
        let i0 = (i0_raw.max(0) as usize).min(self.probs.len());
        let i1 = (i1_raw.max(0) as usize).min(self.probs.len());
        if i0 >= i1 {
            return None;
        }
        let mut counts = vec![0usize; self.n_speakers.max(1)];
        let mut any = false;
        for frame in &self.probs[i0..i1] {
            let mut best_idx = 0usize;
            let mut best_val = f32::NEG_INFINITY;
            for (idx, &v) in frame.iter().enumerate() {
                if v > best_val {
                    best_val = v;
                    best_idx = idx;
                }
            }
            if best_val > THRESHOLD {
                counts[best_idx] += 1;
                any = true;
            }
        }
        if !any {
            return None;
        }
        let mut win_idx = 0usize;
        let mut win_cnt = 0usize;
        for (idx, &cnt) in counts.iter().enumerate() {
            if cnt > win_cnt {
                win_cnt = cnt;
                win_idx = idx;
            }
        }
        let next_num = self.names.len() + 1;
        let label = self
            .names
            .entry(win_idx)
            .or_insert_with(|| format!("S{next_num}"))
            .clone();
        Some(label)
    }

    pub fn reset(&mut self, t: f64) {
        self.probs.clear();
        self.base = (t / Self::STRIDE).round_ties_even().max(0.0) as usize;
    }
}

#[derive(Debug, Clone)]
pub struct LiveMessages {
    pub diarizer_failed_prefix: String,
    pub live_lagging: String,
}

impl LiveMessages {
    pub fn korean() -> Self {
        Self {
            diarizer_failed_prefix: "실시간 화자 구분에 실패해 화자 없이 계속합니다: ".to_string(),
            live_lagging: "실시간 텍스트 변환이 녹음을 따라가지 못해 일부 구간을 건너뜁니다. 녹음과 녹음 종료 후 변환에는 영향이 없습니다".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LiveEvent {
    Live {
        kind: CutKind,
        id: String,
        start: f64,
        end: f64,
        text: String,
        speaker: Option<String>,
    },
    Warning {
        code: String,
        message: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct LiveStats {
    pub audio_sec: f64,
    pub asr_sec: f64,
    pub asr_rtf: Option<f64>,
    pub asr_calls: usize,
    pub finals: usize,
    pub partials: usize,
    pub skipped_partials: usize,
    pub dropped_finals: usize,
}

/// 실시간 루프 (`live.py::Live`).
pub struct Live<V, A, E, C> {
    pub mixer: Mixer,
    resample: Resampler,
    pub seg: Segmenter<V>,
    asr: A,
    emit: E,
    speakers: Option<Box<dyn SpeakerTracker>>,
    clock: C,
    messages: LiveMessages,
    audio_48k: usize,
    asr_sec: f64,
    asr_audio: f64,
    finals: usize,
    partials: usize,
    skipped: usize,
    calls: usize,
    dropped: usize,
    cache: Option<(usize, usize, String)>,
    lagging: bool,
    shown: Option<(usize, String, f64)>,
    deadline: Option<f64>,
}

impl<V, A, E, C> Live<V, A, E, C>
where
    V: FnMut(&[f32]) -> Result<f32, String>,
    A: FnMut(&[f32]) -> Result<String, String>,
    E: FnMut(LiveEvent),
    C: FnMut() -> f64,
{
    pub fn new(
        mixer: Mixer,
        vad_prob: V,
        asr: A,
        emit: E,
        clock: C,
        messages: LiveMessages,
        speakers: Option<Box<dyn SpeakerTracker>>,
    ) -> Self {
        Self {
            mixer,
            resample: Resampler::new(),
            seg: Segmenter::new(vad_prob),
            asr,
            emit,
            speakers,
            clock,
            messages,
            audio_48k: 0,
            asr_sec: 0.0,
            asr_audio: 0.0,
            finals: 0,
            partials: 0,
            skipped: 0,
            calls: 0,
            dropped: 0,
            cache: None,
            lagging: false,
            shown: None,
            deadline: None,
        }
    }

    pub fn stats(&self) -> LiveStats {
        let audio_sec = (self.audio_48k as f64) / (REC_SR as f64);
        LiveStats {
            audio_sec: round2(audio_sec),
            asr_sec: round2(self.asr_sec),
            asr_rtf: if audio_sec > 0.0 {
                Some(((self.asr_sec / audio_sec) * 1000.0).round_ties_even() / 1000.0)
            } else {
                None
            },
            asr_calls: self.calls,
            finals: self.finals,
            partials: self.partials,
            skipped_partials: self.skipped,
            dropped_finals: self.dropped,
        }
    }

    fn rtf(&self) -> f64 {
        if self.asr_audio > 0.0 {
            self.asr_sec / self.asr_audio
        } else {
            0.1
        }
    }

    fn lag(&mut self, cut: &Cut) -> Result<f64, LiveError> {
        let pend = self.mixer.pending()?;
        Ok(((self.mixer.pos + pend) as f64) / (REC_SR as f64) - (cut.end() as f64) / (SR as f64))
    }

    fn is_cached(&self, cut: &Cut) -> bool {
        matches!(self.cache, Some((uid, len, _)) if uid == cut.uid && len == cut.audio.len())
    }

    fn too_old(&mut self, cut: &Cut) -> Result<bool, LiveError> {
        if self.deadline.is_some() || self.is_cached(cut) {
            return Ok(false);
        }
        Ok(self.lag(cut)? > MAX_LAG_S)
    }

    fn warn_lagging(&mut self) {
        if !self.lagging {
            self.lagging = true;
            (self.emit)(LiveEvent::Warning {
                code: "live_lagging".to_string(),
                message: self.messages.live_lagging.clone(),
            });
        }
    }

    fn speaker_for(&mut self, start_s: f64, end_s: f64) -> Option<String> {
        self.speakers.as_mut().and_then(|s| s.label(start_s, end_s))
    }

    fn send(&mut self, kind: CutKind, uid: usize, start: f64, end: f64, text: String, speaker: Option<String>) {
        (self.emit)(LiveEvent::Live {
            kind,
            id: format!("l{uid:04}"),
            start: round2(start),
            end: round2(end),
            text,
            speaker,
        });
    }

    fn drop_final(&mut self, cut: &Cut) {
        self.warn_lagging();
        self.dropped += 1;
        if let Some((uid, text, _)) = self.shown.as_ref() {
            if *uid == cut.uid {
                let text = text.clone();
                self.shown = None;
                self.finals += 1;
                let s = (cut.start as f64) / (SR as f64);
                let e = (cut.end() as f64) / (SR as f64);
                let spk = self.speaker_for(s, e);
                self.send(CutKind::Final, cut.uid, s, e, text, spk);
            }
        }
    }

    fn feed_speakers(&mut self, y: &[f32]) {
        let Some(ref mut spk) = self.speakers else {
            return;
        };
        if y.is_empty() {
            return;
        }
        if let Err(err) = spk.feed(y) {
            self.speakers = None;
            (self.emit)(LiveEvent::Warning {
                code: "diarizer_failed".to_string(),
                message: format!("{}{err}", self.messages.diarizer_failed_prefix),
            });
        }
    }

    fn transcribe_cut(&mut self, cut: &Cut) -> Result<String, String> {
        if let Some((uid, len, ref cached)) = self.cache {
            if uid == cut.uid && len == cut.audio.len() {
                return Ok(cached.clone());
            }
        }
        let t0 = (self.clock)();
        let text = (self.asr)(&cut.audio)?;
        let elapsed = ((self.clock)() - t0).max(0.0);
        self.asr_sec += elapsed;
        self.asr_audio += (cut.audio.len() as f64) / (SR as f64);
        self.calls += 1;
        self.cache = Some((cut.uid, cut.audio.len(), text.clone()));
        Ok(text)
    }

    fn emit_partial(&mut self, cut: &Cut) -> Result<(), String> {
        let text = self.transcribe_cut(cut)?;
        if text.is_empty() {
            return Ok(());
        }
        self.partials += 1;
        let s = (cut.start as f64) / (SR as f64);
        let e = (cut.end() as f64) / (SR as f64);
        self.shown = Some((cut.uid, text.clone(), s));
        let spk = self.speaker_for(s, e);
        self.send(CutKind::Partial, cut.uid, s, e, text, spk);
        Ok(())
    }

    fn emit_final(&mut self, cut: &Cut) -> Result<(), String> {
        let shown_text = self
            .shown
            .as_ref()
            .filter(|(uid, _, _)| *uid == cut.uid)
            .map(|(_, t, _)| t.clone());

        let text = if !self.is_cached(cut)
            && self
                .deadline
                .is_some_and(|dl| (self.clock)() + ((cut.audio.len() as f64) / (SR as f64)) * self.rtf() > dl)
        {
            shown_text.clone().unwrap_or_default()
        } else {
            self.transcribe_cut(cut)?
        };

        if shown_text.is_some() {
            self.shown = None;
        } else if text.is_empty() {
            return Ok(());
        }
        self.finals += 1;
        let s = (cut.start as f64) / (SR as f64);
        let e = (cut.end() as f64) / (SR as f64);
        let spk = self.speaker_for(s, e);
        self.send(CutKind::Final, cut.uid, s, e, text, spk);
        Ok(())
    }

    fn skip_ahead(&mut self) -> Result<(), LiveError> {
        self.warn_lagging();
        let cur_uid = self.seg.uid;
        if let Some((uid, text, start)) = self.shown.take() {
            if Some(uid) == cur_uid {
                let end = (self.mixer.pos as f64) / (REC_SR as f64);
                self.finals += 1;
                self.send(CutKind::Final, uid, start, end, text, None);
            } else {
                self.shown = Some((uid, text, start));
            }
        }
        self.mixer.skip()?;
        self.resample = Resampler::new();
        self.seg.reset(self.mixer.pos / FACTOR);
        let t_sec = (self.mixer.pos as f64) / (REC_SR as f64);
        if let Some(ref mut spk) = self.speakers {
            spk.reset(t_sec);
        }
        Ok(())
    }

    pub fn step(&mut self) -> Result<bool, String> {
        let x = self.mixer.read().map_err(|e| e.to_string())?;
        if x.is_empty() {
            return Ok(false);
        }
        self.audio_48k += x.len();
        let y = self.resample.process(&x);
        self.feed_speakers(&y);
        let cuts = self.seg.push(&y)?;

        let mut last_partial = None;
        for (i, c) in cuts.iter().enumerate() {
            if c.kind == CutKind::Partial {
                last_partial = Some(i);
            }
        }

        for (i, c) in cuts.iter().enumerate() {
            match c.kind {
                CutKind::Final => {
                    if self.too_old(c).map_err(|e| e.to_string())? {
                        self.drop_final(c);
                    } else {
                        self.emit_final(c)?;
                    }
                }
                CutKind::Partial => {
                    let has_final = cuts
                        .iter()
                        .any(|other| other.kind == CutKind::Final && other.uid == c.uid);
                    if self.deadline.is_none()
                        && last_partial == Some(i)
                        && !has_final
                        && self.lag(c).map_err(|e| e.to_string())? < PARTIAL_LAG_S
                    {
                        self.emit_partial(c)?;
                    } else {
                        self.skipped += 1;
                    }
                }
            }
        }

        if self.deadline.is_none()
            && (self.mixer.pending().map_err(|e| e.to_string())? as f64)
                > MAX_LAG_S * (REC_SR as f64)
        {
            self.skip_ahead().map_err(|e| e.to_string())?;
        }
        Ok(true)
    }

    pub fn finish(&mut self) -> Result<(), String> {
        let dl = (self.clock)() + STOP_BUDGET_S;
        self.deadline = Some(dl);
        while (self.clock)() < dl && self.step()? {}
        if let Some(cut) = self.seg.flush() {
            self.emit_final(&cut)?;
        }
        Ok(())
    }
}

/// `recording.json`의 트랙 목록 또는 `mic.wav`·`system.wav`를 찾는다 (`live.py::find_tracks`).
pub fn find_tracks(rec_dir: &Path, stop: &AtomicBool, wait_s: f64) -> Result<Vec<PathBuf>, LiveError> {
    let start = Instant::now();
    let max_wait = Duration::from_secs_f64(wait_s.max(0.0));
    loop {
        if let Ok(raw) = fs::read_to_string(rec_dir.join("recording.json")) {
            if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) {
                if let Some(Value::Object(tracks)) = map.get("tracks") {
                    let out: Vec<PathBuf> = tracks
                        .values()
                        .filter_map(|v| v.as_str().map(|name| rec_dir.join(name)))
                        .collect();
                    if !out.is_empty() {
                        return Ok(out);
                    }
                }
            }
        }
        if start.elapsed() >= max_wait || stop.load(Ordering::Relaxed) {
            break;
        }
        std::thread::sleep(Duration::from_secs_f64(POLL_S));
    }
    let found: Vec<PathBuf> = ["mic.wav", "system.wav"]
        .into_iter()
        .map(|name| rec_dir.join(name))
        .filter(|p| p.is_file())
        .collect();
    if found.is_empty() {
        return Err(LiveError::NoTracks(rec_dir.to_path_buf()));
    }
    Ok(found)
}

/// 모노 16-bit PCM WAV를 직렬화한다.
pub(crate) fn encode_mono_wav_i16(samples: &[i16], sample_rate: u32) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// 48kHz mono 16-bit PCM WAV를 실시간 모의·테스트용으로 직렬화한다.
pub fn encode_wav_48k_i16(samples: &[i16]) -> Vec<u8> {
    encode_mono_wav_i16(samples, REC_SR as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io::Write;
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp_dir(tag: &str) -> PathBuf {
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let d = std::env::temp_dir().join(format!("tractus_live_{tag}_{ns}"));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn wav_header_and_tail_handle_growing_and_half_samples() {
        let dir = tmp_dir("tail");
        let p = dir.join("mic.wav");
        let mut tail = WavTail::new(p.clone());
        assert_eq!(tail.frames().unwrap(), 0);

        fs::write(&p, b"RIFF\x00\x00\x00\x00WA").unwrap();
        assert_eq!(tail.frames().unwrap(), 0);

        let full = encode_wav_48k_i16(&[1000, -2000, 3000]);
        // 마지막 표본 1바이트만 먼저 쓴 상태
        fs::write(&p, &full[..full.len() - 1]).unwrap();
        assert_eq!(tail.frames().unwrap(), 2);
        assert_eq!(tail.read(0, 5).unwrap(), vec![1000, -2000]);

        let mut f = fs::OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(&full[full.len() - 1..]).unwrap();
        assert_eq!(tail.frames().unwrap(), 3);
        assert_eq!(tail.read(2, 5).unwrap(), vec![3000]);

        assert!(matches!(
            data_offset(b"NOTAWAV_____12345678"),
            Err(LiveError::InvalidWav(_))
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mixer_sums_clips_and_skips_stalled_track() {
        let dir = tmp_dir("mix");
        let a_path = dir.join("mic.wav");
        let b_path = dir.join("system.wav");

        let a: Vec<i16> = vec![20_000; 100];
        let b: Vec<i16> = vec![20_000; 100];
        fs::write(&a_path, encode_wav_48k_i16(&a)).unwrap();
        fs::write(&b_path, encode_wav_48k_i16(&b)).unwrap();

        let mut mixer = Mixer::new(vec![WavTail::new(a_path.clone()), WavTail::new(b_path.clone())]);
        let got = mixer.read().unwrap();
        assert_eq!(got.len(), 100);
        assert!(got.iter().all(|&v| (v - 1.0).abs() < 1e-6));

        // 트랙 A만 1.2초 앞질러 가고 트랙 B는 멈춤 -> STALL_S(1.0s) 초과로 0 패딩 진행
        let extra = vec![16_384_i16; REC_SR + 10_000];
        let mut combined_a = a;
        combined_a.extend_from_slice(&extra);
        fs::write(&a_path, encode_wav_48k_i16(&combined_a)).unwrap();
        let stepped = mixer.read().unwrap();
        assert_eq!(stepped.len(), extra.len());
        assert!((stepped[0] - 0.5).abs() < 1e-3);

        mixer.skip().unwrap();
        assert_eq!(mixer.pos % FACTOR, 0);
        mixer.close();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resampler_preserves_unity_dc_gain_and_block_split_invariance() {
        let mut one_shot = Resampler::new();
        let sig: Vec<f32> = (0..1200)
            .map(|i| if i < 200 { 1.0 } else { (2.0 * PI * 400.0 * i as f64 / REC_SR as f64).sin() as f32 })
            .collect();
        let full = one_shot.process(&sig);
        // DC 구간(탭 안정화 이후) ~ 1.0
        assert!((full[35] - 1.0).abs() < 1e-4);

        let mut chunked = Resampler::new();
        let mut cat = Vec::new();
        for ch in sig.chunks(73) {
            cat.extend(chunked.process(ch));
        }
        assert_eq!(full.len(), cat.len());
        let diff = full
            .iter()
            .zip(cat.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(diff < 1e-6, "chunked vs one_shot max diff {diff}");
    }

    #[test]
    fn segmenter_covers_partials_silence_final_cap_and_flush() {
        // 확률 시퀀스: 10프레임 무음, 100프레임 발화, 16프레임 무음 -> PARTIAL + pre-final + FINAL
        let probs: Rc<Vec<f32>> = Rc::new(
            std::iter::repeat_n(0.1_f32, 10)
                .chain(std::iter::repeat_n(0.9, 100))
                .chain(std::iter::repeat_n(0.1, 16))
                .collect(),
        );
        let idx = Rc::new(Cell::new(0usize));
        let p_ref = Rc::clone(&probs);
        let idx_ref = Rc::clone(&idx);
        let mut seg = Segmenter::new(move |_| {
            let k = idx_ref.get();
            idx_ref.set(k + 1);
            Ok(p_ref[k])
        });
        let audio = vec![0.1_f32; probs.len() * FRAME];
        let cuts = seg.push(&audio).unwrap();
        assert!(cuts.iter().any(|c| c.kind == CutKind::Partial));
        let finals: Vec<&Cut> = cuts.iter().filter(|c| c.kind == CutKind::Final).collect();
        assert_eq!(finals.len(), 1);
        // preroll 6 + speech 100 + tail 6
        assert_eq!(finals[0].audio.len(), (6 + 100 + 6) * FRAME);

        // 8초 상한 컷(가장 에너지 낮은 프레임에서 절단) + flush 테스트
        let mut seg_cap = Segmenter::new(|_| Ok(0.9));
        let mut long = Vec::new();
        for f in 0..MAX_FRAMES {
            let amp = if f == MAX_FRAMES - 10 { 0.001 } else { 0.5 };
            long.extend(std::iter::repeat_n(amp, FRAME));
        }
        let cap_cuts = seg_cap.push(&long).unwrap();
        let cap_final = cap_cuts.last().expect("expected final cut at MAX_FRAMES");
        assert_eq!(cap_cuts.iter().filter(|c| c.kind == CutKind::Final).count(), 1);
        assert_eq!(cap_final.kind, CutKind::Final);
        assert_eq!(cap_final.audio.len(), (MAX_FRAMES - 10) * FRAME);
        let flushed = seg_cap.flush().unwrap();
        assert_eq!(flushed.audio.len(), 10 * FRAME);
    }

    #[test]
    fn live_loop_reuses_pre_transcribe_cache_and_tracks_stats() {
        let dir = tmp_dir("loop");
        let mic = dir.join("mic.wav");
        // 1차 쓰기: 4프레임 무음 + 12프레임 발화 + 6프레임 무음(TAIL_FRAMES) -> partial + 캐시 채움
        let first_16k = 22 * FRAME;
        let first_samples: Vec<i16> = vec![100; first_16k * FACTOR];
        fs::write(&mic, encode_wav_48k_i16(&first_samples)).unwrap();

        let clock_val = Rc::new(Cell::new(0.0_f64));
        let cv_asr = Rc::clone(&clock_val);
        let cv_loop = Rc::clone(&clock_val);
        let events: Rc<std::cell::RefCell<Vec<LiveEvent>>> =
            Rc::new(std::cell::RefCell::new(Vec::new()));
        let ev_clone = Rc::clone(&events);

        let frame_idx = Rc::new(Cell::new(0usize));
        let fi = Rc::clone(&frame_idx);

        struct StubSpeakerTracker(SpeakerTrackBuffer);
        impl SpeakerTracker for StubSpeakerTracker {
            fn feed(&mut self, _y: &[f32]) -> Result<(), String> {
                Ok(())
            }
            fn label(&mut self, start: f64, end: f64) -> Option<String> {
                self.0.label(start, end)
            }
            fn reset(&mut self, t: f64) {
                self.0.reset(t);
            }
        }

        let mut spk = SpeakerTrackBuffer::new(4);
        spk.push_frames(vec![vec![0.0, 0.9, 0.0, 0.0]; 200]);

        let mixer = Mixer::new(vec![WavTail::new(mic.clone())]);
        let mut lv = Live::new(
            mixer,
            move |_| {
                let k = fi.get();
                fi.set(k + 1);
                Ok(if (4..16).contains(&k) { 0.9 } else { 0.1 })
            },
            move |_pcm| {
                cv_asr.set(cv_asr.get() + 0.05);
                Ok("안녕하세요".to_string())
            },
            move |e| ev_clone.borrow_mut().push(e),
            move || cv_loop.get(),
            LiveMessages::korean(),
            Some(Box::new(StubSpeakerTracker(spk))),
        );

        assert!(lv.step().unwrap());
        // 2차 쓰기: 나머지 10+ 프레임 무음을 실제 녹음처럼 파일 끝에 append -> 캐시 재사용으로 asr_calls 유지
        let mut f = fs::OpenOptions::new().append(true).open(&mic).unwrap();
        let append_bytes: Vec<u8> = std::iter::repeat_n(100_i16, 12 * FRAME * FACTOR)
            .flat_map(|s| s.to_le_bytes())
            .collect();
        f.write_all(&append_bytes).unwrap();
        assert!(lv.step().unwrap());
        lv.finish().unwrap();
        let st = lv.stats();
        assert_eq!(st.finals, 1);
        assert_eq!(st.partials, 1);
        // TAIL_FRAMES=6 쉼에서 미리 전사한 캐시를 FINAL이 그대로 재사용했으므로 asr_calls는 1번!
        assert_eq!(st.asr_calls, 1);

        let captured = events.borrow();
        assert!(captured.iter().any(|e| matches!(
            e,
            LiveEvent::Live {
                kind: CutKind::Final,
                text,
                speaker: Some(s),
                ..
            } if text == "안녕하세요" && s == "S1"
        )));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_tracks_reads_recording_json_or_falls_back_to_mic_wav() {
        let dir = tmp_dir("tracks");
        let stop = AtomicBool::new(true);
        assert!(find_tracks(&dir, &stop, 0.0).is_err());

        fs::write(dir.join("mic.wav"), b"x").unwrap();
        assert_eq!(find_tracks(&dir, &stop, 0.0).unwrap(), vec![dir.join("mic.wav")]);

        fs::write(
            dir.join("recording.json"),
            r#"{"tracks":{"mic":"mic.wav","sys":"system.wav"}}"#,
        )
        .unwrap();
        let tracks = find_tracks(&dir, &stop, 0.0).unwrap();
        assert!(tracks.contains(&dir.join("mic.wav")));
        assert!(tracks.contains(&dir.join("system.wav")));
        let _ = fs::remove_dir_all(&dir);
    }
}
