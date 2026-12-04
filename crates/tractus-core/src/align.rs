//! 단어 시각 정규화·재배치·정렬 후처리 (`src/tractus/align.py` · `ForceAlignProcessor` 1:1 이식).

use crate::difflib::{SequenceMatcher, Tag};
use crate::pytext::py_split_ws;
use crate::store::seg_text;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

pub const SR: usize = 16_000;
pub const MODEL_DIR: &str = "qwen3-forcedaligner-0.6b-8bit";
pub const MAX_SLICE_S: f64 = 60.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub approx: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

pub fn round2(x: f64) -> f64 {
    (x * 100.0).round_ties_even() / 100.0
}

pub fn is_kept_char(ch: char) -> bool {
    ch == '\'' || ch.is_alphanumeric()
}

pub fn clean_token(token: &str) -> String {
    token.chars().filter(|&ch| is_kept_char(ch)).collect()
}

/// 모델에 보낼 단어: 공백 토큰마다 하나, 문장부호만 있는 토큰 제외 (`align.py::tokenize` 1:1).
pub fn tokenize(text: &str) -> Vec<String> {
    py_split_ws(text)
        .into_iter()
        .map(clean_token)
        .filter(|c| !c.is_empty())
        .collect()
}

/// 최장 비감소 부분수열(LIS) 기반 비단조 타임스탬프 보정 (`ForceAlignProcessor.fix_timestamp` 1:1).
pub fn fix_timestamp(data: &[i64]) -> Vec<i64> {
    let n = data.len();
    if n == 0 {
        return Vec::new();
    }

    let mut dp = vec![1_usize; n];
    let mut parent = vec![-1_isize; n];
    for i in 1..n {
        for j in 0..i {
            if data[j] <= data[i] && dp[j] + 1 > dp[i] {
                dp[i] = dp[j] + 1;
                parent[i] = j as isize;
            }
        }
    }

    let max_len = *dp.iter().max().unwrap_or(&1);
    let max_idx = dp.iter().position(|&x| x == max_len).unwrap_or(0);

    let mut is_normal = vec![false; n];
    let mut idx = max_idx as isize;
    while idx != -1 {
        let u = idx as usize;
        is_normal[u] = true;
        idx = parent[u];
    }

    let mut result: Vec<f64> = data.iter().map(|&v| v as f64).collect();
    let mut i = 0usize;
    while i < n {
        if !is_normal[i] {
            let mut j = i;
            while j < n && !is_normal[j] {
                j += 1;
            }
            let anomaly_count = j - i;
            let left_val = (0..i).rev().find(|&k| is_normal[k]).map(|k| result[k]);
            let right_val = (j..n).find(|&k| is_normal[k]).map(|k| result[k]);

            if anomaly_count <= 2 {
                for (k, slot) in result.iter_mut().enumerate().take(j).skip(i) {
                    *slot = match (left_val, right_val) {
                        (None, Some(r)) => r,
                        (Some(l), None) => l,
                        (Some(l), Some(r)) => {
                            let d_left = k + 1 - i;
                            let d_right = j - k;
                            if d_left <= d_right {
                                l
                            } else {
                                r
                            }
                        }
                        (None, None) => *slot,
                    };
                }
            } else {
                match (left_val, right_val) {
                    (Some(l), Some(r)) => {
                        let step = (r - l) / ((anomaly_count + 1) as f64);
                        for (k, slot) in result.iter_mut().enumerate().take(j).skip(i) {
                            *slot = l + step * ((k - i + 1) as f64);
                        }
                    }
                    (Some(l), None) => {
                        for slot in result.iter_mut().take(j).skip(i) {
                            *slot = l;
                        }
                    }
                    (None, Some(r)) => {
                        for slot in result.iter_mut().take(j).skip(i) {
                            *slot = r;
                        }
                    }
                    (None, None) => {}
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }

    result.into_iter().map(|v| v as i64).collect()
}

/// `Aligner.align` 후처리 (`src/tractus/align.py` 1:1): 문장부호 토큰에 길이 0 구간을 부여하고 `[cur, dur]`로 클램핑.
pub fn postprocess_aligned_words(
    text: &str,
    dur: f64,
    item_spans: &[(f64, f64)],
) -> Option<Vec<Word>> {
    let n = tokenize(text).len();
    if n == 0 || item_spans.len() != n {
        return None;
    }
    let mut spans = item_spans.iter();
    let mut cur = 0.0_f64;
    let mut words = Vec::new();
    for tok in py_split_ws(text) {
        let (raw_s, raw_e) = if clean_token(tok).is_empty() {
            (cur, cur)
        } else {
            *spans.next()?
        };
        let s = raw_s.max(cur).min(dur);
        cur = raw_e.max(s).min(dur);
        words.push(Word {
            text: tok.to_string(),
            start: s,
            end: cur,
            approx: false,
        });
    }
    if !words.iter().any(|w| w.end > w.start) {
        return None;
    }
    Some(words)
}

pub fn to_absolute_words(words: &[Word], seg_start: f64, seg_end: f64) -> Vec<Word> {
    let clamp = |x: f64| round2(seg_start + x).max(seg_start).min(seg_end);
    words
        .iter()
        .map(|w| Word {
            text: w.text.clone(),
            start: clamp(w.start),
            end: clamp(w.end),
            approx: w.approx,
        })
        .collect()
}

pub trait WordAligner {
    fn align(&mut self, pcm: &[f32], text: &str) -> Result<Option<Vec<Word>>, String>;
}

/// 세그먼트 목록의 표시 텍스트를 오디오에 정렬한다 (`src/tractus/align.py::align_segments` 1:1).
/// 반환: `(새 세그먼트 목록, 성공 수, 실패 수, 추정 수)`.
pub fn align_segments<A, F>(
    aligner: &mut A,
    pcm: &[f32],
    segments: &[Value],
    only: Option<&HashSet<String>>,
    mut on_progress: F,
) -> Result<(Vec<Value>, usize, usize, usize), String>
where
    A: WordAligner,
    F: FnMut(usize, usize),
{
    let total = segments
        .iter()
        .filter(|s| {
            only.is_none_or(|set| {
                s.get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| set.contains(id))
            })
        })
        .count();

    let mut out = Vec::with_capacity(segments.len());
    let mut done = 0usize;
    let mut aligned = 0usize;
    let mut approximate = 0usize;

    for s in segments {
        let sid = s.get("id").and_then(Value::as_str).unwrap_or("");
        if let Some(set) = only {
            if !set.contains(sid) {
                out.push(s.clone());
                continue;
            }
        }
        let seg_start = s.get("start").and_then(Value::as_f64).unwrap_or(0.0);
        let seg_end = s.get("end").and_then(Value::as_f64).unwrap_or(seg_start);
        let i0 = ((seg_start * SR as f64).round_ties_even().max(0.0) as usize).min(pcm.len());
        let i1 = ((seg_end * SR as f64).round_ties_even().max(0.0) as usize)
            .min(pcm.len())
            .max(i0);

        let text = seg_text(s);
        let mut rel = aligner.align(&pcm[i0..i1], &text)?;
        let precise = rel.is_some();
        if rel.is_none() && !py_split_ws(&text).is_empty() {
            rel = Some(spread(&text, (seg_end - seg_start).max(0.0)));
        }

        let words_val = match rel {
            Some(ref ws) => {
                if !precise {
                    approximate += 1;
                }
                serde_json::to_value(to_absolute_words(ws, seg_start, seg_end))
                    .map_err(|e| format!("word serialize failed: {e}"))?
            }
            None => Value::Null,
        };
        if precise {
            aligned += 1;
        }

        let mut next = s.clone();
        if let Some(obj) = next.as_object_mut() {
            obj.insert("words".to_string(), words_val);
        }
        out.push(next);

        done += 1;
        on_progress(done, total);
    }

    let failed = total - aligned - approximate;
    Ok((out, aligned, failed, approximate))
}

pub fn spread(text: &str, dur: f64) -> Vec<Word> {
    let tokens = py_split_ws(text);
    if tokens.is_empty() {
        return Vec::new();
    }
    let step = dur / (tokens.len() as f64);
    tokens
        .into_iter()
        .enumerate()
        .map(|(k, tok)| Word {
            text: tok.to_string(),
            start: step * (k as f64),
            end: step * ((k + 1) as f64),
            approx: true,
        })
        .collect()
}

pub fn is_approximate(words: Option<&[Word]>) -> bool {
    match words {
        Some(ws) if !ws.is_empty() => ws.iter().all(|w| w.approx),
        _ => false,
    }
}

/// 텍스트를 고친 뒤 단어 시각을 옮긴다 (`src/tractus/align.py::remap_words` 1:1).
pub fn remap_words(
    old: Option<&[Word]>,
    new_text: &str,
    seg_start: f64,
    seg_end: f64,
) -> Option<Vec<Word>> {
    let old = old?;
    let new: Vec<&str> = py_split_ws(new_text);
    let old_texts: Vec<&str> = old.iter().map(|w| w.text.as_str()).collect();
    let mut out: Vec<Option<Word>> = vec![None; new.len()];

    for op in SequenceMatcher::new(&old_texts, &new, false).get_opcodes() {
        if op.tag == Tag::Equal {
            for k in 0..(op.j2 - op.j1) {
                out[op.j1 + k] = Some(old[op.i1 + k].clone());
            }
        }
    }

    let mut j = 0usize;
    while j < out.len() {
        if out[j].is_some() {
            j += 1;
            continue;
        }
        let k = (j..out.len())
            .find(|&x| out[x].is_some())
            .unwrap_or(out.len());
        let lo = if j > 0 {
            out[j - 1].as_ref().unwrap().end
        } else {
            seg_start
        };
        let hi_raw = if k < out.len() {
            out[k].as_ref().unwrap().start
        } else {
            seg_end
        };
        let hi = hi_raw.max(lo);
        let step = (hi - lo) / ((k - j) as f64);
        for x in j..k {
            out[x] = Some(Word {
                text: new[x].to_string(),
                start: round2(lo + step * ((x - j) as f64)),
                end: round2(lo + step * ((x - j + 1) as f64)),
                approx: true,
            });
        }
        j = k;
    }

    Some(out.into_iter().map(Option::unwrap).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tokenize_keeps_letters_digits_and_apostrophe_without_cjk_split() {
        assert_eq!(tokenize("안녕!  Tractus, 2.0 don't — 한자漢字"), vec![
            "안녕",
            "Tractus",
            "20",
            "don't",
            "한자漢字",
        ]);
        assert!(tokenize("... --- !!!").is_empty());
    }

    #[test]
    fn fix_timestamp_repairs_short_and_long_anomalies() {
        assert_eq!(fix_timestamp(&[100, 200, 300, 400]), vec![100, 200, 300, 400]);
        // 단발 이상치: 가장 가까운 정상 이웃(left_val = 200)
        assert_eq!(fix_timestamp(&[100, 200, 50, 400, 500]), vec![100, 200, 200, 400, 500]);
        // 연속 3개 이상치: 선형 보간 (LIS = [50, 100, 150, 200, 600], 길이 5 > 4)
        assert_eq!(
            fix_timestamp(&[50, 100, 150, 200, 10, 20, 30, 600]),
            vec![50, 100, 150, 200, 300, 400, 500, 600]
        );
        // 시작 부분 이상치: 오른쪽 이웃 사용
        assert_eq!(fix_timestamp(&[900, 200, 300, 400]), vec![200, 200, 300, 400]);
    }

    #[test]
    fn postprocess_handles_punctuation_clamping_and_all_zero_reject() {
        let got = postprocess_aligned_words("안녕 , 세계!", 2.0, &[(0.1, 0.8), (0.7, 2.5)])
            .expect("aligned");
        assert_eq!(got.len(), 3);
        assert_eq!(got[0], Word { text: "안녕".into(), start: 0.1, end: 0.8, approx: false });
        assert_eq!(got[1], Word { text: ",".into(), start: 0.8, end: 0.8, approx: false });
        assert_eq!(got[2], Word { text: "세계!".into(), start: 0.8, end: 2.0, approx: false });

        assert!(postprocess_aligned_words("안녕 세계", 2.0, &[(0.0, 0.0), (0.0, 0.0)]).is_none());
        assert!(postprocess_aligned_words("안녕 세계", 2.0, &[(0.1, 0.5)]).is_none());
    }

    struct StubAligner;
    impl WordAligner for StubAligner {
        fn align(&mut self, _pcm: &[f32], text: &str) -> Result<Option<Vec<Word>>, String> {
            if text.contains("fail") {
                return Ok(None);
            }
            let toks = tokenize(text);
            if toks.is_empty() {
                return Ok(None);
            }
            Ok(Some(
                toks.into_iter()
                    .enumerate()
                    .map(|(i, t)| Word {
                        text: t,
                        start: i as f64 * 0.5,
                        end: (i + 1) as f64 * 0.5,
                        approx: false,
                    })
                    .collect(),
            ))
        }
    }

    #[test]
    fn align_segments_tracks_counts_only_filter_and_spread_fallback() {
        let pcm = vec![0.0_f32; SR * 6];
        let segs = vec![
            json!({"id": "s1", "start": 1.0, "end": 2.0, "text": "hello world"}),
            json!({"id": "s2", "start": 2.0, "end": 4.0, "text": "fail case"}),
            json!({"id": "s3", "start": 4.0, "end": 5.0, "text": "   "}),
            json!({"id": "s4", "start": 5.0, "end": 6.0, "text": "skip me"}),
        ];
        let only: HashSet<String> = ["s1", "s2", "s3"].into_iter().map(String::from).collect();
        let mut progress = Vec::new();
        let mut aligner = StubAligner;
        let (out, aligned, failed, approx) =
            align_segments(&mut aligner, &pcm, &segs, Some(&only), |d, t| progress.push((d, t)))
                .unwrap();

        assert_eq!((aligned, failed, approx), (1, 1, 1));
        assert_eq!(progress, vec![(1, 3), (2, 3), (3, 3)]);
        assert_eq!(out[0]["words"][0]["start"], 1.0);
        assert_eq!(out[0]["words"][1]["end"], 2.0);
        assert_eq!(out[1]["words"][0]["approx"], true);
        assert_eq!(out[2]["words"], Value::Null);
        assert!(out[3].get("words").is_none());
    }
}
