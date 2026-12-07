use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tractus_core::models_ops::{register_custom_entry, write_marker};
use tractus_core::models_registry::{find_model, inspect, ModelState, ModelWords, Platform, MARKER};
use tractus_llm::models_download::{
    DownloadConfig, DownloadEvent, DownloadOutcome, ModelDownloader,
};
use tractus_llm::CancelToken;

#[derive(Clone, Debug)]
struct ReqLog {
    method: String,
    path: String,
    range: Option<String>,
    auth: Option<String>,
}

type Handler = Box<dyn Fn(&ReqLog, &mut TcpStream) + Send + Sync + 'static>;

struct LoopServer {
    addr: std::net::SocketAddr,
    requests: Arc<Mutex<Vec<ReqLog>>>,
    shutdown: Arc<std::sync::atomic::AtomicBool>,
}

impl LoopServer {
    fn start(handler: Handler) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let handler = Arc::new(handler);

        let req_clone = Arc::clone(&requests);
        let shut_clone = Arc::clone(&shutdown);
        std::thread::spawn(move || {
            let _ = listener.set_nonblocking(true);
            while !shut_clone.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let reqs = Arc::clone(&req_clone);
                        let h = Arc::clone(&handler);
                        std::thread::spawn(move || {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                            let mut reader = BufReader::new(stream.try_clone().unwrap());
                            let mut line = String::new();
                            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                                return;
                            }
                            let parts: Vec<&str> = line.split_whitespace().collect();
                            let method = parts.first().copied().unwrap_or("").to_string();
                            let path = parts.get(1).copied().unwrap_or("").to_string();
                            let mut range = None;
                            let mut auth = None;
                            loop {
                                let mut hdr = String::new();
                                if reader.read_line(&mut hdr).unwrap_or(0) == 0 {
                                    break;
                                }
                                let t = hdr.trim_end_matches(['\r', '\n']);
                                if t.is_empty() {
                                    break;
                                }
                                if let Some((k, v)) = t.split_once(':') {
                                    let kl = k.trim().to_ascii_lowercase();
                                    let val = v.trim().to_string();
                                    if kl == "range" {
                                        range = Some(val);
                                    } else if kl == "authorization" {
                                        auth = Some(val);
                                    }
                                }
                            }
                            let rec = ReqLog {
                                method,
                                path,
                                range,
                                auth,
                            };
                            reqs.lock().unwrap().push(rec.clone());
                            h(&rec, &mut stream);
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            addr,
            requests,
            shutdown,
        }
    }

    fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for LoopServer {
    fn drop(&mut self) {
        self.shutdown
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

fn send_http(stream: &mut TcpStream, status: &str, headers: &[(&str, &str)], body: &[u8]) {
    let mut head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n", body.len());
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn tmp(tag: &str) -> PathBuf {
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("tractus_mock_models_{tag}_{ns}"));
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn add_custom_registers_qwen3_and_whisper_and_rejects_sensevoice_or_invalid() {
    let server = LoopServer::start(Box::new(|req, stream| {
        if req.path == "/api/models/owner/qwen-ko?blobs=true" {
            let body = serde_json::to_vec(&json!({
                "sha": "rev123",
                "cardData": { "license": "apache-2.0" },
                "siblings": [
                    { "rfilename": "config.json", "size": 25 },
                    { "rfilename": "model.safetensors", "lfs": { "size": 128 } },
                    { "rfilename": "vocab.json", "size": 10 },
                    { "rfilename": "preprocessor_config.json", "size": 12 },
                    { "rfilename": "sub/ignored.safetensors", "size": 999 }
                ]
            }))
            .unwrap();
            send_http(stream, "200 OK", &[("Content-Type", "application/json")], &body);
        } else if req.path == "/owner/qwen-ko/resolve/rev123/config.json" {
            send_http(
                stream,
                "200 OK",
                &[("Content-Type", "application/json")],
                br#"{"model_type":"qwen3_asr"}"#,
            );
        } else if req.path == "/api/models/owner/sv-repo?blobs=true" {
            let body = serde_json::to_vec(&json!({
                "sha": "revsv",
                "siblings": [
                    { "rfilename": "config.json", "size": 27 },
                    { "rfilename": "model.safetensors", "size": 64 }
                ]
            }))
            .unwrap();
            send_http(stream, "200 OK", &[("Content-Type", "application/json")], &body);
        } else if req.path == "/owner/sv-repo/resolve/revsv/config.json" {
            send_http(
                stream,
                "200 OK",
                &[("Content-Type", "application/json")],
                br#"{"model_type":"sensevoice"}"#,
            );
        } else if req.path == "/api/models/owner/no-tok?blobs=true" {
            let body = serde_json::to_vec(&json!({
                "sha": "revnt",
                "siblings": [
                    { "rfilename": "config.json", "size": 24 },
                    { "rfilename": "model.safetensors", "size": 64 }
                ]
            }))
            .unwrap();
            send_http(stream, "200 OK", &[("Content-Type", "application/json")], &body);
        } else if req.path == "/owner/no-tok/resolve/revnt/config.json" {
            send_http(
                stream,
                "200 OK",
                &[("Content-Type", "application/json")],
                br#"{"model_type":"whisper"}"#,
            );
        } else if req.path == "/api/models/owner/private-repo?blobs=true" {
            send_http(stream, "401 Unauthorized", &[], b"unauthorized");
        } else {
            send_http(stream, "404 Not Found", &[], b"not found");
        }
    }));

    let d = tmp("add_custom");
    let words = ModelWords::korean();
    let dl = ModelDownloader::new().unwrap();
    let cfg = DownloadConfig {
        platform: Platform::Mac,
        diar_bin: None,
        repo_root: None,
        hf_endpoint: Some(server.url()),
        hf_token: Some("hf_secret".into()),
        url_overrides: BTreeMap::new(),
    };

    let spec = dl
        .add_custom("owner/qwen-ko", &d, None, &cfg, &words)
        .unwrap();
    assert_eq!(spec.id, "custom-owner-qwen-ko");
    assert_eq!(spec.engine.as_deref(), Some("qwen3"));
    assert_eq!(spec.revision.as_deref(), Some("rev123"));
    assert!(!spec.files.contains_key("sub/ignored.safetensors"));

    // Updating existing repo keeps same ID
    let spec2 = dl
        .add_custom("owner/qwen-ko", &d, None, &cfg, &words)
        .unwrap();
    assert_eq!(spec2.id, spec.id);

    // SenseVoice excluded
    let err_sv = dl
        .add_custom("owner/sv-repo", &d, None, &cfg, &words)
        .unwrap_err();
    assert_eq!(err_sv.code, "unsupported_engine");

    // Missing tokenizer rejected
    let err_nt = dl
        .add_custom("owner/no-tok", &d, None, &cfg, &words)
        .unwrap_err();
    assert_eq!(err_nt.code, "unsupported_model");

    // 404 -> not_found, 401 -> auth, Windows -> unsupported_platform
    assert_eq!(
        dl.add_custom("owner/missing", &d, None, &cfg, &words)
            .unwrap_err()
            .code,
        "not_found"
    );
    assert_eq!(
        dl.add_custom("owner/private-repo", &d, None, &cfg, &words)
            .unwrap_err()
            .code,
        "auth"
    );
    let mut win_cfg = cfg.clone();
    win_cfg.platform = Platform::Windows;
    assert_eq!(
        dl.add_custom("owner/qwen-ko", &d, None, &win_cfg, &words)
            .unwrap_err()
            .code,
        "unsupported_platform"
    );

    let reqs = server.requests.lock().unwrap();
    assert_eq!(reqs[0].auth.as_deref(), Some("Bearer hf_secret"));

    let _ = fs::remove_dir_all(&d);
}

#[test]
fn hf_download_supports_redirect_range_resume_cancel_and_marker() {
    let payload_cfg = br#"{"model_type":"qwen3_asr"}"#;
    let payload_weights = b"0123456789ABCDEF0123456789abcdef"; // 32 bytes
    let payload_vocab = b"{}";
    let payload_pre = b"{}";

    let server = LoopServer::start(Box::new(move |req, stream| {
        if req.path == "/owner/m/resolve/rev1/model.safetensors" {
            let loc = "/cdn/weights.bin";
            send_http(stream, "302 Found", &[("Location", loc)], b"");
        } else if req.path == "/cdn/weights.bin" {
            // Redirected path should strip HF auth if different host; same host here
            if let Some(r) = &req.range {
                if let Some(off_str) = r.strip_prefix("bytes=").and_then(|s| s.strip_suffix('-')) {
                    if let Ok(off) = off_str.parse::<usize>() {
                        if off < payload_weights.len() {
                            send_http(
                                stream,
                                "206 Partial Content",
                                &[],
                                &payload_weights[off..],
                            );
                            return;
                        }
                    }
                }
            }
            send_http(stream, "200 OK", &[], payload_weights);
        } else if req.path == "/owner/m/resolve/rev1/config.json" {
            send_http(stream, "200 OK", &[], payload_cfg);
        } else if req.path == "/owner/m/resolve/rev1/vocab.json" {
            send_http(stream, "200 OK", &[], payload_vocab);
        } else if req.path == "/owner/m/resolve/rev1/preprocessor_config.json" {
            send_http(stream, "200 OK", &[], payload_pre);
        } else if req.path == "/owner/slow/resolve/rev1/model.safetensors" {
            // Drip slowly so CancelToken cancels mid-transfer
            let mut head = b"HTTP/1.1 200 OK\r\nContent-Length: 32\r\nConnection: close\r\n\r\n"
                .to_vec();
            head.extend_from_slice(b"01234567");
            let _ = stream.write_all(&head);
            let _ = stream.flush();
            std::thread::sleep(Duration::from_millis(600));
            let _ = stream.write_all(b"89ABCDEF0123456789abcdef");
        } else {
            send_http(stream, "200 OK", &[], payload_cfg);
        }
    }));

    let d = tmp("hf_dl");
    let words = ModelWords::korean();
    let files = BTreeMap::from([
        ("config.json".into(), payload_cfg.len() as u64),
        ("model.safetensors".into(), payload_weights.len() as u64),
        ("vocab.json".into(), payload_vocab.len() as u64),
        ("preprocessor_config.json".into(), payload_pre.len() as u64),
    ]);
    let m = register_custom_entry(
        "owner/m",
        "rev1",
        "qwen3",
        &files,
        "apache-2.0",
        &d,
        Platform::Mac,
        &words,
    )
    .unwrap();

    // Seed partial `.part` for weights (first 10 bytes) so Range resume triggers 206
    let model_dir = d.join(&m.local_dir);
    fs::create_dir_all(&model_dir).unwrap();
    fs::write(model_dir.join("model.safetensors.part"), &payload_weights[..10]).unwrap();

    let dl = ModelDownloader::new().unwrap();
    let cfg = DownloadConfig {
        platform: Platform::Mac,
        diar_bin: None,
        repo_root: None,
        hf_endpoint: Some(server.url()),
        hf_token: None,
        url_overrides: BTreeMap::new(),
    };
    let mut events = Vec::new();
    let cancel = CancelToken::new();
    let out = dl
        .download(std::slice::from_ref(&m.id), &d, &cfg, &cancel, &words, &mut |ev| {
            events.push(ev);
        })
        .unwrap();
    assert_eq!(out, DownloadOutcome::Completed(vec![m.id.clone()]));
    assert!(inspect(&m, &d, None).installed());
    assert!(model_dir.join(MARKER).is_file());
    assert_eq!(fs::read(model_dir.join("model.safetensors")).unwrap(), payload_weights);
    assert!(events.iter().any(|e| matches!(e, DownloadEvent::Stage { .. })));
    assert!(events.iter().any(|e| matches!(e, DownloadEvent::Progress { .. })));
    assert!(events.iter().any(|e| matches!(e, DownloadEvent::ModelDone { .. })));

    // Already installed -> skipped on second download
    let mut events2 = Vec::new();
    let out2 = dl
        .download(std::slice::from_ref(&m.id), &d, &cfg, &cancel, &words, &mut |ev| {
            events2.push(ev);
        })
        .unwrap();
    assert_eq!(out2, DownloadOutcome::Completed(vec![]));
    assert!(events2.is_empty());

    // Corrupt detection on download
    fs::write(model_dir.join("vocab.json"), b"wrong-size").unwrap();
    let corrupt_err = dl
        .download(std::slice::from_ref(&m.id), &d, &cfg, &cancel, &words, &mut |_| {})
        .unwrap_err();
    assert_eq!(corrupt_err.code, "corrupt");

    // Slow model cancelled mid-stream leaves `.part` on disk
    let slow = register_custom_entry(
        "owner/slow",
        "rev1",
        "qwen3",
        &files,
        "apache-2.0",
        &d,
        Platform::Mac,
        &words,
    )
    .unwrap();
    let slow_cancel = CancelToken::new();
    let c2 = Arc::clone(&slow_cancel);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        c2.cancel();
    });
    let slow_out = dl
        .download(std::slice::from_ref(&slow.id), &d, &cfg, &slow_cancel, &words, &mut |_| {})
        .unwrap();
    assert_eq!(slow_out, DownloadOutcome::Cancelled);
    assert!(!d.join(&slow.local_dir).join(MARKER).exists());

    // Silence unused helper warning
    let _ = write_marker;
    let _ = ModelState::Installed;
    let _ = find_model(&m.id, &d, Platform::Mac, &words);
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn url_download_skips_range_when_part_full_and_deletes_on_sha256_mismatch() {
    let server = LoopServer::start(Box::new(|_req, stream| {
        send_http(stream, "500 Internal Server Error", &[], b"should not be called");
    }));

    let d = tmp("url_full");
    let words = ModelWords::korean();
    let voices = find_model("voices", &d, Platform::Mac, &words).unwrap();
    let vdir = d.join(&voices.local_dir);
    fs::create_dir_all(&vdir).unwrap();
    let file_name = voices.files.keys().next().unwrap();
    let full_len = *voices.files.get(file_name).unwrap();
    let part_path = vdir.join(format!("{file_name}.part"));
    // Create full-size `.part` with zero bytes (hash won't match voices.sha256)
    fs::write(&part_path, vec![0u8; full_len as usize]).unwrap();

    let mut url_overrides = BTreeMap::new();
    url_overrides.insert("voices".into(), format!("{}/voices.onnx", server.url()));
    let cfg = DownloadConfig {
        platform: Platform::Mac,
        diar_bin: None,
        repo_root: None,
        hf_endpoint: None,
        hf_token: None,
        url_overrides,
    };
    let dl = ModelDownloader::new().unwrap();
    let err = dl
        .download(
            &["voices".into()],
            &d,
            &cfg,
            &CancelToken::new(),
            &words,
            &mut |_| {},
        )
        .unwrap_err();
    assert_eq!(err.code, "hash_mismatch");
    assert!(!part_path.exists());
    // Must not have made any HTTP request because part was already full-size!
    assert!(server.requests.lock().unwrap().is_empty());

    let _ = fs::remove_dir_all(&d);
}

#[test]
fn url_download_resumes_partial_with_range_header_and_helper_maps_errors() {
    let server = LoopServer::start(Box::new(|req, stream| {
        if let Some(r) = &req.range {
            if let Some(off_str) = r.strip_prefix("bytes=").and_then(|s| s.strip_suffix('-')) {
                if let Ok(off) = off_str.parse::<usize>() {
                    let tail = vec![0u8; 28_281_164usize.saturating_sub(off)];
                    send_http(stream, "206 Partial Content", &[], &tail);
                    return;
                }
            }
        }
        send_http(stream, "400 Bad Request", &[], b"expected Range");
    }));

    let d = tmp("url_range");
    let words = ModelWords::korean();
    let voices = find_model("voices", &d, Platform::Mac, &words).unwrap();
    let vdir = d.join(&voices.local_dir);
    fs::create_dir_all(&vdir).unwrap();
    let file_name = voices.files.keys().next().unwrap();
    let part_path = vdir.join(format!("{file_name}.part"));
    fs::write(&part_path, [1u8; 1024]).unwrap();

    let mut url_overrides = BTreeMap::new();
    url_overrides.insert("voices".into(), format!("{}/voices.onnx", server.url()));
    let cfg = DownloadConfig {
        platform: Platform::Mac,
        diar_bin: Some(d.join("missing-diar")),
        repo_root: None,
        hf_endpoint: None,
        hf_token: None,
        url_overrides,
    };
    let dl = ModelDownloader::new().unwrap();
    let err = dl
        .download(&["voices".into()], &d, &cfg, &CancelToken::new(), &words, &mut |_| {})
        .unwrap_err();
    // Resumed cleanly from offset 1024 and detected hash mismatch after assembling full file
    assert_eq!(err.code, "hash_mismatch");
    let reqs = server.requests.lock().unwrap();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].method, "GET");
    assert_eq!(reqs[0].range.as_deref(), Some("bytes=1024-"));

    // Helper missing
    let herr = dl
        .download(&["fluid".into()], &d, &cfg, &CancelToken::new(), &words, &mut |_| {})
        .unwrap_err();
    assert_eq!(herr.code, "helper_missing");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let fake_helper = d.join("tractus-diar");
        fs::write(
            &fake_helper,
            "#!/bin/sh\necho '{\"event\":\"error\",\"message\":\"network offline\"}'\nexit 1\n",
        )
        .unwrap();
        fs::set_permissions(&fake_helper, fs::Permissions::from_mode(0o755)).unwrap();
        let mut hcfg = cfg.clone();
        hcfg.diar_bin = Some(fake_helper);
        let herr2 = dl
            .download(&["fluid".into()], &d, &hcfg, &CancelToken::new(), &words, &mut |_| {})
            .unwrap_err();
        assert_eq!(herr2.code, "no_network");
    }

    let _ = fs::remove_dir_all(&d);
}
