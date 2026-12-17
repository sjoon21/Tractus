use crate::i18n::{t, tv};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const PROTOCOL_VERSION: &str = "2025-11-25";
const CALL_TIMEOUT: Duration = Duration::from_secs(120);

type Pending = Arc<Mutex<HashMap<u64, Sender<Result<Value, String>>>>>;

#[derive(Clone, Debug, PartialEq)]
pub struct Spawn {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
}

struct Conn {
    spec: Spawn,
    child: Child,
    stdin: ChildStdin,
    pending: Pending,
    alive: Arc<AtomicBool>,
}

impl Drop for Conn {
    fn drop(&mut self) {
        crate::procs::kill_tree(&mut self.child);
        let _ = self.child.wait();
    }
}

pub struct McpClient {
    spawn: Mutex<Spawn>,
    conn: Mutex<Option<Conn>>,
    next_id: AtomicU64,
}

impl McpClient {
    pub fn new(spawn: Spawn) -> Self {
        Self { spawn: Mutex::new(spawn), conn: Mutex::new(None), next_id: AtomicU64::new(1) }
    }

    pub fn set_spawn(&self, spawn: Spawn) {
        *self.spawn.lock().unwrap() = spawn;
    }

    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn call_tool(&self, name: &str, arguments: Value) -> Result<Value, String> {
        let params = json!({"name": name, "arguments": arguments});
        match self.request("tools/call", params.clone()) {
            Err(e) if e == disconnected() => self.request("tools/call", params),
            r => r,
        }
    }

    fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let rx = {
            let mut guard = self.conn.lock().unwrap();
            let spec = self.spawn.lock().unwrap().clone();
            if !guard.as_ref().is_some_and(|c| c.alive.load(Ordering::SeqCst) && c.spec == spec) {
                *guard = None;
                *guard = Some(connect(spec, self.next_id.fetch_add(1, Ordering::Relaxed))?);
            }
            let conn = guard.as_mut().unwrap();
            let (tx, rx) = channel();
            conn.pending.lock().unwrap().insert(id, tx);
            if !conn.alive.load(Ordering::SeqCst) {
                conn.pending.lock().unwrap().remove(&id);
                *guard = None;
                return Err(disconnected());
            }
            if let Err(e) = send(&mut conn.stdin, &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})) {
                *guard = None;
                return Err(if e.kind() == std::io::ErrorKind::BrokenPipe { disconnected() } else { e.to_string() });
            }
            rx
        };
        wait(rx)
    }
}

fn connect(spec: Spawn, id: u64) -> Result<Conn, String> {
    let mut cmd = crate::procs::command(&spec.program);
    cmd.args(&spec.args).envs(spec.env.iter().cloned()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
    if let Some(cwd) = &spec.cwd {
        cmd.current_dir(cwd);
    }
    let mut child = crate::procs::spawn(&mut cmd).map_err(|e| tv("스마트 검색을 시작하지 못했습니다 ({path})\n{e}", &[("path", spec.program.display().to_string()), ("e", e.to_string())]))?;
    let stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let pending: Pending = Arc::default();
    let alive = Arc::new(AtomicBool::new(true));
    {
        let (pending, alive) = (pending.clone(), alive.clone());
        std::thread::spawn(move || read_loop(BufReader::new(stdout), &pending, &alive));
    }

    let (tx, rx) = channel();
    pending.lock().unwrap().insert(id, tx);
    let init = json!({"jsonrpc": "2.0", "id": id, "method": "initialize", "params": {
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {},
        "clientInfo": {"name": "tractus-app", "version": env!("CARGO_PKG_VERSION")}
    }});
    let mut conn = Conn { spec, child, stdin, pending, alive };
    send(&mut conn.stdin, &init).map_err(|e| tv("스마트 검색을 시작하지 못했습니다\n{e}", &[("e", e.to_string())]))?;
    wait(rx).map_err(|e| tv("스마트 검색을 시작하지 못했습니다\n{e}", &[("e", e.to_string())]))?;
    send(&mut conn.stdin, &json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).map_err(|e| e.to_string())?;
    Ok(conn)
}

fn disconnected() -> String {
    t("검색 엔진이 종료되었습니다. 다시 검색하면 새로 시작합니다")
}

fn send(w: &mut impl Write, msg: &Value) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(msg)?;
    line.push(b'\n');
    w.write_all(&line)?;
    w.flush()
}

fn wait(rx: std::sync::mpsc::Receiver<Result<Value, String>>) -> Result<Value, String> {
    match rx.recv_timeout(CALL_TIMEOUT) {
        Ok(r) => r,
        Err(RecvTimeoutError::Timeout) => Err(t("검색 응답이 너무 늦습니다. 잠시 후 다시 시도하세요")),
        Err(RecvTimeoutError::Disconnected) => Err(disconnected()),
    }
}

fn read_loop(reader: impl BufRead, pending: &Pending, alive: &AtomicBool) {
    for line in reader.lines() {
        let Ok(line) = line else { break };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(id) = msg.get("id").and_then(Value::as_u64) else { continue };
        if msg.get("method").is_some() {
            continue;
        }
        let result = match msg.get("error") {
            Some(err) => Err(err.get("message").and_then(Value::as_str).map_or_else(|| t("검색 중 오류가 났습니다"), String::from)),
            None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
        };
        if let Some(tx) = pending.lock().unwrap().remove(&id) {
            let _ = tx.send(result);
        }
    }
    alive.store(false, Ordering::SeqCst);
    pending.lock().unwrap().clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    const FAKE: &str = r#"
import json, sys
print("not json noise", flush=True)
ready = False
for line in sys.stdin:
    m = json.loads(line)
    if m.get("method") == "initialize":
        assert m["params"]["protocolVersion"] == "2025-11-25"
        print(json.dumps({"jsonrpc": "2.0", "method": "notifications/message", "params": {}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": "2025-11-25", "capabilities": {}}}), flush=True)
    elif m.get("method") == "notifications/initialized":
        ready = True
    elif m.get("method") == "tools/call":
        name = m["params"]["name"]
        if not ready:
            print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32002, "message": "not initialized"}}), flush=True)
        elif name == "crash":
            sys.exit(3)
        elif name == "bad":
            print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32602, "message": "bad args"}}), flush=True)
        else:
            out = {"echo": m["params"]["arguments"], "pid": __import__("os").getpid()}
            print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": {"content": [{"type": "text", "text": json.dumps(out)}], "structuredContent": out, "isError": False}}), flush=True)
"#;

    #[cfg(unix)]
    fn client() -> McpClient {
        McpClient::new(Spawn { program: "/usr/bin/python3".into(), args: vec!["-c".into(), FAKE.into()], env: vec![], cwd: None })
    }

    #[cfg(unix)]
    #[test]
    fn handshake_then_tool_call() {
        let c = client();
        let r = c.call_tool("search_meetings", json!({"query": "예산", "limit": 3})).unwrap();
        assert_eq!(r["structuredContent"]["echo"]["query"], "예산");
        assert_eq!(r["isError"], false);
    }

    #[cfg(unix)]
    #[test]
    fn jsonrpc_error_is_err() {
        assert_eq!(client().call_tool("bad", json!({})).unwrap_err(), "bad args");
    }

    #[cfg(unix)]
    #[test]
    fn restarts_after_crash() {
        let c = client();
        let pid1 = c.call_tool("status", json!({})).unwrap()["structuredContent"]["pid"].clone();
        assert_eq!(c.call_tool("crash", json!({})).unwrap_err(), disconnected());
        let pid2 = c.call_tool("status", json!({})).unwrap()["structuredContent"]["pid"].clone();
        assert_ne!(pid1, pid2);
    }

    #[cfg(unix)]
    #[test]
    fn concurrent_calls_get_their_own_responses() {
        let c = Arc::new(client());
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let c = c.clone();
                std::thread::spawn(move || c.call_tool("status", json!({"i": i})).unwrap()["structuredContent"]["echo"]["i"].as_i64().unwrap())
            })
            .collect();
        let mut got: Vec<i64> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        got.sort();
        assert_eq!(got, (0..8).collect::<Vec<_>>());
    }

    #[cfg(unix)]
    #[test]
    fn set_spawn_does_not_wait_for_connect_and_takes_effect() {
        let slow = Spawn { program: "/usr/bin/python3".into(), args: vec!["-c".into(), format!("import time; time.sleep(2)\n{FAKE}")], env: vec![], cwd: None };
        let c = Arc::new(McpClient::new(slow));
        let warm = {
            let c = c.clone();
            std::thread::spawn(move || c.call_tool("status", json!({})).unwrap()["structuredContent"]["pid"].clone())
        };
        std::thread::sleep(Duration::from_millis(300));
        let t0 = std::time::Instant::now();
        c.set_spawn(client().spawn.into_inner().unwrap());
        assert!(t0.elapsed() < Duration::from_millis(100), "set_spawn이 {:?} 막힘", t0.elapsed());
        let old_pid = warm.join().unwrap();
        let new_pid = c.call_tool("status", json!({})).unwrap()["structuredContent"]["pid"].clone();
        assert_ne!(old_pid, new_pid);
    }

    #[test]
    fn missing_binary_is_clear_error() {
        let c = McpClient::new(Spawn { program: "/nonexistent/tractus".into(), args: vec![], env: vec![], cwd: None });
        assert!(c.call_tool("status", json!({})).unwrap_err().contains("스마트 검색을 시작하지 못했습니다"));
    }
}
