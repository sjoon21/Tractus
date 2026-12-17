mod applog;
mod ask;
mod attach;
mod calendar;
mod calls;
mod chatgpt;
mod connect;
mod mini;
mod deferred;
mod edits;
mod glossary;
mod jobs;
mod links;
mod llm_key;
mod i18n;
mod mcp;
mod media;
mod meetings;
mod models;
mod obsidian;
mod organize;
mod paths;
mod permissions;
mod procs;
mod quit;
mod recording;
mod removal;
mod search;
mod settings;
mod summaries;
mod tray;
mod voices;

use crate::applog::log_eprintln;
use crate::i18n::tv;
use settings::{expand, merge_flag, patch_settings, Settings};
use serde_json::Value;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{Manager, State};

#[derive(Clone)]
pub(crate) enum Cancellable {
    Child(Arc<Mutex<Child>>),
    Token(Arc<tractus_llm::CancelToken>),
}

impl Cancellable {
    pub(crate) fn cancel(&self) {
        match self {
            Self::Child(child) => {
                if let Ok(mut c) = child.try_lock() {
                    procs::kill_tree(&mut c);
                }
            }
            Self::Token(tok) => tok.cancel(),
        }
    }
}

struct AppState {
    settings: Mutex<Settings>,
    config_path: PathBuf,
    mcp: Arc<mcp::McpClient>,
    rec: Arc<Mutex<Option<ChildStdin>>>,
    asks: Arc<Mutex<HashMap<String, Cancellable>>>,
    live: LiveSlot,
    signin: Mutex<Arc<tractus_llm::CancelToken>>,
    busy: Busy,
    index: IndexSlot,
    search_vector_off_until: Arc<Mutex<Option<Instant>>>,
    local_embed: Arc<search::LocalEmbedCache>,
}

type IndexSlot = Arc<Mutex<Option<Cancellable>>>;

fn cancel_index(slot: &IndexSlot) {
    if let Some(handle) = slot.lock().unwrap().as_ref().cloned() {
        handle.cancel();
    }
}

type Busy = Arc<Mutex<HashMap<String, String>>>;

fn is_busy(busy: &Busy, target: &str) -> bool {
    busy.lock().unwrap().values().any(|t| t == target)
}

fn hold(busy: &Busy, target: &str) -> String {
    let key = ulid::Ulid::new().to_string();
    busy.lock().unwrap().insert(key.clone(), target.to_string());
    key
}

fn release(busy: &Busy, key: &str) {
    busy.lock().unwrap().remove(key);
}

struct BusyGuard {
    busy: Busy,
    key: String,
}

impl BusyGuard {
    fn new(busy: &Busy, target: &str) -> Self {
        BusyGuard { busy: busy.clone(), key: hold(busy, target) }
    }

    fn new_if_idle(busy: &Busy, target: &str) -> Option<Self> {
        let mut m = busy.lock().unwrap();
        if !m.is_empty() {
            return None;
        }
        let key = ulid::Ulid::new().to_string();
        m.insert(key.clone(), target.to_string());
        Some(BusyGuard { busy: busy.clone(), key })
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        release(&self.busy, &self.key);
    }
}

type LiveSlot = Arc<Mutex<Option<procs::Stoppable>>>;

impl AppState {
    fn settings(&self) -> Settings {
        Settings { config_dir: self.config_path.parent().map(Path::to_path_buf), ..self.settings.lock().unwrap().clone() }
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_release_notes(version: String) -> Result<(), String> {
    let url = paths::release_notes_url(&version, i18n::lang()).ok_or_else(|| tv("잘못된 버전입니다: {version}", &[("version", version.clone())]))?;
    tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| e.to_string())
}

// Quirk: WKWebView의 navigator.clipboard는 창이 막 활성화된 클릭에서 NotAllowedError를 낸다.
#[tauri::command]
fn copy_text(text: String) -> Result<(), String> {
    pipe_to("/usr/bin/pbcopy", &[], text.as_bytes())
}

const COPY_RICH_JXA: &str = r#"ObjC.import("AppKit");
var o = JSON.parse($.NSString.alloc.initWithDataEncoding($.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile, $.NSUTF8StringEncoding).js);
var pb = $.NSPasteboard.generalPasteboard;
pb.clearContents;
if (!(pb.setStringForType($(o.html), $.NSPasteboardTypeHTML) && pb.setStringForType($(o.text), $.NSPasteboardTypeString))) throw new Error("pasteboard");"#;

#[tauri::command]
async fn copy_rich(text: String, html: String) -> Result<(), String> {
    let input = serde_json::json!({ "text": text, "html": html }).to_string();
    blocking(move || pipe_to("/usr/bin/osascript", &["-l", "JavaScript", "-e", COPY_RICH_JXA], input.as_bytes())).await
}

#[cfg(not(target_os = "macos"))]
fn pipe_to(program: &str, _args: &[&str], _input: &[u8]) -> Result<(), String> {
    Err(format!("{program}: macOS only"))
}

#[cfg(target_os = "macos")]
fn pipe_to(program: &str, args: &[&str], input: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut child = std::process::Command::new(program)
        .args(args)
        .env("LANG", "en_US.UTF-8")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    child.stdin.take().ok_or("stdin")?.write_all(input).map_err(|e| e.to_string())?;
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() { Ok(()) } else { Err(format!("{program}: {status}")) }
}

#[tauri::command]
async fn list_meetings(state: State<'_, AppState>) -> Result<Vec<meetings::MeetingInfo>, String> {
    let home = state.settings().home();
    blocking(move || Ok(meetings::list(&home))).await
}

#[tauri::command]
async fn list_recordings(state: State<'_, AppState>) -> Result<Vec<meetings::PendingRecording>, String> {
    let home = state.settings().home();
    blocking(move || Ok(meetings::pending_recordings(&home))).await
}

#[tauri::command]
async fn load_meeting(state: State<'_, AppState>, id: String) -> Result<meetings::MeetingDetail, String> {
    let home = state.settings().home();
    blocking(move || meetings::load(&home, &id)).await
}

#[tauri::command]
async fn mcp_call(state: State<'_, AppState>, name: String, arguments: Value) -> Result<Value, String> {
    if !matches!(name.as_str(), "search_meetings" | "status") {
        return Err(tv("허용하지 않는 검색 요청입니다: {name}", &[("name", name.to_string())]));
    }
    let s = state.settings();
    let (local_embed, cooldown) = (state.local_embed.clone(), state.search_vector_off_until.clone());
    blocking(move || search::in_process_mcp_call(&s, &local_embed, &cooldown, &name, arguments)).await
}

#[tauri::command]
async fn load_chat(state: State<'_, AppState>, id: String) -> Result<Vec<meetings::ChatEntry>, String> {
    let home = state.settings().home();
    blocking(move || meetings::load_chat(&home, &id)).await
}

#[tauri::command]
async fn delete_meeting(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let (home, busy) = (state.settings().home(), state.busy.clone());
    blocking(move || removal::trash_note(&home, &id, |k| is_busy(&busy, k), removal::to_trash)).await?;
    sync_index_later(state.settings().home());
    Ok(())
}

#[tauri::command]
async fn delete_recording(state: State<'_, AppState>, dir: String) -> Result<(), String> {
    let (home, busy) = (state.settings().home(), state.busy.clone());
    blocking(move || removal::trash_recording(&home, Path::new(&dir), |k| is_busy(&busy, k), removal::to_trash)).await
}

fn sync_index_later(home: PathBuf) {
    std::thread::spawn(move || {
        if let Err(e) = tractus_index::Index::open(&home).and_then(|mut idx| idx.sync_keywords()) {
            log_eprintln!("검색 색인 정리 실패: {e}");
        }
    });
}

#[derive(serde::Serialize)]
struct NamedLlmConfig {
    #[serde(flatten)]
    config: ask::LlmConfig,
    name: Option<String>,
}

#[tauri::command]
async fn llm_config(state: State<'_, AppState>, provider: Option<String>) -> Result<NamedLlmConfig, String> {
    let s = state.settings();
    blocking(move || {
        let c = s.llm_choice(provider.as_deref())?;
        let cfg = ask::llm_config(&[&s.tractus_cwd(), &s.home()], |k| std::env::var(k).ok());
        let config = llm_key::effective(cfg, &c, s.key_saved(c.provider));
        let name = config.provider.as_ref().and_then(|p| s.llm_profiles.get(p)).map(|p| p.name.clone()).filter(|n| !n.is_empty());
        Ok(NamedLlmConfig { config, name })
    })
    .await
}

fn is_meeting_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())
}

fn is_tagged(s: &str, prefix: char) -> bool {
    s.strip_prefix(prefix).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
fn last_error_line(stderr: &str) -> Option<String> {
    let line = stderr.trim().lines().last()?.trim();
    let line = line.strip_prefix("Error: ").unwrap_or(line);
    let line = match line.strip_prefix("Invalid value for ").and_then(|r| r.split_once(": ")) {
        Some((_, rest)) => rest,
        None => line,
    };
    (!line.is_empty()).then(|| line.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.menu(quit::app_menu);
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
        tray::show_main(app);
        links::open(app, &args);
    }));
    builder
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if id == quit::QUIT_MENU_ID {
                quit::begin_quit(app);
            } else {
                tray::on_menu_event(app, id);
            }
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } if window.label() == "main" && tray::hides_on_close(window.app_handle()) => {
                api.prevent_close();
                let _ = window.hide();
            }
            tauri::WindowEvent::Focused(false) if window.label() == tray::POPOVER_WINDOW => tray::popover_blurred(window.app_handle()),
            tauri::WindowEvent::Focused(_) if window.label() == "main" => window.app_handle().state::<tray::TrayState>().sync_mini(window.app_handle()),
            _ => {}
        })
        .register_asynchronous_uri_scheme_protocol("media", |ctx, request, responder| {
            let home = ctx.app_handle().state::<AppState>().settings().home();
            std::thread::spawn(move || {
                let range = request.headers().get(tauri::http::header::RANGE).and_then(|v| v.to_str().ok());
                responder.respond(media::respond(&home.join("meetings"), request.uri().path(), range));
            });
        })
        .setup(|app| {
            let config_path = app.path().app_config_dir()?.join("settings.json");
            let mut settings = Settings::load(std::fs::read_to_string(&config_path).ok().as_deref());
            settings.config_dir = config_path.parent().map(Path::to_path_buf);
            if let Some(dir) = &settings.config_dir {
                applog::init(dir);
            }
            applog::write(&format!("app start {} ({} {})", app.package_info().version, std::env::consts::OS, std::env::consts::ARCH));
            i18n::set(i18n::resolve(&settings.ui_lang, i18n::system_lang().as_deref()));
            let mcp = Arc::new(mcp::McpClient::new(settings.mcp_spawn()));
            app.manage(AppState {
                settings: Mutex::new(settings.clone()),
                config_path,
                mcp,
                rec: Arc::default(),
                asks: Arc::default(),
                live: Arc::default(),
                signin: Mutex::default(),
                busy: Arc::default(),
                index: Arc::default(),
                search_vector_off_until: Arc::default(),
                local_embed: Arc::default(),
            });
            app.manage(tray::TrayState::default());
            app.manage(calls::CallState::default());
            calls::start(app.handle());
            tractus_core::live_share::remove_leftovers(&settings.home());
            obsidian::start_auto(app.handle());
            app.state::<tray::TrayState>().apply(app.handle(), &settings);
            #[cfg(windows)]
            links::open(app.handle(), &std::env::args().collect::<Vec<_>>());
            Ok(())
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .invoke_handler(tauri::generate_handler![
            settings::get_settings,
            settings::ui_lang,
            settings::set_ui_lang,
            paths::update_available,
            open_release_notes,
            copy_text,
            copy_rich,
            settings::save_settings,
            settings::set_rec_mode,
            settings::set_asr_engine,
            edits::marks_save,
            settings::set_checkup_done,
            tray::tray_update,
            tray::tray_popover_state,
            tray::tray_popover_action,
            tray::tray_popover_hide,
            tray::tray_hides_on_close,
            tray::tray_show_if_hidden,
            tray::set_tray_prefs,
            tray::set_mini_recorder,
            mini::mini_hide,
            calls::call_action,
            calls::set_call_prefs,
            deferred::set_after_record,
            edits::note_sample,
            obsidian::set_obsidian,
            obsidian::obsidian_send,
            obsidian::obsidian_open,
            calendar::calendar_status,
            calendar::calendar_connect,
            calendar::calendar_set,
            calendar::calendar_next,
            calendar::calendar_week,
            calendar::calendar_privacy,
            permissions::mic_permission,
            permissions::open_privacy,
            deferred::recording_finish,
            deferred::convert_note,
            models::models_list,
            models::doctor,
            models::models_download,
            models::models_cancel,
            models::models_remove,
            models::models_add,
            models::models_move,
            models::models_prune,
            list_meetings,
            list_recordings,
            load_meeting,
            edits::edit_speakers,
            edits::edit_segments,
            glossary::glossary_add,
            glossary::glossary_list,
            glossary::glossary_remove,
            glossary::glossary_rename,
            glossary::glossary_corrections,
            jobs::index_refresh,
            edits::export_meeting,
            edits::note_new,
            edits::note_save,
            edits::note_title,
            organize::list_folders,
            organize::note_meta,
            organize::folders_create,
            organize::folders_rename,
            organize::folders_move,
            organize::folders_delete,
            organize::set_list_prefs,
            mcp_call,
            recording::rec_start,
            recording::rec_send,
            jobs::job_start,
            summaries::summary_start,
            summaries::polish_start,
            edits::polish_resolve,
            summaries::summaries_list,
            summaries::summaries_delete,
            summaries::minutes_show,
            summaries::minutes_save,
            summaries::templates_list,
            summaries::templates_save,
            summaries::templates_delete,
            jobs::ask_start,
            jobs::ask_cancel,
            load_chat,
            delete_meeting,
            delete_recording,
            quit::quit_ready,
            quit::quit_cancel,
            quit::quit_asking,
            llm_config,
            llm_key::llm_key_status,
            llm_key::llm_key_save,
            llm_key::llm_key_delete,
            llm_key::llm_settings,
            llm_key::llm_settings_save,
            llm_key::llm_default_save,
            llm_key::llm_server_remove,
            llm_key::llm_local_find,
            llm_key::openrouter_login,
            llm_key::signin_cancel,
            chatgpt::chatgpt_login,
            chatgpt::chatgpt_logout,
            chatgpt::chatgpt_usage_open,
            links::note_link_take,
            connect::ai_apps,
            connect::ai_app_set,
            settings::set_mcp_live,
            llm_key::embedding_model_save,
            llm_key::llm_test,
            llm_key::llm_models,
            voices::voices_list,
            voices::voices_enroll,
            voices::voices_forget
        ])
        .build(tauri::generate_context!())
        .expect("Tauri 앱을 만들 수 없습니다")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = &event {
                quit::defer_exit(app, api);
            }
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { has_visible_windows, .. } = &event {
                tray::reopen(app, *has_visible_windows);
            }
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = &event {
                links::open(app, urls);
            }
            if let tauri::RunEvent::Exit = event {
                app.state::<tray::TrayState>().shutdown();
                let state = app.state::<AppState>();
                applog::write(if state.rec.lock().unwrap().is_some() { "app exit while recording: sent stop to the recorder" } else { "app exit" });
                if let Some(stdin) = state.rec.lock().unwrap().as_mut() {
                    let _ = stdin.write_all(b"stop\n").and_then(|_| stdin.flush());
                }
                let live = state.live.lock().unwrap().take();
                if let Some(p) = live {
                    p.kill();
                }
                models::stop_download();
            }
        });
}

#[cfg(test)]
pub(crate) fn stdout_json(out: &str) -> Result<Value, String> {
    out.lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .and_then(|l| serde_json::from_str::<Value>(l).ok())
        .filter(Value::is_object)
        .ok_or_else(|| "결과를 읽지 못했습니다".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn busy_target_is_held_until_released() {
        let busy = Busy::default();
        let a = hold(&busy, "01AAA");
        let b = hold(&busy, "01AAA");
        assert!(is_busy(&busy, "01AAA") && !is_busy(&busy, "01BBB"));
        release(&busy, &a);
        assert!(is_busy(&busy, "01AAA"));
        release(&busy, &b);
        release(&busy, &b);
        assert!(!is_busy(&busy, "01AAA"));
    }

    #[test]
    fn quick_edit_guard_marks_the_note_busy_and_blocks_delete_until_dropped() {
        let busy = Busy::default();
        let guard = BusyGuard::new(&busy, "01AAA");
        assert!(is_busy(&busy, "01AAA") && !is_busy(&busy, "01BBB"));
        let home = std::env::temp_dir().join(format!("tractus-guard-{}", std::process::id()));
        let dir = home.join("meetings/2026-10-08_t_01AAA");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("transcript.json"), r#"{"meeting_id":"01AAA","segments":[]}"#).unwrap();
        std::fs::create_dir_all(home.join("recordings")).unwrap();
        let e = removal::note_dir(&home, "01AAA", |k| is_busy(&busy, k)).unwrap_err();
        assert!(e.contains("처리하는 중") && dir.exists());
        drop(guard);
        assert!(!is_busy(&busy, "01AAA"));
        assert!(removal::note_dir(&home, "01AAA", |k| is_busy(&busy, k)).is_ok());
        std::fs::remove_dir_all(&home).unwrap();
        let (a, b) = (BusyGuard::new(&busy, "01AAA"), BusyGuard::new(&busy, "01BBB"));
        drop(a);
        assert!(!is_busy(&busy, "01AAA") && is_busy(&busy, "01BBB"));
        drop(b);
    }

    #[test]
    fn cancel_index_kills_a_running_refresh_and_ignores_an_empty_slot() {
        let slot = IndexSlot::default();
        cancel_index(&slot);
        let child = procs::tests::test_child("sleep").stdout(Stdio::null()).spawn().unwrap();
        let child = Arc::new(Mutex::new(child));
        *slot.lock().unwrap() = Some(Cancellable::Child(child.clone()));
        cancel_index(&slot);
        let status = child.lock().unwrap().wait().unwrap();
        assert!(!status.success(), "멈췄다");

        let tok = tractus_llm::CancelToken::new();
        *slot.lock().unwrap() = Some(Cancellable::Token(tok.clone()));
        cancel_index(&slot);
        assert!(tok.is_cancelled());
    }

    #[test]
    fn last_json_line() {
        assert_eq!(stdout_json("log\n{\"path\": \"/a b.txt\"}\n\n").unwrap()["path"], "/a b.txt");
        assert!(stdout_json("").is_err());
        assert!(stdout_json("done").is_err());
    }

    #[test]
    fn last_error_line_strips_typer_prefix() {
        assert_eq!(last_error_line("로그\n같은 참석자끼리는 합칠 수 없습니다.\n").as_deref(), Some("같은 참석자끼리는 합칠 수 없습니다."));
        assert_eq!(last_error_line("Error: 이름을 입력하세요.").as_deref(), Some("이름을 입력하세요."));
        assert_eq!(
            last_error_line("Try 'tractus speakers --help' for help.\n\nError: Invalid value for MEETING: ‘x’에 해당하는 노트가 없습니다. 삭제되었거나 옮겨졌을 수 있습니다.\n").as_deref(),
            Some("‘x’에 해당하는 노트가 없습니다. 삭제되었거나 옮겨졌을 수 있습니다.")
        );
        assert_eq!(last_error_line("Error: Invalid value for '--recording': 녹음된 소리가 없습니다").as_deref(), Some("녹음된 소리가 없습니다"));
        assert_eq!(last_error_line(" \n"), None);
    }

    #[test]
    fn cannot_run_names_the_program() {
        assert!(procs::cannot_run("/x/recorder/.build/release/tractus-rec", "없음").starts_with("녹음 프로그램을 실행할 수 없습니다"));
        assert!(procs::cannot_run("~/.local/bin/tractus", "없음").starts_with("Tractus 엔진을 실행할 수 없습니다"));
    }

    #[test]
    fn cannot_run_keeps_the_os_text_out_of_the_sentence() {
        let e = procs::cannot_run("/x/.venv/bin/tractus", "No such file or directory (os error 2)");
        let (sentence, detail) = e.split_once('\n').expect("문장과 자세히가 줄로 갈린다");
        assert!(!sentence.contains("os error") && !sentence.contains("No such file"), "{sentence}");
        assert!(sentence.ends_with("(/x/.venv/bin/tractus)"));
        assert_eq!(detail, "No such file or directory (os error 2)");
        let real = procs::cannot_run("/nonexistent/tractus", Command::new("/nonexistent/tractus").spawn().unwrap_err());
        assert!(real.lines().next().is_some_and(|l| !l.contains("os error")) && real.contains("os error"), "{real}");
    }
}
