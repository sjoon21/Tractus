//! `tractus ask` 근거 검색·요약 수집 파이프라인 (`src/tractus/ask.py` 1:1 이식).

use crate::{Embedder, Hit, Index, IndexError, SearchFilter, SearchResult};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use tractus_core::ask::{
    is_recap, memo_sources, summary_items, transcript_sources, with_neighbours, ChatTurn,
    CONTEXT_CHARS, CONTEXT_QUESTIONS, GLOBAL_HITS, RECAP_NOTES, RECAP_UNDATED,
};
use tractus_core::pytext::py_strip;
use tractus_core::store::{memo_segments, read_transcript, seg_text};

fn hit_seg_ids(h: &Hit) -> Vec<String> {
    h.segments
        .iter()
        .filter_map(|s| s.get("id").and_then(Value::as_str).map(str::to_string))
        .collect()
}

pub fn search_hits<F>(
    mut run_search: F,
    question: &str,
    history: &[ChatTurn],
) -> Result<Vec<Hit>, IndexError>
where
    F: FnMut(&str, usize) -> Result<SearchResult, IndexError>,
{
    let own = run_search(question, GLOBAL_HITS)?.hits;
    let prev: Vec<String> = history
        .iter()
        .filter(|t| t.role == "user")
        .map(|t| t.content.chars().take(CONTEXT_CHARS).collect::<String>())
        .collect();
    let prev_tail = &prev[prev.len().saturating_sub(CONTEXT_QUESTIONS)..];
    if prev_tail.is_empty()
        || own
            .iter()
            .any(|h| h.matched.iter().any(|m| m == "keyword"))
    {
        return Ok(own);
    }

    let ctx_query = format!("{} {question}", prev_tail.join(" "));
    let ctx = run_search(&ctx_query, GLOBAL_HITS)?.hits;

    let mut out = Vec::with_capacity(GLOBAL_HITS);
    let mut seen: HashSet<(String, Vec<String>)> = HashSet::new();
    let max_len = own.len().max(ctx.len());
    for i in 0..max_len {
        for cand in [own.get(i), ctx.get(i)].into_iter().flatten() {
            let key = (cand.meeting_id.clone(), hit_seg_ids(cand));
            if seen.insert(key) {
                out.push(cand.clone());
                if out.len() >= GLOBAL_HITS {
                    return Ok(out);
                }
            }
        }
    }
    Ok(out)
}

pub fn sources_from_hits(idx: &Index, hits: &[Hit], auto_speaker_tpl: &str) -> Vec<Value> {
    let mut wanted: Vec<(String, HashSet<String>)> = Vec::new();
    let mut pos: HashMap<String, usize> = HashMap::new();
    for h in hits {
        let idx_pos = if let Some(&i) = pos.get(&h.meeting_id) {
            i
        } else {
            let i = wanted.len();
            pos.insert(h.meeting_id.clone(), i);
            wanted.push((h.meeting_id.clone(), HashSet::new()));
            i
        };
        for s in &h.segments {
            if let Some(sid) = s.get("id").and_then(Value::as_str) {
                wanted[idx_pos].1.insert(sid.to_string());
            }
        }
    }

    let mut out = Vec::new();
    for (mid, ids) in wanted {
        let Ok(Some(d)) = idx.meeting_dir(&mid) else {
            continue;
        };
        let Ok(t) = read_transcript(&d) else {
            continue;
        };
        let segs: Vec<Value> = t
            .get("segments")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter(|s| !py_strip(&seg_text(s)).is_empty())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let chosen_segs: Vec<Value> = with_neighbours(&segs, &ids)
            .into_iter()
            .map(|j| segs[j].clone())
            .collect();
        out.extend(transcript_sources(&t, Some(&chosen_segs), auto_speaker_tpl));

        let memo = memo_segments(&t);
        let chosen_memo: Vec<Value> = with_neighbours(&memo, &ids)
            .into_iter()
            .map(|j| memo[j].clone())
            .collect();
        out.extend(memo_sources(&t, Some(&chosen_memo)));
    }
    out
}

pub fn search_sources<'e>(
    idx: &mut Index,
    mut embedder: Option<&mut (dyn Embedder + 'e)>,
    question: &str,
    history: &[ChatTurn],
    filter: &SearchFilter<'_>,
    auto_speaker_tpl: &str,
) -> Result<Vec<Value>, IndexError> {
    let hits = search_hits(
        |q, limit| {
            let emb = embedder.as_mut().map(|e| &mut **e);
            idx.search_with_embedder(q, limit, filter, emb)
        },
        question,
        history,
    )?;
    Ok(sources_from_hits(idx, &hits, auto_speaker_tpl))
}

pub fn recap_sources<'e>(
    idx: &mut Index,
    embedder: Option<&mut (dyn Embedder + 'e)>,
    question: &str,
    history: &[ChatTurn],
    filter: &SearchFilter<'_>,
    precomputed_hits: Option<&[Hit]>,
    auto_speaker_tpl: &str,
) -> Result<Vec<Value>, IndexError> {
    let hits = match precomputed_hits {
        Some(h) => sources_from_hits(idx, h, auto_speaker_tpl),
        None => search_sources(idx, embedder, question, history, filter, auto_speaker_tpl)?,
    };

    let mids: Vec<String> = if filter.date_from.is_some() || filter.date_to.is_some() {
        idx.meeting_ids(filter.date_from, filter.date_to)?
            .into_iter()
            .filter(|m| filter.meeting_ids.is_none_or(|allowed| allowed.contains(m)))
            .take(RECAP_NOTES)
            .collect()
    } else {
        let all_ids = idx.meeting_ids(None, None)?;
        let mut deduped = Vec::new();
        let mut seen = HashSet::new();
        for mid in hits
            .iter()
            .filter_map(|s| s.get("meeting_id").and_then(Value::as_str).map(str::to_string))
            .chain(all_ids)
        {
            if filter.meeting_ids.is_none_or(|allowed| allowed.contains(&mid))
                && seen.insert(mid.clone())
            {
                deduped.push(mid);
                if deduped.len() >= RECAP_UNDATED {
                    break;
                }
            }
        }
        deduped
    };

    let mut out = Vec::new();
    let mut covered = HashSet::new();
    for mid in mids {
        let Ok(Some(d)) = idx.meeting_dir(&mid) else {
            continue;
        };
        let Ok(note) = read_transcript(&d) else {
            continue;
        };
        let mut known: HashSet<String> = note
            .get("segments")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter(|s| !py_strip(&seg_text(s)).is_empty())
                    .filter_map(|s| s.get("id").and_then(Value::as_str).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let memo_segs = memo_segments(&note);
        for m in &memo_segs {
            if let Some(id) = m.get("id").and_then(Value::as_str) {
                known.insert(id.to_string());
            }
        }

        let mut lines = Vec::new();
        for mut item in summary_items(&d) {
            let valid_ids: Vec<Value> = item
                .get("segment_ids")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter(|x| x.as_str().is_some_and(|s| known.contains(s)))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            if !valid_ids.is_empty() {
                if let Some(obj) = item.as_object_mut() {
                    obj.insert("segment_ids".into(), Value::Array(valid_ids));
                }
                lines.push(item);
            }
        }
        if lines.is_empty() {
            continue;
        }
        covered.insert(mid.clone());

        let title = note.get("title").and_then(Value::as_str).unwrap_or("");
        let date: String = note
            .get("created_at")
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .take(10)
            .collect();
        let used: HashSet<String> = lines
            .iter()
            .filter_map(|i| i.get("segment_ids").and_then(Value::as_array))
            .flat_map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string))
            .collect();

        for mut line in lines {
            if let Some(obj) = line.as_object_mut() {
                obj.insert("meeting_id".into(), Value::String(mid.clone()));
                obj.insert("title".into(), Value::String(title.to_string()));
                obj.insert("date".into(), Value::String(date.clone()));
                obj.insert("source".into(), Value::String("summary".to_string()));
            }
            out.push(line);
        }

        let tr_pick: Vec<Value> = note
            .get("segments")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter(|s| s.get("id").and_then(Value::as_str).is_some_and(|id| used.contains(id)))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        out.extend(transcript_sources(&note, Some(&tr_pick), auto_speaker_tpl));

        let memo_pick: Vec<Value> = memo_segs
            .into_iter()
            .filter(|m| m.get("id").and_then(Value::as_str).is_some_and(|id| used.contains(id)))
            .collect();
        out.extend(memo_sources(&note, Some(&memo_pick)));
    }

    if covered.is_empty() {
        return Ok(hits);
    }
    for s in hits {
        let mid = s.get("meeting_id").and_then(Value::as_str).unwrap_or("");
        if !covered.contains(mid) {
            out.push(s);
        }
    }
    Ok(out)
}

pub fn global_sources<'e>(
    idx: &mut Index,
    embedder: Option<&mut (dyn Embedder + 'e)>,
    question: &str,
    history: &[ChatTurn],
    filter: &SearchFilter<'_>,
    precomputed_hits: Option<&[Hit]>,
    auto_speaker_tpl: &str,
) -> Result<Vec<Value>, IndexError> {
    let dated = filter.date_from.is_some() || filter.date_to.is_some();
    if is_recap(question, dated) {
        recap_sources(
            idx,
            embedder,
            question,
            history,
            filter,
            precomputed_hits,
            auto_speaker_tpl,
        )
    } else if let Some(h) = precomputed_hits {
        Ok(sources_from_hits(idx, h, auto_speaker_tpl))
    } else {
        search_sources(idx, embedder, question, history, filter, auto_speaker_tpl)
    }
}
