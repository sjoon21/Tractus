use crate::applog::log_eprintln;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;
use tauri::{AppHandle, Emitter, LogicalPosition, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::tray::Phase;
use crate::AppState;

pub const MINI_WINDOW: &str = "mini";
const MAIN_WINDOW: &str = "main";
const WIDTH: f64 = 320.0;
const HEIGHT: f64 = 56.0;
const MARGIN: f64 = 12.0;
const TOP: f64 = 36.0;

static HIDDEN: AtomicBool = AtomicBool::new(false);

pub fn visible(enabled: bool, phase: Phase, main_focused: bool, hidden: bool, card: bool) -> bool {
    card || enabled && matches!(phase, Phase::Recording | Phase::Paused) && !main_focused && !hidden
}

fn build(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let win = WebviewWindowBuilder::new(app, MINI_WINDOW, WebviewUrl::App("mini.html".into()))
        .title("Tractus")
        .inner_size(WIDTH, HEIGHT)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible_on_all_workspaces(true)
        .focused(false)
        .visible(false)
        .build()?;
    if let Ok(Some(m)) = win.primary_monitor() {
        let s = m.scale_factor();
        let (x, w) = (f64::from(m.position().x) / s, f64::from(m.size().width) / s);
        let y = f64::from(m.position().y) / s;
        let _ = win.set_position(LogicalPosition::new(x + w - WIDTH - MARGIN, y + TOP));
    }
    Ok(win)
}

pub fn sync(app: &AppHandle, phase: Phase, mut state: Value) {
    let enabled = app.try_state::<AppState>().is_none_or(|s| s.settings().mini_recorder);
    let main_focused = app.get_webview_window(MAIN_WINDOW).is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false) && w.is_focused().unwrap_or(false));
    let card = app.try_state::<crate::calls::CallState>().map_or(Value::Null, |c| c.card_json());
    let existing = app.get_webview_window(MINI_WINDOW);
    if !matches!(phase, Phase::Recording | Phase::Paused) {
        HIDDEN.store(false, Ordering::Relaxed);
    }
    if !visible(enabled, phase, main_focused, HIDDEN.load(Ordering::Relaxed), !card.is_null()) {
        if let Some(w) = existing {
            let _ = w.hide();
        }
        return;
    }
    let win = match existing {
        Some(w) => w,
        None => match build(app) {
            Ok(w) => w,
            Err(e) => {
                log_eprintln!("녹음 미니 창을 만들지 못했습니다: {e}");
                return;
            }
        },
    };
    state["call"] = card;
    let _ = win.emit("tray-popover", state);
    if !win.is_visible().unwrap_or(false) {
        let _ = win.show();
    }
}

#[tauri::command]
pub fn mini_hide(app: AppHandle) {
    HIDDEN.store(true, Ordering::Relaxed);
    app.state::<crate::tray::TrayState>().sync_mini(&app);
}

pub fn relabel(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MINI_WINDOW) {
        let _ = w.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_only_while_recording_away_from_the_main_window() {
        assert!(visible(true, Phase::Recording, false, false, false));
        assert!(visible(true, Phase::Paused, false, false, false));
        assert!(!visible(true, Phase::Recording, true, false, false), "메인 창을 보고 있으면 녹음 화면이 같은 단추를 보인다");
        assert!(!visible(false, Phase::Recording, false, false, false), "설정을 끄면 보이지 않는다");
        assert!(!visible(true, Phase::Paused, false, true, false), "ⓧ로 숨기면 이번 녹음 동안 보이지 않는다");
        for p in [Phase::Idle, Phase::Converting] {
            assert!(!visible(true, p, false, false, false));
        }
        assert!(visible(false, Phase::Idle, true, true, true), "통화 카드는 언제나 보인다");
    }
}
