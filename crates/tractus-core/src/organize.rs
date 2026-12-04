//! 노트 정리: 즐겨찾기·태그·폴더·정렬 (`src/tractus/organize.py` 1:1 이식).
//! 화면 문장 대신 구조화된 `OrganizeError`를 돌려주고, 잠금 순서는 `folders_lock` → `note_lock`을 지킨다.

use crate::fs_compat;
use crate::pytext::{parse_iso_dt, py_casefold, py_strip, strip_cf_keep_zwj};
use crate::store::{
    edit_transcript, is_memo, is_recorded, json_pretty_1, new_ulid, note_lock, one_line,
    read_transcript, render_files, DocWords, StoreError,
};
use chrono::{DateTime, Local, SecondsFormat};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

pub const FOLDERS_FILE: &str = "folders.json";
pub const FOLDERS_LOCK: &str = ".folders.lock";
pub const MAX_TAGS: usize = 20;
pub const MAX_TAG: usize = 30;
pub const MAX_FOLDER_NAME: usize = 40;
pub const MAX_DEPTH: usize = 3;
pub const NO_FOLDER: &str = "none";
pub const SORTS: &[&str] = &["created", "updated", "title", "duration"];
pub const ORDERS: &[&str] = &["asc", "desc"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrganizeError {
    TagComma,
    TagTooLong,
    TagsTooMany,
    FolderEmpty,
    FolderReserved,
    FolderSlash,
    FolderTooLong,
    FolderDup,
    FolderDepth,
    FolderMissing,
    FolderLoop,
    FolderAmbiguous,
    MetaFormat,
    SortBad,
    OrderBad,
    Store(StoreError),
}

impl fmt::Display for OrganizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TagComma => write!(f, "tag cannot contain commas"),
            Self::TagTooLong => write!(f, "tag exceeds max length"),
            Self::TagsTooMany => write!(f, "too many tags"),
            Self::FolderEmpty => write!(f, "folder name is empty"),
            Self::FolderReserved => write!(f, "reserved folder name: {NO_FOLDER}"),
            Self::FolderSlash => write!(f, "folder name cannot contain /"),
            Self::FolderTooLong => write!(f, "folder name exceeds max length"),
            Self::FolderDup => write!(f, "duplicate folder name"),
            Self::FolderDepth => write!(f, "folder depth exceeds max depth"),
            Self::FolderMissing => write!(f, "folder not found"),
            Self::FolderLoop => write!(f, "cannot move folder into itself"),
            Self::FolderAmbiguous => write!(f, "ambiguous folder name"),
            Self::MetaFormat => write!(f, "invalid note meta format"),
            Self::SortBad => write!(f, "invalid sort field"),
            Self::OrderBad => write!(f, "invalid sort order"),
            Self::Store(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for OrganizeError {}

impl From<StoreError> for OrganizeError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

impl From<std::io::Error> for OrganizeError {
    fn from(e: std::io::Error) -> Self {
        Self::Store(StoreError::Io(e.to_string()))
    }
}

/// 이름·태그 비교 키: NFC + casefold (로케일에 따르지 않는다).
pub fn fold(s: &str) -> String {
    let nfc: String = s.nfc().collect();
    py_casefold(&nfc)
}

/// 태그 한 개 정리. 비면 빈 문자열(호출자가 건너뛴다), 쉼표·30자 초과는 오류.
pub fn clean_tag(raw: &str) -> Result<String, OrganizeError> {
    let ol = one_line(raw);
    let vis_nfc: String = strip_cf_keep_zwj(&ol).nfc().collect();
    let tag = py_strip(vis_nfc.trim_start_matches('#')).to_string();
    if tag.contains(',') {
        return Err(OrganizeError::TagComma);
    }
    if tag.chars().count() > MAX_TAG {
        return Err(OrganizeError::TagTooLong);
    }
    Ok(tag)
}

/// 태그 목록 정리: 빈 것은 건너뛰고 대소문자 구분 없이 처음 쓴 모양을 남긴다. 20개 초과는 오류.
pub fn clean_tags(raw: &Value) -> Result<Vec<String>, OrganizeError> {
    let Some(arr) = raw.as_array() else {
        return Err(OrganizeError::MetaFormat);
    };
    let mut keys: Vec<String> = Vec::new();
    let mut vals: HashMap<String, String> = HashMap::new();
    for item in arr {
        let Some(s) = item.as_str() else {
            return Err(OrganizeError::MetaFormat);
        };
        let tag = clean_tag(s)?;
        if !tag.is_empty() {
            let k = fold(&tag);
            if let std::collections::hash_map::Entry::Vacant(e) = vals.entry(k.clone()) {
                e.insert(tag);
                keys.push(k);
            }
        }
    }
    if keys.len() > MAX_TAGS {
        return Err(OrganizeError::TagsTooMany);
    }
    Ok(keys.into_iter().map(|k| vals.remove(&k).unwrap()).collect())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteMeta {
    pub favorite: bool,
    pub tags: Vec<String>,
    pub folder: Option<String>,
}

/// 노트의 정리 정보. 키가 없거나 모양이 달라도 기본값을 돌려준다.
pub fn meta_of(t: &Value) -> NoteMeta {
    let favorite = t.get("favorite").and_then(Value::as_bool) == Some(true);
    let tags = match t.get("tags").and_then(Value::as_array) {
        Some(arr) => arr
            .iter()
            .filter_map(Value::as_str)
            .filter(|s| !py_strip(s).is_empty())
            .map(String::from)
            .collect(),
        None => Vec::new(),
    };
    let folder = t
        .get("folder")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);
    NoteMeta {
        favorite,
        tags,
        folder,
    }
}

/// patch(`{"favorite"?, "tags"?, "folder"?}`)를 검증해 반영한 새 전사와 저장된 `NoteMeta`.
pub fn apply_meta(
    t: &Value,
    patch: &Value,
    folder_ids: &HashSet<String>,
) -> Result<(Value, NoteMeta), OrganizeError> {
    let Some(pobj) = patch.as_object() else {
        return Err(OrganizeError::MetaFormat);
    };
    for k in pobj.keys() {
        if !matches!(k.as_str(), "favorite" | "tags" | "folder") {
            return Err(OrganizeError::MetaFormat);
        }
    }
    let mut new = t.clone();
    let Some(root) = new.as_object_mut() else {
        return Err(OrganizeError::MetaFormat);
    };

    if let Some(fav_val) = pobj.get("favorite") {
        let Some(fav) = fav_val.as_bool() else {
            return Err(OrganizeError::MetaFormat);
        };
        root.remove("favorite");
        if fav {
            root.insert("favorite".to_string(), Value::Bool(true));
        }
    }
    if let Some(tags_val) = pobj.get("tags") {
        let tags = clean_tags(tags_val)?;
        root.remove("tags");
        if !tags.is_empty() {
            root.insert("tags".to_string(), json!(tags));
        }
    }
    if let Some(folder_val) = pobj.get("folder") {
        let folder_opt = match folder_val {
            Value::Null => None,
            Value::String(s) => Some(s.clone()),
            _ => return Err(OrganizeError::MetaFormat),
        };
        if let Some(ref fid) = folder_opt {
            if !folder_ids.contains(fid) {
                return Err(OrganizeError::FolderMissing);
            }
        }
        root.remove("folder");
        if let Some(fid) = folder_opt {
            root.insert("folder".to_string(), Value::String(fid));
        }
    }
    let meta = meta_of(&new);
    Ok((new, meta))
}

/// 노트의 정리 정보를 바꾼다 (`note_lock` 안에서 저장, 폴더 지정 시 `folders_lock` → `note_lock`).
pub fn set_note_meta(
    home: &Path,
    dir: &Path,
    patch: &Value,
    words: &DocWords,
) -> Result<NoteMeta, OrganizeError> {
    let Some(pobj) = patch.as_object() else {
        return Err(OrganizeError::MetaFormat);
    };
    for k in pobj.keys() {
        if !matches!(k.as_str(), "favorite" | "tags" | "folder") {
            return Err(OrganizeError::MetaFormat);
        }
    }
    let needs_folder_check = matches!(pobj.get("folder"), Some(v) if !v.is_null());
    let run = |ids: &HashSet<String>| -> Result<NoteMeta, OrganizeError> {
        let mut out_err: Option<OrganizeError> = None;
        let res = edit_transcript(dir, words, |tr| match apply_meta(&tr, patch, ids) {
            Ok(pair) => Ok(pair),
            Err(e) => {
                out_err = Some(e);
                Err(StoreError::InvalidInput("organize error".to_string()))
            }
        });
        match (out_err, res) {
            (Some(e), _) => Err(e),
            (None, Ok(m)) => Ok(m),
            (None, Err(e)) => Err(OrganizeError::Store(e)),
        }
    };
    if !needs_folder_check {
        run(&HashSet::new())
    } else {
        folders_lock(home, || {
            let ids: HashSet<String> = load_folders(home).into_iter().map(|f| f.id).collect();
            run(&ids)
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
    pub order: i64,
    pub created_at: String,
}

fn parse_one_folder(raw: &Value) -> Option<Folder> {
    let obj = raw.as_object()?;
    let id = obj.get("id").and_then(Value::as_str).filter(|s| !s.is_empty())?;
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !py_strip(s).is_empty())?;
    let parent = obj
        .get("parent")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let order = obj.get("order").and_then(Value::as_i64).unwrap_or(0);
    let created_at = obj
        .get("created_at")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Some(Folder {
        id: id.to_string(),
        name: name.to_string(),
        parent,
        order,
        created_at,
    })
}

fn sanitize_folders(mut folders: Vec<Folder>) -> Vec<Folder> {
    let ids: HashSet<String> = folders.iter().map(|f| f.id.clone()).collect();
    for f in &mut folders {
        if f.parent.as_deref().is_some_and(|p| !ids.contains(p) || p == f.id) {
            f.parent = None;
        }
    }
    let idx_of: HashMap<String, usize> = folders
        .iter()
        .enumerate()
        .map(|(i, f)| (f.id.clone(), i))
        .collect();
    for i in 0..folders.len() {
        let mut seen: HashSet<String> = HashSet::from([folders[i].id.clone()]);
        let mut cur = i;
        while let Some(ref p) = folders[cur].parent {
            if !seen.insert(p.clone()) {
                folders[cur].parent = None;
                break;
            }
            cur = idx_of[p];
        }
    }
    folders
}

pub fn load_folders(home: &Path) -> Vec<Folder> {
    let Ok(raw) = fs::read_to_string(home.join(FOLDERS_FILE)) else {
        return Vec::new();
    };
    let Ok(data) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let Some(items) = data.get("folders").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut folders = Vec::new();
    for raw_item in items {
        if let Some(f) = parse_one_folder(raw_item) {
            if seen.insert(f.id.clone()) {
                folders.push(f);
            }
        }
    }
    let mut sane = sanitize_folders(folders);
    sane.sort_by(|a, b| {
        (
            a.parent.as_deref().unwrap_or(""),
            a.order,
            fold(&a.name),
            a.id.as_str(),
        )
            .cmp(&(
                b.parent.as_deref().unwrap_or(""),
                b.order,
                fold(&b.name),
                b.id.as_str(),
            ))
    });
    sane
}

pub fn folders_lock<F, R>(home: &Path, f: F) -> Result<R, OrganizeError>
where
    F: FnOnce() -> Result<R, OrganizeError>,
{
    fs::create_dir_all(home)?;
    let _guard = fs_compat::lock_exclusive(&home.join(FOLDERS_LOCK))?;
    f()
}

fn save_folders(home: &Path, folders: &[Folder]) -> Result<(), OrganizeError> {
    let path = home.join(FOLDERS_FILE);
    if path.exists() {
        let ok = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .is_some();
        if !ok {
            let _ = fs::rename(&path, home.join(format!("{FOLDERS_FILE}.corrupt")));
        }
    }
    let payload = json!({ "version": 1, "folders": folders });
    fs_compat::write_atomic(&path, &json_pretty_1(&payload))?;
    Ok(())
}

pub fn clean_folder_name(raw: &str) -> Result<String, OrganizeError> {
    let ol = one_line(raw);
    let name: String = strip_cf_keep_zwj(&ol).nfc().collect();
    if name.is_empty() {
        return Err(OrganizeError::FolderEmpty);
    }
    if py_casefold(&name) == NO_FOLDER {
        return Err(OrganizeError::FolderReserved);
    }
    if name.contains('/') {
        return Err(OrganizeError::FolderSlash);
    }
    if name.chars().count() > MAX_FOLDER_NAME {
        return Err(OrganizeError::FolderTooLong);
    }
    Ok(name)
}

pub fn folder_depth(folders: &[Folder], fid: Option<&str>) -> usize {
    let by_id: HashMap<&str, &Folder> = folders.iter().map(|f| (f.id.as_str(), f)).collect();
    let mut n = 0usize;
    let mut cur = fid;
    while let Some(id) = cur {
        let Some(f) = by_id.get(id) else {
            break;
        };
        if n > folders.len() {
            break;
        }
        n += 1;
        cur = f.parent.as_deref();
    }
    n
}

pub fn children_of<'a>(folders: &'a [Folder], fid: Option<&str>) -> Vec<&'a Folder> {
    folders
        .iter()
        .filter(|f| f.parent.as_deref() == fid)
        .collect()
}

pub fn descendants(folders: &[Folder], fid: &str) -> HashSet<String> {
    let mut out = HashSet::from([fid.to_string()]);
    let mut stack = vec![fid.to_string()];
    while let Some(top) = stack.pop() {
        for c in children_of(folders, Some(top.as_str())) {
            if out.insert(c.id.clone()) {
                stack.push(c.id.clone());
            }
        }
    }
    out
}

fn height(folders: &[Folder], fid: &str) -> usize {
    let max_child = children_of(folders, Some(fid))
        .into_iter()
        .map(|c| height(folders, &c.id))
        .max()
        .unwrap_or(0);
    1 + max_child
}

fn free_name(folders: &[Folder], parent: Option<&str>, name: &str, skip: Option<&str>) -> String {
    let taken: HashSet<String> = children_of(folders, parent)
        .into_iter()
        .filter(|f| Some(f.id.as_str()) != skip)
        .map(|f| fold(&f.name))
        .collect();
    let mut n = 1usize;
    let mut cand = name.to_string();
    while taken.contains(&fold(&cand)) {
        n += 1;
        let suffix = format!(" ({n})");
        let keep = MAX_FOLDER_NAME.saturating_sub(suffix.chars().count());
        let prefix: String = name.chars().take(keep).collect();
        cand = format!("{prefix}{suffix}");
    }
    cand
}

fn check_unique(
    folders: &[Folder],
    parent: Option<&str>,
    name: &str,
    skip: Option<&str>,
) -> Result<(), OrganizeError> {
    let want = fold(name);
    if children_of(folders, parent)
        .into_iter()
        .any(|f| Some(f.id.as_str()) != skip && fold(&f.name) == want)
    {
        return Err(OrganizeError::FolderDup);
    }
    Ok(())
}

fn known<'a>(folders: &'a [Folder], fid: &str) -> Result<&'a Folder, OrganizeError> {
    folders
        .iter()
        .find(|f| f.id == fid)
        .ok_or(OrganizeError::FolderMissing)
}

pub fn create_folder(
    home: &Path,
    name: &str,
    parent: Option<&str>,
    now_iso: Option<&str>,
) -> Result<Folder, OrganizeError> {
    let name = clean_folder_name(name)?;
    folders_lock(home, || {
        let mut folders = load_folders(home);
        if let Some(p) = parent {
            known(&folders, p)?;
        }
        if folder_depth(&folders, parent) + 1 > MAX_DEPTH {
            return Err(OrganizeError::FolderDepth);
        }
        check_unique(&folders, parent, &name, None)?;
        let order = children_of(&folders, parent)
            .into_iter()
            .map(|f| f.order)
            .max()
            .unwrap_or(0)
            + 1;
        let ts = now_iso
            .map(String::from)
            .unwrap_or_else(|| Local::now().to_rfc3339_opts(SecondsFormat::Secs, false));
        let made = Folder {
            id: new_ulid(),
            name,
            parent: parent.map(String::from),
            order,
            created_at: ts,
        };
        folders.push(made.clone());
        save_folders(home, &folders)?;
        Ok(made)
    })
}

pub fn rename_folder(
    home: &Path,
    fid: &str,
    name: &str,
    words: &DocWords,
) -> Result<Folder, OrganizeError> {
    let name = clean_folder_name(name)?;
    let renamed = folders_lock(home, || {
        let mut folders = load_folders(home);
        let cur = known(&folders, fid)?.clone();
        check_unique(&folders, cur.parent.as_deref(), &name, Some(fid))?;
        let renamed = Folder {
            name: name.clone(),
            ..cur
        };
        for f in &mut folders {
            if f.id == fid {
                *f = renamed.clone();
            }
        }
        save_folders(home, &folders)?;
        Ok(renamed)
    })?;
    let scope = HashSet::from([fid.to_string()]);
    rerender(&note_dirs_in(home, &scope), words);
    Ok(renamed)
}

pub fn move_folder(home: &Path, fid: &str, parent: Option<&str>) -> Result<Folder, OrganizeError> {
    folders_lock(home, || {
        let mut folders = load_folders(home);
        let cur = known(&folders, fid)?.clone();
        if let Some(p) = parent {
            known(&folders, p)?;
            if descendants(&folders, fid).contains(p) {
                return Err(OrganizeError::FolderLoop);
            }
        }
        if folder_depth(&folders, parent) + height(&folders, fid) > MAX_DEPTH {
            return Err(OrganizeError::FolderDepth);
        }
        let moved = if parent != cur.parent.as_deref() {
            check_unique(&folders, parent, &cur.name, Some(fid))?;
            let order = children_of(&folders, parent)
                .into_iter()
                .filter(|f| f.id != fid)
                .map(|f| f.order)
                .max()
                .unwrap_or(0)
                + 1;
            Folder {
                parent: parent.map(String::from),
                order,
                ..cur
            }
        } else {
            cur
        };
        for f in &mut folders {
            if f.id == fid {
                *f = moved.clone();
            }
        }
        save_folders(home, &folders)?;
        Ok(moved)
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletedFolderResult {
    pub deleted: String,
    pub moved_notes: usize,
    pub moved_folders: usize,
}

pub fn delete_folder(
    home: &Path,
    fid: &str,
    words: &DocWords,
) -> Result<DeletedFolderResult, OrganizeError> {
    let (moved_dirs, moved_folders) = folders_lock(home, || {
        let folders = load_folders(home);
        let cur = known(&folders, fid)?.clone();
        let target = cur.parent.clone();
        let patch = json!({ "folder": target });
        let allowed: HashSet<String> = target.iter().cloned().collect();
        let scope = HashSet::from([fid.to_string()]);
        let mut moved_dirs = Vec::new();
        for d in note_dirs_in(home, &scope) {
            let res = edit_transcript(&d, words, |tr| {
                apply_meta(&tr, &patch, &allowed).map_err(|e| StoreError::InvalidInput(e.to_string()))
            });
            if res.is_ok() {
                moved_dirs.push(d);
            }
        }

        let mut order = children_of(&folders, target.as_deref())
            .into_iter()
            .filter(|f| f.id != fid)
            .map(|f| f.order)
            .max()
            .unwrap_or(0);
        let kids_count = children_of(&folders, Some(fid)).len();
        let mut siblings: Vec<Folder> = folders.iter().filter(|f| f.id != fid).cloned().collect();
        let mut out = Vec::with_capacity(siblings.len());
        for mut f in folders {
            if f.id == fid {
                continue;
            }
            if f.parent.as_deref() == Some(fid) {
                order += 1;
                let new_name = free_name(&siblings, target.as_deref(), &f.name, Some(&f.id));
                f.parent = target.clone();
                f.order = order;
                f.name = new_name;
                for s in &mut siblings {
                    if s.id == f.id {
                        *s = f.clone();
                    }
                }
            }
            out.push(f);
        }
        save_folders(home, &out)?;
        Ok((moved_dirs, kids_count))
    })?;
    rerender(&moved_dirs, words);
    Ok(DeletedFolderResult {
        deleted: fid.to_string(),
        moved_notes: moved_dirs.len(),
        moved_folders,
    })
}

pub fn resolve_folder(home: &Path, reference: &str) -> Result<Option<String>, OrganizeError> {
    if reference == NO_FOLDER {
        return Ok(None);
    }
    let folders = load_folders(home);
    if folders.iter().any(|f| f.id == reference) {
        return Ok(Some(reference.to_string()));
    }
    let want = fold(reference);
    let hits: Vec<String> = folders
        .iter()
        .filter(|f| fold(&f.name) == want)
        .map(|f| f.id.clone())
        .collect();
    if hits.len() > 1 {
        return Err(OrganizeError::FolderAmbiguous);
    }
    hits.into_iter()
        .next()
        .map(Some)
        .ok_or(OrganizeError::FolderMissing)
}

/// 노트 폴더의 이름 경로 (최상위부터, 원래 이름). 깊이 상한 8.
pub fn folder_parts(home: &Path, note: &Value) -> Vec<String> {
    let folders = load_folders(home);
    let by_id: HashMap<&str, &Folder> = folders.iter().map(|f| (f.id.as_str(), f)).collect();
    let mut parts = Vec::new();
    let mut fid = meta_of(note).folder;
    while let Some(id) = fid {
        let Some(f) = by_id.get(id.as_str()) else {
            break;
        };
        if parts.len() >= 8 {
            break;
        }
        parts.insert(0, f.name.clone());
        fid = f.parent.clone();
    }
    parts
}

/// 노트 `dir`의 폴더 이름 (`transcript.md` frontmatter용).
pub fn folder_name_for(dir: &Path, t: &Value) -> Option<String> {
    let fid = meta_of(t).folder?;
    let canon = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let home = canon.parent()?.parent()?;
    load_folders(home)
        .into_iter()
        .find(|f| f.id == fid)
        .map(|f| f.name)
}

/// `(폴더, transcript)` 한 쌍씩. `raw_ok`가 false면 JSON을 해석하지 않고 건너뛴다.
pub fn iter_notes<F>(home: &Path, mut raw_ok: F) -> Vec<(PathBuf, Value)>
where
    F: FnMut(&str) -> bool,
{
    let meetings = home.join("meetings");
    let Ok(rd) = fs::read_dir(&meetings) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    dirs.sort();
    let mut out = Vec::new();
    for d in dirs {
        let tj = d.join("transcript.json");
        let Ok(raw) = fs::read_to_string(&tj) else {
            continue;
        };
        if !raw_ok(&raw) {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if val
            .as_object()
            .and_then(|o| o.get("meeting_id"))
            .and_then(Value::as_str)
            .is_some()
        {
            out.push((d, val));
        }
    }
    out
}

pub fn note_dirs_in(home: &Path, folder_ids: &HashSet<String>) -> Vec<PathBuf> {
    iter_notes(home, |raw| folder_ids.iter().any(|f| raw.contains(f)))
        .into_iter()
        .filter(|(_, t)| {
            meta_of(t)
                .folder
                .as_ref()
                .is_some_and(|f| folder_ids.contains(f))
        })
        .map(|(d, _)| d)
        .collect()
}

pub fn rerender(dirs: &[PathBuf], words: &DocWords) {
    for d in dirs {
        let _ = note_lock(d, || {
            let t = read_transcript(d)?;
            render_files(d, &t, words)
        });
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoteRow {
    pub meeting_id: String,
    pub title: String,
    pub kind: String,
    pub state: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub duration_sec: f64,
    pub favorite: bool,
    pub tags: Vec<String>,
    pub folder: Option<String>,
}

pub fn note_row(dir: &Path, t: &Value, folder_ids: Option<&HashSet<String>>) -> NoteRow {
    let mut meta = meta_of(t);
    if let Some(ids) = folder_ids {
        if meta.folder.as_ref().is_some_and(|f| !ids.contains(f)) {
            meta.folder = None;
        }
    }
    let created = t
        .get("created_at")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut updated = t
        .get("updated_at")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| created.clone());
    if updated.is_empty() {
        if let Ok(mtime) = fs::metadata(dir.join("transcript.json")).and_then(|m| m.modified()) {
            let dt: DateTime<Local> = mtime.into();
            updated = dt.to_rfc3339_opts(SecondsFormat::Secs, false);
        }
    }
    let duration_sec = t
        .get("audio")
        .and_then(Value::as_object)
        .and_then(|a| a.get("duration_sec"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    NoteRow {
        meeting_id: t["meeting_id"].as_str().unwrap_or("").to_string(),
        title: t
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        kind: if is_memo(t) { "memo" } else { "recording" }.to_string(),
        state: if is_recorded(t) {
            Some("recorded".to_string())
        } else {
            None
        },
        created_at: created,
        updated_at: updated,
        duration_sec,
        favorite: meta.favorite,
        tags: meta.tags,
        folder: meta.folder,
    }
}

fn parse_ts(s: &str) -> f64 {
    parse_iso_dt(s)
        .and_then(|dt| dt.timestamp_nanos_opt())
        .map(|ns| ns as f64 / 1e9)
        .unwrap_or(0.0)
}

pub fn list_notes(
    home: &Path,
    favorite: bool,
    tags: &[String],
    folder: Option<&str>,
    sort: &str,
    order: &str,
) -> Result<Vec<NoteRow>, OrganizeError> {
    if !SORTS.contains(&sort) {
        return Err(OrganizeError::SortBad);
    }
    if !ORDERS.contains(&order) {
        return Err(OrganizeError::OrderBad);
    }
    let folders = load_folders(home);
    let ids: HashSet<String> = folders.iter().map(|f| f.id.clone()).collect();
    let mut want: HashSet<String> = HashSet::new();
    for x in tags {
        want.insert(fold(&clean_tag(x)?));
    }
    let mut scope: HashSet<String> = HashSet::new();
    let mut only_root = false;
    if let Some(fref) = folder {
        match resolve_folder(home, fref)? {
            None => only_root = true,
            Some(fid) => scope = descendants(&folders, &fid),
        }
    }
    let mut prefilter_keys: Vec<&'static str> = Vec::new();
    if favorite {
        prefilter_keys.push("\"favorite\"");
    }
    if !want.is_empty() {
        prefilter_keys.push("\"tags\"");
    }
    if folder.is_some() && !only_root {
        prefilter_keys.push("\"folder\"");
    }

    let pairs = iter_notes(home, |raw| {
        prefilter_keys.iter().all(|k| raw.contains(k))
    });
    let mut rows: Vec<NoteRow> = Vec::new();
    for (d, t) in pairs {
        let row = note_row(&d, &t, Some(&ids));
        if favorite && !row.favorite {
            continue;
        }
        if !want.is_empty() {
            let have: HashSet<String> = row.tags.iter().map(|x| fold(x)).collect();
            if !want.is_subset(&have) {
                continue;
            }
        }
        if folder.is_some() {
            let ok = if only_root {
                row.folder.is_none()
            } else {
                row.folder.as_ref().is_some_and(|f| scope.contains(f))
            };
            if !ok {
                continue;
            }
        }
        rows.push(row);
    }

    let desc = order == "desc";
    rows.sort_by(|a, b| {
        let ord = match sort {
            "title" => fold(&a.title)
                .cmp(&fold(&b.title))
                .then_with(|| parse_ts(&a.created_at).total_cmp(&parse_ts(&b.created_at)))
                .then_with(|| a.meeting_id.cmp(&b.meeting_id)),
            "created" => parse_ts(&a.created_at)
                .total_cmp(&parse_ts(&b.created_at))
                .then_with(|| a.meeting_id.cmp(&b.meeting_id)),
            "updated" => parse_ts(&a.updated_at)
                .total_cmp(&parse_ts(&b.updated_at))
                .then_with(|| a.meeting_id.cmp(&b.meeting_id)),
            _ => a
                .duration_sec
                .total_cmp(&b.duration_sec)
                .then_with(|| parse_ts(&a.created_at).total_cmp(&parse_ts(&b.created_at)))
                .then_with(|| a.meeting_id.cmp(&b.meeting_id)),
        };
        if desc { ord.reverse() } else { ord }
    });
    Ok(rows)
}

pub fn matching_ids(
    home: &Path,
    favorite: bool,
    tags: &[String],
    folder: Option<&str>,
) -> Result<Option<HashSet<String>>, OrganizeError> {
    if !favorite && tags.is_empty() && folder.is_none() {
        return Ok(None);
    }
    let rows = list_notes(home, favorite, tags, folder, "updated", "desc")?;
    Ok(Some(rows.into_iter().map(|r| r.meeting_id).collect()))
}
