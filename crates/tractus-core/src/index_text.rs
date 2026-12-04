//! 검색 색인 텍스트 토크나이저·청킹·RRF 결합 (`src/tractus/index.py` 순수 규칙 1:1 이식).

use crate::pytext::{py_split_ws, py_strip};
use crate::store::{seg_text, speaker_name};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use unicode_normalization::UnicodeNormalization;

pub const SCHEMA_VERSION: &str = "3";
pub const TOKENIZER_VERSION: &str = "bigram-v2";
pub const CHUNK_MIN: usize = 300;
pub const CHUNK_MAX: usize = 500;
pub const POOL: usize = 50;
pub const RRF_K: usize = 60;
pub const EMBED_COMMIT_ROWS: usize = 200;
pub const VECTOR_WEIGHT: f64 = 0.3;

const JOSA: &[&str] = &[
    "에서는", "으로는", "에게서", "까지는", "이라는", "에서", "으로", "에게", "까지", "부터",
    "처럼", "보다", "라는", "이라", "하고", "은", "는", "이", "가", "을", "를", "의", "에",
    "도", "만", "과", "와", "로",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexChunk {
    pub start: f64,
    pub end: f64,
    pub segments: Vec<Value>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunKind {
    Hangul,
    Number,
    Alpha,
}

fn is_hangul(c: char) -> bool {
    ('\u{AC00}'..='\u{D7A3}').contains(&c)
}

fn bigrams(run: &str) -> Vec<String> {
    let chars: Vec<char> = run.chars().collect();
    if chars.len() <= 1 {
        return vec![run.to_string()];
    }
    chars
        .windows(2)
        .map(|w| {
            let mut s = String::with_capacity(w[0].len_utf8() + w[1].len_utf8());
            s.push(w[0]);
            s.push(w[1]);
            s
        })
        .collect()
}

fn find_runs(word: &str) -> Vec<(RunKind, &str)> {
    let mut out = Vec::new();
    let bytes = word.as_bytes();
    let mut i = 0usize;
    while i < word.len() {
        let ch = word[i..].chars().next().unwrap();
        if is_hangul(ch) {
            let start = i;
            i += ch.len_utf8();
            while i < word.len() {
                let c = word[i..].chars().next().unwrap();
                if is_hangul(c) {
                    i += c.len_utf8();
                } else {
                    break;
                }
            }
            out.push((RunKind::Hangul, &word[start..i]));
        } else if bytes[i].is_ascii_digit() {
            let start = i;
            i += 1;
            while i < word.len() {
                if bytes[i].is_ascii_digit() {
                    i += 1;
                } else if (bytes[i] == b'.' || bytes[i] == b',')
                    && i + 1 < word.len()
                    && bytes[i + 1].is_ascii_digit()
                {
                    i += 2;
                    while i < word.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                } else {
                    break;
                }
            }
            out.push((RunKind::Number, &word[start..i]));
        } else if bytes[i].is_ascii_lowercase() {
            let start = i;
            i += 1;
            while i < word.len() && bytes[i].is_ascii_lowercase() {
                i += 1;
            }
            out.push((RunKind::Alpha, &word[start..i]));
        } else {
            i += ch.len_utf8();
        }
    }
    out
}

fn words_tokens(text: &str) -> Vec<Vec<String>> {
    let norm: String = text.nfkc().collect::<String>().to_lowercase();
    let mut out = Vec::new();
    for word in py_split_ws(&norm) {
        let mut toks = Vec::new();
        for (kind, r) in find_runs(word) {
            match kind {
                RunKind::Hangul => toks.extend(bigrams(r)),
                RunKind::Number => toks.push(r.replace(',', "")),
                RunKind::Alpha => toks.push(r.to_string()),
            }
        }
        if !toks.is_empty() {
            out.push(toks);
        }
    }
    out
}

pub fn to_index_text(text: &str) -> String {
    words_tokens(text).into_iter().flatten().collect::<Vec<_>>().join(" ")
}

pub fn to_fts_query(query: &str, mode: &str) -> String {
    let mut parts = Vec::new();
    for toks in words_tokens(query) {
        if toks.len() == 1 && toks[0].chars().count() == 1 && !toks[0].is_ascii() {
            parts.push(format!("\"{}\"*", toks[0]));
        } else {
            parts.push(format!("\"{}\"", toks.join(" ")));
        }
    }
    parts.join(&format!(" {mode} "))
}

fn strip_josa(run: &str) -> &str {
    let r_chars = run.chars().count();
    for &j in JOSA {
        if run.ends_with(j) && r_chars > j.chars().count() {
            return &run[..run.len() - j.len()];
        }
    }
    run
}

pub fn relaxed_query(query: &str) -> String {
    let norm: String = query.nfkc().collect::<String>().to_lowercase();
    let mut terms: BTreeSet<String> = BTreeSet::new();
    for word in py_split_ws(&norm) {
        for (kind, r) in find_runs(word) {
            match kind {
                RunKind::Hangul => {
                    let stem = strip_josa(r);
                    if stem.chars().count() == 1 {
                        terms.insert(format!("\"{stem}\"*"));
                    } else {
                        for bg in bigrams(stem) {
                            terms.insert(format!("\"{bg}\""));
                        }
                    }
                }
                RunKind::Number => {
                    let no_comma = r.replace(',', "");
                    if r.contains('.') || no_comma.len() > 2 {
                        terms.insert(format!("\"{no_comma}\""));
                    }
                }
                RunKind::Alpha => {
                    if r.len() > 1 {
                        terms.insert(format!("\"{r}\""));
                    }
                }
            }
        }
    }
    terms.into_iter().collect::<Vec<_>>().join(" OR ")
}

pub fn rrf(ranked: &[&[i64]], k: usize) -> (Vec<i64>, HashMap<i64, f64>) {
    let mut score: HashMap<i64, f64> = HashMap::new();
    for &lst in ranked {
        for (rank_zero, &id) in lst.iter().enumerate() {
            let rank = rank_zero + 1;
            *score.entry(id).or_insert(0.0) += 1.0 / ((k + rank) as f64);
        }
    }
    let mut order: Vec<i64> = score.keys().copied().collect();
    order.sort_by(|a, b| {
        score[b]
            .total_cmp(&score[a])
            .then_with(|| a.cmp(b))
    });
    (order, score)
}

pub fn fuse(
    keyword: &[i64],
    strict: &std::collections::HashSet<i64>,
    vector: Option<&[(i64, f64)]>,
    vector_weight: f64,
) -> (Vec<i64>, HashMap<i64, f64>) {
    let first: Vec<i64> = keyword
        .iter()
        .copied()
        .filter(|c| strict.contains(c))
        .collect();
    let mut score: HashMap<i64, f64> = HashMap::new();
    for (rank_zero, &c) in first.iter().enumerate() {
        let rank = rank_zero + 1;
        score.insert(c, 1.0 + 1.0 / ((RRF_K + rank) as f64));
    }

    let mut rest: HashMap<i64, f64> = HashMap::new();
    let mut non_strict_rank = 1usize;
    for &c in keyword {
        if !strict.contains(&c) {
            *rest.entry(c).or_insert(0.0) += 1.0 / ((RRF_K + non_strict_rank) as f64);
            non_strict_rank += 1;
        }
    }
    if let Some(vec_rows) = vector {
        for (rank_zero, &(c, _)) in vec_rows.iter().enumerate() {
            if !strict.contains(&c) {
                let rank = rank_zero + 1;
                *rest.entry(c).or_insert(0.0) += vector_weight / ((RRF_K + rank) as f64);
            }
        }
    }
    for (&c, &s) in &rest {
        score.insert(c, s);
    }
    let mut rest_order: Vec<i64> = rest.keys().copied().collect();
    rest_order.sort_by(|a, b| {
        rest[b]
            .total_cmp(&rest[a])
            .then_with(|| a.cmp(b))
    });
    let mut order = first;
    order.extend(rest_order);
    (order, score)
}

/// 연속 세그먼트를 300~500자 단위로 묶어 색인 청크를 만든다 (`src/tractus/index.py::make_chunks` 1:1).
pub fn make_chunks(segments: &[Value], speakers: Option<&Value>) -> Vec<IndexChunk> {
    let mut groups: Vec<Vec<(&Value, String)>> = Vec::new();
    let mut cur: Vec<(&Value, String)> = Vec::new();
    let mut size = 0usize;

    for s in segments {
        let raw_text = seg_text(s);
        let text = py_strip(&raw_text).to_string();
        if text.is_empty() {
            continue;
        }
        let text_len = text.chars().count();
        if !cur.is_empty() && size + text_len > CHUNK_MAX {
            groups.push(std::mem::take(&mut cur));
            size = 0;
        }
        cur.push((s, text));
        size += text_len;
        if size >= CHUNK_MIN {
            groups.push(std::mem::take(&mut cur));
            size = 0;
        }
    }
    if !cur.is_empty() {
        groups.push(cur);
    }

    let speakers_wrapper = json!({ "speakers": speakers.cloned().unwrap_or(Value::Null) });
    groups
        .into_iter()
        .map(|g| {
            let start = g[0].0.get("start").and_then(Value::as_f64).unwrap_or(0.0);
            let end = g
                .last()
                .unwrap()
                .0
                .get("end")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let joined = g
                .iter()
                .map(|(_, t)| t.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let segs_json: Vec<Value> = g
                .into_iter()
                .map(|(s, t)| {
                    let mut map = serde_json::Map::new();
                    map.insert(
                        "id".to_string(),
                        s.get("id").cloned().unwrap_or(Value::Null),
                    );
                    map.insert(
                        "start".to_string(),
                        json!(s.get("start").and_then(Value::as_f64).unwrap_or(0.0)),
                    );
                    map.insert(
                        "end".to_string(),
                        json!(s.get("end").and_then(Value::as_f64).unwrap_or(0.0)),
                    );
                    map.insert("text".to_string(), Value::String(t));
                    let spk = s.get("speaker").and_then(Value::as_str);
                    map.insert(
                        "speaker".to_string(),
                        match speaker_name(&speakers_wrapper, spk) {
                            Some(n) => Value::String(n),
                            None => Value::Null,
                        },
                    );
                    if let Some(line) = s.get("line") {
                        if !line.is_null() && line != &json!(0) {
                            map.insert("line".to_string(), line.clone());
                        }
                    }
                    if let Some(source) = s.get("source").and_then(Value::as_str) {
                        if !source.is_empty() {
                            map.insert("source".to_string(), Value::String(source.to_string()));
                        }
                    }
                    Value::Object(map)
                })
                .collect();
            IndexChunk {
                start,
                end,
                segments: segs_json,
                text: joined,
            }
        })
        .collect()
}

pub fn validate_transcript(tr: &Value) -> Result<String, String> {
    let obj = tr
        .as_object()
        .ok_or_else(|| "transcript.json 형식이 아닙니다 (meeting_id 없음)".to_string())?;
    let mid = obj
        .get("meeting_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "transcript.json 형식이 아닙니다 (meeting_id 없음)".to_string())?;
    let segs = obj
        .get("segments")
        .and_then(Value::as_array)
        .ok_or_else(|| "segments가 목록이 아닙니다".to_string())?;
    for s in segs {
        let Some(sobj) = s.as_object() else {
            return Err(format!("세그먼트 형식 오류: {s}"));
        };
        let id_ok = sobj.get("id").and_then(Value::as_str).is_some();
        let start_ok = sobj.get("start").and_then(Value::as_f64).is_some();
        let end_ok = sobj.get("end").and_then(Value::as_f64).is_some();
        if !id_ok || !start_ok || !end_ok {
            return Err(format!("세그먼트 형식 오류: {s}"));
        }
        let text_ok = match sobj.get("text") {
            None | Some(Value::Null) | Some(Value::String(_)) => true,
            _ => false,
        };
        let corr_ok = match sobj.get("corrected_text") {
            None | Some(Value::Null) | Some(Value::String(_)) => true,
            _ => false,
        };
        if !text_ok || !corr_ok {
            let sid = sobj.get("id").and_then(Value::as_str).unwrap_or("");
            return Err(format!("세그먼트 텍스트 형식 오류: {sid}"));
        }
    }
    Ok(mid.to_string())
}

pub fn content_sha(path: &Path) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0_u8; 8192];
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
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}
