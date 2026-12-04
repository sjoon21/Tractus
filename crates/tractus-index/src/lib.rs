//! SQLite FTS5(한국어 음절 bigram) + `sqlite-vec` 로컬 검색 색인 (`src/tractus/index.py` 1:1 호환).

use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{Duration, Instant};
#[cfg(any(test, not(unix)))]
use std::time::UNIX_EPOCH;

pub mod ask_search;
use tractus_core::index_text::{
    content_sha, fuse, make_chunks, relaxed_query, to_fts_query, to_index_text,
    validate_transcript, IndexChunk, EMBED_COMMIT_ROWS, POOL, SCHEMA_VERSION, TOKENIZER_VERSION,
    VECTOR_WEIGHT,
};
use tractus_core::store::{is_sample, memo_segments, read_transcript};

#[derive(Debug)]
pub enum IndexError {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
    Data(String),
}

impl fmt::Display for IndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(e) => write!(f, "SQLite 오류: {e}"),
            Self::Io(e) => write!(f, "I/O 오류: {e}"),
            Self::Json(e) => write!(f, "JSON 오류: {e}"),
            Self::Data(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for IndexError {}

impl From<rusqlite::Error> for IndexError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Sqlite(err)
    }
}

impl From<std::io::Error> for IndexError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<serde_json::Error> for IndexError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

pub trait Embedder {
    fn model_id(&self) -> &str;
    fn dim(&self) -> usize;
    fn embed(&mut self, texts: &[&str], is_query: bool) -> Result<Vec<Vec<f32>>, String>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncReport {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub unchanged: usize,
    pub embedded: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub meeting_id: String,
    pub title: String,
    pub date: String,
    pub segments: Vec<Value>,
    pub start: f64,
    pub end: f64,
    pub score: f64,
    pub matched: Vec<String>,
    pub distance: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResult {
    pub query: String,
    pub hits: Vec<Hit>,
    pub vector_used: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexStats {
    pub meetings: usize,
    pub chunks: usize,
    pub vectors: usize,
    pub pending: usize,
    pub embedding_model: Option<String>,
    pub index_path: String,
}

#[derive(Debug, Clone, Default)]
pub struct SearchFilter<'a> {
    pub date_from: Option<&'a str>,
    pub date_to: Option<&'a str>,
    pub meeting_id: Option<&'a str>,
    pub meeting_ids: Option<&'a HashSet<String>>,
}

static VEC_EXT_INIT: Once = Once::new();

fn register_sqlite_vec() {
    VEC_EXT_INIT.call_once(|| unsafe {
        #[allow(clippy::missing_transmute_annotations)]
        rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute(
            sqlite_vec::sqlite3_vec_init as *const (),
        )));
    });
}

fn stat_sig(path: &Path) -> std::io::Result<String> {
    let meta = fs::metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let ns = (meta.mtime() as i128) * 1_000_000_000 + (meta.mtime_nsec() as i128);
        Ok(format!("{ns}:{}", meta.size()))
    }
    #[cfg(not(unix))]
    {
        let ns = meta
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Ok(format!("{ns}:{}", meta.len()))
    }
}

fn vec_to_blob(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for &x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}

fn round_n(v: f64, places: i32) -> f64 {
    let scale = 10_f64.powi(places);
    (v * scale).round_ties_even() / scale
}

pub const VECTOR_RETRY_S: u64 = 60;

pub struct Index {
    meetings_dir: PathBuf,
    path: PathBuf,
    db: Connection,
    vector_off_until: Option<Instant>,
}

impl Index {
    pub fn open(home: &Path) -> Result<Self, IndexError> {
        register_sqlite_vec();
        let meetings_dir = home.join("meetings");
        let path = home.join(".tractus").join("index.sqlite");
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let db = Connection::open(&path)?;
        db.busy_timeout(Duration::from_secs(30))?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")?;

        let mut idx = Self {
            meetings_dir,
            path,
            db,
            vector_off_until: None,
        };
        idx.ensure_schema()?;
        Ok(idx)
    }

    pub fn home(&self) -> &Path {
        self.meetings_dir.parent().unwrap_or(&self.meetings_dir)
    }

    pub fn vector_off_until(&self) -> Option<Instant> {
        self.vector_off_until
    }

    pub fn set_vector_off_until(&mut self, until: Option<Instant>) {
        self.vector_off_until = until;
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn has_table(&self, name: &str) -> Result<bool, IndexError> {
        let found: Option<i64> = self
            .db
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE name=?",
                [name],
                |row| row.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    fn meta(&self, key: &str) -> Result<Option<String>, IndexError> {
        if !self.has_table("meta")? {
            return Ok(None);
        }
        let val: Option<String> = self
            .db
            .query_row("SELECT value FROM meta WHERE key=?", [key], |row| row.get(0))
            .optional()?;
        Ok(val)
    }

    fn set_meta(&self, key: &str, value: &str) -> Result<(), IndexError> {
        self.db.execute(
            "INSERT INTO meta(key, value) VALUES(?, ?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    fn ensure_schema(&mut self) -> Result<(), IndexError> {
        if self.has_table("meta")?
            && self.meta("schema_version")?.as_deref() != Some(SCHEMA_VERSION)
        {
            self.drop_all()?;
        }
        self.db.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS meetings(
              meeting_id TEXT PRIMARY KEY, dir TEXT NOT NULL, title TEXT NOT NULL, date TEXT NOT NULL,
              sig TEXT NOT NULL, sha TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS chunks(
              chunk_id INTEGER PRIMARY KEY,
              meeting_id TEXT NOT NULL REFERENCES meetings(meeting_id) ON DELETE CASCADE,
              ord INTEGER NOT NULL, start REAL NOT NULL, "end" REAL NOT NULL,
              segments TEXT NOT NULL, text TEXT NOT NULL);
            CREATE INDEX IF NOT EXISTS chunks_meeting ON chunks(meeting_id);
            CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(body, tokenize='unicode61 remove_diacritics 2', content='', contentless_delete=1);
            "#,
        )?;
        if self.meta("schema_version")?.is_none() {
            self.set_meta("schema_version", SCHEMA_VERSION)?;
        }
        if self.meta("tokenizer_version")?.as_deref() != Some(TOKENIZER_VERSION) {
            self.rebuild_fts()?;
        }
        Ok(())
    }

    fn drop_all(&self) -> Result<(), IndexError> {
        self.db.execute_batch(
            "BEGIN IMMEDIATE;
             DROP TABLE IF EXISTS chunks_vec;
             DROP TABLE IF EXISTS chunks_fts;
             DROP TABLE IF EXISTS chunks;
             DROP TABLE IF EXISTS meetings;
             DROP TABLE IF EXISTS meta;
             COMMIT;",
        )?;
        Ok(())
    }

    fn rebuild_fts(&self) -> Result<(), IndexError> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let res = (|| -> Result<(), IndexError> {
            self.db
                .execute("INSERT INTO chunks_fts(chunks_fts) VALUES('delete-all')", [])?;
            let mut stmt = self.db.prepare("SELECT chunk_id, text FROM chunks")?;
            let rows: Vec<(i64, String)> = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            for (cid, text) in rows {
                self.db.execute(
                    "INSERT INTO chunks_fts(rowid, body) VALUES(?, ?)",
                    params![cid, to_index_text(&text)],
                )?;
            }
            self.set_meta("tokenizer_version", TOKENIZER_VERSION)?;
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.db.execute_batch("COMMIT")?;
                Ok(())
            }
            Err(e) => {
                let _ = self.db.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    pub fn rebuild(&mut self, embedder: Option<&mut dyn Embedder>) -> Result<SyncReport, IndexError> {
        self.drop_all()?;
        self.ensure_schema()?;
        self.sync(embedder)
    }

    fn vectors_current(&self, model_id: Option<&str>) -> Result<bool, IndexError> {
        let Some(mid) = model_id else {
            return Ok(false);
        };
        if !self.has_table("chunks_vec")? {
            return Ok(false);
        }
        Ok(self.meta("embedding_model")?.as_deref() == Some(mid))
    }

    fn ensure_vectors(
        &self,
        embedder: &mut dyn Embedder,
        report: &mut SyncReport,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<bool, IndexError> {
        let model_id = embedder.model_id().to_string();
        let dim = embedder.dim();
        if !self.vectors_current(Some(&model_id))? {
            self.db.execute_batch("BEGIN IMMEDIATE")?;
            let res = (|| -> Result<(), IndexError> {
                self.db.execute("DROP TABLE IF EXISTS chunks_vec", [])?;
                let create_sql = format!(
                    "CREATE VIRTUAL TABLE chunks_vec USING vec0(chunk_id INTEGER PRIMARY KEY, embedding float[{dim}] distance_metric=cosine, meeting_id text, meeting_date text)"
                );
                self.db.execute(&create_sql, [])?;
                self.set_meta("embedding_model", &model_id)?;
                self.set_meta("embedding_dim", &dim.to_string())?;
                Ok(())
            })();
            match res {
                Ok(()) => self.db.execute_batch("COMMIT")?,
                Err(e) => {
                    let _ = self.db.execute_batch("ROLLBACK");
                    return Err(e);
                }
            }
        }

        let rows: Vec<(i64, String, String, String)> = {
            let mut stmt = self.db.prepare(
                "SELECT c.chunk_id, c.text, c.meeting_id, m.date FROM chunks c JOIN meetings m USING(meeting_id) WHERE c.chunk_id NOT IN (SELECT chunk_id FROM chunks_vec)",
            )?;
            let mapped = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            mapped
        };
        if rows.is_empty() {
            return Ok(false);
        }

        for part in rows.chunks(EMBED_COMMIT_ROWS) {
            if cancelled() {
                return Ok(true);
            }
            let texts: Vec<&str> = part.iter().map(|r| r.1.as_str()).collect();
            let vectors = match embedder.embed(&texts, false) {
                Ok(vs) => vs,
                Err(e) => {
                    report
                        .errors
                        .push(format!("임베딩 실패 (키워드 색인만 함): {e}"));
                    return Ok(false);
                }
            };
            self.db.execute_batch("BEGIN IMMEDIATE")?;
            let mut stored = 0usize;
            let res = (|| -> Result<(), IndexError> {
                for ((cid, text, mid, date), vec) in part.iter().zip(vectors.iter()) {
                    let still_same: Option<i64> = self
                        .db
                        .query_row(
                            "SELECT 1 FROM chunks WHERE chunk_id=? AND text=? AND meeting_id=?",
                            params![cid, text, mid],
                            |row| row.get(0),
                        )
                        .optional()?;
                    if still_same.is_none() {
                        continue;
                    }
                    self.db.execute(
                        "INSERT INTO chunks_vec(chunk_id, embedding, meeting_id, meeting_date) VALUES(?, ?, ?, ?)",
                        params![cid, vec_to_blob(vec), mid, date],
                    )?;
                    stored += 1;
                }
                Ok(())
            })();
            match res {
                Ok(()) => {
                    self.db.execute_batch("COMMIT")?;
                    report.embedded += stored;
                }
                Err(e) => {
                    let _ = self.db.execute_batch("ROLLBACK");
                    return Err(e);
                }
            }
        }
        Ok(false)
    }

    pub fn sync_keywords(&mut self) -> Result<SyncReport, IndexError> {
        self.sync(None)
    }

    pub fn sync(&mut self, embedder: Option<&mut dyn Embedder>) -> Result<SyncReport, IndexError> {
        self.sync_cancellable(embedder, || false).map(|(r, _)| r)
    }

    /// 파일과 색인을 맞추되, 취소 신호가 오면 현재 단위까지만 저장하고 `(report, true)`를 돌려준다.
    pub fn sync_cancellable(
        &mut self,
        embedder: Option<&mut dyn Embedder>,
        cancelled: impl Fn() -> bool,
    ) -> Result<(SyncReport, bool), IndexError> {
        let mut report = SyncReport::default();

        let mut known: HashMap<String, (String, String, String)> = HashMap::new();
        let mut by_dir: HashMap<String, (String, String)> = HashMap::new();
        {
            let mut stmt = self
                .db
                .prepare("SELECT meeting_id, dir, sig, sha FROM meetings")?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            for row in rows {
                let (mid, dir, sig, sha) = row?;
                by_dir.insert(dir.clone(), (mid.clone(), sig.clone()));
                known.insert(mid, (dir, sig, sha));
            }
        }

        let mut transcript_paths: Vec<PathBuf> = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.meetings_dir) {
            for ent in entries.flatten() {
                let d = ent.path();
                let tp = d.join("transcript.json");
                if tp.is_file() {
                    transcript_paths.push(tp);
                }
            }
        }
        transcript_paths.sort();

        let mut seen: HashSet<String> = HashSet::new();
        for tpath in transcript_paths {
            if cancelled() {
                return Ok((report, true));
            }
            let d = tpath.parent().unwrap();
            let dir_name = d
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string();
            let dir_str = d.to_string_lossy().to_string();
            let step: Result<(), String> = (|| {
                let sig = stat_sig(&tpath).map_err(|e| e.to_string())?;
                if let Some((k_mid, k_sig)) = by_dir.get(&dir_str) {
                    if k_sig == &sig && !seen.contains(k_mid) {
                        seen.insert(k_mid.clone());
                        report.unchanged += 1;
                        return Ok(());
                    }
                }
                let tr = read_transcript(d).map_err(|e| e.to_string())?;
                if is_sample(&tr) {
                    return Ok(());
                }
                let mid = validate_transcript(&tr)?;
                if !seen.insert(mid.clone()) {
                    return Err(format!("meeting_id {mid}가 다른 폴더와 겹칩니다"));
                }
                let sha = content_sha(&tpath).map_err(|e| e.to_string())?;
                if let Some(old) = known.get(&mid) {
                    if old.2 == sha {
                        self.db
                            .execute(
                                "UPDATE meetings SET sig=?, dir=? WHERE meeting_id=?",
                                params![sig, dir_str, mid],
                            )
                            .map_err(|e| e.to_string())?;
                        report.unchanged += 1;
                        return Ok(());
                    }
                }
                self.replace_meeting(d, &tr, &sig, &sha)
                    .map_err(|e| e.to_string())?;
                if known.contains_key(&mid) {
                    report.updated += 1;
                } else {
                    report.added += 1;
                }
                Ok(())
            })();
            if let Err(err) = step {
                report.errors.push(format!("{dir_name}: {err}"));
            }
        }

        for mid in known.keys() {
            if cancelled() {
                return Ok((report, true));
            }
            if !seen.contains(mid) {
                self.db.execute_batch("BEGIN IMMEDIATE")?;
                let res = self.delete_meeting(mid);
                match res {
                    Ok(()) => {
                        self.db.execute_batch("COMMIT")?;
                        report.removed += 1;
                    }
                    Err(e) => {
                        let _ = self.db.execute_batch("ROLLBACK");
                        return Err(e);
                    }
                }
            }
        }

        if let Some(emb) = embedder {
            if self.ensure_vectors(emb, &mut report, &cancelled)? {
                return Ok((report, true));
            }
        }

        Ok((report, false))
    }

    fn delete_meeting(&self, mid: &str) -> Result<(), IndexError> {
        let has_vec = self.has_table("chunks_vec")?;
        let cids: Vec<i64> = {
            let mut stmt = self
                .db
                .prepare("SELECT chunk_id FROM chunks WHERE meeting_id=?")?;
            let rows = stmt
                .query_map([mid], |r| r.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };
        for cid in cids {
            self.db
                .execute("DELETE FROM chunks_fts WHERE rowid=?", [cid])?;
            if has_vec {
                self.db
                    .execute("DELETE FROM chunks_vec WHERE chunk_id=?", [cid])?;
            }
        }
        self.db
            .execute("DELETE FROM meetings WHERE meeting_id=?", [mid])?;
        Ok(())
    }

    fn replace_meeting(
        &self,
        dir: &Path,
        t: &Value,
        sig: &str,
        sha: &str,
    ) -> Result<(), IndexError> {
        let segs = t
            .get("segments")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let speakers = t.get("speakers");
        let mut chunks: Vec<IndexChunk> = make_chunks(segs, speakers);
        let memo_segs = memo_segments(t);
        chunks.extend(make_chunks(&memo_segs, None));

        let mid = t
            .get("meeting_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let title = t
            .get("title")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                dir.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
            });
        let date: String = t
            .get("created_at")
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .take(10)
            .collect();
        let dir_str = dir.to_string_lossy().to_string();
        let has_vec = self.has_table("chunks_vec")?;

        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let res = (|| -> Result<(), IndexError> {
            let mut old_vec: HashMap<String, Vec<u8>> = HashMap::new();
            if has_vec {
                let mut stmt = self.db.prepare(
                    "SELECT c.text, v.embedding FROM chunks c JOIN chunks_vec v ON v.chunk_id = c.chunk_id WHERE c.meeting_id=?",
                )?;
                let rows = stmt.query_map([mid], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
                })?;
                for row in rows {
                    let (txt, blob) = row?;
                    old_vec.insert(txt, blob);
                }
            }
            self.delete_meeting(mid)?;
            self.db.execute(
                "INSERT INTO meetings(meeting_id, dir, title, date, sig, sha) VALUES(?, ?, ?, ?, ?, ?)",
                params![mid, dir_str, title, date, sig, sha],
            )?;
            for (ord, c) in chunks.iter().enumerate() {
                let segs_json = serde_json::to_string(&c.segments)?;
                self.db.execute(
                    r#"INSERT INTO chunks(meeting_id, ord, start, "end", segments, text) VALUES(?, ?, ?, ?, ?, ?)"#,
                    params![mid, ord as i64, c.start, c.end, segs_json, c.text],
                )?;
                let cid = self.db.last_insert_rowid();
                self.db.execute(
                    "INSERT INTO chunks_fts(rowid, body) VALUES(?, ?)",
                    params![cid, to_index_text(&c.text)],
                )?;
                if let Some(blob) = old_vec.get(&c.text) {
                    self.db.execute(
                        "INSERT INTO chunks_vec(chunk_id, embedding, meeting_id, meeting_date) VALUES(?, ?, ?, ?)",
                        params![cid, blob, mid, date],
                    )?;
                }
            }
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.db.execute_batch("COMMIT")?;
                Ok(())
            }
            Err(e) => {
                let _ = self.db.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    fn build_filters(
        filter: &SearchFilter<'_>,
        date_col: &str,
        mid_col: &str,
    ) -> Result<(String, Vec<SqlValue>), IndexError> {
        let mut sql = String::new();
        let mut args: Vec<SqlValue> = Vec::new();
        if let Some(df) = filter.date_from {
            sql.push_str(&format!(" AND {date_col} >= ?"));
            args.push(SqlValue::Text(df.to_string()));
        }
        if let Some(dt) = filter.date_to {
            sql.push_str(&format!(" AND {date_col} <= ?"));
            args.push(SqlValue::Text(dt.to_string()));
        }
        if let Some(mid) = filter.meeting_id {
            sql.push_str(&format!(" AND {mid_col} = ?"));
            args.push(SqlValue::Text(mid.to_string()));
        }
        if let Some(mids) = filter.meeting_ids {
            let mut sorted: Vec<&str> = mids.iter().map(String::as_str).collect();
            sorted.sort_unstable();
            let json_arr = serde_json::to_string(&sorted)?;
            sql.push_str(&format!(
                " AND {mid_col} IN (SELECT value FROM json_each(?))"
            ));
            args.push(SqlValue::Text(json_arr));
        }
        Ok((sql, args))
    }

    fn keyword(
        &self,
        query: &str,
        filter: &SearchFilter<'_>,
    ) -> Result<(Vec<i64>, HashSet<i64>), IndexError> {
        let strict_q = to_fts_query(query, "AND");
        if strict_q.is_empty() {
            return Ok((Vec::new(), HashSet::new()));
        }
        let (cond, cargs) = Self::build_filters(filter, "m.date", "c.meeting_id")?;
        let sql = format!(
            "SELECT f.rowid FROM chunks_fts f JOIN chunks c ON c.chunk_id = f.rowid JOIN meetings m ON m.meeting_id = c.meeting_id WHERE chunks_fts MATCH ?{cond} ORDER BY bm25(chunks_fts) LIMIT ?"
        );

        let mut p_strict: Vec<SqlValue> = Vec::with_capacity(cargs.len() + 2);
        p_strict.push(SqlValue::Text(strict_q.clone()));
        p_strict.extend(cargs.iter().cloned());
        p_strict.push(SqlValue::Integer(POOL as i64));

        let mut stmt = self.db.prepare(&sql)?;
        let mut ids: Vec<i64> = stmt
            .query_map(params_from_iter(p_strict.iter()), |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let strict_ids: HashSet<i64> = ids.iter().copied().collect();

        if ids.len() < POOL {
            let relaxed = relaxed_query(query);
            if !relaxed.is_empty() && relaxed != strict_q {
                let mut p_rel: Vec<SqlValue> = Vec::with_capacity(cargs.len() + 2);
                p_rel.push(SqlValue::Text(relaxed));
                p_rel.extend(cargs);
                p_rel.push(SqlValue::Integer(POOL as i64));
                let extra: Vec<i64> = stmt
                    .query_map(params_from_iter(p_rel.iter()), |r| r.get(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                for cid in extra {
                    if !strict_ids.contains(&cid) {
                        ids.push(cid);
                        if ids.len() >= POOL {
                            break;
                        }
                    }
                }
            }
        }
        Ok((ids, strict_ids))
    }

    fn vector_knn(
        &self,
        query_vec: &[f32],
        filter: &SearchFilter<'_>,
    ) -> Result<Vec<(i64, f64)>, IndexError> {
        let vec_filter = SearchFilter {
            date_from: filter.date_from,
            date_to: filter.date_to,
            meeting_id: filter.meeting_id,
            meeting_ids: None,
        };
        let (cond, cargs) = Self::build_filters(&vec_filter, "meeting_date", "meeting_id")?;
        let sql = format!(
            "SELECT chunk_id, distance FROM chunks_vec WHERE embedding MATCH ? AND k = ?{cond} ORDER BY distance"
        );
        let mut p: Vec<SqlValue> = Vec::with_capacity(cargs.len() + 2);
        p.push(SqlValue::Blob(vec_to_blob(query_vec)));
        p.push(SqlValue::Integer(POOL as i64));
        p.extend(cargs);

        let mut stmt = self.db.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(p.iter()), |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn search(
        &self,
        query: &str,
        limit: usize,
        filter: &SearchFilter<'_>,
        query_vec: Option<(&str, &[f32])>,
    ) -> Result<SearchResult, IndexError> {
        if let Some(mids) = filter.meeting_ids {
            if mids.is_empty() {
                return Ok(SearchResult {
                    query: query.to_string(),
                    hits: Vec::new(),
                    vector_used: false,
                });
            }
        }
        let (kw, strict) = self.keyword(query, filter)?;
        let vec_opt = match query_vec {
            Some((model_id, qv))
                if !query.trim().is_empty() && self.vectors_current(Some(model_id))? =>
            {
                let mut rows = self.vector_knn(qv, filter)?;
                if let Some(mids) = filter.meeting_ids {
                    let mut sorted: Vec<&str> = mids.iter().map(String::as_str).collect();
                    sorted.sort_unstable();
                    let json_arr = serde_json::to_string(&sorted)?;
                    let mut stmt = self.db.prepare(
                        "SELECT chunk_id FROM chunks WHERE meeting_id IN (SELECT value FROM json_each(?))",
                    )?;
                    let allowed: HashSet<i64> = stmt
                        .query_map([json_arr], |r| r.get(0))?
                        .collect::<Result<HashSet<_>, _>>()?;
                    rows.retain(|(cid, _)| allowed.contains(cid));
                }
                Some(rows)
            }
            _ => None,
        };

        let vec_map: HashMap<i64, f64> = vec_opt
            .as_ref()
            .map(|rows| rows.iter().copied().collect())
            .unwrap_or_default();
        let (order, score_map) = fuse(&kw, &strict, vec_opt.as_deref(), VECTOR_WEIGHT);
        let kw_set: HashSet<i64> = kw.into_iter().collect();

        let mut hits = Vec::new();
        for cid in order.into_iter().take(limit) {
            let row: Option<(String, String, String, String, f64, f64)> = self
                .db
                .query_row(
                    r#"SELECT c.meeting_id, m.title, m.date, c.segments, c.start, c."end" FROM chunks c JOIN meetings m USING(meeting_id) WHERE c.chunk_id=?"#,
                    [cid],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .optional()?;
            let Some((meeting_id, title, date, segs_str, start, end)) = row else {
                continue;
            };
            let segments: Vec<Value> = serde_json::from_str(&segs_str)?;
            let mut matched = Vec::new();
            if strict.contains(&cid) {
                matched.push("keyword".to_string());
            } else if kw_set.contains(&cid) {
                matched.push("partial".to_string());
            }
            let dist = vec_map.get(&cid).map(|&d| {
                matched.push("vector".to_string());
                round_n(d, 4)
            });
            hits.push(Hit {
                meeting_id,
                title,
                date,
                segments,
                start,
                end,
                score: round_n(score_map[&cid], 5),
                matched,
                distance: dist,
            });
        }

        Ok(SearchResult {
            query: query.to_string(),
            hits,
            vector_used: vec_opt.is_some(),
        })
    }

    /// 질의 임베딩을 시도하고 실패 시 60초 동안 키워드 검색으로 폴백한다 (`Index._vector` 1:1).
    pub fn search_with_embedder<'e>(
        &mut self,
        query: &str,
        limit: usize,
        filter: &SearchFilter<'_>,
        embedder: Option<&mut (dyn Embedder + 'e)>,
    ) -> Result<SearchResult, IndexError> {
        let mut owned_vec: Option<Vec<f32>> = None;
        let mut model_id_str: Option<String> = None;
        if let Some(emb) = embedder {
            let cooldown_active = self
                .vector_off_until
                .is_some_and(|until| Instant::now() < until);
            if !cooldown_active
                && !query.trim().is_empty()
                && self.vectors_current(Some(emb.model_id()))?
            {
                match emb.embed(&[query], true) {
                    Ok(mut vecs) if !vecs.is_empty() => {
                        model_id_str = Some(emb.model_id().to_string());
                        owned_vec = Some(vecs.swap_remove(0));
                    }
                    _ => {
                        self.vector_off_until =
                            Some(Instant::now() + Duration::from_secs(VECTOR_RETRY_S));
                    }
                }
            }
        }
        let qv = match (&model_id_str, &owned_vec) {
            (Some(mid), Some(v)) => Some((mid.as_str(), v.as_slice())),
            _ => None,
        };
        self.search(query, limit, filter, qv)
    }

    pub fn meeting_ids(
        &self,
        date_from: Option<&str>,
        date_to: Option<&str>,
    ) -> Result<Vec<String>, IndexError> {
        let filter = SearchFilter {
            date_from,
            date_to,
            meeting_id: None,
            meeting_ids: None,
        };
        let (cond, args) = Self::build_filters(&filter, "date", "meeting_id")?;
        let sql = format!(
            "SELECT meeting_id FROM meetings WHERE 1=1{cond} ORDER BY date DESC, meeting_id DESC"
        );
        let mut stmt = self.db.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(args.iter()), |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn meeting_dir(&self, meeting_id: &str) -> Result<Option<PathBuf>, IndexError> {
        let val: Option<String> = self
            .db
            .query_row(
                "SELECT dir FROM meetings WHERE meeting_id=?",
                [meeting_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(val.map(PathBuf::from))
    }

    pub fn stats(&self, model_id: Option<&str>) -> Result<IndexStats, IndexError> {
        let one_count = |sql: &str| -> Result<usize, IndexError> {
            let n: i64 = self.db.query_row(sql, [], |r| r.get(0))?;
            Ok(n.max(0) as usize)
        };
        let meetings = one_count("SELECT count(*) FROM meetings")?;
        let chunks = one_count("SELECT count(*) FROM chunks")?;
        let has_vec = self.has_table("chunks_vec")?;
        let vectors = if has_vec {
            one_count("SELECT count(*) FROM chunks_vec")?
        } else {
            0
        };
        let stale = model_id.is_some() && has_vec && !self.vectors_current(model_id)?;
        let pending = if stale || !has_vec {
            chunks
        } else {
            one_count("SELECT count(*) FROM chunks WHERE chunk_id NOT IN (SELECT chunk_id FROM chunks_vec)")?
        };
        Ok(IndexStats {
            meetings,
            chunks,
            vectors,
            pending,
            embedding_model: self.meta("embedding_model")?,
            index_path: self.path.to_string_lossy().to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;
    use tractus_core::store::{apply_speaker_edit, edit_transcript, DocWords, SpeakerEdit};

    struct FakeEmbedder;

    impl Embedder for FakeEmbedder {
        fn model_id(&self) -> &str {
            "fake-embed-v1"
        }

        fn dim(&self) -> usize {
            4
        }

        fn embed(&mut self, texts: &[&str], _is_query: bool) -> Result<Vec<Vec<f32>>, String> {
            Ok(texts
                .iter()
                .map(|t| {
                    if t.contains("예산") {
                        vec![1.0, 0.0, 0.0, 0.0]
                    } else {
                        vec![0.0, 1.0, 0.0, 0.0]
                    }
                })
                .collect())
        }
    }

    fn temp_home(tag: &str) -> PathBuf {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("tractus_index_test_{tag}_{uniq}"))
    }

    #[test]
    fn sync_search_and_preserves_vectors_when_speaker_is_renamed() {
        let home = temp_home("vec_keep");
        let m1 = home.join("meetings").join("2026-12-04_예산_01M1");
        let m2 = home.join("meetings").join("2026-12-04_샘플_01M2");
        fs::create_dir_all(&m1).unwrap();
        fs::create_dir_all(&m2).unwrap();

        let tr1 = serde_json::json!({
            "schema_version": 2,
            "meeting_id": "01M1",
            "title": "예산 회의",
            "created_at": "2026-12-04T10:00:00+09:00",
            "audio": { "file": "audio.ogg", "duration_sec": 30.0, "source": "mic", "sha256": "abc" },
            "speakers": { "S1": { "name": null } },
            "segments": [
                { "id": "s0001", "start": 0.0, "end": 5.0, "text": "다음 분기 예산과 인건비를 확인합니다.", "speaker": "S1", "corrected_text": null, "words": null }
            ]
        });
        let sample_tr = serde_json::json!({
            "schema_version": 2,
            "sample": true,
            "meeting_id": "01M2",
            "title": "예시 노트",
            "created_at": "2026-12-04T11:00:00+09:00",
            "audio": { "file": null, "duration_sec": 0, "source": "sample", "sha256": "sample" },
            "speakers": {},
            "segments": [
                { "id": "s0001", "start": 0.0, "end": 1.0, "text": "예산 예시 문장", "speaker": null, "corrected_text": null, "words": null }
            ]
        });
        fs::write(m1.join("transcript.json"), serde_json::to_string_pretty(&tr1).unwrap()).unwrap();
        fs::write(m2.join("transcript.json"), serde_json::to_string_pretty(&sample_tr).unwrap()).unwrap();

        let mut idx = Index::open(&home).unwrap();
        let mut emb = FakeEmbedder;
        let rep = idx.sync(Some(&mut emb)).unwrap();
        assert_eq!(rep.added, 1);
        assert_eq!(rep.embedded, 1);
        let st = idx.stats(Some("fake-embed-v1")).unwrap();
        assert_eq!(st.meetings, 1);
        assert_eq!(st.chunks, 1);
        assert_eq!(st.vectors, 1);
        assert_eq!(st.pending, 0);

        let res = idx
            .search(
                "인건비는",
                10,
                &SearchFilter::default(),
                Some(("fake-embed-v1", &[1.0, 0.0, 0.0, 0.0])),
            )
            .unwrap();
        assert_eq!(res.hits.len(), 1);
        assert!(res.vector_used);

        // 화자 이름 변경 후 키워드 동기화 시 청크 본문이 같으면 기존 벡터를 보존한다
        let words = DocWords::korean();
        edit_transcript(&m1, &words, |v| {
            let next = apply_speaker_edit(&v, SpeakerEdit::Rename { label: "S1", name: "홍길동" })?;
            Ok((next, ()))
        })
        .unwrap();

        let rep2 = idx.sync_keywords().unwrap();
        assert_eq!(rep2.updated, 1);
        let st2 = idx.stats(Some("fake-embed-v1")).unwrap();
        assert_eq!(st2.vectors, 1);
        assert_eq!(st2.pending, 0);

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn deleted_meeting_is_removed_from_fts_and_vec() {
        let home = temp_home("del_clean");
        let m1 = home.join("meetings").join("2026-12-04_A_01A");
        fs::create_dir_all(&m1).unwrap();
        let tr = serde_json::json!({
            "schema_version": 2,
            "meeting_id": "01A",
            "title": "A",
            "created_at": "2026-12-04T10:00:00+09:00",
            "audio": { "file": "audio.ogg", "duration_sec": 10.0, "source": "mic", "sha256": "x" },
            "speakers": {},
            "segments": [
                { "id": "s0001", "start": 0.0, "end": 2.0, "text": "쿠버네티스 배포 점검", "speaker": null, "corrected_text": null, "words": null }
            ]
        });
        fs::write(m1.join("transcript.json"), serde_json::to_string(&tr).unwrap()).unwrap();

        let mut idx = Index::open(&home).unwrap();
        let mut emb = FakeEmbedder;
        assert_eq!(idx.sync(Some(&mut emb)).unwrap().added, 1);
        fs::remove_dir_all(&m1).unwrap();

        let rep = idx.sync_keywords().unwrap();
        assert_eq!(rep.removed, 1);
        let st = idx.stats(Some("fake-embed-v1")).unwrap();
        assert_eq!(st.meetings, 0);
        assert_eq!(st.chunks, 0);
        assert_eq!(st.vectors, 0);

        let search = idx.search("쿠버네티스", 10, &SearchFilter::default(), None).unwrap();
        assert!(search.hits.is_empty());

        let _ = fs::remove_dir_all(&home);
    }

    struct FailingEmbedder;
    impl Embedder for FailingEmbedder {
        fn model_id(&self) -> &str {
            "fake-embed-v1"
        }
        fn dim(&self) -> usize {
            4
        }
        fn embed(&mut self, _texts: &[&str], _is_query: bool) -> Result<Vec<Vec<f32>>, String> {
            Err("simulated timeout".into())
        }
    }

    #[test]
    fn sync_cancellable_and_search_cooldown_and_ask_helpers() {
        let home = temp_home("cancel_cooldown");
        let m1 = home.join("meetings").join("2026-12-04_A_01M1");
        let m2 = home.join("meetings").join("2026-12-04_B_01M2");
        fs::create_dir_all(&m1).unwrap();
        fs::create_dir_all(&m2).unwrap();
        let make_tr = |mid: &str, title: &str, text: &str| {
            serde_json::json!({
                "schema_version": 2,
                "meeting_id": mid,
                "title": title,
                "created_at": "2026-12-04T10:00:00+09:00",
                "audio": { "file": "audio.ogg", "duration_sec": 10.0, "source": "mic", "sha256": "x" },
                "speakers": {},
                "segments": [
                    { "id": "s0001", "start": 0.0, "end": 2.0, "text": text, "speaker": null, "corrected_text": null, "words": null },
                    { "id": "s0002", "start": 2.0, "end": 4.0, "text": "다음 단계 예산 확정", "speaker": null, "corrected_text": null, "words": null }
                ]
            })
        };
        fs::write(m1.join("transcript.json"), serde_json::to_string(&make_tr("01M1", "노트1", "쿠버네티스 배포 점검")).unwrap()).unwrap();
        fs::write(m2.join("transcript.json"), serde_json::to_string(&make_tr("01M2", "노트2", "Redis 캐시 점검")).unwrap()).unwrap();

        let mut idx = Index::open(&home).unwrap();
        let calls = std::cell::Cell::new(0usize);
        let (rep_cancel, interrupted) = idx
            .sync_cancellable(None, || {
                let c = calls.get();
                calls.set(c + 1);
                c >= 1
            })
            .unwrap();
        assert!(interrupted);
        assert_eq!(rep_cancel.added, 1);

        let mut emb = FakeEmbedder;
        let (rep_full, interrupted2) = idx.sync_cancellable(Some(&mut emb), || false).unwrap();
        assert!(!interrupted2);
        assert_eq!(rep_full.added, 1);
        assert_eq!(rep_full.embedded, 2);

        // 질의 임베딩 실패 -> 60초 쿨다운 활성화 및 키워드 폴백 성공
        let mut fail_emb = FailingEmbedder;
        let res = idx
            .search_with_embedder("예산", 10, &SearchFilter::default(), Some(&mut fail_emb))
            .unwrap();
        assert!(!res.vector_used);
        assert!(!res.hits.is_empty());
        assert!(idx.vector_off_until().is_some());

        // follow-up 질문 + 요약 항목(recap_sources)
        fs::write(
            m1.join("summary.json"),
            serde_json::to_string(&serde_json::json!({
                "schema_version": 2,
                "decisions": [{"text": "배포 연기", "segment_ids": ["s0001"]}],
                "action_items": [{"task": "예산 제출", "owner": "홍길동", "segment_ids": ["s0002"]}]
            }))
            .unwrap(),
        )
        .unwrap();
        let hist = vec![tractus_core::ask::ChatTurn {
            role: "user".into(),
            content: "Redis 캐시는?".into(),
        }];
        let src = crate::ask_search::search_sources(
            &mut idx,
            None,
            "그럼 그건 언제까지?",
            &hist,
            &SearchFilter::default(),
            "참석자 {n}",
        )
        .unwrap();
        assert!(src.iter().any(|s| s["meeting_id"] == "01M2"));

        let recap = crate::ask_search::global_sources(
            &mut idx,
            None,
            "모든 노트의 할 일을 정리해 줘",
            &[],
            &SearchFilter::default(),
            None,
            "참석자 {n}",
        )
        .unwrap();
        assert!(recap.iter().any(|s| s.get("source") == Some(&Value::String("summary".into()))));

        let _ = fs::remove_dir_all(&home);
    }
}
