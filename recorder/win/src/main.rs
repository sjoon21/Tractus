mod fake;
#[cfg_attr(not(windows), allow(dead_code))]
mod gap;
mod meter;
#[cfg_attr(not(windows), allow(dead_code))]
mod mix;
mod protocol;
mod recorder;
mod wav;
#[cfg(windows)]
mod win;

use std::io::BufRead;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::time::Duration;

#[cfg(windows)]
use protocol::emit;
use protocol::{fatal, RecordOptions};
use recorder::{Msg, Recorder, Track};
#[cfg(windows)]
use serde_json::json;

const USAGE: &str = "사용법:
  tractus-rec record --out <dir> [--no-mic] [--no-system] [--echo-cancel] [--fake]
  tractus-rec check
  tractus-rec mic-permission [--request]";

fn run_record(args: &[String]) -> ! {
    let o = RecordOptions::parse(args).unwrap_or_else(|e| fatal(&format!("{e}\n{USAGE}")));
    let tracks: Vec<Track> = [(o.mic, Track::Mic), (o.system, Track::System)].into_iter().filter(|(on, _)| *on).map(|(_, t)| t).collect();
    let (tx, rx) = channel();

    #[cfg(windows)]
    let (opener, _watch) = if o.fake {
        (None, None)
    } else {
        win::com();
        win::keep_awake();
        (Some(win::opener()), win::watch(tx.clone()))
    };
    #[cfg(not(windows))]
    let opener = if o.fake { None } else { fatal("이 운영체제에서는 --fake만 됩니다 (실제 장치는 Windows판, macOS는 Swift판 recorder/)") };

    let mut rec = Recorder::new(PathBuf::from(&o.out), tx.clone(), opener);
    rec.start(&tracks, o.echo_cancel);

    let stdin_tx = tx.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            match line {
                Ok(l) => {
                    if stdin_tx.send(Msg::Cmd(l)).is_err() {
                        return;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = stdin_tx.send(Msg::Eof);
    });
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(20));
        if tx.send(Msg::Tick).is_err() {
            return;
        }
    });
    rec.run(rx)
}

fn run_check() -> ! {
    #[cfg(windows)]
    {
        let mic = match win::mic_permission() {
            "granted" => "granted",
            "denied" => "denied",
            _ => "undetermined",
        };
        emit(json!({ "mic": mic, "system": win::system_check(), "os": "windows" }));
        std::process::exit(0)
    }
    #[cfg(not(windows))]
    fatal("check는 Windows판만 합니다 (macOS는 Swift판)")
}

fn run_mic_permission() -> ! {
    #[cfg(windows)]
    {
        let mic = match win::mic_permission() {
            "granted" => "granted",
            "denied" => "denied",
            _ => "undetermined",
        };
        emit(json!({ "mic": mic }));
        std::process::exit(0)
    }
    #[cfg(not(windows))]
    fatal("mic-permission은 Windows판만 합니다 (macOS는 Swift판)")
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("record") => run_record(&args[1..]),
        Some("check") => run_check(),
        Some("mic-permission") => run_mic_permission(),
        Some(cmd @ ("mic-apps" | "calendar")) => fatal(&format!("{cmd}는 Windows판에 아직 없습니다")),
        Some("--help" | "-h") | None => {
            eprintln!("{USAGE}");
            std::process::exit(0)
        }
        Some(other) => {
            eprintln!("알 수 없는 명령: {other}\n{USAGE}");
            std::process::exit(1)
        }
    }
}
