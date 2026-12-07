//! 모델·기능 레지스트리 및 설치 상태 검사 (`src/tractus/models_registry.py` 1:1 이식).
//! Mac(MLX) / Windows(ONNX) 모델 목록·프리셋·상태(`installed|missing|partial|corrupt`)·기능 매트릭스를 공유한다.

use crate::fs_compat;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub const LEVELS: &[&str] = &["required", "recommended", "optional"];
pub const ONE_OF: &str = "one_of";
pub const PRESETS: &[&str] = &["required", "standard", "lite", "all"];
pub const MARKER: &str = ".tractus-model.json";
pub const LOCK_NAME: &str = ".tractus-models.lock";
pub const CUSTOM_FILE: &str = "custom-models.json";
pub const CUSTOM_PREFIX: &str = "custom-";
pub const STANDARD_MIN_MEMORY: u64 = 16 * 1024 * 1024 * 1024;
pub const MIN_MEMORY: u64 = 8 * 1024 * 1024 * 1024;
pub const FLUID_DIR: &str = "speaker-diarization";
pub const FLUID_REPO: &str = "FluidInference/speaker-diarization-coreml";
pub const FLUID_FILES: &[&str] = &["Segmentation.mlmodelc", "Embedding.mlmodelc"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Mac,
    Windows,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Mac
        }
    }

    pub fn custom_supported(self) -> bool {
        self != Self::Windows
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelKind {
    Hf,
    Url,
    Helper,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSpec {
    pub id: String,
    pub name: String,
    pub purpose: String,
    pub level: String,
    pub group: String,
    pub kind: ModelKind,
    pub local_dir: String,
    pub size_bytes: u64,
    pub repo: Option<String>,
    pub revision: Option<String>,
    pub files: BTreeMap<String, u64>,
    pub url: Option<String>,
    pub sha256: Option<String>,
    pub model_name: String,
    pub publisher: String,
    pub license: String,
    pub converted_by: Option<String>,
    pub languages: Option<String>,
    pub params: Option<String>,
    pub level_note: Option<String>,
    pub engine: Option<String>,
}

impl ModelSpec {
    pub fn source(&self) -> &str {
        self.repo
            .as_deref()
            .or(self.url.as_deref())
            .unwrap_or("")
    }

    pub fn custom(&self) -> bool {
        self.id.starts_with(CUSTOM_PREFIX)
    }

    pub fn needed_by(&self, caps: &[CapabilitySpec], models: &[ModelSpec]) -> Vec<String> {
        let mut found: Vec<String> = caps
            .iter()
            .filter(|c| {
                !capability_is_locked(c, models)
                    && c.models.iter().any(|g| g.iter().any(|id| id == &self.id))
            })
            .map(|c| c.id.clone())
            .collect();
        if found.is_empty() && self.engine.is_some() {
            found.push("convert".to_string());
        }
        found
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilitySpec {
    pub id: String,
    pub name: String,
    pub models: Vec<Vec<String>>,
    pub tools: Vec<String>,
    pub min_memory: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CapabilityStatus {
    pub id: String,
    pub name: String,
    pub ready: bool,
    pub missing: Vec<String>,
    pub hint: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelState {
    Installed,
    Missing,
    Partial,
    Corrupt,
}

impl ModelState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Installed => "installed",
            Self::Missing => "missing",
            Self::Partial => "partial",
            Self::Corrupt => "corrupt",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelStatus {
    pub state: ModelState,
    pub installed_bytes: u64,
    pub has_incomplete: bool,
}

impl ModelStatus {
    pub fn installed(&self) -> bool {
        self.state == ModelState::Installed
    }
}

/// 모델 레지스트리·다운로더·점검 화면 문구 묶음 (호출자가 언어 선택).
#[derive(Debug, Clone)]
pub struct ModelWords {
    pub mlx_converted_by: String,
    pub tractus_mlx_converted_by: String,
    pub istupakov_converted_by: String,
    pub tractus_onnx_converted_by: String,
    pub k2fsa_converted_by: String,
    pub fluid_converted_by: String,
    pub alibaba_qwen: String,

    pub vad_name: String,
    pub vad_purpose: String,
    pub asr_std_name: String,
    pub asr_std_purpose: String,
    pub asr_std_model_name: String,
    pub asr_lite_name: String,
    pub asr_lite_purpose: String,
    pub asr_lite_model_name: String,
    pub asr_ko_mix_name: String,
    pub asr_ko_mix_purpose: String,
    pub asr_ko_mix_model_name: String,
    pub asr_ko_univa_name: String,
    pub asr_ko_univa_purpose: String,
    pub asr_ko_univa_model_name: String,
    pub diarizer_name: String,
    pub diarizer_purpose: String,
    pub aligner_name: String,
    pub aligner_purpose: String,
    pub aligner_model_name: String,
    pub aligner_languages: String,
    pub embedding_name: String,
    pub embedding_purpose: String,
    pub embedding_model_name: String,
    pub embedding_win_model_name: String,
    pub embedding_languages: String,
    pub embedding_qwen_name: String,
    pub embedding_qwen_purpose: String,
    pub embedding_qwen_model_name: String,
    pub embedding_qwen_languages: String,
    pub kure_publisher: String,
    pub voices_name: String,
    pub voices_purpose: String,
    pub voices_model_name: String,
    pub voices_languages: String,
    pub fluid_name: String,
    pub fluid_purpose: String,
    pub win_asr_name: String,
    pub win_asr_purpose: String,
    pub win_asr_model_name: String,
    pub qwen_languages: String,
    pub lang_ko: String,
    pub custom_purpose: String,

    pub cap_record: String,
    pub cap_convert: String,
    pub cap_diarize: String,
    pub cap_diarize_many: String,
    pub cap_align: String,
    pub cap_smart_search: String,
    pub cap_live: String,
    pub cap_voices: String,

    pub platform_locked: String,
    pub memory_mac: String,
    pub memory_win: String,
    pub unsupported_lite_windows: String,
    pub unknown_preset: String,
    pub unknown_model: String,
    pub manual_download: String,
    pub helper_cmd: String,

    pub busy: String,
    pub corrupt_hint: String,
    pub disk_full: String,
    pub unsafe_path_outside: String,
    pub unsafe_path_not_dir: String,
    pub bad_argument_notes_home: String,
    pub bad_argument_same_or_nested: String,
    pub exists_in_dest: String,
    pub move_failed: String,
    pub leftover_warning: String,
    pub bad_repo: String,
    pub unsupported_platform_add: String,
    pub unsupported_model_weights: String,
    pub unsupported_model_missing: String,
    pub unsupported_engine: String,
    pub repo_read_failed: String,
    pub hash_mismatch: String,
    pub size_mismatch: String,
    pub helper_missing: String,
    pub helper_exit_failed: String,
    pub download_failed: String,
}

impl ModelWords {
    pub fn korean() -> Self {
        Self {
            mlx_converted_by: "mlx-community (MLX 변환본)".into(),
            tractus_mlx_converted_by: "Tractus (MLX 변환본)".into(),
            istupakov_converted_by: "istupakov (ONNX 변환본)".into(),
            tractus_onnx_converted_by: "Tractus (ONNX 변환본)".into(),
            k2fsa_converted_by: "k2-fsa sherpa-onnx (ONNX 변환본)".into(),
            fluid_converted_by: "FluidInference (Core ML 변환본)".into(),
            alibaba_qwen: "Alibaba Qwen 팀".into(),

            vad_name: "목소리 구간 감지".into(),
            vad_purpose: "녹음에서 사람이 말하는 구간을 찾습니다.".into(),
            asr_std_name: "변환 엔진 (표준)".into(),
            asr_std_purpose: "가장 정확합니다. 메모리 16GB 이상을 권합니다.".into(),
            asr_std_model_name: "Qwen3-ASR 1.7B (8bit 양자화)".into(),
            asr_lite_name: "변환 엔진 (가벼운 것)".into(),
            asr_lite_purpose: "메모리를 덜 쓰는 가벼운 엔진입니다. 실시간 텍스트 변환에는 이 엔진이 따로 필요합니다.".into(),
            asr_lite_model_name: "Qwen3-ASR 0.6B (8bit 양자화)".into(),
            asr_ko_mix_name: "변환 엔진 (영어 섞인 한국어)".into(),
            asr_ko_mix_purpose: "영어 용어가 많이 섞인 한국어 대화를 더 정확히 적습니다. 한국어만 쓰는 대화는 표준 엔진이 조금 더 정확하고, 사전 단어는 쓰지 않습니다.".into(),
            asr_ko_mix_model_name: "BuzzASR Korean (8bit 양자화)".into(),
            asr_ko_univa_name: "변환 엔진 (한국어 파인튜닝)".into(),
            asr_ko_univa_purpose: "Qwen3-ASR 1.7B를 한국어로 더 학습한 엔진입니다. 간이 점검만 했습니다. 사전 단어를 쓸 수 있습니다.".into(),
            asr_ko_univa_model_name: "Qwen3-ASR 1.7B 한국어 (8bit 양자화)".into(),
            diarizer_name: "참석자 구분".into(),
            diarizer_purpose: "누가 말했는지 나눕니다. 8명까지 구분합니다.".into(),
            aligner_name: "단어 싱크".into(),
            aligner_purpose: "단어마다 재생 시각을 맞춰, 듣는 곳의 단어를 강조합니다.".into(),
            aligner_model_name: "Qwen3-ForcedAligner 0.6B (8bit 양자화)".into(),
            aligner_languages: "한국어·영어 등 11개 언어".into(),
            embedding_name: "스마트 검색 (한국어 특화 · 추천)".into(),
            embedding_purpose: "단어가 달라도 비슷한 뜻의 대화를 찾습니다. 한국어·한영 혼용 노트에 가장 정확합니다.".into(),
            embedding_model_name: "KURE-v3 (8bit 양자화 · 1024차원)".into(),
            embedding_win_model_name: "KURE-v3 (INT8 양자화, ONNX · 1024차원)".into(),
            embedding_languages: "한국어·영어".into(),
            embedding_qwen_name: "스마트 검색 (경량 · 다국어)".into(),
            embedding_qwen_purpose: "용량이 작고 100개 이상의 언어를 지원합니다. 저장 공간을 아끼거나 다국어 노트를 찾을 때 고르세요.".into(),
            embedding_qwen_model_name: "Qwen3-Embedding 0.6B (8bit 양자화)".into(),
            embedding_qwen_languages: "100개 이상의 언어".into(),
            kure_publisher: "NLP&AI Lab (고려대)".into(),
            voices_name: "참석자 목소리 프로필".into(),
            voices_purpose: "등록한 참석자의 목소리를 알아보고 이름을 제안합니다.".into(),
            voices_model_name: "3D-Speaker CAM++ (중국어·영어, 16kHz)".into(),
            voices_languages: "중국어·영어".into(),
            fluid_name: "참석자 구분 (9명 이상)".into(),
            fluid_purpose: "9명 이상이 말한 노트에서 참석자를 더 정확히 나눕니다. 따로 빌드한 도우미 프로그램이 필요합니다.".into(),
            win_asr_name: "변환 엔진".into(),
            win_asr_purpose: "변환하는 동안 메모리를 많이 씁니다 (최대 약 7GB). 메모리 16GB 이상을 권합니다.".into(),
            win_asr_model_name: "Qwen3-ASR 1.7B (8bit 양자화, ONNX)".into(),
            qwen_languages: "한국어·영어 등 30개 언어와 중국어 방언 22개".into(),
            lang_ko: "한국어".into(),
            custom_purpose: "직접 추가한 변환 엔진입니다.".into(),

            cap_record: "녹음".into(),
            cap_convert: "텍스트로 변환".into(),
            cap_diarize: "참석자 구분".into(),
            cap_diarize_many: "참석자 구분 (9명 이상)".into(),
            cap_align: "단어 싱크".into(),
            cap_smart_search: "스마트 검색".into(),
            cap_live: "실시간 텍스트 변환".into(),
            cap_voices: "참석자 목소리 인식".into(),

            platform_locked: "Windows 미리보기에서는 아직 쓸 수 없는 기능입니다.".into(),
            memory_mac: "메모리 16GB 이상인 Mac에서만 켤 수 있습니다".into(),
            memory_win: "메모리 16GB 이상인 컴퓨터에서만 켤 수 있습니다".into(),
            unsupported_lite_windows: "저사양 구성(lite)은 Windows 미리보기에서 쓸 수 없습니다. required를 쓰세요".into(),
            unknown_preset: "알 수 없는 프리셋: {preset} ({choices})".into(),
            unknown_model: "알 수 없는 모델: {id} ({choices})".into(),
            manual_download: "(직접 받기: {cmd})".into(),
            helper_cmd: "(도우미 프로그램: {cmd})".into(),

            busy: "다른 모델 받기가 이미 진행 중입니다".into(),
            corrupt_hint: "파일이 손상됐습니다. `tractus models remove {id} --yes`로 지운 뒤 다시 받으세요".into(),
            disk_full: "저장 공간이 모자랍니다: 필요 {need}GB, 남은 공간 {free}GB ({path})".into(),
            unsafe_path_outside: "모델 폴더가 아닌 곳은 지우지 않습니다: {path}".into(),
            unsafe_path_not_dir: "모델 폴더가 아니어서 지우지 않습니다: {path}".into(),
            bad_argument_notes_home: "노트가 들어 있는 폴더는 모델 폴더로 쓸 수 없습니다: {path}".into(),
            bad_argument_same_or_nested: "같은 폴더이거나 서로 안에 들어 있어 옮길 수 없습니다: {path}".into(),
            exists_in_dest: "대상 폴더에 같은 모델이 이미 있습니다: {ids}".into(),
            move_failed: "{name}을(를) 옮기지 못했습니다: {error}".into(),
            leftover_warning: "경고: 옛 폴더를 다 지우지 못해 남겼습니다 ({path}): {error}".into(),
            bad_repo: "Hugging Face 저장소 ID를 확인하세요 (예: 이름/저장소): {repo}".into(),
            unsupported_platform_add: "변환 엔진 직접 추가는 Windows 미리보기에서 아직 쓸 수 없습니다".into(),
            unsupported_model_weights: "추가할 수 없습니다: config.json과 safetensors 가중치가 있는 저장소만 추가할 수 있습니다".into(),
            unsupported_model_missing: "추가할 수 없습니다: 이 저장소에는 불러오는 데 필요한 파일이 없습니다 ({files})".into(),
            unsupported_engine: "지원하지 않는 변환 엔진 계열입니다 (model_type: {kind}). Qwen3-ASR·Whisper 계열만 추가할 수 있습니다".into(),
            repo_read_failed: "저장소 정보를 읽지 못했습니다: {repo} ({error})".into(),
            hash_mismatch: "내려받은 파일의 sha256이 맞지 않아 지웠습니다: {name}".into(),
            size_mismatch: "받은 파일의 크기가 맞지 않습니다: {name}".into(),
            helper_missing: "tractus-diar 도우미 프로그램이 없습니다:\n  {hint}".into(),
            helper_exit_failed: "tractus-diar 종료 코드 {code}".into(),
            download_failed: "{name}을(를) 받지 못했습니다: {error}".into(),
        }
    }

    pub fn english() -> Self {
        Self {
            mlx_converted_by: "mlx-community (MLX conversion)".into(),
            tractus_mlx_converted_by: "Tractus (MLX conversion)".into(),
            istupakov_converted_by: "istupakov (ONNX conversion)".into(),
            tractus_onnx_converted_by: "Tractus (ONNX conversion)".into(),
            k2fsa_converted_by: "k2-fsa sherpa-onnx (ONNX conversion)".into(),
            fluid_converted_by: "FluidInference (Core ML conversion)".into(),
            alibaba_qwen: "Alibaba Qwen team".into(),

            vad_name: "Voice activity detection".into(),
            vad_purpose: "Finds the parts of a recording where people speak.".into(),
            asr_std_name: "Transcription engine (standard)".into(),
            asr_std_purpose: "Most accurate. 16 GB of memory or more recommended.".into(),
            asr_std_model_name: "Qwen3-ASR 1.7B (8-bit quantized)".into(),
            asr_lite_name: "Transcription engine (lite)".into(),
            asr_lite_purpose: "A lighter engine that uses less memory. Live transcription needs this engine separately.".into(),
            asr_lite_model_name: "Qwen3-ASR 0.6B (8-bit quantized)".into(),
            asr_ko_mix_name: "Transcription engine (Korean with English)".into(),
            asr_ko_mix_purpose: "More accurate when Korean conversations mix in a lot of English terms. For Korean-only conversations the standard engine is slightly more accurate, and this engine does not use custom vocabulary.".into(),
            asr_ko_mix_model_name: "BuzzASR Korean (8-bit quantized)".into(),
            asr_ko_univa_name: "Transcription engine (Korean fine-tune)".into(),
            asr_ko_univa_purpose: "Qwen3-ASR 1.7B trained further on Korean. It has only had a quick check. Custom vocabulary works.".into(),
            asr_ko_univa_model_name: "Qwen3-ASR 1.7B Korean (8-bit quantized)".into(),
            diarizer_name: "Speaker detection".into(),
            diarizer_purpose: "Separates who spoke. Detects up to 8 speakers.".into(),
            aligner_name: "Word sync".into(),
            aligner_purpose: "Times each word to playback and highlights the word being heard.".into(),
            aligner_model_name: "Qwen3-ForcedAligner 0.6B (8-bit quantized)".into(),
            aligner_languages: "11 languages including Korean and English".into(),
            embedding_name: "Smart search (Korean-optimized, recommended)".into(),
            embedding_purpose: "Finds lines with a similar meaning, even when the words differ. Best accuracy for Korean and Korean-English notes.".into(),
            embedding_model_name: "KURE-v3 (8-bit quantized, 1024-dim)".into(),
            embedding_win_model_name: "KURE-v3 (INT8 quantized, ONNX, 1024-dim)".into(),
            embedding_languages: "Korean and English".into(),
            embedding_qwen_name: "Smart search (lightweight, multilingual)".into(),
            embedding_qwen_purpose: "Smaller download with 100+ language support. Choose this to save space or search multilingual notes.".into(),
            embedding_qwen_model_name: "Qwen3-Embedding 0.6B (8-bit quantized)".into(),
            embedding_qwen_languages: "100+ languages".into(),
            kure_publisher: "Korea Univ. NLP&AI Lab".into(),
            voices_name: "Speaker voice profiles".into(),
            voices_purpose: "Recognizes registered speakers’ voices and suggests names.".into(),
            voices_model_name: "3D-Speaker CAM++ (Chinese and English, 16 kHz)".into(),
            voices_languages: "Chinese and English".into(),
            fluid_name: "Speaker detection (9+ speakers)".into(),
            fluid_purpose: "Separates speakers more accurately in notes with 9 or more speakers. Needs a separately built helper.".into(),
            win_asr_name: "Transcription engine".into(),
            win_asr_purpose: "Uses a lot of memory while transcribing (up to about 7 GB). 16 GB of memory or more recommended.".into(),
            win_asr_model_name: "Qwen3-ASR 1.7B (8-bit quantized, ONNX)".into(),
            qwen_languages: "30 languages including Korean and English, plus 22 Chinese dialects".into(),
            lang_ko: "Korean".into(),
            custom_purpose: "A transcription engine you added.".into(),

            cap_record: "Recording".into(),
            cap_convert: "Transcription".into(),
            cap_diarize: "Speaker detection".into(),
            cap_diarize_many: "Speaker detection (9+ speakers)".into(),
            cap_align: "Word sync".into(),
            cap_smart_search: "Smart search".into(),
            cap_live: "Live transcription".into(),
            cap_voices: "Speaker voice recognition".into(),

            platform_locked: "This feature isn’t available in the Windows preview yet.".into(),
            memory_mac: "Available only on Macs with 16 GB of memory or more".into(),
            memory_win: "Available only on computers with 16 GB of memory or more".into(),
            unsupported_lite_windows: "The low-spec set (lite) isn’t available in the Windows preview. Use required".into(),
            unknown_preset: "Unknown preset: {preset} ({choices})".into(),
            unknown_model: "Unknown model: {id} ({choices})".into(),
            manual_download: "(Download manually: {cmd})".into(),
            helper_cmd: "(Helper: {cmd})".into(),

            busy: "Another model download is already in progress".into(),
            corrupt_hint: "Files are damaged. Delete them with `tractus models remove {id} --yes`, then download again".into(),
            disk_full: "Not enough disk space: need {need} GB, {free} GB free ({path})".into(),
            unsafe_path_outside: "Not deleted because it isn’t a model folder: {path}".into(),
            unsafe_path_not_dir: "Not deleted because it isn’t a model folder: {path}".into(),
            bad_argument_notes_home: "A folder with notes can’t be used as the models folder: {path}".into(),
            bad_argument_same_or_nested: "Can’t move: the folders are the same or one is inside the other: {path}".into(),
            exists_in_dest: "The destination already has the same models: {ids}".into(),
            move_failed: "Couldn’t move {name}: {error}".into(),
            leftover_warning: "Warning: couldn’t fully delete the old folder, so it was left ({path}): {error}".into(),
            bad_repo: "Check the Hugging Face repo ID (e.g. owner/name): {repo}".into(),
            unsupported_platform_add: "Adding your own transcription engine isn’t available in the Windows preview yet".into(),
            unsupported_model_weights: "Can't add this: only repos with config.json and safetensors weights are supported".into(),
            unsupported_model_missing: "Can't add this: the repo is missing files needed to load it ({files})".into(),
            unsupported_engine: "Unsupported engine family (model_type: {kind}). Only Qwen3-ASR and Whisper models can be added".into(),
            repo_read_failed: "Couldn't read the repo info: {repo} ({error})".into(),
            hash_mismatch: "Deleted a downloaded file whose sha256 didn’t match: {name}".into(),
            size_mismatch: "Downloaded file size doesn’t match: {name}".into(),
            helper_missing: "The tractus-diar helper is missing:\n  {hint}".into(),
            helper_exit_failed: "tractus-diar exited with code {code}".into(),
            download_failed: "Couldn’t download {name}: {error}".into(),
        }
    }
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn valid_repo(repo: &str) -> bool {
    let part = |p: &str| {
        (1..=96).contains(&p.len())
            && p.as_bytes()[0].is_ascii_alphanumeric()
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    };
    matches!(repo.split_once('/'), Some((a, b)) if part(a) && part(b) && !b.contains('/'))
}

fn tok_files() -> BTreeMap<String, u64> {
    BTreeMap::from([
        ("merges.txt".into(), 1671853),
        ("vocab.json".into(), 2776833),
        ("preprocessor_config.json".into(), 330),
        ("chat_template.json".into(), 1161),
    ])
}

fn qwen_asr_files(size_cfg: u64, weights: u64, index: u64, extra_cfg: u64, gen: u64) -> BTreeMap<String, u64> {
    let mut f = tok_files();
    f.insert("config.json".into(), size_cfg);
    f.insert("model.safetensors".into(), weights);
    f.insert("model.safetensors.index.json".into(), index);
    f.insert("generation_config.json".into(), gen);
    f.insert("tokenizer_config.json".into(), extra_cfg);
    f
}

struct HfSpecArgs<'a> {
    id: &'a str,
    name: &'a str,
    purpose: &'a str,
    level: &'a str,
    group: &'a str,
    repo: &'a str,
    revision: &'a str,
    local_dir: &'a str,
    files: BTreeMap<String, u64>,
    model_name: &'a str,
    publisher: &'a str,
    license: &'a str,
    converted_by: Option<&'a str>,
    languages: Option<&'a str>,
    params: Option<&'a str>,
    level_note: Option<&'a str>,
    engine: Option<&'a str>,
}

fn hf(a: HfSpecArgs<'_>) -> ModelSpec {
    let size_bytes = a.files.values().copied().sum();
    ModelSpec {
        id: a.id.into(),
        name: a.name.into(),
        purpose: a.purpose.into(),
        level: a.level.into(),
        group: a.group.into(),
        kind: ModelKind::Hf,
        local_dir: a.local_dir.into(),
        size_bytes,
        repo: Some(a.repo.into()),
        revision: Some(a.revision.into()),
        files: a.files,
        url: None,
        sha256: None,
        model_name: a.model_name.into(),
        publisher: a.publisher.into(),
        license: a.license.into(),
        converted_by: a.converted_by.map(str::to_string),
        languages: a.languages.map(str::to_string),
        params: a.params.map(str::to_string),
        level_note: a.level_note.map(str::to_string),
        engine: a.engine.map(str::to_string),
    }
}

pub fn mac_models(w: &ModelWords) -> Vec<ModelSpec> {
    vec![
        hf(HfSpecArgs {
            id: "vad",
            name: &w.vad_name,
            purpose: &w.vad_purpose,
            level: "required",
            group: "convert",
            repo: "mlx-community/silero-vad-v6",
            revision: "2ebf4a5e10726a2e78ddd4d70eedfb6f1c33eb06",
            local_dir: "silero-vad-v6",
            files: BTreeMap::from([
                ("config.json".into(), 463),
                ("model.safetensors".into(), 1237860),
            ]),
            model_name: "Silero VAD v6",
            publisher: "Silero",
            license: "MIT",
            converted_by: Some(&w.mlx_converted_by),
            languages: None,
            params: Some("309K"),
            level_note: None,
            engine: None,
        }),
        hf(HfSpecArgs {
            id: "asr-std",
            name: &w.asr_std_name,
            purpose: &w.asr_std_purpose,
            level: "required",
            group: "convert",
            repo: "mlx-community/Qwen3-ASR-1.7B-8bit",
            revision: "a8379a2e2f9e313c9292cdf1af4055ab56d50d55",
            local_dir: "qwen3-asr-1.7b-8bit",
            files: qwen_asr_files(7188, 2463307541, 78968, 12487, 142),
            model_name: &w.asr_std_model_name,
            publisher: &w.alibaba_qwen,
            license: "Apache-2.0",
            converted_by: Some(&w.mlx_converted_by),
            languages: Some(&w.qwen_languages),
            params: Some("1.7B"),
            level_note: Some(ONE_OF),
            engine: Some("qwen3"),
        }),
        hf(HfSpecArgs {
            id: "asr-lite",
            name: &w.asr_lite_name,
            purpose: &w.asr_lite_purpose,
            level: "required",
            group: "convert",
            repo: "mlx-community/Qwen3-ASR-0.6B-8bit",
            revision: "89e96d92ba34aca20b3e29fb10cc284097d1219f",
            local_dir: "qwen3-asr-0.6b-8bit",
            files: qwen_asr_files(7187, 1006229426, 71815, 12487, 142),
            model_name: &w.asr_lite_model_name,
            publisher: &w.alibaba_qwen,
            license: "Apache-2.0",
            converted_by: Some(&w.mlx_converted_by),
            languages: Some(&w.qwen_languages),
            params: Some("0.6B"),
            level_note: Some(ONE_OF),
            engine: Some("qwen3"),
        }),
        hf(HfSpecArgs {
            id: "asr-ko-mix",
            name: &w.asr_ko_mix_name,
            purpose: &w.asr_ko_mix_purpose,
            level: "required",
            group: "convert",
            repo: "voyagar/BuzzASR-korean-mlx-8bit",
            revision: "b73fdad446cfa19ad50dd919d06d7f96af1726ff",
            local_dir: "buzzasr-korean-mlx-8bit",
            files: BTreeMap::from([
                ("added_tokens.json".into(), 34648),
                ("config.json".into(), 1490),
                ("generation_config.json".into(), 3942),
                ("merges.txt".into(), 493869),
                ("model.safetensors".into(), 1644890110),
                ("model.safetensors.index.json".into(), 151144),
                ("normalizer.json".into(), 52666),
                ("preprocessor_config.json".into(), 357),
                ("special_tokens_map.json".into(), 2186),
                ("tokenizer.json".into(), 3930645),
                ("tokenizer_config.json".into(), 282873),
                ("vocab.json".into(), 835528),
            ]),
            model_name: &w.asr_ko_mix_model_name,
            publisher: "BuzzASR",
            license: "MIT",
            converted_by: Some(&w.tractus_mlx_converted_by),
            languages: Some(&w.lang_ko),
            params: Some("1.5B"),
            level_note: Some(ONE_OF),
            engine: Some("whisper"),
        }),
        hf(HfSpecArgs {
            id: "asr-ko-univa",
            name: &w.asr_ko_univa_name,
            purpose: &w.asr_ko_univa_purpose,
            level: "required",
            group: "convert",
            repo: "voyagar/Qwen3-ASR-1.7B-ko-mlx-8bit",
            revision: "8fcc32c42a93394b8c822487e2d595670edae23f",
            local_dir: "qwen3-asr-1.7b-ko-8bit",
            files: BTreeMap::from([
                ("added_tokens.json".into(), 1566),
                ("chat_template.jinja".into(), 1099),
                ("config.json".into(), 7425),
                ("generation_config.json".into(), 143),
                ("merges.txt".into(), 1671853),
                ("model.safetensors".into(), 2463307541),
                ("model.safetensors.index.json".into(), 78928),
                ("preprocessor_config.json".into(), 357),
                ("special_tokens_map.json".into(), 1008),
                ("tokenizer.json".into(), 11429499),
                ("tokenizer_config.json".into(), 12517),
                ("vocab.json".into(), 2776833),
            ]),
            model_name: &w.asr_ko_univa_model_name,
            publisher: "TeamUNIVA",
            license: "Apache-2.0",
            converted_by: Some(&w.tractus_mlx_converted_by),
            languages: Some(&w.lang_ko),
            params: Some("1.7B"),
            level_note: Some(ONE_OF),
            engine: Some("qwen3"),
        }),
        hf(HfSpecArgs {
            id: "diarizer",
            name: &w.diarizer_name,
            purpose: &w.diarizer_purpose,
            level: "recommended",
            group: "speakers",
            repo: "mlx-community/Nemotron-3-Diarization",
            revision: "59ed2dbfc1346dcea9d423c71306a3a2499c568f",
            local_dir: "nemotron-3-diarization",
            files: BTreeMap::from([
                ("config.json".into(), 1521),
                ("model.safetensors".into(), 198632220),
            ]),
            model_name: "Nemotron 3 Diarization",
            publisher: "NVIDIA",
            license: "OpenMDW-1.1",
            converted_by: Some(&w.mlx_converted_by),
            languages: None,
            params: Some("100M"),
            level_note: None,
            engine: None,
        }),
        hf(HfSpecArgs {
            id: "aligner",
            name: &w.aligner_name,
            purpose: &w.aligner_purpose,
            level: "optional",
            group: "words",
            repo: "mlx-community/Qwen3-ForcedAligner-0.6B-8bit",
            revision: "0e1a68e91d815300c7c9754b2a7639378b23db15",
            local_dir: "qwen3-forcedaligner-0.6b-8bit",
            files: qwen_asr_files(6940, 1271924386, 79108, 12666, 115),
            model_name: &w.aligner_model_name,
            publisher: &w.alibaba_qwen,
            license: "Apache-2.0",
            converted_by: Some(&w.mlx_converted_by),
            languages: Some(&w.aligner_languages),
            params: Some("0.6B"),
            level_note: None,
            engine: None,
        }),
        hf(HfSpecArgs {
            id: "embedding",
            name: &w.embedding_name,
            purpose: &w.embedding_purpose,
            level: "optional",
            group: "search",
            repo: "voyagar/KURE-v3-mlx-8bit",
            revision: "0e2a5e7c81982073c5c6274442d6e1e64eb9fda8",
            local_dir: "kure-v3-mlx-8bit",
            files: BTreeMap::from([
                ("LICENSE".into(), 11358),
                ("LICENSE-OpenMDW-1.1".into(), 2796),
                ("NOTICE".into(), 1599),
                ("THIRD_PARTY_NOTICES.md".into(), 24774),
                ("config.json".into(), 1222),
                ("model.safetensors".into(), 1212328483),
                ("tokenizer.json".into(), 17077777),
                ("tokenizer_config.json".into(), 21247),
            ]),
            model_name: &w.embedding_model_name,
            publisher: &w.kure_publisher,
            license: "Apache-2.0 / OpenMDW-1.1",
            converted_by: Some(&w.tractus_mlx_converted_by),
            languages: Some(&w.embedding_languages),
            params: Some("1.1B"),
            level_note: None,
            engine: None,
        }),
        hf(HfSpecArgs {
            id: "embedding-qwen",
            name: &w.embedding_qwen_name,
            purpose: &w.embedding_qwen_purpose,
            level: "optional",
            group: "search",
            repo: "mlx-community/Qwen3-Embedding-0.6B-8bit",
            revision: "407ad2329cd30702720aafe83f74a1ba30fdfbca",
            local_dir: "qwen3-embedding-0.6b-8bit",
            files: BTreeMap::from([
                ("added_tokens.json".into(), 707),
                ("config.json".into(), 857),
                ("merges.txt".into(), 1671853),
                ("model.safetensors".into(), 633152041),
                ("special_tokens_map.json".into(), 613),
                ("tokenizer.json".into(), 11423705),
                ("tokenizer_config.json".into(), 5404),
                ("vocab.json".into(), 2776833),
            ]),
            model_name: &w.embedding_qwen_model_name,
            publisher: &w.alibaba_qwen,
            license: "Apache-2.0",
            converted_by: Some(&w.mlx_converted_by),
            languages: Some(&w.embedding_qwen_languages),
            params: Some("0.6B"),
            level_note: None,
            engine: None,
        }),
        ModelSpec {
            id: "voices".into(),
            name: w.voices_name.clone(),
            purpose: w.voices_purpose.clone(),
            level: "optional".into(),
            group: "speakers".into(),
            kind: ModelKind::Url,
            local_dir: "3dspeaker-campplus-zh-en".into(),
            size_bytes: 28281164,
            repo: None,
            revision: None,
            files: BTreeMap::from([(
                "3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx".into(),
                28281164,
            )]),
            url: Some("https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx".into()),
            sha256: Some("aa3cfc16963a10586a9393f5035d6d6b57e98d358b347f80c2a30bf4f00ceba2".into()),
            model_name: w.voices_model_name.clone(),
            publisher: "3D-Speaker (Alibaba DAMO)".into(),
            license: "Apache-2.0".into(),
            converted_by: Some(w.k2fsa_converted_by.clone()),
            languages: Some(w.voices_languages.clone()),
            params: None,
            level_note: None,
            engine: None,
        },
        ModelSpec {
            id: "fluid".into(),
            name: w.fluid_name.clone(),
            purpose: w.fluid_purpose.clone(),
            level: "optional".into(),
            group: "speakers".into(),
            kind: ModelKind::Helper,
            local_dir: FLUID_DIR.into(),
            size_bytes: 21_800_000,
            repo: Some(FLUID_REPO.into()),
            revision: None,
            files: BTreeMap::new(),
            url: None,
            sha256: None,
            model_name: "pyannote speaker-diarization community-1 (Core ML)".into(),
            publisher: "pyannote".into(),
            license: "CC-BY-4.0".into(),
            converted_by: Some(w.fluid_converted_by.clone()),
            languages: None,
            params: None,
            level_note: None,
            engine: None,
        },
    ]
}

pub fn windows_models(w: &ModelWords) -> Vec<ModelSpec> {
    vec![
        hf(HfSpecArgs {
            id: "vad",
            name: &w.vad_name,
            purpose: &w.vad_purpose,
            level: "required",
            group: "convert",
            repo: "istupakov/silero-vad-onnx",
            revision: "b3e3ee3cce4c11ceb63b1a0b229d916069c1ddf6",
            local_dir: "silero-vad-v6-onnx",
            files: BTreeMap::from([("silero_vad_16k_op15.onnx".into(), 1289603)]),
            model_name: "Silero VAD v6",
            publisher: "Silero",
            license: "MIT",
            converted_by: Some(&w.istupakov_converted_by),
            languages: None,
            params: Some("309K"),
            level_note: None,
            engine: None,
        }),
        hf(HfSpecArgs {
            id: "asr-std",
            name: &w.win_asr_name,
            purpose: &w.win_asr_purpose,
            level: "required",
            group: "convert",
            repo: "voyagar/Qwen3-ASR-1.7B-onnx-int8",
            revision: "550f7a719e1e60fa813c5681193ffa8fb478a924",
            local_dir: "qwen3-asr-1.7b-onnx-int8",
            files: BTreeMap::from([
                ("encoder.int4.onnx".into(), 1270241779),
                ("decoder_init.int4.onnx".into(), 359023),
                ("decoder_step.int4.onnx".into(), 358443),
                ("decoder_weights.int4.data".into(), 2477658112),
                ("embed_tokens.bin".into(), 622329856),
                ("tokenizer.json".into(), 11429377),
                ("config.json".into(), 1310),
            ]),
            model_name: &w.win_asr_model_name,
            publisher: &w.alibaba_qwen,
            license: "Apache-2.0",
            converted_by: Some(&w.tractus_onnx_converted_by),
            languages: Some(&w.qwen_languages),
            params: Some("1.7B"),
            level_note: None,
            engine: Some("qwen3"),
        }),
        hf(HfSpecArgs {
            id: "embedding",
            name: &w.embedding_name,
            purpose: &w.embedding_purpose,
            level: "optional",
            group: "search",
            repo: "voyagar/KURE-v3-onnx-int8",
            revision: "1401ac801f2f8de9c589bdb4391d9cc2c5d4f9e7",
            local_dir: "kure-v3-onnx-int8",
            files: BTreeMap::from([
                ("LICENSE".into(), 11358),
                ("LICENSE-OpenMDW-1.1".into(), 2796),
                ("NOTICE".into(), 1599),
                ("THIRD_PARTY_NOTICES.md".into(), 24774),
                ("config.json".into(), 1093),
                ("model.int8.onnx".into(), 1464463012),
                ("tokenizer.json".into(), 17077777),
                ("tokenizer_config.json".into(), 21247),
            ]),
            model_name: &w.embedding_win_model_name,
            publisher: &w.kure_publisher,
            license: "Apache-2.0 / OpenMDW-1.1",
            converted_by: Some(&w.tractus_onnx_converted_by),
            languages: Some(&w.embedding_languages),
            params: Some("1.1B"),
            level_note: None,
            engine: None,
        }),
    ]
}

pub fn builtin_models(platform: Platform, w: &ModelWords) -> Vec<ModelSpec> {
    match platform {
        Platform::Mac => mac_models(w),
        Platform::Windows => windows_models(w),
    }
}

pub fn onnx_repos(w: &ModelWords) -> Vec<String> {
    windows_models(w)
        .into_iter()
        .filter(|m| m.engine.is_some())
        .filter_map(|m| m.repo)
        .collect()
}

pub fn is_onnx_repo(repo: &str) -> bool {
    windows_models(&ModelWords::korean())
        .into_iter()
        .filter(|m| m.engine.is_some())
        .any(|m| m.repo.as_deref() == Some(repo))
}

pub fn capabilities(models: &[ModelSpec], w: &ModelWords) -> Vec<CapabilitySpec> {
    let asr_group: Vec<String> = models
        .iter()
        .filter(|m| m.engine.is_some())
        .map(|m| m.id.clone())
        .collect();
    let embed_group: Vec<String> = models
        .iter()
        .filter(|m| m.group == "search")
        .map(|m| m.id.clone())
        .collect();
    vec![
        CapabilitySpec {
            id: "record".into(),
            name: w.cap_record.clone(),
            models: vec![],
            tools: vec!["recorder".into()],
            min_memory: 0,
        },
        CapabilitySpec {
            id: "convert".into(),
            name: w.cap_convert.clone(),
            models: vec![vec!["vad".into()], asr_group],
            tools: vec!["ffmpeg".into()],
            min_memory: 0,
        },
        CapabilitySpec {
            id: "diarize".into(),
            name: w.cap_diarize.clone(),
            models: vec![vec!["diarizer".into()]],
            tools: vec![],
            min_memory: 0,
        },
        CapabilitySpec {
            id: "diarize-many".into(),
            name: w.cap_diarize_many.clone(),
            models: vec![vec!["fluid".into()]],
            tools: vec![],
            min_memory: 0,
        },
        CapabilitySpec {
            id: "align".into(),
            name: w.cap_align.clone(),
            models: vec![vec!["aligner".into()]],
            tools: vec!["ffmpeg".into()],
            min_memory: 0,
        },
        CapabilitySpec {
            id: "smart-search".into(),
            name: w.cap_smart_search.clone(),
            models: vec![embed_group],
            tools: vec![],
            min_memory: 0,
        },
        CapabilitySpec {
            id: "live".into(),
            name: w.cap_live.clone(),
            models: vec![vec!["vad".into()], vec!["asr-lite".into()]],
            tools: vec!["recorder".into()],
            min_memory: STANDARD_MIN_MEMORY,
        },
        CapabilitySpec {
            id: "voices".into(),
            name: w.cap_voices.clone(),
            models: vec![vec!["voices".into()]],
            tools: vec!["ffmpeg".into()],
            min_memory: 0,
        },
    ]
}

fn capability_is_locked(c: &CapabilitySpec, models: &[ModelSpec]) -> bool {
    let ids: HashSet<&str> = models.iter().map(|m| m.id.as_str()).collect();
    c.models
        .iter()
        .any(|g| !g.iter().any(|id| ids.contains(id.as_str())))
}

pub fn capability_locked(capability_id: &str, platform: Platform, w: &ModelWords) -> bool {
    let models = builtin_models(platform, w);
    capabilities(&models, w)
        .iter()
        .any(|c| c.id == capability_id && capability_is_locked(c, &models))
}

pub fn custom_entry_from_value(v: &serde_json::Value, w: &ModelWords) -> Option<ModelSpec> {
    let obj = v.as_object()?;
    let mid = obj.get("id")?.as_str()?;
    let repo = obj.get("repo")?.as_str()?;
    let rev = obj.get("revision")?.as_str()?;
    let engine = obj.get("engine")?.as_str()?;
    let files_obj = obj.get("files")?.as_object()?;
    if !mid.starts_with(CUSTOM_PREFIX)
        || !valid_id(mid)
        || mid.len() > 40
        || !repo.contains('/')
        || files_obj.is_empty()
    {
        return None;
    }
    let mut files = BTreeMap::new();
    let mut size_bytes = 0u64;
    for (k, val) in files_obj {
        if k.contains('/') || k.contains("..") {
            return None;
        }
        let n = val.as_u64()?;
        size_bytes = size_bytes.saturating_add(n);
        files.insert(k.clone(), n);
    }
    let name = obj
        .get("name")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(repo);
    let license = obj
        .get("license")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let publisher = repo.split('/').next().unwrap_or("").to_string();
    Some(ModelSpec {
        id: mid.to_string(),
        name: name.to_string(),
        purpose: w.custom_purpose.clone(),
        level: "required".into(),
        group: "convert".into(),
        kind: ModelKind::Hf,
        local_dir: mid.to_string(),
        size_bytes,
        repo: Some(repo.to_string()),
        revision: Some(rev.to_string()),
        files,
        url: None,
        sha256: None,
        model_name: repo.to_string(),
        publisher,
        license,
        converted_by: None,
        languages: None,
        params: None,
        level_note: Some(ONE_OF.into()),
        engine: Some(engine.to_string()),
    })
}

pub fn custom_models(root: &Path, platform: Platform, w: &ModelWords) -> Vec<ModelSpec> {
    if !platform.custom_supported() {
        return vec![];
    }
    let Ok(raw) = fs::read_to_string(root.join(CUSTOM_FILE)) else {
        return vec![];
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return vec![];
    };
    let Some(arr) = v.get("models").and_then(|m| m.as_array()) else {
        return vec![];
    };
    arr.iter()
        .filter_map(|e| custom_entry_from_value(e, w))
        .collect()
}

pub fn all_models(root: &Path, platform: Platform, w: &ModelWords) -> Vec<ModelSpec> {
    let mut out = builtin_models(platform, w);
    out.extend(custom_models(root, platform, w));
    out
}

pub fn find_model(model_id: &str, root: &Path, platform: Platform, w: &ModelWords) -> Option<ModelSpec> {
    let builtins = builtin_models(platform, w);
    if let Some(m) = builtins.into_iter().find(|m| m.id == model_id) {
        return Some(m);
    }
    if model_id.starts_with(CUSTOM_PREFIX) {
        return custom_models(root, platform, w)
            .into_iter()
            .find(|m| m.id == model_id);
    }
    None
}

pub fn preferred_asr(platform: Platform, memory: u64) -> &'static str {
    if platform == Platform::Windows {
        return "asr-std";
    }
    if memory >= STANDARD_MIN_MEMORY {
        "asr-std"
    } else {
        "asr-lite"
    }
}

pub fn pick_asr(
    root: &Path,
    platform: Platform,
    memory: u64,
    diar_bin: Option<&Path>,
    w: &ModelWords,
) -> Option<String> {
    let first = preferred_asr(platform, memory);
    let second = if first == "asr-std" {
        "asr-lite"
    } else {
        "asr-std"
    };
    let models = all_models(root, platform, w);
    let mut order: Vec<String> = vec![first.to_string(), second.to_string()];
    for m in &models {
        if m.engine.is_some() && m.id != "asr-std" && m.id != "asr-lite" {
            order.push(m.id.clone());
        }
    }
    for id in order {
        if let Some(m) = models.iter().find(|x| x.id == id) {
            if usable(m, root, diar_bin) {
                return Some(id);
            }
        }
    }
    None
}

pub fn preset_ids(
    preset: &str,
    platform: Platform,
    memory: u64,
    helper: bool,
    w: &ModelWords,
) -> Result<Vec<String>, String> {
    let builtins = builtin_models(platform, w);
    let ids: HashSet<&str> = match preset {
        "required" => HashSet::from(["vad", preferred_asr(platform, memory)]),
        "standard" => HashSet::from(["vad", "asr-std", "diarizer", "aligner", "embedding", "voices"]),
        "lite" => {
            if !builtins.iter().any(|m| m.id == "asr-lite") {
                return Err(w.unsupported_lite_windows.clone());
            }
            HashSet::from(["vad", "asr-lite", "diarizer"])
        }
        "all" => builtins
            .iter()
            .filter(|m| helper || m.id != "fluid")
            .map(|m| m.id.as_str())
            .collect(),
        _ => {
            return Err(w
                .unknown_preset
                .replace("{preset}", preset)
                .replace("{choices}", &PRESETS.join(", ")));
        }
    };
    Ok(builtins
        .iter()
        .filter(|m| ids.contains(m.id.as_str()))
        .map(|m| m.id.clone())
        .collect())
}

pub fn resolve_ids(
    ids: &[String],
    preset: Option<&str>,
    root: &Path,
    platform: Platform,
    memory: u64,
    helper: bool,
    w: &ModelWords,
) -> Result<Vec<String>, String> {
    let models = all_models(root, platform, w);
    let mut known: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    known.sort_unstable();
    let known_set: HashSet<&str> = known.iter().copied().collect();
    for id in ids {
        if !valid_id(id) || !known_set.contains(id.as_str()) {
            return Err(w
                .unknown_model
                .replace("{id}", id)
                .replace("{choices}", &known.join(", ")));
        }
    }
    let mut wanted: HashSet<String> = ids.iter().cloned().collect();
    if let Some(p) = preset {
        for pid in preset_ids(p, platform, memory, helper, w)? {
            wanted.insert(pid);
        }
    }
    Ok(models
        .into_iter()
        .filter(|m| wanted.contains(&m.id))
        .map(|m| m.id)
        .collect())
}

pub fn incomplete_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let hf_dl = dir.join(".cache").join("huggingface").join("download");
    if let Ok(entries) = fs::read_dir(&hf_dl) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("incomplete") {
                out.push(p);
            }
        }
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("part") {
                out.push(p);
            }
        }
    }
    out
}

pub fn file_size(p: &Path) -> Option<u64> {
    if p.is_file() {
        fs::metadata(p).ok().map(|m| m.len())
    } else {
        None
    }
}

pub fn dir_bytes(d: &Path) -> u64 {
    if !d.is_dir() {
        return 0;
    }
    let mut total = 0u64;
    let Ok(entries) = fs::read_dir(d) else {
        return 0;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            total = total.saturating_add(dir_bytes(&p));
        } else if meta.is_file() {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

pub fn sha256_file(p: &Path) -> io::Result<String> {
    let mut f = File::open(p)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    Ok(hex)
}

fn stale_marker(m: &ModelSpec, d: &Path) -> bool {
    let Some(expected_rev) = m.revision.as_deref() else {
        return false;
    };
    if expected_rev.is_empty() {
        return false;
    }
    let Ok(raw) = fs::read_to_string(d.join(MARKER)) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return false;
    };
    let Some(rev) = v.get("revision").and_then(|r| r.as_str()) else {
        return false;
    };
    rev != expected_rev
}

pub fn fluid_models_ok(dir: &Path) -> bool {
    FLUID_FILES.iter().all(|f| dir.join(f).exists())
}

pub fn inspect(m: &ModelSpec, root: &Path, diar_bin: Option<&Path>) -> ModelStatus {
    let d = root.join(&m.local_dir);
    if !d.is_dir() {
        return ModelStatus {
            state: ModelState::Missing,
            installed_bytes: 0,
            has_incomplete: false,
        };
    }
    if m.kind == ModelKind::Helper {
        let models_ok = fluid_models_ok(&d);
        let helper_ok = diar_bin.is_some_and(fs_compat::is_executable);
        let size = dir_bytes(&d);
        if models_ok && helper_ok {
            return ModelStatus {
                state: ModelState::Installed,
                installed_bytes: size,
                has_incomplete: false,
            };
        }
        return ModelStatus {
            state: if models_ok || size > 0 {
                ModelState::Partial
            } else {
                ModelState::Missing
            },
            installed_bytes: size,
            has_incomplete: false,
        };
    }
    let mut good = 0usize;
    let mut bad = 0usize;
    let mut got = 0u64;
    for (rel, &expected) in &m.files {
        let fp = d.join(rel);
        let Some(n) = file_size(&fp) else {
            continue;
        };
        let hash_bad = if let Some(exp_hash) = m.sha256.as_deref() {
            sha256_file(&fp).ok().as_deref() != Some(exp_hash)
        } else {
            false
        };
        if n != expected || hash_bad {
            bad += 1;
        } else {
            good += 1;
            got = got.saturating_add(n);
        }
    }
    let partial_files = incomplete_files(&d);
    let has_incomplete = !partial_files.is_empty();
    let extra: u64 = partial_files.iter().filter_map(|p| file_size(p)).sum();
    if bad > 0 {
        return ModelStatus {
            state: ModelState::Corrupt,
            installed_bytes: got,
            has_incomplete,
        };
    }
    if good == m.files.len() {
        if stale_marker(m, &d) {
            return ModelStatus {
                state: ModelState::Partial,
                installed_bytes: got,
                has_incomplete: false,
            };
        }
        return ModelStatus {
            state: ModelState::Installed,
            installed_bytes: got,
            has_incomplete: false,
        };
    }
    ModelStatus {
        state: if good > 0 || has_incomplete {
            ModelState::Partial
        } else {
            ModelState::Missing
        },
        installed_bytes: got.saturating_add(extra),
        has_incomplete,
    }
}

pub fn usable(m: &ModelSpec, root: &Path, diar_bin: Option<&Path>) -> bool {
    let st = inspect(m, root, diar_bin);
    if st.installed() {
        return true;
    }
    let d = root.join(&m.local_dir);
    let is_onnx = m.files.keys().any(|f| f.ends_with(".onnx"));
    m.kind == ModelKind::Hf
        && !is_onnx
        && d.join("config.json").is_file()
        && !d.join("model.safetensors").exists()
        && !st.has_incomplete
}

pub fn build_hint(item: &str, platform: Platform, repo_root: Option<&Path>) -> Option<String> {
    if item == "ffmpeg" {
        return Some(
            if platform == Platform::Windows {
                "winget install Gyan.FFmpeg"
            } else {
                "brew install ffmpeg"
            }
            .to_string(),
        );
    }
    let root = repo_root?;
    if !root.join("recorder").join("Package.swift").is_file() {
        return None;
    }
    match item {
        "recorder" => Some(if platform == Platform::Windows {
            format!("cd {}/recorder/win && cargo build --release", root.display())
        } else {
            format!("cd {}/recorder && swift build -c release --product tractus-rec", root.display())
        }),
        "diar_helper" => Some(format!("cd {}/recorder/diar && swift build -c release", root.display())),
        _ => None,
    }
}

pub fn fix_command(
    item: &str,
    platform: Platform,
    repo_root: Option<&Path>,
    w: &ModelWords,
) -> String {
    if item == "memory" {
        return if platform == Platform::Windows {
            w.memory_win.clone()
        } else {
            w.memory_mac.clone()
        };
    }
    if item == "platform" {
        return w.platform_locked.clone();
    }
    build_hint(item, platform, repo_root).unwrap_or_else(|| format!("tractus models download {item}"))
}

pub fn capability_status(
    states: &HashMap<String, String>,
    tools: &HashMap<String, bool>,
    platform: Platform,
    memory: u64,
    repo_root: Option<&Path>,
    w: &ModelWords,
) -> Vec<CapabilityStatus> {
    let models = builtin_models(platform, w);
    let caps = capabilities(&models, w);
    let mut custom_ids: Vec<&str> = states
        .keys()
        .filter(|id| id.starts_with(CUSTOM_PREFIX))
        .map(|s| s.as_str())
        .collect();
    custom_ids.sort_unstable();

    let mut out = Vec::with_capacity(caps.len());
    for c in caps {
        if capability_is_locked(&c, &models) {
            out.push(CapabilityStatus {
                id: c.id,
                name: c.name,
                ready: false,
                missing: vec!["platform".into()],
                hint: fix_command("platform", platform, repo_root, w),
            });
            continue;
        }
        let mut missing: Vec<String> = Vec::new();
        for g in &c.models {
            let has_asr_std = g.iter().any(|x| x == "asr-std");
            let mut candidates: Vec<&str> = g.iter().map(|s| s.as_str()).collect();
            if has_asr_std {
                candidates.extend(custom_ids.iter().copied());
            }
            if !candidates
                .iter()
                .any(|id| states.get(*id).map(|s| s.as_str()) == Some("installed"))
            {
                if has_asr_std {
                    missing.push(preferred_asr(platform, memory).to_string());
                } else if let Some(first) = g.first() {
                    missing.push(first.clone());
                }
            }
        }
        for tool in &c.tools {
            if !tools.get(tool).copied().unwrap_or(false) {
                missing.push(tool.clone());
            }
        }
        if memory < c.min_memory {
            missing.push("memory".into());
        }
        let hints: Vec<String> = missing
            .iter()
            .map(|item| fix_command(item, platform, repo_root, w))
            .collect();
        out.push(CapabilityStatus {
            id: c.id,
            name: c.name,
            ready: missing.is_empty(),
            missing,
            hint: hints.join("; "),
        });
    }
    out
}

pub fn expand_user_path(raw: &str, home_dir: Option<&Path>) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(h) = home_dir {
            return h.join(rest);
        }
    } else if raw == "~" {
        if let Some(h) = home_dir {
            return h.to_path_buf();
        }
    }
    PathBuf::from(raw)
}

pub fn user_home_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
    } else {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

pub fn default_app_models_dir(platform: Platform) -> PathBuf {
    let home = user_home_dir();
    match platform {
        Platform::Windows => {
            let local = std::env::var_os("LOCALAPPDATA")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    home.unwrap_or_else(|| PathBuf::from("."))
                        .join("AppData")
                        .join("Local")
                });
            local.join("dev.tractus.app").join("models")
        }
        Platform::Mac => expand_user_path(
            "~/Library/Application Support/dev.tractus.app/models",
            home.as_deref(),
        ),
    }
}

/// `paths.py::models_dir` 및 `settings.rs::models_dir_resolved`와 같은 우선순위:
/// 명시 `override_dir` → `TRACTUS_MODELS_DIR` → 기존 모델이 들어 있는 `<home>/models` → OS 기본 모델 폴더.
pub fn resolve_models_dir(
    override_dir: Option<&str>,
    env_dir: Option<&str>,
    home: &Path,
    platform: Platform,
) -> PathBuf {
    let user_home = user_home_dir();
    if let Some(ov) = override_dir.map(str::trim).filter(|s| !s.is_empty()) {
        return expand_user_path(ov, user_home.as_deref());
    }
    if let Some(ev) = env_dir.map(str::trim).filter(|s| !s.is_empty()) {
        return expand_user_path(ev, user_home.as_deref());
    }
    let words = ModelWords::korean();
    let known: HashSet<String> = mac_models(&words)
        .into_iter()
        .chain(windows_models(&words))
        .map(|m| m.local_dir)
        .collect();
    let legacy = home.join("models");
    if known.iter().any(|d| legacy.join(d).is_dir()) {
        return legacy;
    }
    default_app_models_dir(platform)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_and_windows_catalogs_match_expected_ids_and_sizes() {
        let w = ModelWords::korean();
        let mac = mac_models(&w);
        assert_eq!(mac.len(), 11);
        assert_eq!(
            mac.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            [
                "vad",
                "asr-std",
                "asr-lite",
                "asr-ko-mix",
                "asr-ko-univa",
                "diarizer",
                "aligner",
                "embedding",
                "embedding-qwen",
                "voices",
                "fluid",
            ]
        );
        // Check each HF/URL model size equals sum of file sizes
        for m in &mac {
            if m.kind != ModelKind::Helper {
                let sum: u64 = m.files.values().copied().sum();
                assert_eq!(m.size_bytes, sum, "size mismatch for {}", m.id);
            }
        }
        assert_eq!(mac[7].converted_by.as_deref(), Some(w.tractus_mlx_converted_by.as_str()));
        assert_eq!(mac[8].converted_by.as_deref(), Some(w.mlx_converted_by.as_str()));
        let win = windows_models(&w);
        assert_eq!(win.len(), 3);
        assert_eq!(win[1].level_note, None);
        assert_eq!(win[2].id, "embedding");
        assert_eq!(win[2].size_bytes, win[2].files.values().copied().sum::<u64>());
    }

    #[test]
    fn presets_and_capabilities_respect_memory_and_platform() {
        let w = ModelWords::korean();
        assert_eq!(
            preset_ids("required", Platform::Mac, 16 * 1024 * 1024 * 1024, false, &w).unwrap(),
            ["vad", "asr-std"]
        );
        assert_eq!(
            preset_ids("required", Platform::Mac, 8 * 1024 * 1024 * 1024, false, &w).unwrap(),
            ["vad", "asr-lite"]
        );
        assert!(preset_ids("lite", Platform::Windows, 16 * 1024 * 1024 * 1024, false, &w).is_err());

        let states = HashMap::new();
        let tools = HashMap::from([("recorder".into(), true), ("ffmpeg".into(), true)]);
        let caps = capability_status(&states, &tools, Platform::Windows, 16 * 1024 * 1024 * 1024, None, &w);
        let live = caps.iter().find(|c| c.id == "live").unwrap();
        assert_eq!(live.missing, ["platform"]);
    }
}
