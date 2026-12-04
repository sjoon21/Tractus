//! 단어 시각 정규화·재배치 (`src/tractus/align.py` 순수 데이터 규칙 1:1 이식).

use crate::difflib::{SequenceMatcher, Tag};
use crate::pytext::py_split_ws;
use serde::{Deserialize, Serialize};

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
