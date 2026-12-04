//! 목소리 프로필 (`src/tractus/voices.py` 및 `commands/voiceprint.py` 도메인 로직 1:1 이식).
//! 임베딩은 생체정보로 `$TRACTUS_HOME/voices.json`(권한 `0o600`)에만 두고 회의 폴더·MCP·LLM·로그로 내보내지 않는다.

use crate::audio;
use crate::fs_compat;
use crate::store::{self, DocWords, StoreError};
use chrono::{Local, SecondsFormat};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub const SR: usize = 16_000;
pub const MODEL_ID: &str = "3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced";
pub const MODEL_FILE: &str = "3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx";
pub const MODEL_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx";
pub const MODEL_SHA256: &str = "aa3cfc16963a10586a9393f5035d6d6b57e98d358b347f80c2a30bf4f00ceba2";
pub const MODEL_DIR: &str = "3dspeaker-campplus-zh-en";

pub const THRESHOLD: f64 = 0.70;
pub const MARGIN: f64 = 0.08;
pub const MIN_CLIP_S: f64 = 1.5;
pub const MAX_CLIP_S: f64 = 10.0;
pub const MAX_CLIPS: usize = 3;
pub const MAX_SAMPLES: usize = 5;
pub const VOICES_FILE: &str = "voices.json";
pub const VOICES_LOCK_FILE: &str = ".voices.lock";
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceError {
    InvalidProfile(PathBuf),
    ModelMissing(PathBuf),
    InvalidModel(PathBuf, String),
    ClipTooShort,
    NoUsableClips,
    EmbedFailed(String),
    Io(String),
    Json(String),
}

impl fmt::Display for VoiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidProfile(p) => write!(f, "invalid voice profile format: {}", p.display()),
            Self::ModelMissing(p) => write!(f, "voice model file missing: {}", p.display()),
            Self::InvalidModel(p, msg) => {
                write!(f, "invalid voice model file {}: {msg}", p.display())
            }
            Self::ClipTooShort => write!(f, "voice segment is too short"),
            Self::NoUsableClips => write!(f, "no usable speech segment for voice registration"),
            Self::EmbedFailed(msg) => write!(f, "voice embedding failed: {msg}"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
            Self::Json(msg) => write!(f, "JSON error: {msg}"),
        }
    }
}

impl std::error::Error for VoiceError {}

impl From<std::io::Error> for VoiceError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

impl From<serde_json::Error> for VoiceError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err.to_string())
    }
}

/// 16 kHz mono float32 PCM 구간에서 L2 정규화된 화자 임베딩을 뽑는다.
pub trait VoiceEmbedder {
    fn embed(&self, pcm: &[f32]) -> Result<Vec<f32>, VoiceError>;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceSample {
    pub embedding: Vec<f32>,
    pub meeting_id: String,
    #[serde(default)]
    pub added_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoicePerson {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default = "default_consent")]
    pub consent: bool,
    #[serde(default)]
    pub samples: Vec<VoiceSample>,
}

fn default_consent() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceProfiles {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub people: Vec<VoicePerson>,
}

fn default_version() -> u32 {
    VERSION
}

impl VoiceProfiles {
    pub fn empty() -> Self {
        Self {
            version: VERSION,
            model: MODEL_ID.to_string(),
            people: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub person_id: String,
    pub name: String,
    pub score: f64,
}

impl Suggestion {
    pub fn to_value(&self) -> Value {
        serde_json::json!({
            "person_id": self.person_id,
            "name": self.name,
            "score": self.score,
        })
    }
}

pub fn suggestions_to_values(map: &BTreeMap<String, Suggestion>) -> BTreeMap<String, Value> {
    map.iter()
        .map(|(k, v)| (k.clone(), v.to_value()))
        .collect()
}

pub fn unit_vec(v: &[f32]) -> Vec<f32> {
    let norm = v.iter().map(|&x| (x * x) as f64).sum::<f64>().sqrt() as f32;
    if norm > 0.0 {
        v.iter().map(|&x| x / norm).collect()
    } else {
        v.to_vec()
    }
}

fn dot_f32(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

fn round_2(v: f64) -> f64 {
    (v * 100.0).round_ties_even() / 100.0
}

fn round_6(v: f64) -> f64 {
    (v * 1_000_000.0).round_ties_even() / 1_000_000.0
}

pub fn model_path(models_dir: &Path) -> PathBuf {
    models_dir.join(MODEL_DIR).join(MODEL_FILE)
}

pub fn model_hint(models_dir: &Path) -> String {
    let p = model_path(models_dir);
    let parent = p.parent().map(Path::display).map(|d| d.to_string()).unwrap_or_default();
    format!(
        "{}\n  tractus models download voices\n  mkdir -p {parent} && curl -L -o {} {MODEL_URL}  sha256 {MODEL_SHA256}",
        p.display(),
        p.display()
    )
}

/// 목소리 인식 ONNX 파일이 존재하고 고정 SHA-256과 일치하는지 확인한다.
pub fn model_present(models_dir: &Path) -> bool {
    let p = model_path(models_dir);
    if !p.is_file() {
        return false;
    }
    audio::sha256_files(&[p]).is_ok_and(|hex| hex == MODEL_SHA256)
}

/// 모델 파일이 없으면 `Ok(None)`, 해시가 다르면 `Err(VoiceError::InvalidModel)`, 정상이면 `Ok(Some(path))`.
pub fn verify_model_file(models_dir: &Path) -> Result<Option<PathBuf>, VoiceError> {
    let p = model_path(models_dir);
    if !p.is_file() {
        return Ok(None);
    }
    let hex = audio::sha256_files(std::slice::from_ref(&p))
        .map_err(|e| VoiceError::Io(e.to_string()))?;
    if hex != MODEL_SHA256 {
        return Err(VoiceError::InvalidModel(p, "sha256 mismatch".to_string()));
    }
    Ok(Some(p))
}

/// 화자 `label`의 구간 중 `MIN_CLIP_S` 이상인 것을 긴 순서대로 최대 `MAX_CLIPS`개 고른다.
/// `MAX_CLIP_S`보다 길면 앞부분만 자른다 (`voices.py::clips` 1:1 이식).
pub fn clips(segments: &[Value], label: &str) -> Vec<(f64, f64)> {
    let mut mine: Vec<(f64, f64)> = segments
        .iter()
        .filter(|s| s.get("speaker").and_then(Value::as_str) == Some(label))
        .filter_map(|s| {
            let start = s.get("start").and_then(Value::as_f64)?;
            let end = s.get("end").and_then(Value::as_f64)?;
            ((end - start) >= MIN_CLIP_S - 1e-9).then_some((start, end))
        })
        .collect();
    mine.sort_by(|a, b| (b.1 - b.0).total_cmp(&(a.1 - a.0)));
    mine.into_iter()
        .take(MAX_CLIPS)
        .map(|(s, e)| (s, e.min(s + MAX_CLIP_S)))
        .collect()
}

/// 화자 구간 임베딩들의 L2 정규화 평균 (`voices.py::speaker_embedding` 1:1 이식).
pub fn speaker_embedding<E: VoiceEmbedder + ?Sized>(
    embedder: &E,
    pcm: &[f32],
    segments: &[Value],
    label: &str,
) -> Result<Option<Vec<f32>>, VoiceError> {
    let selected = clips(segments, label);
    if selected.is_empty() {
        return Ok(None);
    }
    let mut sum: Vec<f64> = Vec::new();
    let count = selected.len();
    for (s, e) in selected {
        let a = ((s * (SR as f64)).round_ties_even().max(0.0) as usize).min(pcm.len());
        let b = ((e * (SR as f64)).round_ties_even().max(0.0) as usize).min(pcm.len());
        let slice = if b > a { &pcm[a..b] } else { &[][..] };
        let emb = embedder.embed(slice)?;
        if sum.is_empty() {
            sum.resize(emb.len(), 0.0);
        }
        for (acc, &val) in sum.iter_mut().zip(emb.iter()) {
            *acc += val as f64;
        }
    }
    let mean: Vec<f32> = sum.into_iter().map(|x| (x / (count as f64)) as f32).collect();
    Ok(Some(unit_vec(&mean)))
}

/// 정방·직사각 비용 행렬에 대한 정확한 최소 비용 1:1 배정 (Hungarian / Jonker-Volgenant).
pub fn linear_sum_assignment(cost: &[Vec<f64>]) -> Vec<(usize, usize)> {
    let rows = cost.len();
    if rows == 0 {
        return Vec::new();
    }
    let cols = cost[0].len();
    if cols == 0 {
        return Vec::new();
    }

    let transposed = rows > cols;
    let (r, c) = if transposed { (cols, rows) } else { (rows, cols) };

    let mut u = vec![0.0_f64; r + 1];
    let mut v = vec![0.0_f64; c + 1];
    let mut p = vec![0usize; c + 1];
    let mut way = vec![0usize; c + 1];

    for i in 1..=r {
        p[0] = i;
        let mut j0 = 0usize;
        let mut minv = vec![f64::INFINITY; c + 1];
        let mut used = vec![false; c + 1];
        loop {
            used[j0] = true;
            let i0 = p[j0];
            let mut delta = f64::INFINITY;
            let mut j1 = 0usize;
            for j in 1..=c {
                if !used[j] {
                    let w = if transposed {
                        cost[j - 1][i0 - 1]
                    } else {
                        cost[i0 - 1][j - 1]
                    };
                    let cur = w - u[i0] - v[j];
                    if cur < minv[j] {
                        minv[j] = cur;
                        way[j] = j0;
                    }
                    if minv[j] < delta {
                        delta = minv[j];
                        j1 = j;
                    }
                }
            }
            for j in 0..=c {
                if used[j] {
                    u[p[j]] += delta;
                    v[j] -= delta;
                } else {
                    minv[j] -= delta;
                }
            }
            j0 = j1;
            if p[j0] == 0 {
                break;
            }
        }
        loop {
            let j1 = way[j0];
            p[j0] = p[j1];
            j0 = j1;
            if j0 == 0 {
                break;
            }
        }
    }

    let mut pairs = Vec::with_capacity(r);
    for (j, &row_idx) in p.iter().enumerate().skip(1) {
        if row_idx != 0 {
            let pair = if transposed {
                (j - 1, row_idx - 1)
            } else {
                (row_idx - 1, j - 1)
            };
            pairs.push(pair);
        }
    }
    pairs.sort_by_key(|&(i, _)| i);
    pairs
}

/// 화자 임베딩들과 등록된 사람 중심 벡터를 코사인 유사도 + 헝가리안 1:1 배정으로 맞춘다 (`voices.py::match`).
/// `dismissed[label]`에 속한 사람은 배정 후보에서 빼지만, 2위 점수(`MARGIN`) 계산에는 남겨 둔다.
pub fn match_speakers_with_params(
    speaker_embs: &[(String, Vec<f32>)],
    people: &[VoicePerson],
    dismissed: &BTreeMap<String, HashSet<String>>,
    threshold: f64,
    margin: f64,
) -> BTreeMap<String, Suggestion> {
    let valid_people: Vec<&VoicePerson> = people.iter().filter(|p| !p.samples.is_empty()).collect();
    if valid_people.is_empty() || speaker_embs.is_empty() {
        return BTreeMap::new();
    }

    let centroids: Vec<Vec<f32>> = valid_people
        .iter()
        .map(|p| {
            let dim = p.samples[0].embedding.len();
            let mut sum = vec![0.0_f64; dim];
            for s in &p.samples {
                for (acc, &x) in sum.iter_mut().zip(s.embedding.iter()) {
                    *acc += x as f64;
                }
            }
            let n = p.samples.len() as f64;
            let mean: Vec<f32> = sum.into_iter().map(|x| (x / n) as f32).collect();
            unit_vec(&mean)
        })
        .collect();

    let n_labels = speaker_embs.len();
    let n_people = valid_people.len();
    let mut scores = vec![vec![0.0_f64; n_people]; n_labels];
    let mut allowed = vec![vec![true; n_people]; n_labels];
    let mut cost = vec![vec![1.0_f64; n_people]; n_labels];

    for (i, (label, emb)) in speaker_embs.iter().enumerate() {
        let u_emb = unit_vec(emb);
        let refused = dismissed.get(label);
        for (j, p) in valid_people.iter().enumerate() {
            let s = dot_f32(&u_emb, &centroids[j]) as f64;
            scores[i][j] = s;
            let ok = !refused.is_some_and(|set| set.contains(&p.id));
            allowed[i][j] = ok;
            cost[i][j] = if ok { -s } else { 1.0 };
        }
    }

    let mut out = BTreeMap::new();
    for (i, j) in linear_sum_assignment(&cost) {
        if !allowed[i][j] {
            continue;
        }
        let s = scores[i][j];
        let second = (0..n_people)
            .filter(|&k| k != j)
            .map(|k| scores[i][k])
            .fold(-1.0_f64, f64::max);
        if s >= threshold && (s - second) >= margin {
            out.insert(
                speaker_embs[i].0.clone(),
                Suggestion {
                    person_id: valid_people[j].id.clone(),
                    name: valid_people[j].name.clone(),
                    score: round_2(s),
                },
            );
        }
    }
    out
}

pub fn match_speakers(
    speaker_embs: &[(String, Vec<f32>)],
    people: &[VoicePerson],
    dismissed: &BTreeMap<String, HashSet<String>>,
) -> BTreeMap<String, Suggestion> {
    match_speakers_with_params(speaker_embs, people, dismissed, THRESHOLD, MARGIN)
}

pub fn suggest<E: VoiceEmbedder + ?Sized>(
    embedder: &E,
    pcm: &[f32],
    segments: &[Value],
    people: &[VoicePerson],
    labels: &[String],
    dismissed: &BTreeMap<String, HashSet<String>>,
) -> Result<BTreeMap<String, Suggestion>, VoiceError> {
    let mut embs = Vec::new();
    for lb in labels {
        if let Some(v) = speaker_embedding(embedder, pcm, segments, lb)? {
            embs.push((lb.clone(), v));
        }
    }
    Ok(match_speakers(&embs, people, dismissed))
}

pub fn load_profiles(home: &Path) -> Result<VoiceProfiles, VoiceError> {
    let path = home.join(VOICES_FILE);
    if !path.exists() {
        return Ok(VoiceProfiles::empty());
    }
    let raw = fs::read_to_string(&path)?;
    let val: Value = serde_json::from_str(&raw).map_err(|_| VoiceError::InvalidProfile(path.clone()))?;
    let Some(obj) = val.as_object() else {
        return Err(VoiceError::InvalidProfile(path));
    };
    if !obj.get("people").is_some_and(Value::is_array) {
        return Err(VoiceError::InvalidProfile(path));
    }
    serde_json::from_value::<VoiceProfiles>(val).map_err(|_| VoiceError::InvalidProfile(path))
}

/// `$TRACTUS_HOME/.voices.lock` 배타 잠금.
/// 잠금 순서 규칙: 반드시 `store::note_lock` 다음 순서로 잡아야 하며, 이 잠금을 쥔 채 `note_lock`을 잡지 않는다.
pub fn profiles_lock(home: &Path) -> Result<fs_compat::LockGuard, VoiceError> {
    fs::create_dir_all(home)?;
    Ok(fs_compat::lock_exclusive(&home.join(VOICES_LOCK_FILE))?)
}

pub fn save_profiles(home: &Path, data: &VoiceProfiles) -> Result<(), VoiceError> {
    fs::create_dir_all(home)?;
    let text = serde_json::to_string(data)?;
    fs_compat::write_atomic_restricted(&home.join(VOICES_FILE), &text)?;
    Ok(())
}

pub fn restore_profiles(home: &Path, previous: Option<&VoiceProfiles>) -> Result<(), VoiceError> {
    match previous {
        None => {
            let p = home.join(VOICES_FILE);
            if p.exists() {
                let _ = fs::remove_file(p);
            }
            Ok(())
        }
        Some(prev) => save_profiles(home, prev),
    }
}

pub fn needs_reenroll(data: &VoiceProfiles) -> bool {
    data.model != MODEL_ID && !data.people.is_empty()
}

pub fn usable_people(data: &VoiceProfiles) -> Vec<VoicePerson> {
    if data.model == MODEL_ID {
        data.people.clone()
    } else {
        Vec::new()
    }
}

fn now_iso() -> String {
    Local::now().to_rfc3339_opts(SecondsFormat::Secs, false)
}

/// 순수 함수: 이름이 정확히 같은 사람에게 표본(최대 `MAX_SAMPLES`)을 덧붙이고 새 프로필과 그 사람을 돌려준다.
/// 다른 모델로 등록한 기존 프로필은 폐기한다 (`voices.py::enroll`).
pub fn enroll(
    data: &VoiceProfiles,
    name: &str,
    embedding: &[f32],
    meeting_id: &str,
) -> (VoiceProfiles, VoicePerson) {
    let unit = unit_vec(embedding);
    let rounded: Vec<f32> = unit.into_iter().map(|x| round_6(x as f64) as f32).collect();
    let now = now_iso();
    let sample = VoiceSample {
        embedding: rounded,
        meeting_id: meeting_id.to_string(),
        added_at: now.clone(),
    };

    let mut people = usable_people(data);
    let person = if let Some(pos) = people.iter().position(|p| p.name == name) {
        let mut updated = people[pos].clone();
        updated.consent = true;
        updated.samples.push(sample);
        if updated.samples.len() > MAX_SAMPLES {
            let drop_n = updated.samples.len() - MAX_SAMPLES;
            updated.samples.drain(0..drop_n);
        }
        people[pos] = updated.clone();
        updated
    } else {
        let created = VoicePerson {
            id: store::new_ulid(),
            name: name.to_string(),
            created_at: now,
            consent: true,
            samples: vec![sample],
        };
        people.push(created.clone());
        created
    };

    (
        VoiceProfiles {
            version: VERSION,
            model: MODEL_ID.to_string(),
            people,
        },
        person,
    )
}

/// 순수 함수: ID 또는 이름이 `reference`와 일치하는 사람을 지운 프로필과 지운 ID 목록을 돌려준다.
pub fn forget(data: &VoiceProfiles, reference: &str) -> (VoiceProfiles, Vec<String>) {
    let gone: Vec<String> = data
        .people
        .iter()
        .filter(|p| p.id == reference || p.name == reference)
        .map(|p| p.id.clone())
        .collect();
    let gone_set: HashSet<&str> = gone.iter().map(String::as_str).collect();
    let kept: Vec<VoicePerson> = data
        .people
        .iter()
        .filter(|p| !gone_set.contains(p.id.as_str()))
        .cloned()
        .collect();
    (
        VoiceProfiles {
            version: data.version,
            model: data.model.clone(),
            people: kept,
        },
        gone,
    )
}

pub fn still_registered(
    home: &Path,
    suggestions: BTreeMap<String, Suggestion>,
) -> BTreeMap<String, Suggestion> {
    if suggestions.is_empty() {
        return suggestions;
    }
    let Ok(profiles) = load_profiles(home) else {
        return suggestions;
    };
    let ids: HashSet<String> = profiles.people.into_iter().map(|p| p.id).collect();
    suggestions
        .into_iter()
        .filter(|(_, v)| ids.contains(&v.person_id))
        .collect()
}

/// `voices forget` 직후 각 회의 노트의 `suggested`/`dismissed` 및 미완료 `.job.json` 제안을 정리한다.
/// 잠금 순서 준수: 반드시 `profiles_lock`을 놓은 뒤에 호출해야 한다.
pub fn forget_from_meetings(home: &Path, gone: &[String], words: &DocWords) {
    if gone.is_empty() {
        return;
    }
    let meetings = home.join("meetings");
    let Ok(entries) = fs::read_dir(&meetings) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|ent| ent.path()))
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();

    let gone_set: HashSet<String> = gone.iter().cloned().collect();

    for dir in &dirs {
        let tr_path = dir.join("transcript.json");
        if !tr_path.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&tr_path) else {
            continue;
        };
        if !gone.iter().any(|id| raw.contains(id.as_str())) {
            continue;
        }
        let _ = store::edit_transcript(dir, words, |t| -> Result<(Value, ()), StoreError> {
            Ok((store::forget_person(&t, &gone_set), ()))
        });
    }

    for dir in &dirs {
        if dir.join("transcript.json").is_file() {
            continue;
        }
        let job_path = dir.join(store::JOB_FILE);
        if !job_path.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&job_path) else {
            continue;
        };
        let Ok(mut job) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(sug) = job.get_mut("suggestions").and_then(Value::as_object_mut) else {
            continue;
        };
        let before = sug.len();
        sug.retain(|_, v| {
            v.get("person_id")
                .and_then(Value::as_str)
                .is_none_or(|pid| !gone_set.contains(pid))
        });
        if sug.len() != before {
            let _ = fs_compat::write_atomic(&job_path, &store::json_pretty_1(&job));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp_dir(tag: &str) -> PathBuf {
        let ns = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("tractus_voices_{tag}_{ns}"));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn unit_axis(axis: usize) -> Vec<f32> {
        let mut v = vec![0.0_f32; 8];
        v[axis] = 1.0;
        v
    }

    #[test]
    fn profiles_saved_with_0600_and_corrupt_raises() {
        let home = tmp_dir("perm");
        let data = load_profiles(&home).unwrap();
        assert_eq!(data.people.len(), 0);
        let (enrolled, p) = enroll(&data, "홍길동", &unit_axis(0), "m1");
        assert_eq!(p.samples.len(), 1);
        save_profiles(&home, &enrolled).unwrap();
        let path = home.join(VOICES_FILE);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            save_profiles(&home, &enrolled).unwrap();
            let mode2 = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode2, 0o600);
        }

        fs::write(&path, "{not json").unwrap();
        assert!(matches!(load_profiles(&home), Err(VoiceError::InvalidProfile(_))));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn restore_profiles_reverts_or_removes() {
        let home = tmp_dir("restore");
        let empty = VoiceProfiles::empty();
        let (v1, _) = enroll(&empty, "김철수", &unit_axis(0), "m1");
        save_profiles(&home, &v1).unwrap();
        restore_profiles(&home, None).unwrap();
        assert!(!home.join(VOICES_FILE).exists());

        save_profiles(&home, &v1).unwrap();
        let (v2, _) = enroll(&v1, "이영희", &unit_axis(1), "m2");
        save_profiles(&home, &v2).unwrap();
        restore_profiles(&home, Some(&v1)).unwrap();
        assert_eq!(load_profiles(&home).unwrap().people.len(), 1);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn hungarian_solves_non_greedy_2x2_and_keeps_dismissed_in_margin() {
        // 비탐욕 2x2: [[-0.90, -0.80], [-0.85, -0.20]] -> 최적 (0,1), (1,0)
        let assign = linear_sum_assignment(&[vec![-0.90, -0.80], vec![-0.85, -0.20]]);
        assert_eq!(assign, vec![(0, 1), (1, 0)]);

        // dismissed된 사람도 2위 비교(margin)에는 남는다
        let people = vec![
            VoicePerson {
                id: "P1".into(),
                name: "김".into(),
                created_at: String::new(),
                consent: true,
                samples: vec![VoiceSample {
                    embedding: unit_axis(0),
                    meeting_id: "m".into(),
                    added_at: String::new(),
                }],
            },
            VoicePerson {
                id: "P2".into(),
                name: "박".into(),
                created_at: String::new(),
                consent: true,
                samples: vec![VoiceSample {
                    embedding: unit_axis(1),
                    meeting_id: "m".into(),
                    added_at: String::new(),
                }],
            },
        ];
        let mut s1 = vec![0.0_f32; 8];
        s1[0] = 0.65;
        s1[1] = 0.62; // S1은 P1=0.65, P2=0.62 -> P1이 거절되어 P2에 배정되려 하지만 1위였던 P1(0.65) 때문에 P2-P1 < MARGIN
        let mut dismissed = BTreeMap::new();
        dismissed.insert("S1".to_string(), HashSet::from(["P1".to_string()]));
        let got = match_speakers_with_params(&[("S1".into(), s1)], &people, &dismissed, 0.5, 0.08);
        assert!(got.is_empty());
    }

    #[test]
    fn forget_from_meetings_cleans_transcript_and_job_without_touching_unrelated() {
        let home = tmp_dir("forget_mtgs");
        let m1 = home.join("meetings/2026-10-01_a_01M1");
        let m2 = home.join("meetings/2026-10-02_b_01M2");
        let m3 = home.join("meetings/2026-10-03_c_01M3");
        fs::create_dir_all(&m1).unwrap();
        fs::create_dir_all(&m2).unwrap();
        fs::create_dir_all(&m3).unwrap();

        let tr1 = serde_json::json!({
            "schema_version": 2,
            "meeting_id": "01M1",
            "title": "A",
            "created_at": "2026-10-01T10:00:00+09:00",
            "updated_at": "2026-10-01T10:00:00+09:00",
            "audio": {"file": "audio.ogg", "duration_sec": 3.0, "source": "a.wav", "sha256": "x"},
            "asr": {"model": "m", "track": "lite", "runtime": "onnxruntime", "language": "auto", "hotwords": []},
            "speakers": {"S1": {"name": None::<&str>, "suggested": {"person_id": "01P1", "name": "홍길동", "score": 0.9}}},
            "diarization": None::<&str>,
            "segments": [{"id": "s0001", "start": 0.0, "end": 2.0, "text": "안녕", "speaker": "S1", "corrected_text": None::<&str>, "words": None::<&str>}]
        });
        fs::write(m1.join("transcript.json"), store::json_pretty_1(&tr1)).unwrap();

        let tr2 = serde_json::json!({
            "schema_version": 2,
            "meeting_id": "01M2",
            "title": "B",
            "created_at": "2026-10-02T10:00:00+09:00",
            "audio": {"file": "audio.ogg", "duration_sec": 3.0, "source": "b.wav", "sha256": "y"},
            "asr": {"model": "m", "track": "lite", "runtime": "onnxruntime", "language": "auto", "hotwords": []},
            "speakers": {"S1": {"name": "다른사람"}},
            "diarization": None::<&str>,
            "segments": [{"id": "s0001", "start": 0.0, "end": 2.0, "text": "가", "speaker": "S1"}]
        });
        fs::write(m2.join("transcript.json"), store::json_pretty_1(&tr2)).unwrap();

        let job3 = serde_json::json!({
            "meeting_id": "01M3",
            "suggestions": {
                "S1": {"person_id": "01P1", "name": "홍길동", "score": 0.85},
                "S2": {"person_id": "01P2", "name": "김철수", "score": 0.88}
            }
        });
        fs::write(m3.join(store::JOB_FILE), store::json_pretty_1(&job3)).unwrap();

        forget_from_meetings(&home, &["01P1".to_string()], &DocWords::korean());

        let tr1_after = store::read_transcript(&m1).unwrap();
        assert!(tr1_after["speakers"]["S1"].get("suggested").is_none());
        // 무관한 노트는 잠금 파일조차 만들지 않는다
        assert!(!m2.join(store::LOCK_FILE).exists());
        let job3_after: Value = serde_json::from_str(&fs::read_to_string(m3.join(store::JOB_FILE)).unwrap()).unwrap();
        assert!(job3_after["suggestions"].get("S1").is_none());
        assert!(job3_after["suggestions"].get("S2").is_some());

        let _ = fs::remove_dir_all(&home);
    }
}
