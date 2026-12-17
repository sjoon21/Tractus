use crate::i18n::{t, tv};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const STDERR_TAIL: usize = 20;

pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    cmd
}

pub fn cannot_run(program: &str, e: impl std::fmt::Display) -> String {
    if is_recorder(program) {
        tv("녹음 프로그램을 실행할 수 없습니다. 설정에서 tractus-rec 실행 파일 경로를 확인하세요 ({program})\n{e}", &[("program", program.to_string()), ("e", e.to_string())])
    } else {
        tv("Tractus 엔진을 실행할 수 없습니다. 설정에서 tractus 실행 파일 경로를 확인하세요 ({program})\n{e}", &[("program", program.to_string()), ("e", e.to_string())])
    }
}

fn is_recorder(program: &str) -> bool {
    Path::new(program).file_name().is_some_and(|n| n.to_string_lossy().starts_with("tractus-rec"))
}

pub fn spawn(cmd: &mut Command) -> std::io::Result<Child> {
    let child = cmd.spawn()?;
    #[cfg(windows)]
    if !is_recorder(&cmd.get_program().to_string_lossy()) {
        win::adopt(&child);
    }
    Ok(child)
}

// Quirk: Child::kill은 자손 프로세스를 끝내지 않는다.
pub fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    if matches!(child.try_wait(), Ok(None)) {
        let _ = command("taskkill").args(["/F", "/T", "/PID", &child.id().to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    let _ = child.kill();
}

pub fn log_exit<'a>(program: &str, code: Option<i32>, stderr: &str, args: impl IntoIterator<Item = &'a OsStr>) {
    if code == Some(0) && !is_recorder(program) {
        return;
    }
    let name = Path::new(program).file_name().map_or_else(|| program.to_string(), |n| n.to_string_lossy().into_owned());
    let stderr = hide_arg_files(stderr, args);
    let lines: Vec<&str> = stderr.lines().collect();
    let tail = lines[lines.len().saturating_sub(STDERR_TAIL)..].join("\n");
    let code = code.map_or_else(|| "none".to_string(), |c| c.to_string());
    crate::applog::write(&format!("{name} exited (code {code}){}{tail}", if tail.is_empty() { "" } else { ":\n" }));
}

fn hide_arg_files<'a>(stderr: &str, args: impl IntoIterator<Item = &'a OsStr>) -> String {
    args.into_iter()
        .filter_map(|a| a.to_str().filter(|a| a.contains(['/', '\\'])))
        .filter_map(|a| Path::new(a).extension().and(Path::new(a).file_name()).and_then(|n| n.to_str()).map(str::to_owned))
        .fold(stderr.to_string(), |s, n| s.replace(&n, "…"))
}

pub fn spawn_streaming(
    mut cmd: Command,
    tag: Map<String, Value>,
    emit: impl Fn(Value) + Send + Sync + 'static,
) -> Result<(ChildStdin, Arc<Mutex<Child>>), String> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let args: Vec<OsString> = cmd.get_args().map(OsStr::to_owned).collect();
    let mut child = spawn(cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())).map_err(|e| cannot_run(&program, e))?;
    let stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();

    let tail = Arc::new(Mutex::new(VecDeque::new()));
    let err_thread = {
        let tail = tail.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut t = tail.lock().unwrap();
                if t.len() == STDERR_TAIL {
                    t.pop_front();
                }
                t.push_back(line);
            }
        })
    };

    let child = Arc::new(Mutex::new(child));
    let waiter = child.clone();
    let with_tag = move |mut v: Map<String, Value>| {
        v.extend(tag.clone());
        Value::Object(v)
    };
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&line) {
                emit(with_tag(obj));
            }
        }
        let code = waiter.lock().unwrap().wait().ok().and_then(|s| s.code());
        let _ = err_thread.join();
        let stderr = tail.lock().unwrap().iter().cloned().collect::<Vec<String>>().join("\n");
        log_exit(&program, code, &stderr, args.iter().map(OsString::as_os_str));
        let Value::Object(exit) = json!({"event": "exit", "code": code, "stderr": stderr}) else { unreachable!() };
        emit(with_tag(exit));
    });
    Ok((stdin, child))
}

pub fn recorder_line(cmd: &str, text: Option<&str>, index: Option<u32>) -> Result<String, String> {
    let one_line = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    match (cmd, text, index) {
        ("bookmark" | "stop" | "pause" | "resume" | "mute" | "unmute", _, _) => Ok(format!("{cmd}\n")),
        ("memo", Some(t), _) if !t.trim().is_empty() => Ok(format!("memo {}\n", one_line(t))),
        ("memo", _, _) => Err(t("메모가 비어 있습니다")),
        ("mark_edit", Some(t), Some(i)) if !t.trim().is_empty() => Ok(format!("mark_edit {i} {}\n", one_line(t))),
        ("mark_edit", _, Some(i)) | ("mark_delete", _, Some(i)) => Ok(format!("mark_delete {i}\n")),
        _ => Err(tv("알 수 없는 녹음 명령: {cmd}", &[("cmd", cmd.to_string())])),
    }
}

pub struct Stoppable {
    stdin: ChildStdin,
    child: Arc<Mutex<Child>>,
    exited: Receiver<()>,
}

pub fn spawn_stoppable(cmd: Command, tag: Map<String, Value>, emit: impl Fn(Value) + Send + Sync + 'static) -> Result<Stoppable, String> {
    let (tx, exited) = channel();
    let (stdin, child) = spawn_streaming(cmd, tag, move |ev| {
        let exit = ev["event"] == "exit";
        emit(ev);
        if exit {
            let _ = tx.send(());
        }
    })?;
    Ok(Stoppable { stdin, child, exited })
}

impl Stoppable {
    pub fn send_stop(&mut self) {
        let _ = self.stdin.write_all(b"stop\n").and_then(|_| self.stdin.flush());
    }

    pub fn stop(mut self, wait: Duration) -> bool {
        self.send_stop();
        let Stoppable { stdin, child, exited } = self;
        drop(stdin);
        if exited.recv_timeout(wait).is_ok() {
            return true;
        }
        kill(&child);
        let _ = exited.recv_timeout(Duration::from_secs(1));
        false
    }

    pub fn kill(&self) {
        kill(&self.child);
    }
}

fn kill(child: &Mutex<Child>) {
    if let Ok(mut c) = child.try_lock() {
        kill_tree(&mut c);
    }
}

#[cfg(windows)]
mod win {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE};

    pub struct Job(HANDLE);
    // SAFETY: Job Object 핸들은 어느 스레드에서 써도 된다
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub fn new() -> Option<Job> {
            // SAFETY: 널 보안 속성·이름 없는 Job을 만들고, 크기를 맞춘 구조체를 넘긴다
            unsafe {
                let job = Job(CreateJobObjectW(std::ptr::null(), std::ptr::null()));
                if job.0.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
                (SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, &info as *const _ as *const _, size) != 0).then_some(job)
            }
        }

        pub fn assign(&self, child: &std::process::Child) -> bool {
            // SAFETY: child가 살아 있는 동안 그 핸들을 빌린다
            unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle() as HANDLE) != 0 }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: new에서 만든 핸들을 한 번만 닫는다
            unsafe { CloseHandle(self.0) };
        }
    }

    static APP_JOB: OnceLock<Option<Job>> = OnceLock::new();

    pub fn adopt(child: &std::process::Child) {
        match APP_JOB.get_or_init(Job::new) {
            Some(job) if job.assign(child) => {}
            _ => crate::applog::write("could not put a child process in the app job object"),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn log_hides_the_names_of_files_passed_as_arguments() {
        let args = ["transcribe", "/Users/kim/Downloads/김민수 면담.m4a", "--progress-json", "-m", "tractus.cli", "/Users/kim/Tractus"].map(OsStr::new);
        let err = "ffmpeg: /Users/kim/Downloads/김민수 면담.m4a: Invalid data\nFileNotFoundError: '/x/김민수 면담.m4a'";
        let got = hide_arg_files(err, args);
        assert!(!got.contains("김민수"), "{got}");
        assert!(got.contains("Invalid data") && got.contains("/Users/kim/Downloads/…"));
        assert_eq!(hide_arg_files("tractus.cli failed in /Users/kim/Tractus", args), "tractus.cli failed in /Users/kim/Tractus");
    }

    #[cfg(unix)]
    #[test]
    fn forwards_json_lines_with_tag_then_exit() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", r#"read cmd; echo '{"event":"stage","stage":"decode"}'; echo 'human text'; echo "got $cmd" >&2; echo '{"event":"progress","done":1,"total":2}'; exit 1"#]);
        let (tx, rx) = channel();
        let tag = json!({"job": "J1"}).as_object().unwrap().clone();
        let (mut stdin, _) = spawn_streaming(cmd, tag, move |v| tx.send(v).unwrap()).unwrap();
        stdin.write_all(b"stop\n").unwrap();
        let got: Vec<Value> = (0..3).map(|_| rx.recv_timeout(Duration::from_secs(5)).unwrap()).collect();
        assert_eq!(got[0], json!({"event": "stage", "stage": "decode", "job": "J1"}));
        assert_eq!(got[1]["done"], 1);
        assert_eq!(got[2], json!({"event": "exit", "code": 1, "stderr": "got stop", "job": "J1"}));
    }

    #[cfg(unix)]
    #[test]
    fn kill_ends_with_exit_event() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", r#"echo '{"event":"stage","stage":"retrieve"}'; exec sleep 30"#]);
        let (tx, rx) = channel();
        let (_stdin, child) = spawn_streaming(cmd, Map::new(), move |v| tx.send(v).unwrap()).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap()["stage"], "retrieve");
        child.lock().unwrap().kill().unwrap();
        let exit = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(exit["event"], "exit");
        assert_eq!(exit["code"], Value::Null);
        let _ = child.lock().unwrap().kill();
    }

    #[cfg(unix)]
    #[test]
    fn stoppable_stops_on_stop_line() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", r#"echo '{"event":"stage","stage":"live"}'; read cmd; echo '{"event":"done"}'"#]);
        let (tx, rx) = channel();
        let p = spawn_stoppable(cmd, Map::new(), move |v| tx.send(v).unwrap()).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap()["stage"], "live");
        assert!(p.stop(Duration::from_secs(5)));
        let got: Vec<Value> = rx.try_iter().collect();
        assert_eq!(got.iter().map(|v| v["event"].as_str().unwrap()).collect::<Vec<_>>(), ["done", "exit"]);
        assert_eq!(got[1]["code"], 0);
    }

    #[cfg(unix)]
    #[test]
    fn stoppable_is_killed_after_timeout() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", r#"trap '' TERM; echo '{"event":"stage","stage":"live"}'; exec sleep 30 < /dev/null"#]);
        let (tx, rx) = channel();
        let p = spawn_stoppable(cmd, Map::new(), move |v| tx.send(v).unwrap()).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap()["stage"], "live");
        let t = std::time::Instant::now();
        assert!(!p.stop(Duration::from_millis(300)));
        assert!(t.elapsed() < Duration::from_secs(3));
        let exit = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(exit["event"], "exit");
        assert_eq!(exit["code"], Value::Null);
    }

    #[test]
    #[ignore = "test_child가 하위 프로세스로 띄운다"]
    fn child_main() {
        let Ok(mode) = std::env::var("TRACTUS_TEST_CHILD") else { return };
        println!();
        let say = |v: Value| println!("{v}");
        match mode.as_str() {
            "json" => {
                let mut line = String::new();
                std::io::stdin().read_line(&mut line).unwrap();
                say(json!({"event": "stage", "stage": "decode"}));
                println!("human text");
                eprintln!("got {}", line.trim());
                say(json!({"event": "progress", "done": 1, "total": 2}));
                std::process::exit(1);
            }
            "stop" => {
                say(json!({"event": "stage", "stage": "live"}));
                let _ = std::io::stdin().read_line(&mut String::new());
                say(json!({"event": "done"}));
            }
            "sleep" => {
                say(json!({"event": "stage", "stage": "sleep"}));
                std::thread::sleep(Duration::from_secs(30));
            }
            "tree" => {
                #[allow(clippy::zombie_processes)]
                let grandchild = test_child("sleep").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
                say(json!({"event": "child", "pid": grandchild.id()}));
                std::thread::sleep(Duration::from_secs(30));
            }
            other => panic!("모르는 모드: {other}"),
        }
    }

    pub(crate) fn test_child(mode: &str) -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["procs::tests::child_main", "--exact", "--ignored", "--nocapture", "--test-threads=1", "-q"]).env("TRACTUS_TEST_CHILD", mode);
        cmd
    }

    fn killed(code: &Value) -> bool {
        if cfg!(windows) { code == 1 } else { code.is_null() }
    }

    #[test]
    fn child_streams_json_lines_then_exit_on_every_platform() {
        let (tx, rx) = channel();
        let tag = json!({"job": "J1"}).as_object().unwrap().clone();
        let (mut stdin, _) = spawn_streaming(test_child("json"), tag, move |v| tx.send(v).unwrap()).unwrap();
        stdin.write_all(b"stop\n").unwrap();
        let got: Vec<Value> = (0..3).map(|_| rx.recv_timeout(Duration::from_secs(20)).unwrap()).collect();
        assert_eq!(got[0], json!({"event": "stage", "stage": "decode", "job": "J1"}));
        assert_eq!(got[1]["done"], 1);
        assert_eq!(got[2], json!({"event": "exit", "code": 1, "stderr": "got stop", "job": "J1"}));
    }

    #[test]
    fn stop_and_kill_end_a_child_on_every_platform() {
        let (tx, rx) = channel();
        let (_stdin, child) = spawn_streaming(test_child("sleep"), Map::new(), move |v| tx.send(v).unwrap()).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap()["stage"], "sleep");
        kill(&child);
        let exit = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(exit["event"] == "exit" && killed(&exit["code"]), "{exit}");
        kill_tree(&mut child.lock().unwrap());

        let (tx, rx) = channel();
        let p = spawn_stoppable(test_child("stop"), Map::new(), move |v| tx.send(v).unwrap()).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap()["stage"], "live");
        assert!(p.stop(Duration::from_secs(10)));
        let got: Vec<Value> = rx.try_iter().collect();
        assert_eq!(got.iter().map(|v| v["event"].as_str().unwrap()).collect::<Vec<_>>(), ["done", "exit"]);
        assert_eq!(got[1]["code"], 0);

        let (tx, rx) = channel();
        let p = spawn_stoppable(test_child("sleep"), Map::new(), move |v| tx.send(v).unwrap()).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap()["stage"], "sleep");
        let t = std::time::Instant::now();
        assert!(!p.stop(Duration::from_millis(300)));
        assert!(t.elapsed() < Duration::from_secs(5));
        let exit = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(exit["event"] == "exit" && killed(&exit["code"]), "{exit}");
    }

    #[cfg(windows)]
    fn gone(pid: u64, timeout: Duration) -> bool {
        let t = std::time::Instant::now();
        while t.elapsed() < timeout {
            let out = command("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"]).output().unwrap();
            if !String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\"")) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        false
    }

    #[cfg(windows)]
    #[test]
    fn stop_ends_grandchildren_on_windows() {
        let (tx, rx) = channel();
        let (_stdin, child) = spawn_streaming(test_child("tree"), Map::new(), move |v| tx.send(v).unwrap()).unwrap();
        let pid = rx.recv_timeout(Duration::from_secs(20)).unwrap()["pid"].as_u64().unwrap();
        kill(&child);
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap()["event"], "exit");
        assert!(gone(pid, Duration::from_secs(10)), "손자 {pid}가 남았다");
    }

    #[cfg(windows)]
    #[test]
    fn closing_the_job_ends_children_and_grandchildren_on_windows() {
        let job = win::Job::new().expect("Job Object를 만든다");
        let mut child = test_child("tree").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        assert!(job.assign(&child));
        let pid = BufReader::new(child.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok)
            .find_map(|l| serde_json::from_str::<Value>(&l).ok().and_then(|v| v["pid"].as_u64()))
            .unwrap();
        drop(job);
        let t = std::time::Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(t.elapsed() < Duration::from_secs(10), "자식이 남았다");
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(gone(pid, Duration::from_secs(10)), "손자 {pid}가 남았다");
    }

    #[test]
    fn missing_program_is_error() {
        assert!(spawn_streaming(Command::new("/nonexistent/tractus-rec"), Map::new(), |_| {}).is_err());
    }

    #[test]
    #[ignore = "recorder/.build/release/tractus-rec가 필요하다 (cd recorder && swift build -c release)"]
    fn real_recorder_pause_resume_events() {
        use std::io::Write;
        let rec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recorder/.build/release/tractus-rec");
        let out = std::env::temp_dir().join(format!("tractus-rec-pause-{}", std::process::id()));
        let mut cmd = Command::new(rec);
        cmd.arg("record").arg("--out").arg(&out).args(["--fake", "--no-system"]);
        let (tx, rx) = channel();
        let (mut stdin, _) = spawn_streaming(cmd, Map::new(), move |v| tx.send(v).unwrap()).unwrap();
        let mut send = |cmd: &str| stdin.write_all(recorder_line(cmd, None, None).unwrap().as_bytes()).and_then(|_| stdin.flush()).unwrap();
        let mut seen: Vec<Value> = vec![];
        let mut wait = |event: &str| loop {
            let v = rx.recv_timeout(Duration::from_secs(10)).unwrap();
            seen.push(v.clone());
            if v["event"] == event {
                return v;
            }
        };
        wait("started");
        std::thread::sleep(Duration::from_millis(1200));
        send("pause");
        let paused = wait("paused");
        assert!(paused["elapsed"].as_f64().unwrap() > 0.5, "{paused}");
        send("bookmark");
        let mark = wait("mark");
        assert_eq!(mark["t"], paused["elapsed"]);
        std::thread::sleep(Duration::from_millis(800));
        send("resume");
        let resumed = wait("resumed");
        assert_eq!(resumed["elapsed"], paused["elapsed"]);
        send("stop");
        let stopped = wait("stopped");
        assert!(stopped["duration"].as_f64().unwrap() >= paused["elapsed"].as_f64().unwrap());
        assert_eq!(wait("exit")["code"], 0);
        let names: Vec<&str> = seen.iter().map(|v| v["event"].as_str().unwrap()).collect();
        let (a, b) = (names.iter().position(|n| *n == "paused").unwrap(), names.iter().position(|n| *n == "resumed").unwrap());
        assert!(names[a..b].iter().all(|n| *n != "level"), "{names:?}");
        let info: Value = serde_json::from_str(&std::fs::read_to_string(out.join("recording.json")).unwrap()).unwrap();
        assert_eq!(info["pauses"].as_array().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn recorder_commands() {
        assert_eq!(recorder_line("bookmark", None, None).unwrap(), "bookmark\n");
        assert_eq!(recorder_line("pause", None, None).unwrap(), "pause\n");
        assert_eq!(recorder_line("resume", Some("x"), None).unwrap(), "resume\n");
        assert!(recorder_line("Pause", None, None).is_err() && recorder_line("pause now", None, None).is_err());
        assert_eq!(recorder_line("mute", None, None).unwrap(), "mute\n");
        assert_eq!(recorder_line("unmute", Some("x"), None).unwrap(), "unmute\n");
        assert_eq!(recorder_line("memo", Some(" 예산\n다시  확인 "), None).unwrap(), "memo 예산 다시 확인\n");
        assert!(recorder_line("memo", Some("  "), None).is_err());
        assert!(recorder_line("rm -rf", None, None).is_err());
        assert_eq!(recorder_line("mark_edit", Some(" 고친\n 메모 "), Some(2)).unwrap(), "mark_edit 2 고친 메모\n");
        assert_eq!(recorder_line("mark_edit", Some("  "), Some(2)).unwrap(), "mark_delete 2\n");
        assert_eq!(recorder_line("mark_delete", None, Some(0)).unwrap(), "mark_delete 0\n");
        assert!(recorder_line("mark_edit", Some("글"), None).is_err() && recorder_line("mark_delete", None, None).is_err());
    }
}
