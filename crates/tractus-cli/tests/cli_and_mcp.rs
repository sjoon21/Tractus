use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tractus_core::models_ops::register_custom_entry;
use tractus_core::models_registry::{ModelWords, Platform};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_tractus")
}

fn tmp(tag: &str) -> PathBuf {
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("tractus_cli_{tag}_{ns}"));
    fs::create_dir_all(&d).unwrap();
    d
}

fn setup_fake_home(root: &Path) -> PathBuf {
    let home = root.join("home");
    let mdir = home.join("meetings");
    fs::create_dir_all(&mdir).unwrap();

    let d1 = mdir.join("2026-09-03_출시점검_01HAAAAAAAAAAAAAAAAAAAAAAA");
    fs::create_dir_all(&d1).unwrap();
    fs::write(
        d1.join("transcript.json"),
        serde_json::to_string_pretty(&json!({
            "schema_version": 2,
            "meeting_id": "01HAAAAAAAAAAAAAAAAAAAAAAA",
            "title": "출시 점검",
            "created_at": "2026-09-03T10:00:00+09:00",
            "audio": { "duration_sec": 120.0 },
            "speakers": {
                "S1": { "name": "김민수", "suggested": "비밀후보" },
                "S2": { "name": Value::Null }
            },
            "segments": [
                { "id": "s0001", "start": 0.0, "end": 5.0, "text": "오늘 Redis latency 확인하겠습니다.", "speaker": "S1" },
                { "id": "s0002", "start": 5.0, "end": 10.0, "text": "네 응답 시간이 20ms로 줄었습니다.", "speaker": "S2" }
            ],
            "memo": {
                "lines": [
                    { "id": "m0001", "line": 1, "text": "배포 전 체크 필요" }
                ]
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let sample_dir = mdir.join("2026-09-01_예시_01HSAMPLE00000000000000000");
    fs::create_dir_all(&sample_dir).unwrap();
    fs::write(
        sample_dir.join("transcript.json"),
        serde_json::to_string_pretty(&json!({
            "schema_version": 2,
            "meeting_id": "01HSAMPLE00000000000000000",
            "title": "예시 노트",
            "created_at": "2026-09-01T09:00:00+09:00",
            "sample": true,
            "segments": [
                { "id": "s0001", "start": 0.0, "end": 2.0, "text": "샘플 대화" }
            ]
        }))
        .unwrap(),
    )
    .unwrap();

    let bad_dir = mdir.join("2026-01-01_broken_01HBROKEN00000000000000000");
    fs::create_dir_all(&bad_dir).unwrap();
    fs::write(bad_dir.join("transcript.json"), "[]").unwrap();

    home
}

#[test]
fn mcp_stdio_handshake_and_all_tools_work_with_clean_stdout() {
    let d = tmp("mcp");
    let home = setup_fake_home(&d);
    let models = d.join("models");
    fs::create_dir_all(&models).unwrap();

    let mut child = Command::new(bin())
        .arg("mcp")
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());

    let init_req = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name":"test","version":"1"} }
    });
    writeln!(stdin, "{}", serde_json::to_string(&init_req).unwrap()).unwrap();
    stdin.flush().unwrap();
    let mut init_line = String::new();
    reader.read_line(&mut init_line).unwrap();
    let init: Value = serde_json::from_str(&init_line).unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "tractus");
    writeln!(stdin, "{}", serde_json::to_string(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).unwrap()).unwrap();
    stdin.flush().unwrap();

    let mut rpc = |msg: Value| -> Value {
        writeln!(stdin, "{}", serde_json::to_string(&msg).unwrap()).unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).expect("stdout must contain pure JSON-RPC")
    };

    let listed = rpc(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
    let tools = listed["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 8);
    for t in tools {
        let expected_ro = t["name"] != "save_summary";
        assert_eq!(t["annotations"]["readOnlyHint"], expected_ro);
    }

    let st = rpc(json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "status", "arguments": {} } }));
    assert_eq!(st["result"]["isError"], false);
    assert_eq!(st["result"]["structuredContent"]["meetings"], 1);

    let list = rpc(json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "list_meetings", "arguments": {} } }));
    let meetings = list["result"]["structuredContent"]["meetings"].as_array().unwrap();
    assert_eq!(meetings.len(), 1);
    assert_eq!(meetings[0]["meeting_id"], "01HAAAAAAAAAAAAAAAAAAAAAAA");
    assert_eq!(meetings[0]["link"], "tractus://note/01HAAAAAAAAAAAAAAAAAAAAAAA");

    let search = rpc(json!({
        "jsonrpc": "2.0", "id": 5, "method": "tools/call",
        "params": { "name": "search_meetings", "arguments": { "query": "Redis latency" } }
    }));
    let search_txt = search["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!search_txt.contains("비밀후보"));
    assert_eq!(search["result"]["structuredContent"]["hits"].as_array().unwrap().len(), 1);
    assert!(search_txt.contains("tractus://note/01HAAAAAAAAAAAAAAAAAAAAAAA?line=s0001"));

    let tr = rpc(json!({
        "jsonrpc": "2.0", "id": 6, "method": "tools/call",
        "params": { "name": "get_transcript", "arguments": { "meeting_id": "AAAAAAAA" } }
    }));
    let tr_text = tr["result"]["content"][0]["text"].as_str().unwrap();
    assert!(tr_text.contains("[s0001 00:00:00 김민수]") && tr_text.contains("memo"));
    assert!(tr_text.contains("link: tractus://note/01HAAAAAAAAAAAAAAAAAAAAAAA?line=s0001"));

    let mut live = |after: u64| {
        let r = rpc(json!({ "jsonrpc": "2.0", "id": 20, "method": "tools/call", "params": { "name": "get_live_transcript", "arguments": { "after": after } } }));
        r["result"]["structuredContent"].clone()
    };
    assert_eq!(live(0)["recording"], false);
    #[cfg(unix)]
    {
        fs::create_dir_all(home.join("recordings")).unwrap();
        let mut share = tractus_core::live_share::LiveShare::create(&home, "01REC").unwrap();
        for (start, text) in [(1.0, "안녕하세요"), (65.0, "시작할게요")] {
            share.push(&tractus_core::live_share::LiveLine { start, end: start + 1.0, text: text.into(), speaker: None }).unwrap();
        }
        assert_eq!(live(1), json!({ "recording": true, "lines": [{ "time": "00:01:05", "text": "시작할게요", "speaker": null }], "next": 2, "more": false }));
        assert_eq!(live(2)["lines"], json!([]));
        drop(share);
        assert_eq!(live(2)["recording"], false);
    }

    let outside = rpc(json!({
        "jsonrpc": "2.0", "id": 7, "method": "tools/call",
        "params": { "name": "get_transcript", "arguments": { "meeting_id": d.join("other").to_str().unwrap() } }
    }));
    assert_eq!(outside["result"]["isError"], true);

    let bad_save = rpc(json!({
        "jsonrpc": "2.0", "id": 8, "method": "tools/call",
        "params": {
            "name": "save_summary",
            "arguments": {
                "meeting_id": "01HAAAAAAAAAAAAAAAAAAAAAAA",
                "author": "codex",
                "summary": {
                    "title": "점검",
                    "summary": "요약",
                    "topics": [{"title": "Redis", "segment_ids": ["s9999"]}],
                    "decisions": [],
                    "action_items": []
                }
            }
        }
    }));
    assert_eq!(bad_save["result"]["isError"], true);

    let good_save = rpc(json!({
        "jsonrpc": "2.0", "id": 9, "method": "tools/call",
        "params": {
            "name": "save_summary",
            "arguments": {
                "meeting_id": "01HAAAAAAAAAAAAAAAAAAAAAAA",
                "author": "codex",
                "summary": {
                    "title": "점검",
                    "summary": "요약",
                    "topics": [{"title": "Redis", "segment_ids": ["s0001"]}],
                    "decisions": [{"text": "확정", "segment_ids": ["s0002"]}],
                    "action_items": [{"task": "배포", "owner": "S2", "due": None::<&str>, "segment_ids": ["s0002"]}]
                }
            }
        }
    }));
    assert_eq!(good_save["result"]["isError"], false);

    let gs = rpc(json!({
        "jsonrpc": "2.0", "id": 10, "method": "tools/call",
        "params": { "name": "get_summary", "arguments": { "meeting_id": "01HAAAAAAAAAAAAAAAAAAAAAAA" } }
    }));
    assert!(gs["result"]["content"][0]["text"].as_str().unwrap().contains("## 할 일"));

    let ai = rpc(json!({
        "jsonrpc": "2.0", "id": 11, "method": "tools/call",
        "params": { "name": "list_action_items", "arguments": {} }
    }));
    let item = &ai["result"]["structuredContent"]["items"][0];
    assert!(item["owner"].is_null());
    assert!(item["cite"].as_str().unwrap().starts_with("[출시 점검 "));
    assert_eq!(item["link"], "tractus://note/01HAAAAAAAAAAAAAAAAAAAAAAA?line=s0002");

    drop(stdin);
    let _ = child.wait().unwrap();
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn mcp_app_mode_follows_the_app_settings_and_ignores_the_project_folder() {
    let d = tmp("mcp_app");
    let home = setup_fake_home(&d);
    let project = d.join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(".env"), "TRACTUS_HOME=/nowhere\nTRACTUS_LANG=en\n").unwrap();
    let config = d.join("settings.json");
    fs::write(&config, json!({ "home": home, "models_dir": d.join("models"), "embedding_model": "kure" }).to_string()).unwrap();
    let out = run_cli_with_stdin_in(&project, &config, "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"status\",\"arguments\":{}}}\n");
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["result"]["structuredContent"]["home"], home.to_str().unwrap());
    assert_eq!(v["result"]["structuredContent"]["meetings"], 1);
    let _ = fs::remove_dir_all(&d);
}

fn run_cli_with_stdin_in(cwd: &Path, config: &Path, input: &str) -> std::process::Output {
    let mut child = Command::new(bin())
        .args(["mcp", "--app"])
        .current_dir(cwd)
        .env("TRACTUS_APP_CONFIG", config)
        .env_remove("TRACTUS_HOME")
        .env_remove("TRACTUS_MODELS_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn doctor_and_models_cli_subcommands_work_end_to_end() {
    let d = tmp("models_cli");
    let home = d.join("home");
    let models = d.join("models");
    let dest = d.join("moved-models");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&models).unwrap();

    let out = Command::new(bin())
        .args(["doctor", "--json"])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["system"]["models_dir"], models.to_string_lossy().as_ref());
    assert!(!doc["models"].as_array().unwrap().is_empty());

    let cfg_bytes = br#"{"model_type":"qwen3_asr"}"#;
    let weights_bytes = b"0123456789ABCDEF";
    let vocab_bytes = b"{}";
    let pre_bytes = b"{}";

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let shut = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let shut_c = Arc::clone(&shut);
    std::thread::spawn(move || {
        let _ = listener.set_nonblocking(true);
        while !shut_c.load(std::sync::atomic::Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut s, _)) => {
                    let _ = s.set_nonblocking(false);
                    std::thread::spawn(move || {
                        let mut r = BufReader::new(s.try_clone().unwrap());
                        let mut line = String::new();
                        let _ = r.read_line(&mut line);
                        let path = line.split_whitespace().nth(1).unwrap_or("");
                        let (status, body): (&str, Vec<u8>) = if path == "/api/models/owner/cli-m?blobs=true" {
                            ("200 OK", serde_json::to_vec(&json!({
                                "sha": "r1",
                                "cardData": {"license": "apache-2.0"},
                                "siblings": [
                                    {"rfilename":"config.json","size":cfg_bytes.len()},
                                    {"rfilename":"model.safetensors","size":weights_bytes.len()},
                                    {"rfilename":"vocab.json","size":vocab_bytes.len()},
                                    {"rfilename":"preprocessor_config.json","size":pre_bytes.len()}
                                ]
                            })).unwrap())
                        } else if path.ends_with("/config.json") {
                            ("200 OK", cfg_bytes.to_vec())
                        } else if path.ends_with("/model.safetensors") {
                            ("200 OK", weights_bytes.to_vec())
                        } else if path.ends_with("/vocab.json") || path.ends_with("/preprocessor_config.json") {
                            ("200 OK", b"{}".to_vec())
                        } else {
                            ("404 Not Found", b"no".to_vec())
                        };
                        let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                        let _ = s.write_all(head.as_bytes());
                        let _ = s.write_all(&body);
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(5)),
                Err(_) => break,
            }
        }
    });

    let ep = format!("http://{addr}");
    #[cfg(target_os = "windows")]
    {
        let add_out = Command::new(bin())
            .args(["models", "add", "owner/cli-m"])
            .env("TRACTUS_HOME", &home)
            .env("TRACTUS_MODELS_DIR", &models)
            .env("HF_ENDPOINT", &ep)
            .output()
            .unwrap();
        assert_eq!(add_out.status.code(), Some(2));

        let stale = models.join("old-stale");
        fs::create_dir_all(&stale).unwrap();
        fs::write(stale.join("config.json"), "{}").unwrap();
        let prune_out = Command::new(bin())
            .args(["models", "prune", "--yes", "--json"])
            .env("TRACTUS_HOME", &home)
            .env("TRACTUS_MODELS_DIR", &models)
            .output()
            .unwrap();
        assert!(prune_out.status.success());
        let pr: Value = serde_json::from_slice(&prune_out.stdout).unwrap();
        assert!(pr["removed"].is_array());
        let _ = &dest;
    }

    #[cfg(not(target_os = "windows"))]
    {
        let add_out = Command::new(bin())
            .args(["models", "add", "owner/cli-m"])
            .env("TRACTUS_HOME", &home)
            .env("TRACTUS_MODELS_DIR", &models)
            .env("HF_ENDPOINT", &ep)
            .output()
            .unwrap();
        assert!(add_out.status.success(), "stderr: {}", String::from_utf8_lossy(&add_out.stderr));
        let added: Value = serde_json::from_slice(&add_out.stdout).unwrap();
        let custom_id = added["id"].as_str().unwrap().to_string();
        assert_eq!(custom_id, "custom-owner-cli-m");

        let dl_out = Command::new(bin())
            .args(["models", "download", &custom_id, "--progress-json"])
            .env("TRACTUS_HOME", &home)
            .env("TRACTUS_MODELS_DIR", &models)
            .env("HF_ENDPOINT", &ep)
            .output()
            .unwrap();
        assert!(dl_out.status.success(), "stderr: {}", String::from_utf8_lossy(&dl_out.stderr));
        let dl_lines: Vec<Value> = String::from_utf8_lossy(&dl_out.stdout)
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert!(dl_lines.iter().any(|v| v["event"] == "done"));

        let stale = models.join("old-stale");
        fs::create_dir_all(&stale).unwrap();
        fs::write(stale.join("config.json"), "{}").unwrap();
        let prune_out = Command::new(bin())
            .args(["models", "prune", "--yes", "--json"])
            .env("TRACTUS_HOME", &home)
            .env("TRACTUS_MODELS_DIR", &models)
            .output()
            .unwrap();
        assert!(prune_out.status.success());
        let pr: Value = serde_json::from_slice(&prune_out.stdout).unwrap();
        assert_eq!(pr["removed"][0]["name"], "old-stale");

        let mv_out = Command::new(bin())
            .args(["models", "move", dest.to_str().unwrap(), "--yes"])
            .env("TRACTUS_HOME", &home)
            .env("TRACTUS_MODELS_DIR", &models)
            .output()
            .unwrap();
        assert!(mv_out.status.success());
        let mv: Value = serde_json::from_slice(&mv_out.stdout).unwrap();
        assert_eq!(mv["moved"], json!([custom_id]));

        let rm_out = Command::new(bin())
            .args(["models", "remove", &custom_id, "--yes"])
            .env("TRACTUS_HOME", &home)
            .env("TRACTUS_MODELS_DIR", &dest)
            .output()
            .unwrap();
        assert!(rm_out.status.success());
        let rm: Value = serde_json::from_slice(&rm_out.stdout).unwrap();
        assert_eq!(rm["removed"], true);
    }

    shut.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = (register_custom_entry, BTreeMap::<String, u64>::new, ModelWords::korean, Platform::Mac);
    let _ = TcpStream::connect(addr);
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn voices_cli_list_consent_and_forget_work_end_to_end() {
    let d = tmp("voices_cli");
    let home = d.join("home");
    let models = d.join("models");
    let mdir = home.join("meetings");
    fs::create_dir_all(&mdir).unwrap();
    fs::create_dir_all(&models).unwrap();

    let p1 = "01P1AAAAAAAAAAAAAAAAAAAAAA";
    let p2 = "01P2BBBBBBBBBBBBBBBBBBBBBB";
    let profiles = json!({
        "version": 1,
        "model": tractus_core::voices::MODEL_ID,
        "people": [
            {
                "id": p1,
                "name": "홍길동",
                "created_at": "2026-10-07T10:00:00+09:00",
                "consent": true,
                "samples": [{"embedding": [1.0, 0.0], "meeting_id": "m1", "added_at": "2026-10-07T10:00:00+09:00"}]
            },
            {
                "id": p2,
                "name": "김영희",
                "created_at": "2026-10-07T11:00:00+09:00",
                "consent": true,
                "samples": [{"embedding": [0.0, 1.0], "meeting_id": "m2", "added_at": "2026-10-07T11:00:00+09:00"}]
            }
        ]
    });
    fs::write(home.join("voices.json"), serde_json::to_string(&profiles).unwrap()).unwrap();

    let m1 = mdir.join("2026-10-01_m1_01M10000000000000000000000");
    fs::create_dir_all(&m1).unwrap();
    fs::write(
        m1.join("transcript.json"),
        serde_json::to_string_pretty(&json!({
            "schema_version": 2,
            "meeting_id": "01M10000000000000000000000",
            "title": "회의1",
            "created_at": "2026-10-01T10:00:00+09:00",
            "audio": {"file": "audio.ogg", "duration_sec": 5.0, "source": "x.wav", "sha256": "abc"},
            "asr": {"model": "m", "track": "lite", "runtime": "onnxruntime", "language": "auto", "hotwords": []},
            "speakers": {
                "S1": {"name": Value::Null, "suggested": {"person_id": p1, "name": "홍길동", "score": 0.9}},
                "S2": {"name": Value::Null, "dismissed": [p1]}
            },
            "diarization": Value::Null,
            "segments": [
                {"id": "s0001", "start": 0.0, "end": 2.0, "text": "가", "speaker": "S1"},
                {"id": "s0002", "start": 2.0, "end": 4.0, "text": "나", "speaker": "S2"}
            ]
        }))
        .unwrap(),
    )
    .unwrap();

    let m2 = mdir.join("2026-10-02_m2_01M20000000000000000000000");
    fs::create_dir_all(&m2).unwrap();
    fs::write(
        m2.join(".job.json"),
        serde_json::to_string_pretty(&json!({
            "meeting_id": "01M20000000000000000000000",
            "suggestions": {
                "S1": {"person_id": p1, "name": "홍길동", "score": 0.85},
                "S2": {"person_id": p2, "name": "김영희", "score": 0.88}
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let list_out = Command::new(bin())
        .args(["voices", "list", "--json"])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .output()
        .unwrap();
    assert!(list_out.status.success());
    let stdout_str = String::from_utf8_lossy(&list_out.stdout);
    assert!(!stdout_str.contains("embedding"), "stdout must never leak embeddings: {stdout_str}");
    let list_json: Value = serde_json::from_str(&stdout_str).unwrap();
    assert_eq!(list_json["people"].as_array().unwrap().len(), 2);
    assert_eq!(list_json["reenroll"], false);
    assert_eq!(list_json["model_present"], false);

    let no_consent = Command::new(bin())
        .args(["voices", "enroll", "01M10000000000000000000000", "S1", "--name=홍길동"])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .output()
        .unwrap();
    assert_eq!(no_consent.status.code(), Some(2));
    #[cfg(not(target_os = "windows"))]
    assert!(String::from_utf8_lossy(&no_consent.stderr).contains("동의"));

    let fg_out = Command::new(bin())
        .args(["voices", "forget", "--", p1])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .output()
        .unwrap();
    assert!(fg_out.status.success(), "stderr: {}", String::from_utf8_lossy(&fg_out.stderr));
    let fg_json: Value = serde_json::from_slice(&fg_out.stdout).unwrap();
    assert_eq!(fg_json["forgotten"], 1);

    let after_prof: Value = serde_json::from_str(&fs::read_to_string(home.join("voices.json")).unwrap()).unwrap();
    assert_eq!(after_prof["people"].as_array().unwrap().len(), 1);
    assert_eq!(after_prof["people"][0]["id"], p2);

    let tr1_after: Value = serde_json::from_str(&fs::read_to_string(m1.join("transcript.json")).unwrap()).unwrap();
    assert!(tr1_after["speakers"]["S1"].get("suggested").is_none());
    assert!(tr1_after["speakers"]["S2"].get("dismissed").is_none());

    let job2_after: Value = serde_json::from_str(&fs::read_to_string(m2.join(".job.json")).unwrap()).unwrap();
    assert!(job2_after["suggestions"].get("S1").is_none());
    assert!(job2_after["suggestions"].get("S2").is_some());

    let _ = fs::remove_dir_all(&d);
}

#[test]
fn index_command_syncs_and_rebuilds_keywords() {
    let d = tmp("index_cmd");
    let home = setup_fake_home(&d);
    let models = d.join("models");
    fs::create_dir_all(&models).unwrap();

    let out = Command::new(bin())
        .args(["index"])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("노트 1개"), "stdout: {stdout}");

    let rebuild = Command::new(bin())
        .args(["index", "--rebuild"])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .output()
        .unwrap();
    assert!(rebuild.status.success());
    let rebuild_out = String::from_utf8_lossy(&rebuild.stdout);
    assert!(rebuild_out.contains("노트 1개"), "stdout: {rebuild_out}");

    let _ = fs::remove_dir_all(&d);
}

#[test]
fn note_new_save_title_and_notes_list_work() {
    let d = tmp("notes_cli");
    let home = setup_fake_home(&d);
    let models = d.join("models");
    fs::create_dir_all(&models).unwrap();

    let out = Command::new(bin())
        .args(["note", "new", "--title", "아침 메모", "--body", "첫째 줄\n둘째 줄"])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let created: Value = serde_json::from_slice(&out.stdout).unwrap();
    let mid = created["meeting_id"].as_str().unwrap().to_string();
    let mdir = PathBuf::from(created["meeting_dir"].as_str().unwrap());
    assert!(mdir.join("transcript.json").is_file());
    assert!(mdir.join("transcript.md").is_file());

    let mut child = Command::new(bin())
        .args(["note", "new", "--json"])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(r#"{"title":"스탠드업","body":"진행 공유"}"#.as_bytes())
        .unwrap();
    let stdin_out = child.wait_with_output().unwrap();
    assert!(stdin_out.status.success());
    let created2: Value = serde_json::from_slice(&stdin_out.stdout).unwrap();
    assert!(created2["meeting_id"].as_str().is_some());

    let mut save_c = Command::new(bin())
        .args(["note", "save", &mid])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    save_c
        .stdin
        .take()
        .unwrap()
        .write_all(r#"{"body":"고친 본문"}"#.as_bytes())
        .unwrap();
    let save_out = save_c.wait_with_output().unwrap();
    assert!(save_out.status.success());
    let save_json: Value = serde_json::from_slice(&save_out.stdout).unwrap();
    assert_eq!(save_json["saved"], true);

    let mut title_c = Command::new(bin())
        .args(["note", "title", &mid])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    title_c
        .stdin
        .take()
        .unwrap()
        .write_all(r#"{"title":"바뀐 제목"}"#.as_bytes())
        .unwrap();
    let title_out = title_c.wait_with_output().unwrap();
    assert!(title_out.status.success());

    let list_out = Command::new(bin())
        .args(["notes", "list", "--json"])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .output()
        .unwrap();
    assert!(list_out.status.success());
    let list_json: Value = serde_json::from_slice(&list_out.stdout).unwrap();
    let notes = list_json["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 4);
    assert!(notes.iter().any(|n| n["meeting_id"] == mid && n["title"] == "바뀐 제목"));

    let _ = fs::remove_dir_all(&d);
}

#[test]
fn engines_transcribe_validation_and_recording_finish_work() {
    let d = tmp("engines_rec");
    let home = setup_fake_home(&d);
    let models = d.join("models");
    fs::create_dir_all(&models).unwrap();

    let eng_out = Command::new(bin())
        .args(["engines", "--json"])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .output()
        .unwrap();
    assert!(eng_out.status.success(), "stderr: {}", String::from_utf8_lossy(&eng_out.stderr));
    let eng_json: Value = serde_json::from_slice(&eng_out.stdout).unwrap();
    assert!(!eng_json["engines"].as_array().unwrap().is_empty());

    let bad = Command::new(bin())
        .args(["transcribe"])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2));

    let wav_path = d.join("sample.wav");
    let mut wav = b"RIFF".to_vec();
    wav.extend(36u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
    wav.extend([16000u32, 32000].iter().flat_map(|v| v.to_le_bytes()));
    wav.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
    wav.extend(b"data");
    wav.extend(0u32.to_le_bytes());
    fs::write(&wav_path, wav).unwrap();

    let miss = Command::new(bin())
        .args(["transcribe", wav_path.to_str().unwrap(), "--progress-json"])
        .env("TRACTUS_HOME", &home)
        .env("TRACTUS_MODELS_DIR", &models)
        .output()
        .unwrap();
    assert_eq!(miss.status.code(), Some(2));
    let miss_ev: Value = serde_json::from_str(
        String::from_utf8_lossy(&miss.stdout).lines().last().unwrap(),
    )
    .unwrap();
    assert_eq!(miss_ev["event"], "error");

    if tractus_core::audio::find_ffmpeg(None).is_some() {
        let rec = home.join("recordings").join("01REC_TEST");
        fs::create_dir_all(&rec).unwrap();
        let data = vec![0u8; 96000];
        let mut rw = b"RIFF".to_vec();
        rw.extend((36 + data.len() as u32).to_le_bytes());
        rw.extend(b"WAVEfmt ");
        rw.extend(16u32.to_le_bytes());
        rw.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
        rw.extend([48000u32, 96000].iter().flat_map(|v| v.to_le_bytes()));
        rw.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
        rw.extend(b"data");
        rw.extend((data.len() as u32).to_le_bytes());
        rw.extend(data);
        fs::write(rec.join("mic.wav"), rw).unwrap();
        fs::write(
            rec.join("recording.json"),
            json!({
                "schema_version": 1,
                "started_at": "2026-10-07T10:00:00+09:00",
                "duration": 1.0,
                "tracks": { "mic": "mic.wav" },
                "marks": []
            })
            .to_string(),
        )
        .unwrap();

        let fin = Command::new(bin())
            .args([
                "recording",
                "finish",
                rec.to_str().unwrap(),
                "--title",
                "녹음 완료 시험",
                "--progress-json",
            ])
            .env("TRACTUS_HOME", &home)
            .env("TRACTUS_MODELS_DIR", &models)
            .output()
            .unwrap();
        assert!(
            fin.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&fin.stderr)
        );
        let events: Vec<Value> = String::from_utf8_lossy(&fin.stdout)
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let done = events.last().unwrap();
        assert_eq!(done["event"], "done");
        let note_dir = PathBuf::from(done["meeting_dir"].as_str().unwrap());
        assert!(note_dir.join("audio.ogg").is_file());
        assert!(note_dir.join("tracks").join("mic.wav").is_file());
        let tr: Value = serde_json::from_str(
            &fs::read_to_string(note_dir.join("transcript.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(tr["state"], "recorded");
        assert!(!rec.exists());
    }

    let _ = fs::remove_dir_all(&d);
}

fn run_cli_with_stdin(
    home: &Path,
    args: &[&str],
    stdin_body: Option<&str>,
) -> std::process::Output {
    let mut cmd = Command::new(bin());
    cmd.args(args)
        .env("TRACTUS_HOME", home)
        .env("TRACTUS_MODELS_DIR", home.join("models"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin_body.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    let mut child = cmd.spawn().unwrap();
    if let Some(body) = stdin_body {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(body.as_bytes()).unwrap();
    }
    child.wait_with_output().unwrap()
}

fn parse_stdout_json(out: &std::process::Output) -> Value {
    let s = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str(s.trim()).unwrap_or_else(|e| {
        panic!(
            "stdout not valid JSON: {e}\nstdout: {s}\nstderr: {}",
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

#[test]
fn folders_note_meta_glossary_and_marks_subcommands_work() {
    let d = tmp("cli_step2_meta");
    let home = setup_fake_home(&d);

    let out = run_cli_with_stdin(&home, &["folders", "create", "--name", "업무"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let work_id = parse_stdout_json(&out)["folder"]["id"].as_str().unwrap().to_string();

    let out = run_cli_with_stdin(
        &home,
        &["folders", "create", "--name", "주간", "--parent", "업무"],
        None,
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let sub_id = parse_stdout_json(&out)["folder"]["id"].as_str().unwrap().to_string();

    let out = run_cli_with_stdin(&home, &["folders", "list", "--json"], None);
    assert!(out.status.success());
    assert_eq!(parse_stdout_json(&out)["folders"].as_array().unwrap().len(), 2);

    let out = run_cli_with_stdin(&home, &["folders", "rename", &sub_id, "--name", "정례"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(parse_stdout_json(&out)["folder"]["name"], "정례");

    let out = run_cli_with_stdin(&home, &["folders", "move", &sub_id, "--parent", "none"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(parse_stdout_json(&out)["folder"]["parent"].is_null());

    let out = run_cli_with_stdin(
        &home,
        &["note", "new", "--title", "정리 노트", "--body", "메모 본문"],
        None,
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let created = parse_stdout_json(&out);
    let mid = created["meeting_id"].as_str().unwrap().to_string();
    let ndir = PathBuf::from(created["meeting_dir"].as_str().unwrap());

    let meta_body = json!({"favorite": true, "tags": [" #중요 ", "주간"], "folder": work_id}).to_string();
    let out = run_cli_with_stdin(&home, &["note", "meta", &mid], Some(&meta_body));
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let meta = parse_stdout_json(&out);
    assert_eq!(meta["favorite"], true);
    assert_eq!(meta["tags"], json!(["중요", "주간"]));
    assert_eq!(meta["folder"], work_id);

    let out = run_cli_with_stdin(
        &home,
        &["notes", "list", "--json", "--favorite", "--tag", "중요", "--folder", &work_id],
        None,
    );
    assert!(out.status.success());
    assert_eq!(parse_stdout_json(&out)["notes"].as_array().unwrap().len(), 1);

    let out = run_cli_with_stdin(&home, &["folders", "delete", &work_id], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(parse_stdout_json(&out)["moved_notes"], 1);

    fs::write(
        ndir.join("memos.json"),
        serde_json::to_string_pretty(&json!([
            {"t": 2.0, "kind": "memo", "text": "원래 메모"},
            {"t": 5.0, "kind": "bookmark", "text": null}
        ]))
        .unwrap(),
    )
    .unwrap();
    let marks_req = json!({"marks": [{"t": 2.0, "kind": "memo", "text": "수정 메모"}]}).to_string();
    let out = run_cli_with_stdin(&home, &["marks", &mid, "save"], Some(&marks_req));
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let saved_marks = parse_stdout_json(&out);
    assert_eq!(saved_marks["marks"].as_array().unwrap().len(), 1);
    assert_eq!(saved_marks["marks"][0]["text"], "수정 메모");

    let bad_marks = json!({"marks": [{"t": 99.0, "kind": "memo", "text": "없는 시각"}]}).to_string();
    let out = run_cli_with_stdin(&home, &["marks", &mid, "save"], Some(&bad_marks));
    assert_eq!(out.status.code(), Some(2));

    let out = run_cli_with_stdin(&home, &["glossary", "add", "--", "-dash", "Qwen3"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(parse_stdout_json(&out), json!({"added": 2, "skipped": 0}));

    let out = run_cli_with_stdin(&home, &["glossary", "list", "--json"], None);
    assert!(out.status.success());
    assert_eq!(
        parse_stdout_json(&out)["terms"],
        json!(["Qwen3", "-dash"])
    );

    let out = run_cli_with_stdin(&home, &["glossary", "rename", "Qwen3", "Qwen3ASR"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(parse_stdout_json(&out)["changed"], true);

    let out = run_cli_with_stdin(&home, &["glossary", "remove", "--", "-dash"], None);
    assert!(out.status.success());
    assert_eq!(parse_stdout_json(&out)["removed"], 1);

    let out = run_cli_with_stdin(&home, &["glossary", "rename", "Qwen3ASR", ""], None);
    assert_eq!(out.status.code(), Some(2));

    let _ = fs::remove_dir_all(&d);
}

#[test]
fn speakers_segments_render_export_and_obsidian_subcommands_work() {
    let d = tmp("cli_step2_edit");
    let home = setup_fake_home(&d);
    let mid = "01TEST20000000000000000000";
    let ndir = home
        .join("meetings")
        .join(format!("2026-12-04_테스트_회의_{mid}"));
    fs::create_dir_all(ndir.join("summaries")).unwrap();
    fs::write(ndir.join("audio.ogg"), b"OggS fake audio").unwrap();
    let tr = json!({
        "schema_version": 2,
        "meeting_id": mid,
        "title": "테스트 회의",
        "created_at": "2026-12-04T10:00:00+09:00",
        "updated_at": "2026-12-04T10:00:00+09:00",
        "audio": {
            "file": "audio.ogg",
            "duration_sec": 12.5,
            "source": "recorded",
            "sha256": null,
        },
        "asr": {
            "model": "qwen3-asr-0.6b",
            "track": "fast",
            "engine": "qwen3",
            "runtime": "mlx",
            "language": "ko",
            "hotwords": [],
        },
        "diarization": null,
        "speakers": {
            "S1": {"name": null, "suggested": {"person_id": "p1", "name": "홍길동", "score": 0.9}},
            "S2": {"name": null},
        },
        "segments": [
            {"id": "s0001", "start": 0.0, "end": 5.0, "text": "안녕 하세요", "lang": "ko", "speaker": "S1", "corrected_text": null, "words": null},
            {"id": "s0002", "start": 5.0, "end": 12.5, "text": "반갑습니다", "lang": "ko", "speaker": "S2", "corrected_text": null, "words": null},
        ],
    });
    fs::write(
        ndir.join("transcript.json"),
        serde_json::to_string_pretty(&tr).unwrap(),
    )
    .unwrap();
    fs::write(
        ndir.join("memos.json"),
        serde_json::to_string_pretty(&json!([{"t": 1.0, "kind": "memo", "text": "첫 메모"}]))
            .unwrap(),
    )
    .unwrap();
    fs::write(
        ndir.join("summaries").join("brief.json"),
        serde_json::to_string_pretty(&json!({
            "schema_version": 2,
            "template": "brief",
            "template_name": "간단 요약",
            "meeting_id": mid,
            "title": "테스트 회의",
            "provider": "openai",
            "model": "gpt-4o-mini",
            "generated_at": "2026-12-04T10:05:00+09:00",
            "overview": "핵심 내용 요약",
            "sections": [],
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        ndir.join("summaries").join("brief.md"),
        "---\nmeeting_id: 01TEST20000000000000000000\ntemplate: brief\n---\n\n# 간단 요약\n\n핵심 내용 요약\n",
    )
    .unwrap();

    let out = run_cli_with_stdin(&home, &["speakers", mid, "list", "--json"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let spks = parse_stdout_json(&out);
    assert_eq!(spks["speakers"].as_array().unwrap().len(), 2);

    let out = run_cli_with_stdin(&home, &["speakers", mid, "dismiss", "S1"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let out = run_cli_with_stdin(&home, &["speakers", mid, "rename", "S1", "홍길동"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let out = run_cli_with_stdin(&home, &["speakers", mid, "set", "s0002", "S1"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let out = run_cli_with_stdin(&home, &["speakers", mid, "rename", "S1", ""], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

    let edit_req = json!({"edits": [{"id": "s0001", "text": "안녕하세요"}]}).to_string();
    let out = run_cli_with_stdin(&home, &["segments", mid, "edit"], Some(&edit_req));
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(parse_stdout_json(&out)["changed"], 1);
    let updated_tr: Value =
        serde_json::from_str(&fs::read_to_string(ndir.join("transcript.json")).unwrap()).unwrap();
    assert_eq!(updated_tr["segments"][0]["corrected_text"], "안녕하세요");

    let out = run_cli_with_stdin(&home, &["render", mid], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(parse_stdout_json(&out)["rendered"], 1);

    let out = run_cli_with_stdin(&home, &["render", "--all"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(parse_stdout_json(&out)["rendered"], 4);
    assert!(ndir.join("transcript.md").is_file());
    assert!(ndir.join("transcript.vtt").is_file());

    let txt_out = d.join("out.txt");
    let out = run_cli_with_stdin(
        &home,
        &["export", mid, "--format", "txt", "--out", txt_out.to_str().unwrap()],
        None,
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(txt_out.is_file());
    assert!(fs::read_to_string(&txt_out).unwrap().contains("안녕하세요"));

    let out = run_cli_with_stdin(
        &home,
        &["export", mid, "--format", "txt", "--out", txt_out.to_str().unwrap()],
        None,
    );
    assert_eq!(out.status.code(), Some(1));
    let out = run_cli_with_stdin(
        &home,
        &["export", mid, "--format", "txt", "--out", txt_out.to_str().unwrap(), "--force"],
        None,
    );
    assert!(out.status.success());

    let md_out = d.join("sum_only.md");
    let out = run_cli_with_stdin(
        &home,
        &[
            "export",
            mid,
            "--format",
            "md",
            "--summary",
            "brief",
            "--parts",
            "",
            "--out",
            md_out.to_str().unwrap(),
        ],
        None,
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let md_txt = fs::read_to_string(&md_out).unwrap();
    assert!(md_txt.contains("핵심 내용 요약"));
    assert!(!md_txt.contains("안녕하세요"));

    let docx_out = d.join("note.docx");
    let out = run_cli_with_stdin(
        &home,
        &["export", mid, "--format", "docx", "--out", docx_out.to_str().unwrap()],
        None,
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(docx_out.is_file());

    let bundle_out = d.join("note.zip");
    let out = run_cli_with_stdin(
        &home,
        &["export", mid, "--format", "bundle", "--out", bundle_out.to_str().unwrap()],
        None,
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(bundle_out.is_file());

    let out = run_cli_with_stdin(
        &home,
        &[
            "export",
            mid,
            "--format",
            "md",
            "--parts",
            "nope",
            "--out",
            d.join("bad.md").to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(out.status.code(), Some(2));

    let vault = d.join("vault");
    fs::create_dir_all(&vault).unwrap();
    let out = run_cli_with_stdin(
        &home,
        &["obsidian", mid, "--vault", vault.to_str().unwrap(), "--summary", "brief", "--audio"],
        None,
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let obs = parse_stdout_json(&out);
    assert_eq!(obs["status"], "created");
    assert!(Path::new(obs["path"].as_str().unwrap()).is_file());
    assert!(obs["audio"].as_str().is_some());

    let out = run_cli_with_stdin(
        &home,
        &["obsidian", mid, "--vault", vault.to_str().unwrap(), "--summary", "brief", "--audio"],
        None,
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(parse_stdout_json(&out)["status"], "unchanged");

    let _ = fs::remove_dir_all(&d);
}

fn spawn_mock_openai_server() -> (String, Arc<std::sync::atomic::AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().unwrap();
    let shut = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let shut_c = Arc::clone(&shut);
    std::thread::spawn(move || {
        listener.set_nonblocking(true).ok();
        while !shut_c.load(std::sync::atomic::Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut s, _)) => {
                    let _ = s.set_nonblocking(false);
                    std::thread::spawn(move || {
                        let mut reader = BufReader::new(s.try_clone().unwrap());
                        let mut req_line = String::new();
                        if reader.read_line(&mut req_line).is_err() {
                            return;
                        }
                        let mut content_len = 0usize;
                        loop {
                            let mut hdr = String::new();
                            match reader.read_line(&mut hdr) {
                                Ok(0) | Err(_) => break,
                                Ok(_) => {
                                    let trimmed = hdr.trim();
                                    if trimmed.is_empty() {
                                        break;
                                    }
                                    if let Some((k, v)) = trimmed.split_once(':') {
                                        if k.eq_ignore_ascii_case("content-length") {
                                            content_len = v.trim().parse().unwrap_or(0);
                                        }
                                    }
                                }
                            }
                        }
                        let mut body_bytes = vec![0u8; content_len];
                        if content_len > 0 {
                            let _ = std::io::Read::read_exact(&mut reader, &mut body_bytes);
                        }
                        let req_json: Value =
                            serde_json::from_slice(&body_bytes).unwrap_or(Value::Null);
                        let path = req_line.split_whitespace().nth(1).unwrap_or("");
                        if path.ends_with("/models") {
                            let body = serde_json::to_vec(&json!({
                                "data": [{"id": "models/gpt-test"}, {"id": "gpt-alpha"}]
                            }))
                            .unwrap();
                            let head = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = s.write_all(head.as_bytes());
                            let _ = s.write_all(&body);
                            return;
                        }
                        if req_json.get("stream").and_then(Value::as_bool) == Some(true) {
                            let c1 = json!({"choices": [{"delta": {"content": "일정은 [s0001]에서 "}}]});
                            let c2 = json!({"choices": [{"delta": {"content": "확인했습니다."}}]});
                            let sse = format!("data: {c1}\n\ndata: {c2}\n\ndata: [DONE]\n\n");
                            let head = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                sse.len()
                            );
                            let _ = s.write_all(head.as_bytes());
                            let _ = s.write_all(sse.as_bytes());
                            return;
                        }
                        let schema_name = req_json
                            .pointer("/response_format/json_schema/name")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let sys_text = req_json["messages"][0]["content"].as_str().unwrap_or("");
                        let usr_text = req_json["messages"][1]["content"].as_str().unwrap_or("");
                        let content = if schema_name == "MeetingSummary"
                            || sys_text.contains("\"MeetingSummary\"")
                        {
                            serde_json::to_string(&json!({
                                "title": "일정 논의",
                                "summary": "핵심 일정을 논의했습니다.",
                                "topics": [{"title": "주제", "segment_ids": ["s0001"]}],
                                "decisions": [],
                                "action_items": [],
                            }))
                            .unwrap()
                        } else if schema_name == "GenericSummary"
                            || sys_text.contains("\"GenericSummary\"")
                        {
                            serde_json::to_string(&json!({
                                "title": "간단 요약",
                                "overview": "간단한 요약입니다.",
                                "sections": [{
                                    "heading": "요점",
                                    "style": "bullets",
                                    "items": [{"text": "핵심 논의", "segment_ids": ["s0001"], "owner": null, "due": null}]
                                }]
                            }))
                            .unwrap()
                        } else if schema_name == "Minutes" || sys_text.contains("\"Minutes\"") {
                            serde_json::to_string(&json!({
                                "agenda": "주간 회의",
                                "summary": [{"text": "일정을 정리했습니다.", "segment_ids": ["s0001"]}],
                                "topics": [{
                                    "title": "주제",
                                    "open": false,
                                    "background": [],
                                    "discussed": [{"text": "테스트 논의", "segment_ids": ["s0001"]}],
                                    "agreed": [],
                                    "points": [],
                                    "approach": []
                                }],
                                "actions": [],
                                "next_meeting": []
                            }))
                            .unwrap()
                        } else if schema_name == "Polish"
                            || usr_text.contains("고칠 수 있는 문장")
                        {
                            serde_json::to_string(&json!({
                                "edits": [{"id": "s0001", "text": "안녕하세요 일정 확인합시다", "kind": "style"}]
                            }))
                            .unwrap()
                        } else {
                            "OK".to_string()
                        };
                        let resp =
                            serde_json::to_vec(&json!({"choices": [{"message": {"content": content}}]}))
                                .unwrap();
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            resp.len()
                        );
                        let _ = s.write_all(head.as_bytes());
                        let _ = s.write_all(&resp);
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });
    (format!("http://{addr}/v1"), shut)
}

#[test]
fn search_templates_summaries_and_minutes_offline_subcommands_work() {
    let d = tmp("cli_step3_offline");
    let home = setup_fake_home(&d);

    let out = run_cli_with_stdin(
        &home,
        &["note", "new", "--title", "검색 대상 회의", "--body", "xyzzy987unique 확인"],
        None,
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let created = parse_stdout_json(&out);
    let mid = created["meeting_id"].as_str().unwrap().to_string();

    let out = run_cli_with_stdin(&home, &["search", "xyzzy987unique", "--json"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let sres = parse_stdout_json(&out);
    assert_eq!(sres["hits"].as_array().unwrap().len(), 1);
    assert_eq!(sres["hits"][0]["meeting_id"], mid);

    let out = run_cli_with_stdin(&home, &["search", "xyzzy987unique"], None);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("검색 대상 회의"));

    let out = run_cli_with_stdin(&home, &["search", "xyzzy987unique", "--favorite", "--json"], None);
    assert!(out.status.success());
    assert_eq!(parse_stdout_json(&out)["hits"].as_array().unwrap().len(), 0);

    let out = run_cli_with_stdin(&home, &["search", "키워드", "--from", "bad-date"], None);
    assert_eq!(out.status.code(), Some(2));

    let out = run_cli_with_stdin(&home, &["templates", "list", "--json"], None);
    assert!(out.status.success());
    let base_len = parse_stdout_json(&out)["templates"].as_array().unwrap().len();
    assert!(base_len >= 5);

    let out = run_cli_with_stdin(
        &home,
        &["templates", "save", "--name", "내 요약 방식", "--description", "짧은 설명"],
        Some(r#"{"prompt":"핵심만 두 줄로 적어 주세요"}"#),
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let saved_tpl = parse_stdout_json(&out);
    let tid = saved_tpl["id"].as_str().unwrap().to_string();

    let out = run_cli_with_stdin(
        &home,
        &["templates", "save", "--id", &tid, "--name", "바뀐 이름"],
        Some(r#"{"prompt":"세 줄 요약"}"#),
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(parse_stdout_json(&out)["name"], "바뀐 이름");

    let out = run_cli_with_stdin(&home, &["templates", "delete", &tid], None);
    assert!(out.status.success());
    assert_eq!(parse_stdout_json(&out)["deleted"], tid);

    let out = run_cli_with_stdin(&home, &["templates", "delete", "brief"], None);
    assert_eq!(out.status.code(), Some(2));

    let out = run_cli_with_stdin(&home, &["summaries", &mid, "list", "--json"], None);
    assert!(out.status.success());
    assert!(parse_stdout_json(&out)["summaries"].as_array().unwrap().is_empty());

    let out = run_cli_with_stdin(&home, &["summaries", &mid, "delete", "brief"], None);
    assert_eq!(out.status.code(), Some(2));

    let out = run_cli_with_stdin(&home, &["minutes", &mid, "show"], None);
    assert!(out.status.success());
    assert!(parse_stdout_json(&out)["minutes"].is_null());

    let out = run_cli_with_stdin(
        &home,
        &["minutes", &mid, "save"],
        Some(r#"{"minutes":{"agenda":"a"}}"#),
    );
    assert_eq!(out.status.code(), Some(2));

    let _ = fs::remove_dir_all(&d);
}

#[test]
fn llm_summarize_ask_and_polish_work_with_mock_http() {
    let d = tmp("cli_step3_llm");
    let home = setup_fake_home(&d);
    let mid = "01TEST30000000000000000000";
    let ndir = home
        .join("meetings")
        .join(format!("2026-12-04_모의_회의_{mid}"));
    fs::create_dir_all(&ndir).unwrap();
    let tr = json!({
        "schema_version": 2,
        "meeting_id": mid,
        "title": "모의 회의",
        "created_at": "2026-12-04T10:00:00+09:00",
        "updated_at": "2026-12-04T10:00:00+09:00",
        "audio": {"file": "audio.ogg", "duration_sec": 8.0, "source": "recorded", "sha256": null},
        "asr": {"model": "qwen3-asr-0.6b", "track": "fast", "engine": "qwen3", "runtime": "mlx", "language": "ko", "hotwords": []},
        "diarization": null,
        "speakers": {"S1": {"name": null}},
        "segments": [
            {"id": "s0001", "start": 0.0, "end": 8.0, "text": "안녕 하세요 일정 확인합시다", "lang": "ko", "speaker": "S1", "corrected_text": null, "words": null}
        ]
    });
    fs::write(ndir.join("transcript.json"), serde_json::to_string_pretty(&tr).unwrap()).unwrap();

    let (base_url, shut) = spawn_mock_openai_server();
    let run_llm_cli = |args: &[&str], stdin_body: Option<&str>| -> std::process::Output {
        let mut cmd = Command::new(bin());
        cmd.args(args)
            .env("TRACTUS_HOME", &home)
            .env("TRACTUS_MODELS_DIR", home.join("models"))
            .env("TRACTUS_LLM_PROVIDER", "custom")
            .env("TRACTUS_LLM_BASE_URL", &base_url)
            .env("TRACTUS_LLM_MODEL", "gpt-test")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if stdin_body.is_some() {
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }
        let mut child = cmd.spawn().unwrap();
        if let Some(body) = stdin_body {
            child.stdin.take().unwrap().write_all(body.as_bytes()).unwrap();
        }
        child.wait_with_output().unwrap()
    };

    let out = run_llm_cli(&["llm", "test"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let test_res = parse_stdout_json(&out);
    assert_eq!(test_res["ok"], true);
    assert_eq!(test_res["model"], "gpt-test");

    let out = run_llm_cli(&["llm", "models"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(parse_stdout_json(&out)["models"], json!(["gpt-alpha", "gpt-test"]));

    let out = run_llm_cli(&["summarize", mid, "--progress-json"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(ndir.join("summary.json").is_file());

    let out = run_llm_cli(&["summarize", mid, "--template", "brief", "--progress-json"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(ndir.join("summaries").join("brief.json").is_file());

    let out = run_llm_cli(&["summarize", mid, "--template", "minutes", "--progress-json"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(ndir.join("summaries").join("minutes.json").is_file());

    let out = run_llm_cli(&["summaries", mid, "list", "--json"], None);
    assert!(out.status.success());
    assert_eq!(parse_stdout_json(&out)["summaries"].as_array().unwrap().len(), 3);

    let out = run_llm_cli(&["summaries", mid, "delete", "brief"], None);
    assert!(out.status.success());
    assert!(!ndir.join("summaries").join("brief.json").exists());

    let out = run_llm_cli(&["minutes", mid, "show"], None);
    assert!(out.status.success());
    let min_show = parse_stdout_json(&out);
    assert_eq!(min_show["minutes"]["agenda"], "주간 회의");

    let out = run_llm_cli(
        &["ask", "일정이 언제인가요?", "--meeting", mid, "--save", "--progress-json"],
        None,
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let ask_events: Vec<Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let done = ask_events.iter().find(|v| v["event"] == "done").unwrap();
    assert_eq!(done["no_evidence"], false);
    assert_eq!(done["citations"].as_array().unwrap().len(), 1);
    assert!(ndir.join("chat.json").is_file());

    let out = run_llm_cli(&["polish", mid, "run", "--progress-json"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(ndir.join("polish.json").is_file());

    let out = run_llm_cli(&["polish", mid, "show"], None);
    assert!(out.status.success());
    let suggs = parse_stdout_json(&out);
    assert_eq!(suggs["suggestions"].as_array().unwrap().len(), 1);

    let out = run_llm_cli(&["polish", mid, "accept"], Some(r#"{"ids":["s0001"]}"#));
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let accepted = parse_stdout_json(&out);
    assert_eq!(accepted["changed"], 1);
    assert_eq!(accepted["remaining"], 0);

    shut.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = fs::remove_dir_all(&d);
}
