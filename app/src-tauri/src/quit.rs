use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

static QUIT_ASKED: AtomicBool = AtomicBool::new(false);
static QUIT_READY: AtomicBool = AtomicBool::new(false);
static ASKING_RECORDING: AtomicBool = AtomicBool::new(false);
static ASK_ID: AtomicU32 = AtomicU32::new(0);
static ASK_SHOWN: AtomicU32 = AtomicU32::new(0);
const QUIT_WAIT: Duration = Duration::from_secs(3);

#[tauri::command]
pub fn quit_ready(app: AppHandle) {
    QUIT_READY.store(true, Ordering::SeqCst);
    app.exit(0);
}

#[tauri::command]
pub fn quit_asking() {
    ASK_SHOWN.store(ASK_ID.load(Ordering::SeqCst), Ordering::SeqCst);
}

fn ask_unanswered(id: u32) -> bool {
    ASK_ID.load(Ordering::SeqCst) == id && ASK_SHOWN.load(Ordering::SeqCst) != id && ASKING_RECORDING.load(Ordering::SeqCst)
}

#[tauri::command]
pub fn quit_cancel() {
    ASKING_RECORDING.store(false, Ordering::SeqCst);
    QUIT_ASKED.store(false, Ordering::SeqCst);
}

#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    AskRecording,
    ExitSoon,
}

fn step(recording: bool) -> Step {
    if QUIT_ASKED.swap(true, Ordering::SeqCst) {
        return if ASKING_RECORDING.swap(false, Ordering::SeqCst) { Step::ExitSoon } else { Step::Wait };
    }
    if recording {
        ASKING_RECORDING.store(true, Ordering::SeqCst);
        Step::AskRecording
    } else {
        Step::ExitSoon
    }
}

pub(crate) fn begin_quit(app: &AppHandle) {
    if app.webview_windows().is_empty() {
        QUIT_READY.store(true, Ordering::SeqCst);
        return app.exit(0);
    }
    let recording = app.state::<crate::AppState>().rec.lock().unwrap().is_some();
    match step(recording) {
        Step::Wait => return,
        Step::AskRecording => {
            let id = ASK_ID.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = app.emit("quit-requested", serde_json::json!({ "recording": true }));
            crate::tray::show_main(app);
            let handle = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(QUIT_WAIT);
                if ask_unanswered(id) {
                    QUIT_READY.store(true, Ordering::SeqCst);
                    handle.exit(0);
                }
            });
            return;
        }
        Step::ExitSoon => {
            let _ = app.emit("quit-requested", serde_json::json!({ "recording": false }));
        }
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(QUIT_WAIT);
        QUIT_READY.store(true, Ordering::SeqCst);
        handle.exit(0);
    });
}

pub(crate) fn defer_exit(app: &AppHandle, api: &tauri::ExitRequestApi) {
    if QUIT_READY.load(Ordering::SeqCst) || app.webview_windows().is_empty() {
        return;
    }
    api.prevent_exit();
    begin_quit(app);
}

pub(crate) const QUIT_MENU_ID: &str = "quit-tractus";

#[cfg(target_os = "macos")]
pub(crate) fn app_menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem, MenuItemKind};
    let menu = Menu::default(app)?;
    if let Some(MenuItemKind::Submenu(app_sub)) = menu.items()?.into_iter().next() {
        if let Some(last) = app_sub.items()?.pop().filter(|k| matches!(k, MenuItemKind::Predefined(_))) {
            app_sub.remove(&last)?;
        }
        let name = app.package_info().name.clone();
        app_sub.append(&MenuItem::with_id(app, QUIT_MENU_ID, format!("Quit {name}"), true, Some("Cmd+Q"))?)?;
    }
    Ok(menu)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_quit_while_asking_about_the_recording_quits_instead_of_waiting_forever() {
        quit_cancel();
        assert_eq!(step(false), Step::ExitSoon);
        assert_eq!(step(false), Step::Wait);
        quit_cancel();
        assert_eq!(step(true), Step::AskRecording);
        assert_eq!(step(true), Step::ExitSoon);
        assert_eq!(step(true), Step::Wait);
        quit_cancel();
        assert_eq!(step(true), Step::AskRecording);
        quit_cancel();

        assert_eq!(step(true), Step::AskRecording);
        let id = ASK_ID.fetch_add(1, Ordering::SeqCst) + 1;
        assert!(ask_unanswered(id));
        quit_asking();
        assert!(!ask_unanswered(id));
        ASK_ID.fetch_add(1, Ordering::SeqCst);
        assert!(!ask_unanswered(id));
        quit_cancel();
        assert!(!ask_unanswered(id + 1));
    }
}
