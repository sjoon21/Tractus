use crate::i18n::{t, tv};
use super::{attach, calendar, cancel_index, hold, is_busy, meetings, procs, release, AppState, LiveSlot, Settings};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tractus_core::live_share::{LiveLine, LiveShare};

const REC_FLAGS: &[&str] = &["--no-system", "--echo-cancel"];

fn check_rec_flags(flags: &[String]) -> Result<(), String> {
    match flags.iter().find(|f| !REC_FLAGS.contains(&f.as_str())) {
        Some(f) => Err(tv("허용하지 않는 녹음 설정입니다: {f}", &[("f", f.to_string())])),
        None => Ok(()),
    }
}

const LIVE_STOP_WAIT: Duration = Duration::from_secs(5);

fn live_args(home: &Path, dir: &Path) -> Result<Vec<String>, String> {
    if !meetings::is_recording_dir(home, dir) {
        return Err(tv("녹음 폴더가 아닙니다: {path}", &[("path", dir.display().to_string())]));
    }
    Ok(vec!["live".into(), "--recording".into(), dir.to_string_lossy().into_owned(), "--progress-json".into()])
}

fn open_share(home: &Path, dir: &Path) -> Option<LiveShare> {
    let name = dir.file_name()?.to_str()?;
    LiveShare::create(home, name).map_err(|e| crate::applog::write(&format!("could not share live lines: {e}"))).ok()
}

fn share_line(share: &mut Option<LiveShare>, ev: &Value) {
    if ev["event"] == "exit" {
        *share = None;
    } else if ev["event"] == "live" && ev["kind"] == "final" {
        let Ok(line) = serde_json::from_value::<LiveLine>(ev.clone()) else { return };
        if let Some(s) = share.as_mut().filter(|_| !line.text.is_empty()) {
            let _ = s.push(&line);
        }
    }
}

fn start_live(app: &AppHandle, s: &Settings, dir: &Path, live: &LiveSlot) {
    let forward = app.clone();
    let share = Mutex::new(s.mcp_live.then(|| open_share(&s.home(), dir)).flatten());
    let spawned = live_args(&s.home(), dir).and_then(|args| {
        procs::spawn_stoppable(s.tractus(&args), serde_json::Map::new(), move |ev| {
            share_line(&mut share.lock().unwrap(), &ev);
            let _ = forward.emit("live", ev);
        })
    });
    match spawned {
        Ok(p) => {
            let old = live.lock().unwrap().replace(p);
            if let Some(old) = old {
                old.kill();
            }
        }
        Err(e) => {
            let _ = app.emit("live", json!({"event": "error", "message": e}));
            let _ = app.emit("live", json!({"event": "exit", "code": null, "stderr": ""}));
        }
    }
}

fn stop_live(live: &LiveSlot) {
    let running = live.lock().unwrap().take();
    if let Some(p) = running {
        p.stop(LIVE_STOP_WAIT);
    }
}

#[tauri::command]
pub fn rec_start(app: AppHandle, state: State<'_, AppState>, flags: Vec<String>, target: Option<String>, event: Option<Value>) -> Result<String, String> {
    check_rec_flags(&flags)?;
    let event = event.as_ref().map(calendar::clean_event).transpose()?;
    let mut rec = state.rec.lock().unwrap();
    if rec.is_some() {
        return Err(t("이미 녹음 중입니다"));
    }
    let s = state.settings();
    if let Some(id) = &target {
        attach::check_target(&s.home(), id, |t| is_busy(&state.busy, t))?;
    }
    let dir = s.home().join("recordings").join(ulid::Ulid::new().to_string());
    std::fs::create_dir_all(dir.parent().unwrap()).map_err(|e| e.to_string())?;
    if let Some(id) = &target {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        attach::write_attach(&dir, id).inspect_err(|_| attach::discard(&dir))?;
    }
    if let Some(ev) = &event {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        calendar::write_event(&dir, ev).inspect_err(|_| {
            attach::discard(&dir);
            calendar::discard(&dir);
        })?;
    }
    let mut cmd = procs::command(s.rec_path());
    cmd.arg("record").arg("--out").arg(&dir).args(&flags).envs(s.child_env());
    if s.fake_recorder {
        cmd.arg("--fake");
    }
    let (slot, live, live_dir) = (state.rec.clone(), state.live.clone(), dir.clone());
    let (busy, busy_key) = (state.busy.clone(), hold(&state.busy, &dir.to_string_lossy()));
    let note_key = target.as_deref().map(|id| hold(&state.busy, id));
    cancel_index(&state.index);
    let release_key = busy_key.clone();
    let release_note = note_key.clone();
    let live_settings = s.live_captions.then(|| s.clone());
    let started = procs::spawn_streaming(cmd, serde_json::Map::new(), move |ev| {
        match (ev["event"].as_str(), &live_settings) {
            (Some("started"), Some(ls)) => start_live(&app, ls, &live_dir, &live),
            (Some("stopped" | "exit"), _) => stop_live(&live),
            _ => {}
        }
        if ev["event"] == "exit" {
            slot.lock().unwrap().take();
            release(&busy, &busy_key);
            if let Some(k) = &note_key {
                release(&busy, k);
            }
        }
        let _ = app.emit("rec", ev);
    });
    let (stdin, _) = match started {
        Ok(s) => s,
        Err(e) => {
            release(&state.busy, &release_key);
            if let Some(k) = &release_note {
                release(&state.busy, k);
            }
            if target.is_some() {
                attach::discard(&dir);
            }
            if event.is_some() {
                calendar::discard(&dir);
            }
            return Err(e);
        }
    };
    *rec = Some(stdin);
    Ok(dir.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn rec_send(state: State<'_, AppState>, cmd: String, text: Option<String>, index: Option<u32>) -> Result<(), String> {
    let line = procs::recorder_line(&cmd, text.as_deref(), index)?;
    let mut rec = state.rec.lock().unwrap();
    let stdin = rec.as_mut().ok_or_else(|| t("녹음 중이 아닙니다"))?;
    stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush()).map_err(|e| tv("녹음 프로그램에 명령을 보내지 못했습니다\n{e}", &[("e", e.to_string())]))?;
    if cmd == "stop" {
        if let Some(p) = state.live.lock().unwrap().as_mut() {
            p.send_stop();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn only_finished_live_lines_are_shared_until_exit() {
        let home = std::env::temp_dir().join(format!("tractus-share-{}", std::process::id()));
        std::fs::create_dir_all(home.join("recordings")).unwrap();
        let mut share = open_share(&home, &home.join("recordings/01REC"));
        let line = |kind: &str, text: &str| json!({"event": "live", "kind": kind, "id": "l1", "start": 1.0, "end": 2.0, "text": text, "speaker": null});
        for ev in [line("partial", "안"), line("final", "안녕"), line("final", ""), json!({"event": "stage", "stage": "live"})] {
            share_line(&mut share, &ev);
        }
        let read = || tractus_core::live_share::read(&home);
        assert_eq!(read().unwrap().iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["안녕"]);
        share_line(&mut share, &json!({"event": "exit", "code": 0}));
        assert_eq!(read(), None);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn live_command_args() {
        let home = Path::new("/h");
        assert_eq!(live_args(home, Path::new("/h/recordings/01REC")).unwrap(), ["live", "--recording", "/h/recordings/01REC", "--progress-json"]);
        for bad in ["/etc", "/h/recordings", "/h/recordings/../x", "/h/recordings/01REC/mic.wav", "/h/meetings/01ABC"] {
            assert!(live_args(home, Path::new(bad)).is_err(), "{bad}");
        }
        let partial: Settings = serde_json::from_str(r#"{"home":"/x"}"#).unwrap();
        assert!(!partial.live_captions);
    }

    #[test]
    #[ignore]
    fn real_live_starts_and_stops_through_app_command() {
        let home = std::env::temp_dir().join(format!("tractus-live-{}", std::process::id()));
        let dir = home.join("recordings").join("01LIVETEST");
        std::fs::create_dir_all(&dir).unwrap();
        let data = vec![0u8; 96000];
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + data.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
        wav.extend([48000u32, 96000].iter().flat_map(|v| v.to_le_bytes()));
        wav.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
        wav.extend(b"data");
        wav.extend((data.len() as u32).to_le_bytes());
        wav.extend(data);
        std::fs::write(dir.join("mic.wav"), wav).unwrap();
        std::fs::write(dir.join("recording.json"), r#"{"schema_version":1,"started_at":"2026-10-07T10:00:00+09:00","duration":null,"tracks":{"mic":"mic.wav"},"marks":[]}"#).unwrap();

        let s = Settings { home: home.to_string_lossy().into_owned(), ..Default::default() };
        let (tx, rx) = std::sync::mpsc::channel();
        let p = procs::spawn_stoppable(s.tractus(&live_args(&s.home(), &dir).unwrap()), serde_json::Map::new(), move |v| tx.send(v).unwrap()).unwrap();
        let wait_live = std::time::Instant::now();
        loop {
            let ev = rx.recv_timeout(Duration::from_secs(60)).expect("no event from tractus live");
            assert_ne!(ev["event"], "exit", "tractus live exited early: {ev}");
            if ev["stage"] == "live" {
                break;
            }
        }
        assert!(wait_live.elapsed() < Duration::from_secs(60));
        let t = std::time::Instant::now();
        assert!(p.stop(LIVE_STOP_WAIT), "not stopped by the stop line");
        assert!(t.elapsed() < Duration::from_secs(2), "stop took {:?}", t.elapsed());
        let rest: Vec<Value> = rx.try_iter().collect();
        let kinds: Vec<&str> = rest.iter().filter_map(|v| v["event"].as_str()).collect();
        assert_eq!(kinds[kinds.len() - 2..], ["done", "exit"], "{rest:?}");
        assert_eq!(rest.last().unwrap()["code"], 0);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn rec_flags_allowlist() {
        assert!(check_rec_flags(&["--no-system".into()]).is_ok());
        assert!(check_rec_flags(&["--echo-cancel".into()]).is_ok());
        assert!(check_rec_flags(&[]).is_ok());
        assert!(check_rec_flags(&["--out".into(), "/etc".into()]).is_err());
        assert!(check_rec_flags(&["--fake".into()]).is_err());
    }
}
