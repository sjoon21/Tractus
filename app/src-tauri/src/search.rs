//! 프로세스 내 검색·상태 조회 및 Upstage 임베더 어댑터 (`mcp_server.py` · `embed.py` 대체).

use crate::applog::log_eprintln;
use crate::i18n::{embed_words, llm_words, t};
use crate::Settings;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;
#[cfg(target_os = "macos")]
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
#[cfg(target_os = "macos")]
use std::sync::MutexGuard;
use std::time::Instant;
use tractus_core::ask::{cite_label, ChatTurn};
use tractus_core::organize::{matching_ids, OrganizeError};
use tractus_core::store::{find_meeting_dir, read_transcript, seg_text, stamp};
use tractus_index::ask_search::{global_sources, search_sources};
use tractus_index::{Embedder, Hit, Index, SearchFilter};
use tractus_llm::embed::{resolve_upstage_embedder, UpstageEmbedder};
use tractus_llm::{resolve_env_layers, CancelToken, LlmClient};

/// macOS 프로세스 내 로컬 MLX 임베딩(`Qwen3-Embedding-0.6B-8bit`) 지연 캐시.
/// 첫 벡터 검색·색인 때만 가중치를 올리고, 설정 변경·모델 삭제 시 `clear()`로 즉시 해제한다.
#[cfg(target_os = "macos")]
pub struct LocalMlxCache {
    slot: Mutex<Option<(PathBuf, tractus_mlx::qwen3_embed::LazyMlxEmbedder)>>,
}

#[cfg(not(target_os = "macos"))]
pub struct LocalMlxCache;

impl LocalMlxCache {
    pub fn new() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self {
                slot: Mutex::new(None),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            Self
        }
    }

    pub fn clear(&self) {
        #[cfg(target_os = "macos")]
        {
            if let Ok(mut guard) = self.slot.lock() {
                *guard = None;
            }
            let _ = tractus_mlx::clear_cache();
        }
    }
}

impl Default for LocalMlxCache {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_os = "macos")]
struct LocalMlxGuardEmbedder<'a> {
    guard: MutexGuard<'a, Option<(PathBuf, tractus_mlx::qwen3_embed::LazyMlxEmbedder)>>,
}

#[cfg(target_os = "macos")]
impl Embedder for LocalMlxGuardEmbedder<'_> {
    fn model_id(&self) -> &str {
        tractus_llm::embed::LOCAL_EMBED_MODEL_ID
    }

    fn dim(&self) -> usize {
        tractus_mlx::qwen3_embed::DIM
    }

    fn embed(&mut self, texts: &[&str], is_query: bool) -> Result<Vec<Vec<f32>>, String> {
        let (_, inner) = self
            .guard
            .as_mut()
            .ok_or_else(|| "local MLX embedder missing".to_string())?;
        inner.embed(texts, is_query).map_err(|e| e.to_string())
    }
}

fn active_model_id(s: &Settings, env_fn: impl Fn(&str) -> Option<String>) -> Option<String> {
    if s.embedding_provider == "upstage" {
        return UpstageIndexEmbedder::from_settings(s, env_fn, None)
            .map(|e| e.model_id().to_string());
    }
    #[cfg(target_os = "macos")]
    if s.has_local_embedding_model() && tractus_mlx::is_available() {
        return Some(tractus_llm::embed::LOCAL_EMBED_MODEL_ID.to_string());
    }
    None
}

fn with_embedder<R>(
    s: &Settings,
    local_cache: &LocalMlxCache,
    cancel: Option<Arc<CancelToken>>,
    env_fn: impl Fn(&str) -> Option<String>,
    use_vector: bool,
    f: impl FnOnce(Option<&mut dyn Embedder>) -> R,
) -> R {
    if !use_vector {
        return f(None);
    }
    if s.embedding_provider == "upstage" {
        let mut emb = UpstageIndexEmbedder::from_settings(s, env_fn, cancel);
        return f(emb.as_mut().map(|e| e as &mut dyn Embedder));
    }
    #[cfg(target_os = "macos")]
    if s.has_local_embedding_model() && tractus_mlx::is_available() {
        let model_dir = s
            .models_dir_resolved()
            .join(tractus_llm::embed::LOCAL_EMBED_DIR);
        let mut guard = local_cache.slot.lock().unwrap();
        if guard.as_ref().is_none_or(|(d, _)| d != &model_dir) {
            *guard = Some((
                model_dir.clone(),
                tractus_mlx::qwen3_embed::LazyMlxEmbedder::new(model_dir),
            ));
        }
        let mut adapter = LocalMlxGuardEmbedder { guard };
        return f(Some(&mut adapter));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = local_cache;
    f(None)
}

/// `tractus-llm::embed::UpstageEmbedder`를 `tractus_index::Embedder` 트레잇으로 감싼 어댑터.
pub struct UpstageIndexEmbedder {
    inner: UpstageEmbedder,
    cancel: Option<Arc<CancelToken>>,
}

impl UpstageIndexEmbedder {
    pub fn from_settings(
        s: &Settings,
        env_fn: impl Fn(&str) -> Option<String>,
        cancel: Option<Arc<CancelToken>>,
    ) -> Option<Self> {
        if s.embedding_provider != "upstage" {
            return None;
        }
        let cwd = s.tractus_cwd();
        let home = s.home();
        let overrides = s.embed_key_env(&env_fn);
        let layer = resolve_env_layers(&overrides, &[cwd.as_path(), home.as_path()], env_fn);
        let ew = embed_words();
        let lw = llm_words();
        let cfg = match resolve_upstage_embedder(|k| layer.get(k).cloned(), &ew, &lw) {
            Ok(Some(c)) => c,
            Ok(None) => {
                log_eprintln!("Upstage 검색 비활성: UPSTAGE_API_KEY가 없습니다");
                return None;
            }
            Err(reason) => {
                log_eprintln!("Upstage 검색 비활성: {reason}");
                return None;
            }
        };
        let client = match LlmClient::new() {
            Ok(c) => c,
            Err(e) => {
                log_eprintln!("Upstage 검색 클라이언트 초기화 실패: {e}");
                return None;
            }
        };
        Some(Self {
            inner: UpstageEmbedder::new(client, cfg, ew),
            cancel,
        })
    }
}

impl Embedder for UpstageIndexEmbedder {
    fn model_id(&self) -> &str {
        self.inner.model_id()
    }

    fn dim(&self) -> usize {
        self.inner.dim()
    }

    fn embed(&mut self, texts: &[&str], is_query: bool) -> Result<Vec<Vec<f32>>, String> {
        self.inner
            .embed(texts, is_query, self.cancel.as_deref())
            .map_err(|e| e.message)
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
    local_cache: &LocalMlxCache,
    cooldown: &Mutex<Option<Instant>>,
    env_fn: impl Fn(&str) -> Option<String>,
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
            let model_id = active_model_id(s, env_fn);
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
            let res = with_embedder(s, local_cache, None, env_fn, true, |emb| {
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

/// 프로세스 내 질의용 색인 근거 검색 (`ask_start`의 Upstage · macOS 로컬 MLX 공통 경로).
#[allow(clippy::too_many_arguments)]
pub fn ask_indexed_sources(
    idx: &mut Index,
    s: &Settings,
    local_cache: &LocalMlxCache,
    cancel: &Arc<CancelToken>,
    query: &str,
    hist_turns: &[ChatTurn],
    filter: &SearchFilter<'_>,
    speaker_tmpl: &str,
    use_vector: bool,
) -> Vec<Value> {
    with_embedder(
        s,
        local_cache,
        Some(cancel.clone()),
        |k| std::env::var(k).ok(),
        use_vector,
        |emb| {
            if filter.meeting_id.is_some() {
                search_sources(idx, emb, query, hist_turns, filter, speaker_tmpl).unwrap_or_default()
            } else {
                global_sources(idx, emb, query, hist_turns, filter, None, speaker_tmpl)
                    .unwrap_or_default()
            }
        },
    )
}

/// `state.mcp.call_tool("search_meetings", ...)` 결과를 `tractus_index::Hit` 목록으로 복원한다.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn hits_from_mcp_result(val: &Value) -> Result<Vec<Hit>, String> {
    let sc = if let Some(s) = val.get("structuredContent").filter(|v| v.is_object()) {
        s.clone()
    } else if let Some(text) = val
        .get("content")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)
    {
        serde_json::from_str::<Value>(text).map_err(|e| e.to_string())?
    } else {
        return Err("invalid mcp search response".to_string());
    };
    let hits = sc
        .get("hits")
        .and_then(Value::as_array)
        .ok_or_else(|| "missing hits".to_string())?;
    Ok(hits
        .iter()
        .filter_map(|h| {
            let mid = h.get("meeting_id").and_then(Value::as_str)?.to_string();
            let title = h.get("title").and_then(Value::as_str).unwrap_or("").to_string();
            let date = h.get("date").and_then(Value::as_str).unwrap_or("").to_string();
            let matched: Vec<String> = h
                .get("matched")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let distance = h.get("vector_distance").and_then(Value::as_f64);
            let segs: Vec<Value> = h
                .get("segments")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            Some(Hit {
                meeting_id: mid,
                title,
                date,
                segments: segs,
                start: 0.0,
                end: 0.0,
                score: 0.0,
                matched,
                distance,
            })
        })
        .collect())
}

/// 색인 갱신 실행 (Upstage · macOS 로컬 MLX · 키워드 전용).
pub fn refresh_in_process(
    s: &Settings,
    local_cache: &LocalMlxCache,
    cancel: &CancelToken,
    env_fn: impl Fn(&str) -> Option<String>,
) -> Result<bool, String> {
    let home = s.home();
    let _ = std::fs::create_dir_all(&home);
    let mut idx = Index::open(&home).map_err(|e| e.to_string())?;
    let (_rep, interrupted) = with_embedder(s, local_cache, None, env_fn, true, |emb| {
        idx.sync_cancellable(emb, || cancel.is_cancelled())
    })
    .map_err(|e| e.to_string())?;
    Ok(!interrupted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm_key;
    use tractus_llm::embed::UPSTAGE_DIM;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

    fn spawn_embed_server(status: u16) -> (String, Arc<AtomicBool>) {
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
                let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let resp_body = if status == 200 {
                    let n = req["input"].as_array().map_or(1, Vec::len);
                    let mut emb = vec![0.0_f64; UPSTAGE_DIM];
                    emb[0] = 1.0;
                    let data: Vec<Value> = (0..n)
                        .map(|i| json!({"object": "embedding", "index": i, "embedding": emb}))
                        .collect();
                    json!({"object": "list", "data": data}).to_string()
                } else {
                    json!({"error": {"message": "fail"}}).to_string()
                };
                let head = format!(
                    "HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    resp_body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(resp_body.as_bytes());
            }
        });
        (format!("http://{addr}/v1"), stop)
    }

    #[test]
    fn in_process_status_search_and_upstage_vectors_work() {
        let root = tmp_dir("mcp_inproc");
        let cfg_dir = root.join("cfg");
        let home = root.join("home");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        seed_note(&home, "01A", "2026-12-04_A_01A", "Kubernetes 배포와 예산 논의");

        let mut s = Settings {
            home: home.to_string_lossy().into_owned(),
            config_dir: Some(cfg_dir.clone()),
            ..Settings::default()
        };
        let cache = LocalMlxCache::new();
        let cooldown = Mutex::new(None);
        let st = in_process_mcp_call(&s, &cache, &cooldown, |_| None, "status", json!({})).unwrap();
        assert_eq!(st["structuredContent"]["meetings"], 1);
        assert_eq!(st["structuredContent"]["vector_search"], false);

        let res = in_process_mcp_call(
            &s,
            &cache,
            &cooldown,
            |_| None,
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

        // Upstage 임베딩 동기화 + 벡터 검색
        let (url, stop) = spawn_embed_server(200);
        llm_key::save(&cfg_dir, "upstage", "test-upstage-key").unwrap();
        s.embedding_provider = "upstage".into();
        s.llm_profiles.insert(
            "upstage".into(),
            llm_key::Profile {
                base_url: url,
                model: String::new(),
            },
        );
        let tok = CancelToken::new();
        assert!(refresh_in_process(&s, &cache, &tok, |_| None).unwrap());
        let st2 = in_process_mcp_call(&s, &cache, &cooldown, |_| None, "status", json!({})).unwrap();
        assert_eq!(st2["structuredContent"]["vector_search"], true);
        assert_eq!(st2["structuredContent"]["vectors"], 1);

        let res2 = in_process_mcp_call(
            &s,
            &cache,
            &cooldown,
            |_| None,
            "search_meetings",
            json!({"query": "관련 질의"}),
        )
        .unwrap();
        assert_eq!(res2["structuredContent"]["vector_used"], true);
        cache.clear();
        stop.store(true, Ordering::Relaxed);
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
        let cache = LocalMlxCache::new();
        let tok = CancelToken::new();
        tok.cancel();
        assert!(!refresh_in_process(&s, &cache, &tok, |_| None).unwrap());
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
