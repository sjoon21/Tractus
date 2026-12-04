//! ASR 프롬프트·언어 파싱·반복 루프 방지·노트 용어 추출·공통 `Transcriber`.
//! `src/tractus/asr.py`와 `src/tractus/asr_onnx.py`의 텍스트·안전장치 규칙 1:1 이식.

use crate::itn;
use crate::pytext::{is_py_space, py_collapse_ws, py_split_ws, py_strip};
use std::collections::HashSet;

pub const SR: usize = 16_000;
pub const TOKENS_PER_SEC_CAP: usize = 16;
pub const TOKENS_BASE: usize = 32;
pub const HOTWORD_MIN_S: f64 = 1.0;
pub const HOTWORDS_MAX: usize = 50;
pub const ECHO_MIN_TERMS: usize = 3;
pub const ECHO_COVER: f64 = 0.8;
pub const LOOP_RETRY_TEMPERATURE: f32 = 0.3;
pub const MISDETECT_MAX_S: f64 = 5.0;
pub const MIN_AUDIO_S: f64 = 1.0;
pub const NOTE_TERMS_MAX: usize = 20;

pub const LANGUAGES: &[&str] = &[
    "Chinese", "English", "Cantonese", "Arabic", "German", "French", "Spanish", "Portuguese",
    "Indonesian", "Italian", "Korean", "Russian", "Thai", "Vietnamese", "Japanese", "Turkish",
    "Hindi", "Malay", "Dutch", "Swedish", "Danish", "Finnish", "Polish", "Czech", "Filipino",
    "Persian", "Greek", "Romanian", "Hungarian", "Macedonian",
];

const JOSA: &[&str] = &[
    "에서는", "에서", "으로", "이랑", "한테", "까지", "부터", "처럼", "보다", "에게",
    "로", "를", "을", "이", "가", "은", "는", "에", "와", "과", "도", "의", "랑", "만",
];

const COMMON_TERMS: &[&str] = &[
    "회의", "미팅", "메모", "녹음", "노트", "오늘", "내일", "어제", "다음", "이번", "지난",
    "확인", "정리", "논의", "관련", "진행", "공유", "그리고", "그래서", "하지만", "예시",
    "recording", "memo", "meeting", "note", "the", "and", "for", "with",
];

const NOTE_TERM_STRIP: &[char] = &[
    '.', ',', '!', '?', ';', ':', '(', ')', '[', ']', '{', '}', '"', '\'',
    '“', '”', '‘', '’', '「', '」', '『', '』', '·', '-', '–', '—', '~', '*', '#', '>',
];

/// 지원하는 변환 엔진 계열 (`sensevoice`는 제외 확정).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineFamily {
    Qwen3,
    Whisper,
}

impl EngineFamily {
    pub fn from_model_type(kind: &str) -> Result<Self, String> {
        match kind {
            "" | "qwen3_asr" => Ok(Self::Qwen3),
            "whisper" => Ok(Self::Whisper),
            other => Err(format!("unsupported model_type={other}")),
        }
    }

    pub fn hotwords(self) -> bool {
        matches!(self, Self::Qwen3)
    }

    pub fn misdetect_retry(self) -> bool {
        matches!(self, Self::Qwen3)
    }

    pub fn token_cap(self) -> bool {
        matches!(self, Self::Qwen3)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsrOutput {
    pub text: String,
    pub language: Option<String>,
    pub generation_tokens: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    pub lang: Option<String>,
    pub repaired: bool,
}

pub trait AsrBackend {
    fn generate(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        hotwords: Option<&[String]>,
        max_tokens: usize,
        temperature: f32,
    ) -> Result<AsrOutput, String>;
}

pub fn max_tokens_for(duration_s: f64) -> usize {
    (duration_s * TOKENS_PER_SEC_CAP as f64).ceil() as usize + TOKENS_BASE
}

/// `min_s = 1.0`: 1초(16,000 표본) 미만 오디오는 뒤에 0을 채워 1초로 만든다.
pub fn pad_short(pcm: &[f32]) -> Vec<f32> {
    let min_len = (MIN_AUDIO_S * SR as f64) as usize;
    if pcm.len() < min_len {
        let mut out = Vec::with_capacity(min_len);
        out.extend_from_slice(pcm);
        out.resize(min_len, 0.0);
        out
    } else {
        pcm.to_vec()
    }
}

pub fn canonical_language(language: &str) -> String {
    let low = language.to_ascii_lowercase();
    LANGUAGES
        .iter()
        .find(|&&name| name.eq_ignore_ascii_case(&low))
        .map(|&name| name.to_string())
        .unwrap_or_else(|| language.to_string())
}

/// `mlx-audio` `_build_prompt` · `asr_onnx.build_prompt`와 동일한 프롬프트 생성.
pub fn build_prompt(n_audio: usize, language: Option<&str>, hotwords: &[&str]) -> String {
    let terms: Vec<&str> = hotwords
        .iter()
        .map(|&h| py_strip(h))
        .filter(|h| !h.is_empty())
        .collect();
    let system = if terms.is_empty() {
        String::new()
    } else {
        format!("{}\n", terms.join(", "))
    };
    let prefix = match language {
        Some(lang) => format!("language {}<asr_text>", canonical_language(lang)),
        None => String::new(),
    };
    let audio_pads = "<|audio_pad|>".repeat(n_audio);
    format!(
        "<|im_start|>system\n{system}<|im_end|>\n<|im_start|>user\n<|audio_start|>{audio_pads}<|audio_end|><|im_end|>\n<|im_start|>assistant\n{prefix}"
    )
}

/// 자동 감지 출력 `language Korean<asr_text>본문` 분리 (`asr_onnx.parse_language` 1:1).
pub fn parse_language(text: &str) -> (String, String) {
    if let Some(rest) = text.strip_prefix("language ") {
        if let Some(cut) = rest.find("<asr_text>") {
            let lang = py_strip(&rest[..cut]).to_string();
            let body = rest[cut + "<asr_text>".len()..].to_string();
            return (lang, body);
        }
    }
    ("English".to_string(), text.to_string())
}

pub fn lang_code(name: Option<&str>) -> Option<String> {
    let name = name?;
    if name.is_empty() {
        return None;
    }
    let code = match name.to_ascii_lowercase().as_str() {
        "korean" => "ko",
        "english" => "en",
        "japanese" => "ja",
        "chinese" => "zh",
        other => return Some(other.to_string()),
    };
    Some(code.to_string())
}

fn lang_arg(family: EngineFamily, code: Option<&str>) -> Option<&'static str> {
    let code = code?;
    if family == EngineFamily::Qwen3 {
        match code {
            "ko" => Some("Korean"),
            "en" => Some("English"),
            _ => None,
        }
    } else {
        None
    }
}

/// Python `re.compile(r"(.{4,}?)(?:\1){2,}", re.DOTALL)` 매처.
/// 바이트 위치 목록 `[b_0, b_1, ..., b_len]` 상에서 `(match_start_byte, unit_end_byte, match_end_byte)` 반환.
fn find_first_loop(s: &str, from_byte: usize) -> Option<(usize, usize, usize)> {
    let char_bounds: Vec<usize> = s[from_byte..]
        .char_indices()
        .map(|(i, _)| from_byte + i)
        .chain(std::iter::once(s.len()))
        .collect();
    let n_chars = char_bounds.len() - 1;
    for i in 0..n_chars {
        let max_pat_chars = (n_chars - i) / 3;
        for plen in 4..=max_pat_chars {
            let start = char_bounds[i];
            let p_end = char_bounds[i + plen];
            let pat = &s[start..p_end];
            if !s[p_end..].starts_with(pat) {
                continue;
            }
            let second_end = char_bounds[i + 2 * plen];
            if !s[second_end..].starts_with(pat) {
                continue;
            }
            let mut m_end = char_bounds[i + 3 * plen];
            while s[m_end..].starts_with(pat) {
                m_end += pat.len();
            }
            return Some((start, p_end, m_end));
        }
    }
    None
}

/// 4글자 이상 문자열이 연속 3회 이상 반복되면 루프로 본다 (`asr.has_loop`).
pub fn has_loop(text: &str) -> bool {
    let mut padded = String::with_capacity(text.len() + 1);
    padded.push_str(text);
    padded.push(' ');
    find_first_loop(&padded, 0).is_some()
}

/// 연속 반복을 한 번만 남긴다 (`asr.collapse_repeats`).
pub fn collapse_repeats(text: &str) -> String {
    let mut padded = String::with_capacity(text.len() + 1);
    padded.push_str(text);
    padded.push(' ');

    let mut collapsed = String::with_capacity(padded.len());
    let mut pos = 0usize;
    while let Some((m_start, pat_end, m_end)) = find_first_loop(&padded, pos) {
        collapsed.push_str(&padded[pos..m_start]);
        collapsed.push_str(&padded[m_start..pat_end]);
        pos = m_end;
    }
    collapsed.push_str(&padded[pos..]);
    py_collapse_ws(&collapsed)
}

/// 출력이 자주 쓰는 단어 목록을 받아 적은 것 같은지 판정 (`asr.echoes_hotwords`).
pub fn echoes_hotwords(text: &str, hotwords: &[&str]) -> bool {
    let low = text.to_lowercase();
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for &h in hotwords {
        if !seen.insert(h) {
            continue;
        }
        if !py_strip(h).is_empty() && low.contains(&h.to_lowercase()) {
            found.push(h);
        }
    }
    if found.len() < ECHO_MIN_TERMS {
        return false;
    }
    let body_len = text
        .chars()
        .filter(|&c| !is_py_space(c) && !matches!(c, ',' | '.' | '、' | '·'))
        .count();
    let covered: usize = found
        .iter()
        .map(|h| h.chars().filter(|&c| !is_py_space(c)).count())
        .sum();
    (covered as f64) >= ECHO_COVER * (body_len.max(1) as f64)
}

/// 노트 제목·메모에서 hotwords 후보 추출 (`asr.note_terms`).
pub fn note_terms(texts: &[&str]) -> Vec<String> {
    let common: HashSet<&str> = COMMON_TERMS.iter().copied().collect();
    let mut out = Vec::new();
    for &text in texts {
        for raw in py_split_ws(text) {
            let trimmed = raw.trim_matches(NOTE_TERM_STRIP);
            let mut w = trimmed.to_string();
            if w.chars().next_back().is_some_and(|c| ('가'..='힣').contains(&c)) {
                let w_chars = w.chars().count();
                for &j in JOSA {
                    let j_chars = j.chars().count();
                    if w.ends_with(j) && w_chars >= j_chars + 2 {
                        w.truncate(w.len() - j.len());
                        break;
                    }
                }
            }
            let char_count = w.chars().count();
            let all_num_punct = !w.is_empty()
                && w.chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, ':' | '.' | '/' | '%'));
            let has_alpha = w.chars().any(|c| c.is_ascii_alphabetic());
            let all_hangul = !w.is_empty() && w.chars().all(|c| ('가'..='힣').contains(&c));
            let keep = char_count >= 2 && !all_num_punct && (has_alpha || all_hangul);
            if keep && !common.contains(w.to_lowercase().as_str()) && !out.contains(&w) {
                out.push(w);
            }
            if out.len() >= NOTE_TERMS_MAX {
                return out;
            }
        }
    }
    out
}

pub struct Transcriber<B: AsrBackend> {
    pub backend: B,
    pub family: EngineFamily,
}

impl<B: AsrBackend> Transcriber<B> {
    pub fn new(backend: B, family: EngineFamily) -> Self {
        Self { backend, family }
    }

    fn capped(&self, out: &AsrOutput, cap: usize) -> bool {
        has_loop(&out.text) || (self.family.token_cap() && out.generation_tokens >= cap)
    }

    /// `language`: `None`(자동 감지) | `Some("ko")` | `Some("en")`.
    pub fn transcribe(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        hotwords: Option<&[String]>,
    ) -> Result<Segment, String> {
        let mut seg = self.transcribe_inner(audio, language, hotwords)?;
        seg.text = itn::korean_numbers(&seg.text);
        Ok(seg)
    }

    fn transcribe_inner(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        hotwords: Option<&[String]>,
    ) -> Result<Segment, String> {
        let duration_s = audio.len() as f64 / SR as f64;
        let cap = max_tokens_for(duration_s);
        let name = if self.family == EngineFamily::Qwen3 {
            lang_arg(self.family, language)
        } else {
            language
        };

        let active_hw: Vec<String> = if self.family.hotwords() && duration_s >= HOTWORD_MIN_S {
            hotwords
                .unwrap_or(&[])
                .iter()
                .take(HOTWORDS_MAX)
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let mut hw_opt = (!active_hw.is_empty()).then_some(active_hw);

        let mut out = self
            .backend
            .generate(audio, name, hw_opt.as_deref(), cap, 0.0)?;
        let mut repaired = false;

        if let Some(hw) = hw_opt.as_ref() {
            let refs: Vec<&str> = hw.iter().map(String::as_str).collect();
            if echoes_hotwords(&out.text, &refs) {
                out = self.backend.generate(audio, name, None, cap, 0.0)?;
                hw_opt = None;
                repaired = true;
            }
        }

        if self.family.misdetect_retry() && name.is_none() && py_strip(&out.text).is_empty() {
            let ko = self
                .backend
                .generate(audio, lang_arg(self.family, Some("ko")), hw_opt.as_deref(), cap, 0.0)?;
            if !self.capped(&ko, cap) {
                return Ok(Segment {
                    text: py_strip(&ko.text).to_string(),
                    lang: Some("ko".to_string()),
                    repaired: true,
                });
            }
        }

        let looped = self.capped(&out, cap);
        if looped && name.is_some() {
            let auto_out = self
                .backend
                .generate(audio, None, hw_opt.as_deref(), cap, 0.0)?;
            let still_looped = self.capped(&auto_out, cap);
            let text = if still_looped {
                collapse_repeats(&auto_out.text)
            } else {
                py_strip(&auto_out.text).to_string()
            };
            return Ok(Segment {
                text,
                lang: lang_code(auto_out.language.as_deref()),
                repaired: true,
            });
        }

        let detected = lang_code(out.language.as_deref());
        if self.family.misdetect_retry()
            && !looped
            && name.is_none()
            && duration_s < MISDETECT_MAX_S
            && matches!(detected.as_deref(), Some("zh" | "ja"))
        {
            let ko = self
                .backend
                .generate(audio, lang_arg(self.family, Some("ko")), hw_opt.as_deref(), cap, 0.0)?;
            if !self.capped(&ko, cap) {
                return Ok(Segment {
                    text: py_strip(&ko.text).to_string(),
                    lang: Some("ko".to_string()),
                    repaired: true,
                });
            }
        }

        if looped {
            let retry = self.backend.generate(
                audio,
                None,
                hw_opt.as_deref(),
                cap,
                LOOP_RETRY_TEMPERATURE,
            )?;
            if !self.capped(&retry, cap) {
                return Ok(Segment {
                    text: py_strip(&retry.text).to_string(),
                    lang: lang_code(retry.language.as_deref()),
                    repaired: true,
                });
            }
            return Ok(Segment {
                text: collapse_repeats(&out.text),
                lang: detected,
                repaired: true,
            });
        }

        Ok(Segment {
            text: py_strip(&out.text).to_string(),
            lang: detected.or_else(|| language.map(str::to_string)),
            repaired,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Clone)]
    struct Call {
        language: Option<String>,
        hotwords: Option<Vec<String>>,
        max_tokens: usize,
        temperature: f32,
    }

    struct FakeBackend {
        outputs: HashMap<(u8, Option<String>), AsrOutput>,
        calls: Vec<Call>,
    }

    impl FakeBackend {
        fn new(items: Vec<((u8, Option<&str>), AsrOutput)>) -> Self {
            let outputs = items
                .into_iter()
                .map(|((mode, k), v)| ((mode, k.map(str::to_string)), v))
                .collect();
            Self {
                outputs,
                calls: Vec::new(),
            }
        }
    }

    impl AsrBackend for FakeBackend {
        fn generate(
            &mut self,
            _audio: &[f32],
            language: Option<&str>,
            hotwords: Option<&[String]>,
            max_tokens: usize,
            temperature: f32,
        ) -> Result<AsrOutput, String> {
            self.calls.push(Call {
                language: language.map(str::to_string),
                hotwords: hotwords.map(|h| h.to_vec()),
                max_tokens,
                temperature,
            });
            let key = language.map(str::to_string);
            if temperature > 0.0 {
                if let Some(v) = self.outputs.get(&(2, key.clone())) {
                    return Ok(v.clone());
                }
            }
            if hotwords.is_none() {
                if let Some(v) = self.outputs.get(&(1, key.clone())) {
                    return Ok(v.clone());
                }
            }
            Ok(self.outputs.get(&(0, key)).cloned().unwrap())
        }
    }

    fn audio_10s() -> Vec<f32> {
        vec![0.0_f32; SR * 10]
    }

    #[test]
    fn fixed_language_loop_retries_with_auto_detect() {
        let lp = "조사를 하며 ".repeat(20);
        let backend = FakeBackend::new(vec![
            (
                (0, Some("Korean")),
                AsrOutput {
                    text: lp,
                    language: Some("Korean".into()),
                    generation_tokens: 10,
                },
            ),
            (
                (0, None),
                AsrOutput {
                    text: "Thank you all".into(),
                    language: Some("English".into()),
                    generation_tokens: 10,
                },
            ),
        ]);
        let mut tr = Transcriber::new(backend, EngineFamily::Qwen3);
        let seg = tr.transcribe(&audio_10s(), Some("ko"), None).unwrap();
        assert_eq!(seg.text, "Thank you all");
        assert_eq!(seg.lang.as_deref(), Some("en"));
        assert!(seg.repaired);
        assert_eq!(tr.backend.calls[0].max_tokens, max_tokens_for(10.0));
        assert_eq!(
            tr.backend
                .calls
                .iter()
                .map(|c| c.language.as_deref())
                .collect::<Vec<_>>(),
            vec![Some("Korean"), None]
        );
    }

    #[test]
    fn loop_retry_temperature_then_collapses() {
        let lp = format!("준비해 {}", "조사를 하며 ".repeat(20));
        let backend = FakeBackend::new(vec![(
            (0, None),
            AsrOutput {
                text: lp,
                language: Some("Korean".into()),
                generation_tokens: 10,
            },
        )]);
        let mut tr = Transcriber::new(backend, EngineFamily::Qwen3);
        let seg = tr.transcribe(&audio_10s(), None, None).unwrap();
        assert_eq!(tr.backend.calls.len(), 2);
        assert!((tr.backend.calls[1].temperature - LOOP_RETRY_TEMPERATURE).abs() < 1e-6);
        assert_eq!(seg.text, "준비해 조사를 하며");
        assert!(seg.repaired);
    }

    #[test]
    fn hotword_echo_redoes_without_hotwords_and_short_zh_retries_ko() {
        let hw: Vec<String> = ["Kubernetes", "Project Atlas", "김민수", "p95"]
            .into_iter()
            .map(String::from)
            .collect();
        let backend = FakeBackend::new(vec![
            (
                (0, None),
                AsrOutput {
                    text: "Kubernetes, Project Atlas, 김민수, p95".into(),
                    language: Some("English".into()),
                    generation_tokens: 10,
                },
            ),
            (
                (1, None),
                AsrOutput {
                    text: "对，嗯，对。".into(),
                    language: Some("Chinese".into()),
                    generation_tokens: 5,
                },
            ),
            (
                (1, Some("Korean")),
                AsrOutput {
                    text: "점유율이 삼십 프로입니다".into(),
                    language: Some("Korean".into()),
                    generation_tokens: 6,
                },
            ),
        ]);
        let short = vec![0.0_f32; SR * 2];
        let mut tr = Transcriber::new(backend, EngineFamily::Qwen3);
        let seg = tr.transcribe(&short, None, Some(&hw)).unwrap();
        assert_eq!(tr.backend.calls[0].hotwords.as_deref(), Some(hw.as_slice()));
        assert_eq!(tr.backend.calls[1].hotwords, None);
        assert_eq!(tr.backend.calls[2].hotwords, None);
        assert_eq!(seg.text, "점유율이 30프로입니다");
        assert_eq!(seg.lang.as_deref(), Some("ko"));
        assert!(seg.repaired);
    }

    #[test]
    fn hotwords_capped_and_skipped_on_short_chunks() {
        let words: Vec<String> = (0..HOTWORDS_MAX + 10).map(|i| format!("단어{i}")).collect();
        let backend = FakeBackend::new(vec![(
            (0, None),
            AsrOutput {
                text: "짧은 말".into(),
                language: Some("Korean".into()),
                generation_tokens: 4,
            },
        )]);
        let mut tr = Transcriber::new(backend, EngineFamily::Qwen3);
        tr.transcribe(&audio_10s(), None, Some(&words)).unwrap();
        tr.transcribe(&vec![0.0_f32; SR / 2], None, Some(&words)).unwrap();
        assert_eq!(tr.backend.calls[0].hotwords.as_ref().unwrap().len(), HOTWORDS_MAX);
        assert_eq!(tr.backend.calls[1].hotwords, None);
    }
}
