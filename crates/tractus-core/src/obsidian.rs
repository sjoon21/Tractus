//! Obsidian으로 보내기: 노트 하나 → 볼트/Tractus/<폴더…>/<날짜 제목>.md (`src/tractus/obsidian.py` 1:1 이식).

use crate::calendar_event::load_event;
use crate::export::export_rows;
use crate::fs_compat;
use crate::organize::folder_parts;
use crate::pytext::{is_py_space, py_collapse_ws, py_strip};
use crate::store::{
    hms, is_memo, is_recorded, json_pretty_1, memo_lines, meta_lines, seg_text, yaml_scalar,
    DocWords, StoreError,
};
use crate::summary_io::{
    demote_summary_body, list_summaries, pick_summary, read_summary_markdown, SummaryWords,
    ENHANCED_KEY,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const ROOT: &str = "Tractus";
pub const MANIFEST: &str = ".tractus.json";
pub const ATTACHMENTS: &str = "attachments";
/// `render`가 frontmatter에 쓰는 키. 이 밖의 키는 사람이 볼트에서 넣은 속성이라 다시 쓸 때 그대로 둔다
const OWN_KEYS: &[&str] = &[
    "tractus_id",
    "title",
    "created",
    "duration",
    "participants",
    "attendees",
    "tags",
    "favorite",
    "folder",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObsidianWords {
    pub doc: DocWords,
    pub summary: SummaryWords,
    pub untitled: String,
    pub enhanced_heading: String,
    pub my_memo_heading: String,
    pub summary_with_name: String,
    pub transcript_heading: String,
}

impl ObsidianWords {
    pub fn korean() -> Self {
        Self {
            doc: DocWords::korean(),
            summary: SummaryWords::korean(),
            untitled: "제목 없음".to_string(),
            enhanced_heading: "완성된 노트".to_string(),
            my_memo_heading: "내 메모".to_string(),
            summary_with_name: "요약 · {name}".to_string(),
            transcript_heading: "대화 내용".to_string(),
        }
    }

    pub fn english() -> Self {
        Self {
            doc: DocWords {
                not_converted: "Not transcribed yet.".to_string(),
                memo: "Memo".to_string(),
                bookmark: "Bookmark".to_string(),
                speaker: "Speaker {n}".to_string(),
            },
            summary: SummaryWords::english(),
            untitled: "Untitled".to_string(),
            enhanced_heading: "Enhanced note".to_string(),
            my_memo_heading: "My memo".to_string(),
            summary_with_name: "Summary · {name}".to_string(),
            transcript_heading: "Transcript".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObsidianError {
    NoVault,
    InsideHome,
    TooManySameName,
    Store(StoreError),
    Io(String),
}

impl fmt::Display for ObsidianError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoVault => write!(f, "vault directory does not exist"),
            Self::InsideHome => write!(f, "vault overlaps with Tractus data folder"),
            Self::TooManySameName => write!(f, "too many files with the same name"),
            Self::Store(e) => e.fmt(f),
            Self::Io(msg) => write!(f, "obsidian I/O error: {msg}"),
        }
    }
}

impl std::error::Error for ObsidianError {}

impl From<StoreError> for ObsidianError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

impl From<std::io::Error> for ObsidianError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

fn is_bad_filename_char(c: char) -> bool {
    matches!(
        c,
        '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\u{007f}'
    ) || ('\u{0000}'..='\u{001f}').contains(&c)
}

pub fn safe_name(s: &str, limit: usize, untitled: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if is_bad_filename_char(c) { ' ' } else { c })
        .collect();
    let collapsed = py_collapse_ws(&cleaned);
    let stripped_lead = collapsed.trim_start_matches(['.', ' ']);
    let sliced: String = stripped_lead.chars().take(limit).collect();
    let trimmed = py_strip(&sliced);
    if trimmed.is_empty() {
        untitled.to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn render(
    dir: &Path,
    note: &Value,
    home: &Path,
    summary: Option<&str>,
    audio: Option<&str>,
    words: &ObsidianWords,
) -> String {
    let names: Vec<String> = note
        .get("speakers")
        .and_then(Value::as_object)
        .map(|sp| {
            sp.values()
                .filter_map(|v| {
                    v.as_object()
                        .and_then(|o| o.get("name"))
                        .and_then(Value::as_str)
                        .map(|n| py_strip(n).to_string())
                        .filter(|n| !n.is_empty())
                })
                .collect()
        })
        .unwrap_or_default();
    let parts = folder_parts(home, note);
    let recording = !is_memo(note);
    let mid = note.get("meeting_id").and_then(Value::as_str).unwrap_or("");
    let title = note.get("title").and_then(Value::as_str).unwrap_or("");
    let created_at = note
        .get("created_at")
        .and_then(Value::as_str)
        .unwrap_or("");

    let mut out = vec![
        "---".to_string(),
        format!("tractus_id: {mid}"),
        format!("title: {}", yaml_scalar(title)),
        format!("created: {created_at}"),
    ];
    if recording {
        if let Some(dur) = note
            .get("audio")
            .and_then(Value::as_object)
            .and_then(|a| a.get("duration_sec"))
            .and_then(Value::as_f64)
        {
            out.push(format!("duration: {}", hms(dur)));
        }
    }
    if !names.is_empty() {
        let joined = names
            .iter()
            .map(|x| yaml_scalar(x))
            .collect::<Vec<_>>()
            .join(", ");
        out.push(format!("participants: [{joined}]"));
    }
    if let Some(ev) = load_event(dir) {
        if !ev.attendees.is_empty() {
            let joined = ev
                .attendees
                .iter()
                .map(|x| yaml_scalar(x))
                .collect::<Vec<_>>()
                .join(", ");
            out.push(format!("attendees: [{joined}]"));
        }
    }
    out.extend(meta_lines(note, parts.last().map(String::as_str)));
    out.push("---".to_string());
    out.push(String::new());
    out.push(format!("# {title}"));
    out.push(String::new());

    if let Some(att) = audio {
        out.push(format!("![[{att}]]"));
        out.push(String::new());
    }

    if !recording {
        if let Some(segs) = note.get("segments").and_then(Value::as_array) {
            for s in segs {
                let p = seg_text(s);
                if !p.is_empty() {
                    out.push(p);
                    out.push(String::new());
                }
            }
        }
    } else if let Some(enhanced_md) = read_summary_markdown(dir, ENHANCED_KEY) {
        let enhanced = demote_summary_body(&enhanced_md);
        if !enhanced.is_empty() {
            out.push(format!("## {}", words.enhanced_heading));
            out.push(String::new());
            out.extend(enhanced);
            out.push(String::new());
        } else {
            let memos = memo_lines(note);
            if !memos.is_empty() {
                out.push(format!("## {}", words.my_memo_heading));
                out.push(String::new());
                for m in memos {
                    out.push(m["text"].as_str().unwrap_or("").to_string());
                }
                out.push(String::new());
            }
        }
    } else {
        let memos = memo_lines(note);
        if !memos.is_empty() {
            out.push(format!("## {}", words.my_memo_heading));
            out.push(String::new());
            for m in memos {
                out.push(m["text"].as_str().unwrap_or("").to_string());
            }
            out.push(String::new());
        }
    }

    let summary_arg = summary.filter(|&k| k != ENHANCED_KEY);
    let mut picked = pick_summary(dir, summary_arg, &words.summary.minutes_name);
    if picked.as_deref() == Some(ENHANCED_KEY) {
        picked = None;
    }
    if let Some(ref k) = picked {
        if let Some(raw_md) = read_summary_markdown(dir, k) {
            let body = demote_summary_body(&raw_md);
            if !body.is_empty() {
                let name = list_summaries(dir, &words.summary.minutes_name)
                    .into_iter()
                    .find(|x| x.key == *k)
                    .map(|x| x.name)
                    .unwrap_or_else(|| k.clone());
                out.push(format!(
                    "## {}",
                    words.summary_with_name.replace("{name}", &name)
                ));
                out.push(String::new());
                out.extend(body);
                out.push(String::new());
            }
        }
    }

    if recording && is_recorded(note) {
        out.push(words.doc.not_converted.clone());
        out.push(String::new());
    } else if recording {
        let rows = export_rows(note, &words.doc.speaker);
        if !rows.is_empty() {
            out.push(format!("> [!note]- {}", words.transcript_heading));
            for (s, who, text) in rows {
                let start = s.get("start").and_then(Value::as_f64).unwrap_or(0.0);
                let prefix = match who {
                    Some(w) => format!("**{w}**: "),
                    None => String::new(),
                };
                out.push(format!("> [{}] {prefix}{text}", hms(start)));
            }
            out.push(String::new());
        }
    }

    let joined = out.join("\n");
    format!("{}\n", joined.trim_end_matches('\n'))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// frontmatter(`---` … `---`) 줄들과 그 아래 본문으로 나눈다. frontmatter가 없으면 None
fn split_front(text: &str) -> Option<(Vec<&str>, &str)> {
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))?;
    let mut front = Vec::new();
    let mut pos = 0;
    for line in rest.split_inclusive('\n') {
        pos += line.len();
        let bare = line.trim_end_matches(['\n', '\r']);
        if bare == "---" {
            return Some((front, &rest[pos..]));
        }
        front.push(bare);
    }
    None
}

/// frontmatter 아래 본문 (없으면 전부). 고쳤는지는 이것으로 본다: 속성만 더한 파일은 고친 것이 아니다
fn body_of(text: &str) -> &str {
    split_front(text).map_or(text, |(_, body)| body)
}

/// 사람이 볼트에서 본문을 고쳤는가. 예전 기록(본문 해시 없음)은 파일 전체를 비교한다
fn is_edited(bytes: &[u8], rec: &Value) -> bool {
    match rec.get("body_sha256").and_then(Value::as_str) {
        Some(h) => sha256_hex(body_of(&String::from_utf8_lossy(bytes)).as_bytes()) != h,
        None => sha256_hex(bytes) != rec["sha256"].as_str().unwrap_or(""),
    }
}

/// frontmatter 줄을 맨 위 키마다 (키, 줄들)로 묶는다. 들여 쓴 줄·`- ` 목록·주석 줄은 앞 키에 붙는다
fn front_blocks<'a>(front: &[&'a str]) -> Vec<(String, Vec<&'a str>)> {
    let mut out: Vec<(String, Vec<&'a str>)> = Vec::new();
    for &line in front {
        if !line.starts_with([' ', '\t', '-', '#']) && line.contains(':') {
            let key = line.split(':').next().unwrap_or("").trim().trim_matches(['"', '\'']);
            out.push((key.to_string(), vec![line]));
        } else if let Some(last) = out.last_mut() {
            last.1.push(line);
        }
    }
    out
}

/// 새로 그린 파일에 예전 파일에서 사람이 넣은 속성(Tractus가 쓰지 않는 키)을 frontmatter 끝에 다시 붙인다
pub fn keep_person_props(rendered: &str, prev: &str) -> String {
    let (Some((new_front, body)), Some((old_front, _))) = (split_front(rendered), split_front(prev)) else {
        return rendered.to_string();
    };
    let extra: Vec<&str> = front_blocks(&old_front)
        .into_iter()
        .filter(|(k, _)| !OWN_KEYS.contains(&k.as_str()))
        .flat_map(|(_, lines)| lines)
        .collect();
    if extra.is_empty() {
        return rendered.to_string();
    }
    let mut out = String::from("---\n");
    for line in new_front.iter().chain(&extra) {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str("---\n");
    out.push_str(body);
    out
}

/// 존재하지 않는 꼬리 경로가 있어도 존재하는 상위 조상을 canonicalize해 실제 경로를 만든다.
fn resolve_path(p: &Path) -> PathBuf {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(p)
    };
    let mut stack = Vec::new();
    let mut cur = abs.as_path();
    while !cur.exists() {
        let Some(name) = cur.file_name() else {
            break;
        };
        stack.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent;
    }
    let mut base = fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
    for part in stack.into_iter().rev() {
        base.push(part);
    }
    base
}

fn is_inside(p: &Path, root: &Path) -> bool {
    p == root || p.ancestors().any(|a| a == root)
}

fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if !a.exists() || !b.exists() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) {
            return ma.dev() == mb.dev() && ma.ino() == mb.ino();
        }
        false
    }
    #[cfg(not(unix))]
    {
        matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(ca), Ok(cb)) if ca == cb)
    }
}

fn claims_tractus_id(p: &Path, mid: &str) -> bool {
    let Ok(bytes) = fs::read(p) else {
        return false;
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return false;
    };
    let mut lines = text.split('\n').take(40);
    let Some(first) = lines.next() else {
        return false;
    };
    if first.trim_end_matches('\r').trim_matches(is_py_space) != "---" {
        return false;
    }
    let want = format!("tractus_id: {mid}");
    lines.any(|l| l.trim_end_matches('\r').trim_matches(is_py_space) == want)
}

fn collect_md_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            if name.starts_with('.') {
                continue;
            }
        }
        if p.is_dir() {
            collect_md_files(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("md") && p.is_file() {
            out.push(p);
        }
    }
}

fn find_existing(
    root: &Path,
    mid: &str,
    rec: Option<&Value>,
) -> Option<PathBuf> {
    if let Some(rel) = rec.and_then(|r| r.get("path")).and_then(Value::as_str) {
        let p = root.join(rel);
        if p.is_file() && is_inside(&resolve_path(&p), root) && claims_tractus_id(&p, mid) {
            return Some(p);
        }
    }
    let mut candidates = Vec::new();
    collect_md_files(root, &mut candidates);
    candidates.sort();
    candidates
        .into_iter()
        .find(|p| claims_tractus_id(p, mid))
}

fn find_free_target(
    root: &Path,
    parts: &[String],
    stem: &str,
    mid: &str,
    mine: Option<&Path>,
    untitled: &str,
) -> Result<PathBuf, ObsidianError> {
    let mut folder = root.to_path_buf();
    for x in parts {
        folder.push(safe_name(x, 40, untitled));
    }
    for n in 1..1000 {
        let fname = if n == 1 {
            format!("{stem}.md")
        } else {
            format!("{stem} ({n}).md")
        };
        let p = folder.join(fname);
        if !p.exists() || mine.is_some_and(|m| same_file(&p, m)) || claims_tractus_id(&p, mid) {
            return Ok(p);
        }
    }
    Err(ObsidianError::TooManySameName)
}

fn load_manifest(root: &Path) -> BTreeMap<String, Value> {
    let Ok(raw) = fs::read_to_string(root.join(MANIFEST)) else {
        return BTreeMap::new();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return BTreeMap::new();
    };
    let Some(notes) = val.get("notes").and_then(Value::as_object) else {
        return BTreeMap::new();
    };
    notes
        .iter()
        .filter(|(_, v)| {
            v.as_object()
                .is_some_and(|o| o.get("path").is_some_and(Value::is_string) && o.get("sha256").is_some_and(Value::is_string))
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

fn rel_posix(target: &Path, root: &Path) -> String {
    let rel = target.strip_prefix(root).unwrap_or(target);
    rel.components()
        .filter_map(|c| match c {
            Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendResult {
    pub status: String,
    pub path: String,
    pub audio: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn send(
    dir: &Path,
    note: &Value,
    home: &Path,
    vault: &Path,
    summary: Option<&str>,
    with_audio: bool,
    force: bool,
    words: &ObsidianWords,
) -> Result<SendResult, ObsidianError> {
    if !vault.is_dir() {
        return Err(ObsidianError::NoVault);
    }
    let root = resolve_path(&resolve_path(vault).join(ROOT));
    let h = resolve_path(home);
    if is_inside(&root, &h) || is_inside(&h, &root) {
        return Err(ObsidianError::InsideHome);
    }
    let mid = note
        .get("meeting_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let title = note.get("title").and_then(Value::as_str).unwrap_or("");
    let created_prefix: String = note
        .get("created_at")
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .take(10)
        .collect();

    let mut manifest = load_manifest(&root);
    let old = if root.is_dir() {
        find_existing(&root, mid, manifest.get(mid))
    } else {
        None
    };
    let edited = match old {
        Some(ref old_p) => match manifest.get(mid) {
            None => true,
            Some(rec) => is_edited(&fs::read(old_p)?, rec),
        },
        None => false,
    };
    // 요약을 고르지 않았으면(자동 보내기) 지난번에 보낸 요약을 쓴다. 볼트 파일의 값이라 이 노트에 있는 요약일 때만
    let remembered = manifest
        .get(mid)
        .and_then(|r| r.get("summary"))
        .and_then(Value::as_str)
        .filter(|k| list_summaries(dir, &words.summary.minutes_name).iter().any(|x| x.key == *k))
        .map(str::to_string);
    let summary = summary.or(remembered.as_deref());
    if edited && !force {
        return Ok(SendResult {
            status: "edited".to_string(),
            path: old.as_ref().unwrap().to_string_lossy().into_owned(),
            audio: None,
        });
    }

    send_write(
        dir,
        note,
        home,
        &root,
        summary,
        with_audio,
        &mut manifest,
        old.as_deref(),
        edited,
        &created_prefix,
        title,
        mid,
        words,
    )
}

#[allow(clippy::too_many_arguments)]
fn send_write(
    dir: &Path,
    note: &Value,
    home: &Path,
    root: &Path,
    summary: Option<&str>,
    with_audio: bool,
    manifest: &mut BTreeMap<String, Value>,
    old: Option<&Path>,
    edited: bool,
    created_prefix: &str,
    title: &str,
    mid: &str,
    words: &ObsidianWords,
) -> Result<SendResult, ObsidianError> {
    let stem = safe_name(&format!("{created_prefix} {title}"), 100, &words.untitled);
    let target = find_free_target(
        root,
        &folder_parts(home, note),
        &stem,
        mid,
        old,
        &words.untitled,
    )?;

    let src_audio = note
        .get("audio")
        .and_then(Value::as_object)
        .and_then(|a| a.get("file"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|f| dir.join(f));

    let mut att: Option<PathBuf> = None;
    if with_audio {
        if let Some(ref src) = src_audio {
            if src.is_file() {
                let ext = src
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| format!(".{e}"))
                    .unwrap_or_default();
                let dst = root.join(ATTACHMENTS).join(format!("{mid}{ext}"));
                let same_size = dst.is_file()
                    && fs::metadata(&dst).ok().map(|m| m.len())
                        == fs::metadata(src).ok().map(|m| m.len());
                if !same_size {
                    if let Some(parent) = dst.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let tmp = dst.with_file_name(format!(
                        "{}.tmp",
                        dst.file_name().and_then(|n| n.to_str()).unwrap_or("att")
                    ));
                    fs::copy(src, &tmp)?;
                    fs::rename(&tmp, &dst)?;
                }
                att = Some(dst);
            }
        }
    }

    let att_name = att
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str());
    let mut rendered = render(dir, note, home, summary, att_name, words);
    if let Some(prev) = old.and_then(|p| fs::read_to_string(p).ok()) {
        rendered = keep_person_props(&rendered, &prev);
    }
    let data = rendered.as_bytes();

    let status = match old {
        None => "created",
        Some(old_p) if same_file(&target, old_p) && fs::read(old_p).ok().as_deref() == Some(data) => {
            "unchanged"
        }
        Some(_) => "updated",
    };

    if status != "unchanged" {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs_compat::write_atomic(&target, &rendered)?;
        if let Some(old_p) = old {
            if !same_file(&target, old_p) && !edited {
                let _ = fs::remove_file(old_p);
            }
        }
    }

    let mut rec = json!({
        "path": rel_posix(&target, root),
        "sha256": sha256_hex(data),
        "body_sha256": sha256_hex(body_of(&rendered).as_bytes()),
    });
    if let Some(k) = summary {
        rec["summary"] = json!(k);
    }
    // 같은 기록이면 다시 쓰지 않는다 (자동 보내기가 바뀌지 않은 노트마다 기록 파일을 쓰지 않게)
    if manifest.get(mid) != Some(&rec) {
        manifest.insert(mid.to_string(), rec);
        if let Some(parent) = root.join(MANIFEST).parent() {
            fs::create_dir_all(parent)?;
        }
        fs_compat::write_atomic(
            &root.join(MANIFEST),
            &json_pretty_1(&json!({ "notes": manifest })),
        )?;
    }

    Ok(SendResult {
        status: status.to_string(),
        path: target.to_string_lossy().into_owned(),
        audio: att.map(|p| p.to_string_lossy().into_owned()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp_dir(tag: &str) -> PathBuf {
        let ns = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("tractus_obs_{tag}_{ns}"));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn person_props_are_kept_and_own_keys_are_redrawn() {
        let rendered = "---\ntractus_id: A\ntitle: 새 제목\n---\n\n# 새 제목\n";
        let prev = "---\ntractus_id: A\ntitle: 옛 제목\ntags: [옛]\nstatus: done\naliases:\n  - 별칭\n- 둘\n\"my key\": 1\n---\n\n# 옛 제목\n고친 본문\n";
        assert_eq!(
            keep_person_props(rendered, prev),
            "---\ntractus_id: A\ntitle: 새 제목\nstatus: done\naliases:\n  - 별칭\n- 둘\n\"my key\": 1\n---\n\n# 새 제목\n"
        );
        // 더한 속성이 없거나 frontmatter가 없으면 그대로
        assert_eq!(keep_person_props(rendered, "---\ntitle: x\ntags: [a]\n---\nbody"), rendered);
        assert_eq!(keep_person_props(rendered, "no front matter"), rendered);
        assert_eq!(keep_person_props("plain", prev), "plain");
        // CRLF로 저장된 파일도 읽는다
        assert_eq!(
            keep_person_props(rendered, "---\r\ntractus_id: A\r\nstatus: done\r\n---\r\nbody"),
            "---\ntractus_id: A\ntitle: 새 제목\nstatus: done\n---\n\n# 새 제목\n"
        );
        assert_eq!(body_of(prev), "\n# 옛 제목\n고친 본문\n");
        assert_eq!(body_of("no front"), "no front");
    }

    #[test]
    fn every_rendered_front_key_is_an_own_key() {
        let home = tmp_dir("keys");
        let note = json!({
            "meeting_id": "01KEYS", "title": "키", "created_at": "2026-12-08T09:00:00+09:00",
            "audio": {"file": "audio.ogg", "duration_sec": 61.0},
            "speakers": {"S1": {"name": "김민수"}}, "tags": ["개발"], "favorite": true,
            "segments": [],
        });
        let out = render(&home, &note, &home, None, None, &ObsidianWords::korean());
        let (front, _) = split_front(&out).unwrap();
        let keys: Vec<String> = front_blocks(&front).into_iter().map(|(k, _)| k).collect();
        assert!(keys.len() >= 7, "{keys:?}");
        assert!(keys.iter().all(|k| OWN_KEYS.contains(&k.as_str())), "{keys:?}");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn send_keeps_added_props_moves_on_rename_and_skips_body_edits() {
        let base = tmp_dir("send");
        let home = base.join("home");
        let dir = home.join("meetings/n1");
        let vault = base.join("vault");
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(&vault).unwrap();
        let words = ObsidianWords::korean();
        let mut note = json!({
            "meeting_id": "01SEND", "title": "첫 제목", "created_at": "2026-12-08T09:00:00+09:00",
            "kind": "memo", "segments": [{"id": "m0001", "text": "본문", "start": 0.0, "end": 0.0}],
        });
        let send = |note: &Value, force: bool| send(&dir, note, &home, &vault, None, false, force, &words).unwrap();

        let r1 = send(&note, false);
        assert_eq!(r1.status, "created");
        // 사람이 속성만 더했다: 고친 것이 아니다. 제목이 바뀌면 새 위치로 옮기고 속성은 남긴다
        let text = fs::read_to_string(&r1.path).unwrap();
        fs::write(&r1.path, text.replacen("---\n\n", "status: done\n---\n\n", 1)).unwrap();
        assert_eq!(send(&note, false).status, "unchanged");
        note["title"] = json!("새 제목");
        let r2 = send(&note, false);
        assert_eq!(r2.status, "updated");
        assert!(r2.path.ends_with("2026-12-08 새 제목.md") && !Path::new(&r1.path).exists());
        let moved = fs::read_to_string(&r2.path).unwrap();
        assert!(moved.contains("title: 새 제목\n") && moved.contains("status: done\n---\n"), "{moved}");

        // 본문을 고쳤다: 쓰지 않는다. force면 덮어쓰고 속성은 남긴다
        fs::write(&r2.path, format!("{moved}고친 줄\n")).unwrap();
        let r3 = send(&note, false);
        assert_eq!((r3.status.as_str(), r3.path.as_str()), ("edited", r2.path.as_str()));
        assert!(fs::read_to_string(&r2.path).unwrap().ends_with("고친 줄\n"));
        assert_eq!(send(&note, true).status, "updated");
        let forced = fs::read_to_string(&r2.path).unwrap();
        assert!(!forced.contains("고친 줄") && forced.contains("status: done\n"));

        // 예전 기록(본문 해시 없음)은 파일 전체로 비교한다
        let root = resolve_path(&vault).join(ROOT);
        let mut m: Value = serde_json::from_str(&fs::read_to_string(root.join(MANIFEST)).unwrap()).unwrap();
        m["notes"]["01SEND"].as_object_mut().unwrap().remove("body_sha256");
        fs::write(root.join(MANIFEST), m.to_string()).unwrap();
        fs::write(&r2.path, forced.replacen("---\n\n", "x: 1\n---\n\n", 1)).unwrap();
        assert_eq!(send(&note, false).status, "edited");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn remembered_summary_is_used_only_when_the_note_has_it() {
        let base = tmp_dir("sum");
        let home = base.join("home");
        let dir = home.join("meetings/n1");
        let vault = base.join("vault");
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(&vault).unwrap();
        let words = ObsidianWords::korean();
        let note = json!({"meeting_id": "01SUM", "title": "요약", "created_at": "2026-12-08T09:00:00+09:00", "kind": "memo", "segments": []});
        let root = resolve_path(&vault).join(ROOT);
        fs::create_dir_all(&root).unwrap();
        // 볼트의 기록이 이 노트에 없는 요약(또는 경로)을 가리키면 쓰지 않는다
        fs::write(root.join(MANIFEST), r#"{"notes": {"01SUM": {"path": "x.md", "sha256": "0", "summary": "../../etc"}}}"#).unwrap();
        send(&dir, &note, &home, &vault, None, false, false, &words).unwrap();
        let m: Value = serde_json::from_str(&fs::read_to_string(root.join(MANIFEST)).unwrap()).unwrap();
        assert!(m["notes"]["01SUM"].get("summary").is_none(), "{m}");
        send(&dir, &note, &home, &vault, Some("brief"), false, false, &words).unwrap();
        let m: Value = serde_json::from_str(&fs::read_to_string(root.join(MANIFEST)).unwrap()).unwrap();
        assert_eq!(m["notes"]["01SUM"]["summary"], "brief");
        let _ = fs::remove_dir_all(&base);
    }
}
