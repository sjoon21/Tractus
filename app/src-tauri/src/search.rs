//! 프로세스 내 검색·상태 조회 및 Upstage 임베더 어댑터 (`mcp_server.py` · `embed.py` 대체).

use crate::i18n::t;
use crate::Settings;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;
use tractus_core::ask::{cite_label, ChatTurn};
#[cfg(target_os = "macos")]
use tractus_core::embed::LocalEmbedKind;
use tractus_core::organize::{matching_ids, OrganizeError};
use tractus_core::store::{find_meeting_dir, read_transcript, seg_text, stamp};
use tractus_index::ask_search::{global_sources, search_sources};
use tractus_index::{Embedder, Hit, Index, SearchFilter};
use tractus_llm::CancelToken;

#[cfg(target_os = "macos")]
enum CachedMlxEmbedder {
    Kure(tractus_mlx::kure_embed::LazyKureMlxEmbedder),
    Qwen(tractus_mlx::qwen3_embed::LazyMlxEmbedder),
}

#[cfg(target_os = "macos")]
impl CachedMlxEmbedder {
    fn model_id(&self) -> &str {
        match self {
            Self::Kure(e) => e.model_id(),
            Self::Qwen(e) => e.model_id(),
        }
    }

    fn dim(&self) -> usize {
        match self {
            Self::Kure(e) => e.dim(),
            Self::Qwen(e) => e.dim(),
        }
    }

    fn embed(&mut self, texts: &[&str], is_query: bool) -> Result<Vec<Vec<f32>>, String> {
        match self {
            Self::Kure(e) => e.embed(texts, is_query).map_err(|err| err.to_string()),
            Self::Qwen(e) => e.embed(texts, is_query).map_err(|err| err.to_string()),
        }
    }
}

/// 프로세스 내 로컬 임베딩 지연 캐시 (macOS: MLX KURE-v3 / Qwen3, Windows: ONNX KURE-v3).
/// 첫 벡터 검색·색인 때만 가중치를 올리고, 설정 변경·모델 삭제 시 `clear()`로 즉시 해제한다.
#[cfg(target_os = "macos")]
pub struct LocalEmbedCache {
    slot: Mutex<Option<(LocalEmbedKind, PathBuf, CachedMlxEmbedder)>>,
}

#[cfg(not(target_os = "macos"))]
pub struct LocalEmbedCache {
    slot: Mutex<Option<(PathBuf, tractus_onnx::kure_embed::LazyKureOnnxEmbedder)>>,
}

impl LocalEmbedCache {
    pub fn new() -> Self {
        Self {
            slot: Mutex::new(None),
        }
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.slot.lock() {
            *guard = None;
        }
        #[cfg(target_os = "macos")]
        let _ = tractus_mlx::clear_cache();
    }
}

impl Default for LocalEmbedCache {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_os = "macos")]
struct LocalMlxGuardEmbedder<'a> {
    guard: MutexGuard<'a, Option<(LocalEmbedKind, PathBuf, CachedMlxEmbedder)>>,
}

#[cfg(target_os = "macos")]
impl Embedder for LocalMlxGuardEmbedder<'_> {
    fn model_id(&self) -> &str {
        self.guard
            .as_ref()
            .map_or(tractus_core::embed::KURE_MLX_MODEL_ID, |(_, _, inner)| {
                inner.model_id()
            })
    }

    fn dim(&self) -> usize {
        self.guard
            .as_ref()
            .map_or(tractus_core::embed::EMBED_DIM, |(_, _, inner)| inner.dim())
    }

    fn embed(&mut self, texts: &[&str], is_query: bool) -> Result<Vec<Vec<f32>>, String> {
        let (_, _, inner) = self
            .guard
            .as_mut()
            .ok_or_else(|| "local MLX embedder missing".to_string())?;
        inner.embed(texts, is_query)
    }
}

#[cfg(not(target_os = "macos"))]
struct LocalOnnxGuardEmbedder<'a> {
    guard: MutexGuard<'a, Option<(PathBuf, tractus_onnx::kure_embed::LazyKureOnnxEmbedder)>>,
}

#[cfg(not(target_os = "macos"))]
impl Embedder for LocalOnnxGuardEmbedder<'_> {
    fn model_id(&self) -> &str {
        self.guard
            .as_ref()
            .map_or(tractus_core::embed::KURE_ONNX_MODEL_ID, |(_, inner)| {
                inner.model_id()
            })
    }

    fn dim(&self) -> usize {
        self.guard
            .as_ref()
            .map_or(tractus_core::embed::EMBED_DIM, |(_, inner)| inner.dim())
    }

    fn embed(&mut self, texts: &[&str], is_query: bool) -> Result<Vec<Vec<f32>>, String> {
        let (_, inner) = self
            .guard
            .as_mut()
            .ok_or_else(|| "local ONNX embedder missing".to_string())?;
        inner.embed(texts, is_query).map_err(|e| e.to_string())
    }
}

fn active_model_id(s: &Settings) -> Option<String> {
    let resolved = s.resolved_local_embed()?;
    #[cfg(target_os = "macos")]
    if !tractus_mlx::is_available() {
        return None;
    }
    Some(resolved.model_id.to_string())
}

fn with_embedder<R>(
    s: &Settings,
    local_cache: &LocalEmbedCache,
    use_vector: bool,
    f: impl FnOnce(Option<&mut dyn Embedder>) -> R,
) -> R {
    if !use_vector {
        return f(None);
    }
    let Some(resolved) = s.resolved_local_embed() else {
        return f(None);
    };
    #[cfg(target_os = "macos")]
    {
        if !tractus_mlx::is_available() {
            return f(None);
        }
        let mut guard = local_cache.slot.lock().unwrap();
        if guard
            .as_ref()
            .is_none_or(|(k, d, _)| *k != resolved.kind || d != &resolved.dir)
        {
            let inner = match resolved.kind {
                LocalEmbedKind::Kure => CachedMlxEmbedder::Kure(
                    tractus_mlx::kure_embed::LazyKureMlxEmbedder::new(resolved.dir.clone()),
                ),
                LocalEmbedKind::Qwen => CachedMlxEmbedder::Qwen(
                    tractus_mlx::qwen3_embed::LazyMlxEmbedder::new(resolved.dir.clone()),
                ),
            };
            *guard = Some((resolved.kind, resolved.dir, inner));
        }
        let mut adapter = LocalMlxGuardEmbedder { guard };
        let out = f(Some(&mut adapter));
        // 가중치는 다음 검색을 위해 두고, 계산에 쓴 버퍼 캐시는 앱 프로세스에 남기지 않는다
        let _ = tractus_mlx::clear_cache();
        out
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut guard = local_cache.slot.lock().unwrap();
        if guard.as_ref().is_none_or(|(d, _)| d != &resolved.dir) {
            *guard = Some((
                resolved.dir.clone(),
                tractus_onnx::kure_embed::LazyKureOnnxEmbedder::new(resolved.dir),
            ));
        }
        let mut adapter = LocalOnnxGuardEmbedder { guard };
        f(Some(&mut adapter))
    }
}

fn map_organize_err(err: OrganizeError) -> String {
    match err {
        OrganizeError::FolderMissing | OrganizeError::FolderAmbiguous => {
            t("폴더를 찾지 못했습니다. 노트 목록을 다시 불러 주세요.")
        }
        other => other.to_string(),
    }
}

pub fn resolve_allowed_ids(
    home: &Path,
    favorite: bool,
    tags: &[String],
    folder: Option<&str>,
) -> Result<Option<HashSet<String>>, String> {
    matching_ids(home, favorite, tags, folder).map_err(map_organize_err)
}

fn mcp_wrap(payload: &Value) -> Value {
    let text = serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string());
    json!({
        "content": [{"type": "text", "text": text}],
        "structuredContent": payload,
        "isError": false,
    })
}

fn hit_to_json(h: &Hit) -> Value {
    let segs: Vec<Value> = h
        .segments
        .iter()
        .map(|s| {
            let time = stamp(s);
            let cite = cite_label(&h.title, &time);
            json!({
                "id": s.get("id").cloned().unwrap_or(Value::Null),
                "source": s.get("source").and_then(Value::as_str).unwrap_or("transcript"),
                "line": s.get("line").cloned().unwrap_or(Value::Null),
                "time": time,
                "text": seg_text(s),
                "speaker": s.get("speaker").cloned().unwrap_or(Value::Null),
                "cite": cite,
            })
        })
        .collect();
    json!({
        "meeting_id": h.meeting_id,
        "title": h.title,
        "date": h.date,
        "segments": segs,
        "matched": h.matched,
        "vector_distance": h.distance,
    })
}

/// 프로세스 내 `"status"` · `"search_meetings"` 실행 (`mcp_server.py` JSON-RPC result 형식 1:1 호환).
pub fn in_process_mcp_call(
    s: &Settings,
    local_cache: &LocalEmbedCache,
    cooldown: &Mutex<Option<Instant>>,
    name: &str,
    arguments: Value,
) -> Result<Value, String> {
    let home = s.home();
    let _ = std::fs::create_dir_all(&home);
    let mut idx = Index::open(&home).map_err(|e| format!("{}: {e}", t("검색 중 오류가 났습니다")))?;
    let sync_rep = idx
        .sync_keywords()
        .map_err(|e| format!("{}: {e}", t("검색 중 오류가 났습니다")))?;

    match name {
        "status" => {
            let model_id = active_model_id(s);
            let st = idx
                .stats(model_id.as_deref())
                .map_err(|e| format!("{}: {e}", t("검색 중 오류가 났습니다")))?;
            let vector_search = model_id.is_some() && st.vectors > 0;
            let payload = json!({
                "home": home.to_string_lossy(),
                "meetings": st.meetings,
                "indexed_chunks": st.chunks,
                "vectors": st.vectors,
                "vector_search": vector_search,
                "embedding_model": st.embedding_model,
                "index_errors": sync_rep.errors,
                "hint": Value::Null,
            });
            Ok(mcp_wrap(&payload))
        }
        "search_meetings" => {
            let query = arguments.get("query").and_then(Value::as_str).unwrap_or("");
            let limit = arguments
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(10)
                .clamp(1, 50) as usize;
            let date_from = arguments
                .get("date_from")
                .and_then(Value::as_str)
                .filter(|x| !x.is_empty());
            let date_to = arguments
                .get("date_to")
                .and_then(Value::as_str)
                .filter(|x| !x.is_empty());
            let tag = arguments
                .get("tag")
                .and_then(Value::as_str)
                .filter(|x| !x.is_empty());
            let folder = arguments
                .get("folder")
                .and_then(Value::as_str)
                .filter(|x| !x.is_empty());
            let favorite = arguments
                .get("favorite")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let meeting_ref = arguments
                .get("meeting_id")
                .and_then(Value::as_str)
                .filter(|x| !x.is_empty());

            let tags: Vec<String> = tag.into_iter().map(str::to_string).collect();
            let allowed = resolve_allowed_ids(&home, favorite, &tags, folder)?;
            let scoped_mid = if let Some(mref) = meeting_ref {
                let d = find_meeting_dir(&home.join("meetings"), mref)
                    .map_err(|_| t("노트를 찾을 수 없습니다. 삭제되었거나 옮겨졌을 수 있습니다."))?;
                let tr = read_transcript(&d)
                    .map_err(|_| t("노트를 찾을 수 없습니다. 삭제되었거나 옮겨졌을 수 있습니다."))?;
                tr.get("meeting_id").and_then(Value::as_str).map(str::to_string)
            } else {
                None
            };

            let filter = SearchFilter {
                date_from,
                date_to,
                meeting_id: scoped_mid.as_deref(),
                meeting_ids: allowed.as_ref(),
            };
            idx.set_vector_off_until(*cooldown.lock().unwrap());
            let res = with_embedder(s, local_cache, true, |emb| {
                idx.search_with_embedder(query, limit, &filter, emb)
            })
            .map_err(|e| format!("{}: {e}", t("검색 중 오류가 났습니다")))?;
            *cooldown.lock().unwrap() = idx.vector_off_until();

            let hits_json: Vec<Value> = res.hits.iter().map(hit_to_json).collect();
            let payload = json!({
                "query": res.query,
                "vector_used": res.vector_used,
                "hits": hits_json,
            });
            Ok(mcp_wrap(&payload))
        }
        other => Err(other.to_string()),
    }
}

/// 프로세스 내 질의용 색인 근거 검색 (macOS MLX · Windows ONNX 공통 경로).
#[allow(clippy::too_many_arguments)]
pub fn ask_indexed_sources(
    idx: &mut Index,
    s: &Settings,
    local_cache: &LocalEmbedCache,
    query: &str,
    hist_turns: &[ChatTurn],
    filter: &SearchFilter<'_>,
    speaker_tmpl: &str,
    use_vector: bool,
) -> Vec<Value> {
    with_embedder(s, local_cache, use_vector, |emb| {
        if filter.meeting_id.is_some() {
            search_sources(idx, emb, query, hist_turns, filter, speaker_tmpl).unwrap_or_default()
        } else {
            global_sources(idx, emb, query, hist_turns, filter, None, speaker_tmpl)
                .unwrap_or_default()
        }
    })
}

/// 색인 갱신 실행 (macOS MLX · Windows ONNX · 키워드 전용).
pub fn refresh_in_process(
    s: &Settings,
    local_cache: &LocalEmbedCache,
    cancel: &CancelToken,
) -> Result<bool, String> {
    let home = s.home();
    let _ = std::fs::create_dir_all(&home);
    let mut idx = Index::open(&home).map_err(|e| e.to_string())?;
    let (_rep, interrupted) = with_embedder(s, local_cache, true, |emb| {
        idx.sync_cancellable(emb, || cancel.is_cancelled())
    })
    .map_err(|e| e.to_string())?;
    Ok(!interrupted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use tractus_llm::LlmClient;

    fn tmp_dir(tag: &str) -> PathBuf {
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let d = std::env::temp_dir().join(format!("tractus_app_search_{tag}_{ns}"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn seed_note(home: &Path, mid: &str, folder_name: &str, text: &str) {
        let dir = home.join("meetings").join(folder_name);
        std::fs::create_dir_all(&dir).unwrap();
        let tr = json!({
            "schema_version": 2,
            "meeting_id": mid,
            "title": "예산 점검 회의",
            "created_at": "2026-12-04T10:00:00+09:00",
            "audio": { "file": "audio.ogg", "duration_sec": 30.0, "source": "mic", "sha256": "abc" },
            "speakers": {},
            "segments": [
                { "id": "s0001", "start": 0.0, "end": 5.0, "text": text, "speaker": null, "corrected_text": null, "words": null }
            ]
        });
        std::fs::write(dir.join("transcript.json"), serde_json::to_string(&tr).unwrap()).unwrap();
    }

    #[test]
    fn in_process_status_and_keyword_search_work() {
        let root = tmp_dir("mcp_inproc");
        let home = root.join("home");
        let models = root.join("models");
        std::fs::create_dir_all(&models).unwrap();
        seed_note(&home, "01A", "2026-12-04_A_01A", "Kubernetes 배포와 예산 논의");

        let s = Settings {
            home: home.to_string_lossy().into_owned(),
            models_dir: models.to_string_lossy().into_owned(),
            ..Settings::default()
        };
        let cache = LocalEmbedCache::new();
        let cooldown = Mutex::new(None);
        let st = in_process_mcp_call(&s, &cache, &cooldown, "status", json!({})).unwrap();
        assert_eq!(st["structuredContent"]["meetings"], 1);
        assert_eq!(st["structuredContent"]["vector_search"], false);

        let res = in_process_mcp_call(
            &s,
            &cache,
            &cooldown,
            "search_meetings",
            json!({"query": "Kubernetes", "limit": 5}),
        )
        .unwrap();
        assert_eq!(res["structuredContent"]["vector_used"], false);
        assert_eq!(res["structuredContent"]["hits"].as_array().unwrap().len(), 1);
        assert_eq!(
            res["structuredContent"]["hits"][0]["segments"][0]["cite"],
            "[예산 점검 회의 00:00:00]"
        );

        let tok = CancelToken::new();
        assert!(refresh_in_process(&s, &cache, &tok).unwrap());
        cache.clear();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn refresh_in_process_honors_cancel_token() {
        let root = tmp_dir("cancel");
        let home = root.join("home");
        seed_note(&home, "01A", "2026-12-04_A_01A", "하나");
        let s = Settings {
            home: home.to_string_lossy().into_owned(),
            ..Settings::default()
        };
        let cache = LocalEmbedCache::new();
        let tok = CancelToken::new();
        tok.cancel();
        assert!(!refresh_in_process(&s, &cache, &tok).unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ask_streaming_citation_and_chat_save_work_in_process() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        std::thread::spawn(move || {
            listener.set_nonblocking(true).ok();
            while !stop_bg.load(Ordering::Relaxed) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                let _ = stream.set_nonblocking(false);
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    let t = line.trim_end_matches(['\r', '\n']);
                    if t.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = t.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            len = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
                let mut body = vec![0u8; len];
                let _ = reader.read_exact(&mut body);
                let chunks = concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"배포와 \"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"예산을 논의했습니다 [s0001][s0999].\"}}]}\n\n",
                    "data: [DONE]\n\n"
                );
                let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(chunks.as_bytes());
            }
        });

        let root = tmp_dir("ask_e2e");
        let home = root.join("home");
        seed_note(&home, "01A", "2026-12-04_A_01A", "Kubernetes 배포와 예산 논의");
        let note_dir = home.join("meetings/2026-12-04_A_01A");
        let tr = read_transcript(&note_dir).unwrap();
        let sources = tractus_core::ask::transcript_sources(&tr, None, "참석자 {n}");
        let msgs_val = tractus_core::ask::build_messages(
            "뭘 논의했어?",
            &[],
            &sources,
            "meeting",
            Some("2026-12-04"),
            "노트 내용에서 답을 찾지 못했습니다.",
        );
        let msgs: Vec<tractus_llm::ChatMessage> = msgs_val
            .into_iter()
            .map(|m| tractus_llm::ChatMessage {
                role: m["role"].as_str().unwrap().into(),
                content: m["content"].as_str().unwrap().into(),
            })
            .collect();

        let client = LlmClient::new().unwrap();
        let prov = tractus_llm::Provider {
            name: "custom",
            base_url: format!("http://{addr}/v1"),
            api_key_env: None,
            default_model: Some("m"),
            json_schema: false,
            local: true,
            temperature: Some(0.2),
        };
        let mut streamed = String::new();
        client
            .stream_chat_cancellable(
                &prov,
                "m",
                "",
                &msgs,
                |d| streamed.push_str(d),
                None,
                &tractus_llm::LlmWords::korean(),
            )
            .unwrap();
        let (answer, cites) = tractus_core::ask::finalize(&streamed, &sources, "meeting");
        assert_eq!(answer, "배포와 예산을 논의했습니다 [s0001].");
        assert_eq!(cites.len(), 1);

        let turn = json!({
            "question": "뭘 논의했어?",
            "answer": answer,
            "citations": cites,
            "provider": "custom",
            "model": "m",
            "no_evidence": false,
        });
        tractus_core::ask::save_chat(&note_dir, "01A", &turn, None).unwrap();
        let chat: Value =
            serde_json::from_str(&std::fs::read_to_string(note_dir.join("chat.json")).unwrap())
                .unwrap();
        assert_eq!(chat["turns"][0]["answer"], "배포와 예산을 논의했습니다 [s0001].");

        stop.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(&root);
    }
}
