//! Hugging Face · URL · 도우미 모델 다운로더 및 커스텀 변환 엔진 추가 (`src/tractus/models_install.py` 이식).

use crate::client::{ensure_ring_provider, select_cancel, shared_runtime, CancelToken};
use crate::provider::is_loopback;
use reqwest::header::{AUTHORIZATION, RANGE};
use reqwest::{Method, Response, StatusCode};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tractus_core::fs_compat;
use tractus_core::models_ops::{
    acquire_download_lock, check_disk_space, engine_of_config, is_disk_full_io,
    matches_custom_pattern, plan, register_custom_entry, write_marker, ModelError,
};
use tractus_core::models_registry::{
    build_hint, file_size, find_model, inspect, sha256_file, valid_repo, ModelKind, ModelSpec,
    ModelWords, Platform,
};
use url::Url;

pub const DEFAULT_HF_ENDPOINT: &str = "https://huggingface.co";
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
pub const URL_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadEvent {
    Stage {
        model: String,
        index: usize,
        count: usize,
        size_bytes: u64,
    },
    Progress {
        model: String,
        file: Option<String>,
        bytes_done: u64,
        bytes_total: u64,
        overall_done: u64,
        overall_total: u64,
    },
    ModelDone {
        model: String,
    },
}

impl DownloadEvent {
    pub fn to_json(&self) -> Value {
        match self {
            Self::Stage {
                model,
                index,
                count,
                size_bytes,
            } => json!({
                "event": "stage",
                "stage": "download",
                "model": model,
                "index": index,
                "count": count,
                "size_bytes": size_bytes,
            }),
            Self::Progress {
                model,
                file,
                bytes_done,
                bytes_total,
                overall_done,
                overall_total,
            } => json!({
                "event": "progress",
                "model": model,
                "file": file,
                "bytes_done": bytes_done,
                "bytes_total": bytes_total,
                "overall_done": overall_done,
                "overall_total": overall_total,
            }),
            Self::ModelDone { model } => json!({
                "event": "model_done",
                "model": model,
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadOutcome {
    Completed(Vec<String>),
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct DownloadConfig {
    pub platform: Platform,
    pub diar_bin: Option<PathBuf>,
    pub repo_root: Option<PathBuf>,
    pub hf_endpoint: Option<String>,
    pub hf_token: Option<String>,
    pub url_overrides: BTreeMap<String, String>,
}

impl DownloadConfig {
    pub fn from_env(diar_bin: Option<PathBuf>, repo_root: Option<PathBuf>) -> Self {
        let hf_endpoint = std::env::var("HF_ENDPOINT")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty());
        let hf_token = std::env::var("HF_TOKEN")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                std::env::var("HUGGING_FACE_HUB_TOKEN")
                    .ok()
                    .filter(|s| !s.is_empty())
            });
        Self {
            platform: Platform::current(),
            diar_bin,
            repo_root,
            hf_endpoint,
            hf_token,
            url_overrides: BTreeMap::new(),
        }
    }

    fn endpoint(&self) -> &str {
        self.hf_endpoint
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_HF_ENDPOINT)
            .trim_end_matches('/')
    }
}

#[derive(Clone)]
pub struct ModelDownloader {
    http: reqwest::Client,
    http_local: reqwest::Client,
    rt: Arc<tokio::runtime::Runtime>,
}

impl ModelDownloader {
    pub fn new() -> Result<Self, ModelError> {
        ensure_ring_provider();
        let build = |local: bool| {
            let mut b = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::limited(10))
                .user_agent("tractus")
                .connect_timeout(Duration::from_secs(30));
            if local {
                b = b.no_proxy();
            }
            b.build()
                .map_err(|e| ModelError::new("unknown", format!("http client init failed: {e}")))
        };
        Ok(Self {
            http: build(false)?,
            http_local: build(true)?,
            rt: shared_runtime().map_err(|e| ModelError::new("unknown", e.message))?,
        })
    }

    fn client_for(&self, url: &str) -> &reqwest::Client {
        if is_loopback(url) {
            &self.http_local
        } else {
            &self.http
        }
    }

    fn auth_for<'a>(
        url: &str,
        hf_host: Option<&str>,
        token: Option<&'a str>,
    ) -> Option<&'a str> {
        let tok = token.filter(|t| !t.is_empty())?;
        let parsed = Url::parse(url).ok()?;
        let host = parsed.host_str()?;
        if hf_host.is_some_and(|h| h.eq_ignore_ascii_case(host)) {
            Some(tok)
        } else {
            None
        }
    }

    async fn send_request(
        &self,
        url: &str,
        range_from: Option<u64>,
        hf_host: Option<&str>,
        token: Option<&str>,
        timeout: Option<Duration>,
        cancel: Option<&CancelToken>,
    ) -> Result<Response, InternalErr> {
        let mut req = self.client_for(url).request(Method::GET, url);
        if let Some(t) = timeout {
            req = req.timeout(t);
        }
        if let Some(from) = range_from {
            req = req.header(RANGE, format!("bytes={from}-"));
        }
        if let Some(tok) = Self::auth_for(url, hf_host, token) {
            req = req.header(AUTHORIZATION, format!("Bearer {tok}"));
        }
        match select_cancel(cancel, req.send()).await {
            Err(()) => Err(InternalErr::Cancelled),
            Ok(Ok(resp)) => Ok(resp),
            Ok(Err(e)) => Err(InternalErr::Reqwest(e)),
        }
    }

    async fn stream_to_file(
        &self,
        mut resp: Response,
        part_path: &Path,
        append: bool,
        start_done: u64,
        cancel: Option<&CancelToken>,
        on_chunk: &mut impl FnMut(u64),
    ) -> Result<(), InternalErr> {
        if let Some(parent) = part_path.parent() {
            fs::create_dir_all(parent).map_err(InternalErr::Io)?;
        }
        let mut file = if append {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(part_path)
                .map_err(InternalErr::Io)?
        } else {
            OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(part_path)
                .map_err(InternalErr::Io)?
        };
        let mut done = start_done;
        loop {
            let next = match select_cancel(cancel, resp.chunk()).await {
                Err(()) => {
                    let _ = file.flush();
                    return Err(InternalErr::Cancelled);
                }
                Ok(Ok(chunk)) => chunk,
                Ok(Err(e)) => {
                    let _ = file.flush();
                    return Err(InternalErr::Reqwest(e));
                }
            };
            let Some(bytes) = next else {
                break;
            };
            if bytes.is_empty() {
                continue;
            }
            if let Err(e) = file.write_all(&bytes) {
                return Err(InternalErr::Io(e));
            }
            done = done.saturating_add(bytes.len() as u64);
            on_chunk(done);
        }
        file.flush().map_err(InternalErr::Io)?;
        Ok(())
    }

    pub fn download(
        &self,
        ids: &[String],
        root: &Path,
        cfg: &DownloadConfig,
        cancel: &CancelToken,
        words: &ModelWords,
        emit: &mut dyn FnMut(DownloadEvent),
    ) -> Result<DownloadOutcome, ModelError> {
        if cancel.is_cancelled() {
            return Ok(DownloadOutcome::Cancelled);
        }
        fs::create_dir_all(root).map_err(|e| map_io_err(&e, words, None))?;
        let diar_opt = cfg.diar_bin.as_deref();
        let (todo, need) = plan(ids, root, cfg.platform, diar_opt, words)?;
        check_disk_space(root, need, words)?;
        let overall_total: u64 = todo
            .iter()
            .filter_map(|id| find_model(id, root, cfg.platform, words))
            .map(|m| m.size_bytes)
            .sum();
        let _lock = acquire_download_lock(root, words)?;
        let mut base = 0u64;
        let mut done = Vec::new();
        let hf_host = Url::parse(cfg.endpoint())
            .ok()
            .and_then(|u| u.host_str().map(str::to_string));

        for (idx, id) in todo.iter().enumerate() {
            if cancel.is_cancelled() {
                return Ok(DownloadOutcome::Cancelled);
            }
            let Some(m) = find_model(id, root, cfg.platform, words) else {
                continue;
            };
            emit(DownloadEvent::Stage {
                model: m.id.clone(),
                index: idx + 1,
                count: todo.len(),
                size_bytes: m.size_bytes,
            });
            let mut reporter = Reporter::new(&m, root.join(&m.local_dir), base, overall_total);
            let fetch_res = match m.kind {
                ModelKind::Hf => self.download_hf(
                    &m,
                    root,
                    cfg.endpoint(),
                    hf_host.as_deref(),
                    cfg.hf_token.as_deref(),
                    cancel,
                    words,
                    &mut reporter,
                    emit,
                ),
                ModelKind::Url => self.download_url(
                    &m,
                    root,
                    cfg.url_overrides.get(&m.id).map(String::as_str),
                    hf_host.as_deref(),
                    cfg.hf_token.as_deref(),
                    cancel,
                    words,
                    &mut reporter,
                    emit,
                ),
                ModelKind::Helper => download_helper(&m, root, cfg, cancel, words),
            };
            match fetch_res {
                Ok(()) => {}
                Err(FetchErr::Cancelled) => return Ok(DownloadOutcome::Cancelled),
                Err(FetchErr::Model(e)) => return Err(e),
                Err(FetchErr::Internal(e)) => {
                    return Err(wrap_unexpected(&m, e, words));
                }
            }
            if m.kind != ModelKind::Helper {
                let dir = root.join(&m.local_dir);
                let all_match = m
                    .files
                    .iter()
                    .all(|(rel, &expected)| file_size(&dir.join(rel)) == Some(expected))
                    && m.sha256.as_deref().is_none_or(|exp| {
                        m.files.keys().all(|rel| {
                            sha256_file(&dir.join(rel)).ok().as_deref() == Some(exp)
                        })
                    });
                if !all_match {
                    return Err(ModelError::with_model(
                        "hash_mismatch",
                        words.size_mismatch.replace("{name}", &m.name),
                        m.id.clone(),
                    ));
                }
                if m.kind == ModelKind::Hf {
                    write_marker(&m, &dir).map_err(|e| {
                        ModelError::with_model(
                            classify_io_code(&e),
                            words
                                .download_failed
                                .replace("{name}", &m.name)
                                .replace("{error}", &e.to_string()),
                            m.id.clone(),
                        )
                    })?;
                }
                if !inspect(&m, root, diar_opt).installed() {
                    return Err(ModelError::with_model(
                        "hash_mismatch",
                        words.size_mismatch.replace("{name}", &m.name),
                        m.id.clone(),
                    ));
                }
            }
            reporter.report(m.size_bytes, true, emit);
            base = base.saturating_add(m.size_bytes);
            emit(DownloadEvent::ModelDone {
                model: m.id.clone(),
            });
            done.push(m.id);
        }
        Ok(DownloadOutcome::Completed(done))
    }

    #[allow(clippy::too_many_arguments)]
    fn download_hf(
        &self,
        m: &ModelSpec,
        root: &Path,
        hf_endpoint: &str,
        hf_host: Option<&str>,
        hf_token: Option<&str>,
        cancel: &CancelToken,
        words: &ModelWords,
        reporter: &mut Reporter<'_>,
        emit: &mut dyn FnMut(DownloadEvent),
    ) -> Result<(), FetchErr> {
        let dir = root.join(&m.local_dir);
        fs::create_dir_all(&dir).map_err(InternalErr::Io)?;
        let repo = m
            .repo
            .as_deref()
            .ok_or_else(|| FetchErr::Model(ModelError::with_model("unknown", "missing repo", &m.id)))?;
        let rev = m.revision.as_deref().unwrap_or("main");
        let enc_rev = encode_path_segment(rev);

        let mut completed_bytes: u64 = m
            .files
            .iter()
            .filter_map(|(rel, &expected)| {
                (file_size(&dir.join(rel)) == Some(expected)).then_some(expected)
            })
            .sum();
        if completed_bytes > 0 {
            reporter.report(completed_bytes, false, emit);
        }

        for (rel, &expected) in &m.files {
            if cancel.is_cancelled() {
                return Err(FetchErr::Cancelled);
            }
            let final_path = dir.join(rel);
            if file_size(&final_path) == Some(expected) {
                continue;
            }
            let part_path = dir.join(format!("{rel}.part"));
            let mut have = file_size(&part_path).unwrap_or(0);
            if have > expected {
                have = 0;
            }
            if have < expected {
                let enc_rel = rel
                    .split('/')
                    .map(encode_path_segment)
                    .collect::<Vec<_>>()
                    .join("/");
                let url = format!("{hf_endpoint}/{repo}/resolve/{enc_rev}/{enc_rel}");
                let range_from = (have > 0).then_some(have);
                self.rt.block_on(async {
                    let resp = self
                        .send_request(&url, range_from, hf_host, hf_token, None, Some(cancel))
                        .await?;
                    let status = resp.status();
                    check_http_status(status)?;
                    let append = have > 0 && status == StatusCode::PARTIAL_CONTENT;
                    let start = if append { have } else { 0 };
                    self.stream_to_file(resp, &part_path, append, start, Some(cancel), &mut |cur| {
                        let overall_in_model = completed_bytes.saturating_add(cur);
                        reporter.report(overall_in_model, false, emit);
                    })
                    .await
                })?;
            }
            let got_size = file_size(&part_path);
            if got_size != Some(expected) {
                return Err(FetchErr::Model(ModelError::with_model(
                    "hash_mismatch",
                    words.size_mismatch.replace("{name}", rel),
                    m.id.clone(),
                )));
            }
            fs::rename(&part_path, &final_path).map_err(InternalErr::Io)?;
            completed_bytes = completed_bytes.saturating_add(expected);
            reporter.report(completed_bytes, false, emit);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn download_url(
        &self,
        m: &ModelSpec,
        root: &Path,
        url_override: Option<&str>,
        hf_host: Option<&str>,
        hf_token: Option<&str>,
        cancel: &CancelToken,
        words: &ModelWords,
        reporter: &mut Reporter<'_>,
        emit: &mut dyn FnMut(DownloadEvent),
    ) -> Result<(), FetchErr> {
        let dir = root.join(&m.local_dir);
        fs::create_dir_all(&dir).map_err(InternalErr::Io)?;
        let (name, &expected) = m
            .files
            .iter()
            .next()
            .ok_or_else(|| FetchErr::Model(ModelError::with_model("unknown", "missing url file", &m.id)))?;
        let url = url_override
            .or(m.url.as_deref())
            .ok_or_else(|| FetchErr::Model(ModelError::with_model("unknown", "missing url", &m.id)))?;
        let final_path = dir.join(name);
        let part_path = dir.join(format!("{name}.part"));
        let have = file_size(&part_path).unwrap_or(0);
        if have < expected {
            let range_from = (have > 0).then_some(have);
            self.rt.block_on(async {
                let resp = self
                    .send_request(
                        url,
                        range_from,
                        hf_host,
                        hf_token,
                        Some(URL_TIMEOUT),
                        Some(cancel),
                    )
                    .await?;
                let status = resp.status();
                check_http_status(status)?;
                let append = have > 0 && status == StatusCode::PARTIAL_CONTENT;
                let start = if append { have } else { 0 };
                self.stream_to_file(resp, &part_path, append, start, Some(cancel), &mut |cur| {
                    reporter.report(cur, false, emit);
                })
                .await
            })?;
        }
        if let Some(exp_sha) = m.sha256.as_deref() {
            let got_sha = sha256_file(&part_path).map_err(InternalErr::Io)?;
            if got_sha != exp_sha {
                let _ = fs::remove_file(&part_path);
                return Err(FetchErr::Model(ModelError::with_model(
                    "hash_mismatch",
                    words.hash_mismatch.replace("{name}", name),
                    m.id.clone(),
                )));
            }
        }
        fs::rename(&part_path, &final_path).map_err(InternalErr::Io)?;
        Ok(())
    }

    pub fn add_custom(
        &self,
        repo: &str,
        root: &Path,
        revision: Option<&str>,
        cfg: &DownloadConfig,
        words: &ModelWords,
    ) -> Result<ModelSpec, ModelError> {
        if !cfg.platform.custom_supported() {
            return Err(ModelError::new(
                "unsupported_platform",
                words.unsupported_platform_add.clone(),
            ));
        }
        let repo = repo.trim();
        if !valid_repo(repo) {
            return Err(ModelError::new(
                "bad_repo",
                words.bad_repo.replace("{repo}", repo),
            ));
        }
        let hf_endpoint = cfg.endpoint();
        let hf_host = Url::parse(hf_endpoint)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string));
        let info_url = match revision.map(str::trim).filter(|r| !r.is_empty()) {
            Some(rev) => format!(
                "{hf_endpoint}/api/models/{repo}/revision/{}?blobs=true",
                encode_path_segment(rev)
            ),
            None => format!("{hf_endpoint}/api/models/{repo}?blobs=true"),
        };

        let info_val: Value = self
            .rt
            .block_on(async {
                let resp = self
                    .send_request(
                        &info_url,
                        None,
                        hf_host.as_deref(),
                        cfg.hf_token.as_deref(),
                        Some(URL_TIMEOUT),
                        None,
                    )
                    .await?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(InternalErr::HttpStatus(status));
                }
                resp.json::<Value>().await.map_err(InternalErr::Reqwest)
            })
            .map_err(|e| map_add_custom_err(e, repo, words))?;

        let mut files = BTreeMap::new();
        if let Some(siblings) = info_val.get("siblings").and_then(Value::as_array) {
            for sib in siblings {
                let Some(name) = sib.get("rfilename").and_then(Value::as_str) else {
                    continue;
                };
                if !matches_custom_pattern(name) {
                    continue;
                }
                let size = sib
                    .get("size")
                    .and_then(Value::as_u64)
                    .or_else(|| {
                        sib.get("lfs")
                            .and_then(|l| l.get("size"))
                            .and_then(Value::as_u64)
                    });
                if let Some(sz) = size.filter(|&n| n > 0) {
                    files.insert(name.to_string(), sz);
                }
            }
        }
        if !files.contains_key("config.json")
            || !files
                .keys()
                .any(|k| k.ends_with(".safetensors") || k.ends_with(".npz"))
        {
            return Err(ModelError::new(
                "unsupported_model",
                words.unsupported_model_weights.clone(),
            ));
        }

        let sha = info_val
            .get("sha")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| revision.unwrap_or("main"));
        let cfg_url = format!(
            "{hf_endpoint}/{repo}/resolve/{}/config.json",
            encode_path_segment(sha)
        );
        let cfg_val: Value = self
            .rt
            .block_on(async {
                let resp = self
                    .send_request(
                        &cfg_url,
                        None,
                        hf_host.as_deref(),
                        cfg.hf_token.as_deref(),
                        Some(URL_TIMEOUT),
                        None,
                    )
                    .await?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(InternalErr::HttpStatus(status));
                }
                resp.json::<Value>().await.map_err(InternalErr::Reqwest)
            })
            .map_err(|e| map_add_custom_err(e, repo, words))?;

        let Some(engine) = engine_of_config(&cfg_val) else {
            let kind = cfg_val
                .get("model_type")
                .and_then(Value::as_str)
                .unwrap_or("?");
            return Err(ModelError::new(
                "unsupported_engine",
                words.unsupported_engine.replace("{kind}", kind),
            ));
        };

        let license = extract_license(&info_val);
        register_custom_entry(repo, sha, engine, &files, &license, root, cfg.platform, words)
    }
}

fn download_helper(
    m: &ModelSpec,
    root: &Path,
    cfg: &DownloadConfig,
    cancel: &CancelToken,
    words: &ModelWords,
) -> Result<(), FetchErr> {
    let binary = cfg
        .diar_bin
        .as_deref()
        .filter(|p| fs_compat::is_executable(p))
        .ok_or_else(|| {
            let hint = build_hint("diar_helper", cfg.platform, cfg.repo_root.as_deref())
                .unwrap_or_default();
            FetchErr::Model(ModelError::with_model(
                "helper_missing",
                words.helper_missing.replace("{hint}", &hint),
                m.id.clone(),
            ))
        })?;
    let model_dir = root.join(&m.local_dir);
    let mut cmd = Command::new(binary);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    cmd.args(["download", "--models"])
        .arg(&model_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(InternalErr::Io)?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let out_handle = std::thread::spawn(move || read_pipe(stdout_pipe));
    let err_handle = std::thread::spawn(move || read_pipe(stderr_pipe));

    let status = loop {
        if cancel.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_handle.join();
            let _ = err_handle.join();
            return Err(FetchErr::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(FetchErr::Internal(InternalErr::Io(e)));
            }
        }
    };
    let out = out_handle.join().unwrap_or_default();
    let err = err_handle.join().unwrap_or_default();
    if cancel.is_cancelled() {
        return Err(FetchErr::Cancelled);
    }
    if !status.success() {
        let mut msg = String::new();
        for line in out.lines() {
            if let Ok(ev) = serde_json::from_str::<Value>(line) {
                if ev.get("event").and_then(Value::as_str) == Some("error") {
                    if let Some(mtxt) = ev.get("message").and_then(Value::as_str) {
                        msg = mtxt.to_string();
                    }
                }
            }
        }
        let lower = format!("{msg}{err}").to_ascii_lowercase();
        let code = if lower.contains("network") || lower.contains("offline") {
            "no_network"
        } else {
            "unknown"
        };
        let trimmed_err: String = {
            let s = err.trim();
            if s.len() > 300 {
                let start = s
                    .char_indices()
                    .rev()
                    .nth(299)
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                s[start..].to_string()
            } else {
                s.to_string()
            }
        };
        let detail = if !msg.is_empty() {
            msg
        } else if !trimmed_err.is_empty() {
            trimmed_err
        } else {
            let exit_code = status.code().unwrap_or(-1);
            words
                .helper_exit_failed
                .replace("{code}", &exit_code.to_string())
        };
        return Err(FetchErr::Model(ModelError::with_model(
            code,
            detail,
            m.id.clone(),
        )));
    }
    Ok(())
}

fn read_pipe(pipe: Option<impl Read>) -> String {
    let Some(mut p) = pipe else {
        return String::new();
    };
    let mut s = String::new();
    let _ = p.read_to_string(&mut s);
    s
}

struct Reporter<'a> {
    m: &'a ModelSpec,
    dir: PathBuf,
    base: u64,
    overall: u64,
    last: Option<Instant>,
}

impl<'a> Reporter<'a> {
    fn new(m: &'a ModelSpec, dir: PathBuf, base: u64, overall: u64) -> Self {
        Self {
            m,
            dir,
            base,
            overall,
            last: None,
        }
    }

    fn current_file(&self) -> Option<String> {
        self.m
            .files
            .iter()
            .filter(|(rel, &expected)| file_size(&self.dir.join(rel)) != Some(expected))
            .max_by(|(ra, sa), (rb, sb)| sa.cmp(sb).then_with(|| ra.cmp(rb)))
            .map(|(rel, _)| rel.clone())
    }

    fn report(&mut self, done: u64, force: bool, emit: &mut dyn FnMut(DownloadEvent)) {
        let now = Instant::now();
        if !force {
            if let Some(prev) = self.last {
                if now.duration_since(prev) < PROGRESS_INTERVAL {
                    return;
                }
            }
        }
        self.last = Some(now);
        let clamped = done.min(self.m.size_bytes);
        emit(DownloadEvent::Progress {
            model: self.m.id.clone(),
            file: self.current_file(),
            bytes_done: clamped,
            bytes_total: self.m.size_bytes,
            overall_done: self.base.saturating_add(clamped),
            overall_total: self.overall,
        });
    }
}

enum InternalErr {
    HttpStatus(StatusCode),
    Reqwest(reqwest::Error),
    Io(io::Error),
    Cancelled,
}

enum FetchErr {
    Cancelled,
    Model(ModelError),
    Internal(InternalErr),
}

impl From<InternalErr> for FetchErr {
    fn from(e: InternalErr) -> Self {
        match e {
            InternalErr::Cancelled => Self::Cancelled,
            other => Self::Internal(other),
        }
    }
}

fn check_http_status(status: StatusCode) -> Result<(), InternalErr> {
    if status.is_success() {
        Ok(())
    } else {
        Err(InternalErr::HttpStatus(status))
    }
}

fn classify_io_code(err: &io::Error) -> &'static str {
    if is_disk_full_io(err) {
        "disk_full"
    } else {
        "unknown"
    }
}

fn map_io_err(err: &io::Error, _w: &ModelWords, model: Option<&str>) -> ModelError {
    let code = classify_io_code(err);
    match model {
        Some(id) => ModelError::with_model(code, err.to_string(), id.to_string()),
        None => ModelError::new(code, err.to_string()),
    }
}

fn classify_internal(e: &InternalErr) -> (&'static str, String) {
    match e {
        InternalErr::HttpStatus(status) => {
            let code = if matches!(status.as_u16(), 401 | 403) {
                "auth"
            } else {
                "unknown"
            };
            (code, format!("HTTP {}", status.as_u16()))
        }
        InternalErr::Reqwest(re) => {
            if let Some(status) = re.status() {
                let code = if matches!(status.as_u16(), 401 | 403) {
                    "auth"
                } else {
                    "unknown"
                };
                return (code, format!("HTTP {}", status.as_u16()));
            }
            let code = if re.is_timeout() || re.is_connect() || re.is_request() || re.is_body() {
                "no_network"
            } else {
                "unknown"
            };
            (code, re.to_string())
        }
        InternalErr::Io(ioe) => (classify_io_code(ioe), ioe.to_string()),
        InternalErr::Cancelled => ("cancelled", "cancelled".into()),
    }
}

fn wrap_unexpected(m: &ModelSpec, err: InternalErr, w: &ModelWords) -> ModelError {
    let (code, detail) = classify_internal(&err);
    ModelError::with_model(
        code,
        w.download_failed
            .replace("{name}", &m.name)
            .replace("{error}", &detail),
        m.id.clone(),
    )
}

fn map_add_custom_err(err: InternalErr, repo: &str, w: &ModelWords) -> ModelError {
    let (mut code, detail) = classify_internal(&err);
    if let InternalErr::HttpStatus(s) = &err {
        if s.as_u16() == 404 {
            code = "not_found";
        }
    } else if let InternalErr::Reqwest(re) = &err {
        if re.status().is_some_and(|s| s.as_u16() == 404) {
            code = "not_found";
        }
    }
    ModelError::new(
        code,
        w.repo_read_failed
            .replace("{repo}", repo)
            .replace("{error}", &detail),
    )
}

fn extract_license(info: &Value) -> String {
    let card = info.get("cardData").or_else(|| info.get("card_data"));
    let Some(lic) = card.and_then(|c| c.get("license")) else {
        return String::new();
    };
    if let Some(s) = lic.as_str() {
        return s.to_string();
    }
    if let Some(arr) = lic.as_array() {
        return arr
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect::<Vec<_>>()
            .join(", ");
    }
    String::new()
}

pub fn encode_path_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-') {
            out.push(*b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}
