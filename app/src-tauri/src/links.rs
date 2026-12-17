use crate::tray;
use serde::Serialize;
use serde_json::json;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter};

const SCHEME: &str = "tractus://note/";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NoteLink {
    id: String,
    #[serde(rename = "segId")]
    seg_id: Option<String>,
}

struct LinkState {
    ready: bool,
    waiting: Option<NoteLink>,
}

static LINKS: Mutex<LinkState> = Mutex::new(LinkState { ready: false, waiting: None });

fn is_line_id(s: &str) -> bool {
    s.strip_prefix(['s', 'm']).is_some_and(|n| (4..=9).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
}

fn parse(url: &str) -> Option<NoteLink> {
    let rest = url.strip_prefix(SCHEME)?;
    let (id, line) = rest.split_once("?line=").map_or((rest, None), |(id, line)| (id, Some(line)));
    (crate::is_meeting_id(id) && line.is_none_or(is_line_id)).then(|| NoteLink { id: id.into(), seg_id: line.map(String::from) })
}

pub fn open<S: AsRef<str>>(app: &AppHandle, urls: &[S]) {
    let Some(link) = urls.iter().find_map(|u| parse(u.as_ref())) else { return };
    let mut links = LINKS.lock().unwrap();
    if !links.ready {
        links.waiting = Some(link);
        return;
    }
    drop(links);
    tray::show_main(app);
    let _ = app.emit_to("main", "tray-action", json!({ "action": "open_note", "id": link.id, "segId": link.seg_id }));
}

#[tauri::command]
pub fn note_link_take() -> Option<NoteLink> {
    let mut links = LINKS.lock().unwrap();
    links.ready = true;
    links.waiting.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_note_links_open() {
        let link = |id: &str, line: Option<&str>| Some(NoteLink { id: id.into(), seg_id: line.map(String::from) });
        assert_eq!(parse("tractus://note/01M4ABC"), link("01M4ABC", None));
        assert_eq!(parse("tractus://note/01M4ABC?line=s0012"), link("01M4ABC", Some("s0012")));
        assert_eq!(parse("tractus://note/01M4ABC?line=m0003"), link("01M4ABC", Some("m0003")));
        for bad in ["tractus://note/", "tractus://note/../x", "tractus://note/01A/x", "tractus://delete/01A", "tractus://note/01A?line=", "tractus://note/01A?line=x0001", "tractus://note/01A?t=3", "https://note/01A", "C:\\Tractus.exe", "--flag"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
