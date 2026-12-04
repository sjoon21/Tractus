//! 노트 정리: 즐겨찾기·태그·폴더·정렬 설정 (docs/desktop.md §2.12).
//! 쓰기와 읽기는 `tractus-core::organize`를 프로세스 안에서 직접 호출한다.

use crate::edits::{clean_title, map_store_err};
use crate::i18n::{doc_words, t, tv};
use super::{blocking, is_meeting_id, AppState, BusyGuard};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use tauri::State;
use tractus_core::organize::{
    create_folder, delete_folder, load_folders as core_load_folders, move_folder, rename_folder,
    set_note_meta, Folder as CoreFolder, NoteMeta as CoreNoteMeta, OrganizeError,
};
use tractus_core::store::find_meeting_dir;

/// 폴더 작업이 쓰는 표시 대상 (노트 ID가 아니므로 노트 삭제를 막지 않는다. 검색 정보 갱신은 비켜 간다)
const FOLDERS_TARGET: &str = "<folders>";
const MAX_TAGS: usize = 20;
const MAX_TAG: usize = 30;
const MAX_FOLDER_NAME: usize = 40;
const SORTS: &[&str] = &["created", "updated", "title", "duration"];
const ORDERS: &[&str] = &["asc", "desc"];

/// folders.json 폴더 하나
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
    pub order: i64,
    pub created_at: String,
}

fn one_folder(v: &Value) -> Option<Folder> {
    let o = v.as_object()?;
    let id = o.get("id")?.as_str().filter(|s| !s.is_empty())?;
    let name = o.get("name")?.as_str().filter(|s| !s.trim().is_empty())?;
    Some(Folder {
        id: id.to_string(),
        name: name.to_string(),
        parent: o.get("parent").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from),
        order: o.get("order").and_then(Value::as_i64).unwrap_or(0),
        created_at: o.get("created_at").and_then(Value::as_str).unwrap_or_default().to_string(),
    })
}

/// 너그럽게 읽는다 (코어 organize.load_folders와 같다): 읽을 수 없는 항목·겹친 ID는 버리고, 없는 부모는 최상위로, 고리는 끊는다.
/// 부모별로 order·이름 순
fn parse_folders(raw: &str) -> Vec<Folder> {
    let Ok(v) = serde_json::from_str::<Value>(raw) else { return vec![] };
    let Some(items) = v.get("folders").and_then(Value::as_array) else { return vec![] };
    let mut seen = HashSet::new();
    let mut out: Vec<Folder> = items.iter().filter_map(one_folder).filter(|f| seen.insert(f.id.clone())).collect();
    let ids: HashSet<String> = out.iter().map(|f| f.id.clone()).collect();
    for f in out.iter_mut() {
        if f.parent.as_deref().is_some_and(|p| !ids.contains(p) || p == f.id) {
            f.parent = None;
        }
    }
    let at: std::collections::HashMap<String, usize> = out.iter().enumerate().map(|(i, f)| (f.id.clone(), i)).collect();
    for i in 0..out.len() {
        let mut seen = HashSet::from([out[i].id.clone()]);
        let mut cur = i;
        while let Some(p) = out[cur].parent.clone() {
            if !seen.insert(p.clone()) {
                out[cur].parent = None; // 고리는 되돌아온 자리에서 끊는다
                break;
            }
            cur = at[&p]; // 없는 부모는 위에서 이미 비웠다
        }
    }
    out.sort_by(|a, b| (a.parent.as_deref().unwrap_or(""), a.order, a.name.to_lowercase(), &a.id).cmp(&(b.parent.as_deref().unwrap_or(""), b.order, b.name.to_lowercase(), &b.id)));
    out
}

pub fn load_folders(home: &Path) -> Vec<Folder> {
    fs::read_to_string(home.join("folders.json")).map(|raw| parse_folders(&raw)).unwrap_or_default()
}

#[tauri::command]
pub async fn list_folders(state: State<'_, AppState>) -> Result<Vec<Folder>, String> {
    let home = state.settings().home();
    blocking(move || Ok(load_folders(&home))).await
}

// ── 노트 정리 정보 ───────────────────────────────────────────────────

/// 준 키만 바뀐다. folder: 없으면 그대로, null이면 폴더 없음, 문자열이면 그 폴더
#[derive(Deserialize, Debug, Default)]
pub struct MetaPatch {
    #[serde(default)]
    pub favorite: Option<bool>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default, deserialize_with = "present")]
    pub folder: Option<Option<String>>,
}

/// 키가 있으면 (null이어도) Some
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Ok(Some(Option::deserialize(d)?))
}

/// 코어가 저장한 정리 정보
#[derive(Serialize, Debug, PartialEq)]
pub struct NoteMeta {
    pub favorite: bool,
    pub tags: Vec<String>,
    pub folder: Option<String>,
}

fn clean_tag(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ").trim_start_matches('#').trim().to_string()
}

fn map_organize_err(err: OrganizeError, fallback: &str) -> String {
    match err {
        OrganizeError::TagComma => t("태그에 쉼표는 쓸 수 없습니다."),
        OrganizeError::TagTooLong => tv("태그는 {MAX_TAG}자까지 쓸 수 있습니다.", &[("MAX_TAG", MAX_TAG.to_string())]),
        OrganizeError::TagsTooMany => tv("태그는 {MAX_TAGS}개까지 붙일 수 있습니다.", &[("MAX_TAGS", MAX_TAGS.to_string())]),
        OrganizeError::FolderEmpty => t("폴더 이름을 입력하세요."),
        OrganizeError::FolderReserved => t("‘none’은 폴더 이름으로 쓸 수 없습니다."),
        OrganizeError::FolderSlash => t("폴더 이름에 /는 쓸 수 없습니다."),
        OrganizeError::FolderTooLong => tv("폴더 이름은 {MAX_FOLDER_NAME}자까지 쓸 수 있습니다.", &[("MAX_FOLDER_NAME", MAX_FOLDER_NAME.to_string())]),
        OrganizeError::FolderDup => t("같은 위치에 이름이 같은 폴더가 있습니다."),
        OrganizeError::FolderDepth => tv("폴더는 {n}단계까지 만들 수 있습니다.", &[("n", tractus_core::organize::MAX_DEPTH.to_string())]),
        OrganizeError::FolderMissing => t("폴더를 찾지 못했습니다. 노트 목록을 다시 불러 주세요."),
        OrganizeError::FolderLoop => t("폴더를 자기 안으로 옮길 수 없습니다."),
        OrganizeError::FolderAmbiguous => t("이름이 같은 폴더가 여러 개입니다. 폴더 ID로 지정하세요."),
        OrganizeError::MetaFormat | OrganizeError::SortBad | OrganizeError::OrderBad => fallback.to_string(),
        OrganizeError::Store(e) => map_store_err(e, fallback),
    }
}

pub fn build_meta_patch(id: &str, p: &MetaPatch) -> Result<Value, String> {
    if !is_meeting_id(id) {
        return Err(tv("잘못된 노트 ID: {id}", &[("id", id.to_string())]));
    }
    let mut body = serde_json::Map::new();
    if let Some(f) = p.favorite {
        body.insert("favorite".into(), json!(f));
    }
    if let Some(tags) = &p.tags {
        let tags: Vec<String> = tags.iter().map(|t| clean_tag(t)).filter(|t| !t.is_empty()).collect();
        if tags.iter().any(|t| t.contains(',')) {
            return Err(t("태그에 쉼표는 쓸 수 없습니다."));
        }
        if tags.iter().any(|t| t.chars().count() > MAX_TAG) {
            return Err(tv("태그는 {MAX_TAG}자까지 쓸 수 있습니다.", &[("MAX_TAG", MAX_TAG.to_string())]));
        }
        if tags.len() > MAX_TAGS {
            return Err(tv("태그는 {MAX_TAGS}개까지 붙일 수 있습니다.", &[("MAX_TAGS", MAX_TAGS.to_string())]));
        }
        body.insert("tags".into(), json!(tags));
    }
    if let Some(folder) = &p.folder {
        if folder.as_deref().is_some_and(|f| !is_meeting_id(f)) {
            return Err(t("폴더를 찾지 못했습니다. 노트 목록을 다시 불러 주세요."));
        }
        body.insert("folder".into(), json!(folder));
    }
    if body.is_empty() {
        return Err(t("바꿀 내용이 없습니다"));
    }
    Ok(Value::Object(body))
}

impl From<CoreNoteMeta> for NoteMeta {
    fn from(m: CoreNoteMeta) -> Self {
        Self { favorite: m.favorite, tags: m.tags, folder: m.folder }
    }
}

impl From<CoreFolder> for Folder {
    fn from(f: CoreFolder) -> Self {
        Self { id: f.id, name: f.name, parent: f.parent, order: f.order, created_at: f.created_at }
    }
}

fn note_meta_in(home: &Path, id: &str, p: &MetaPatch) -> Result<NoteMeta, String> {
    let body = build_meta_patch(id, p)?;
    let fail = t("노트 정리를 저장하지 못했습니다");
    let dir = find_meeting_dir(&home.join("meetings"), id).map_err(|e| map_store_err(e, &fail))?;
    set_note_meta(home, &dir, &body, &doc_words()).map(NoteMeta::from).map_err(|e| map_organize_err(e, &fail))
}

/// 즐겨찾기·태그·폴더를 바꾼다 (수정 시각은 올리지 않는다). 노트를 처리 중으로 표시해 삭제가 기다리게 한다. 코어가 저장한 값을 돌려준다
#[tauri::command]
pub async fn note_meta(state: State<'_, AppState>, id: String, patch: MetaPatch) -> Result<NoteMeta, String> {
    let _ = build_meta_patch(&id, &patch)?;
    let home = state.settings().home();
    let guard = BusyGuard::new(&state.busy, &id);
    blocking(move || {
        let _guard = guard;
        note_meta_in(&home, &id, &patch)
    })
    .await
}

// ── 폴더 ─────────────────────────────────────────────────────────────

fn folder_name(raw: &str) -> Result<String, String> {
    clean_title(raw).or(Err(t("폴더 이름을 입력하세요."))).and_then(|name| {
        if name.contains('/') {
            return Err(t("폴더 이름에 /는 쓸 수 없습니다."));
        }
        if name.eq_ignore_ascii_case("none") {
            return Err(t("‘none’은 폴더 이름으로 쓸 수 없습니다."));
        }
        if name.chars().count() > MAX_FOLDER_NAME {
            return Err(tv("폴더 이름은 {MAX_FOLDER_NAME}자까지 쓸 수 있습니다.", &[("MAX_FOLDER_NAME", MAX_FOLDER_NAME.to_string())]));
        }
        Ok(name)
    })
}

pub(crate) fn folder_id(id: &str) -> Result<&str, String> {
    if is_meeting_id(id) {
        Ok(id)
    } else {
        Err(t("폴더를 찾지 못했습니다. 노트 목록을 다시 불러 주세요."))
    }
}

fn validate_create(name: &str, parent: Option<&str>) -> Result<(String, Option<String>), String> {
    let n = folder_name(name)?;
    let p = parent.map(folder_id).transpose()?.map(String::from);
    Ok((n, p))
}

fn validate_rename(id: &str, name: &str) -> Result<(String, String), String> {
    Ok((folder_id(id)?.to_string(), folder_name(name)?))
}

fn validate_move(id: &str, parent: Option<&str>) -> Result<(String, Option<String>), String> {
    Ok((folder_id(id)?.to_string(), parent.map(folder_id).transpose()?.map(String::from)))
}

#[tauri::command]
pub async fn folders_create(state: State<'_, AppState>, name: String, parent: Option<String>) -> Result<Vec<Folder>, String> {
    let (name, parent) = validate_create(&name, parent.as_deref())?;
    let home = state.settings().home();
    let guard = BusyGuard::new(&state.busy, FOLDERS_TARGET);
    blocking(move || {
        let _guard = guard;
        let fail = t("폴더를 만들지 못했습니다");
        create_folder(&home, &name, parent.as_deref(), None).map_err(|e| map_organize_err(e, &fail))?;
        Ok(core_load_folders(&home).into_iter().map(Folder::from).collect())
    })
    .await
}

#[tauri::command]
pub async fn folders_rename(state: State<'_, AppState>, id: String, name: String) -> Result<Vec<Folder>, String> {
    let (id, name) = validate_rename(&id, &name)?;
    let home = state.settings().home();
    let guard = BusyGuard::new(&state.busy, FOLDERS_TARGET);
    blocking(move || {
        let _guard = guard;
        let fail = t("폴더 이름을 바꾸지 못했습니다");
        rename_folder(&home, &id, &name, &doc_words()).map_err(|e| map_organize_err(e, &fail))?;
        Ok(core_load_folders(&home).into_iter().map(Folder::from).collect())
    })
    .await
}

#[tauri::command]
pub async fn folders_move(state: State<'_, AppState>, id: String, parent: Option<String>) -> Result<Vec<Folder>, String> {
    let (id, parent) = validate_move(&id, parent.as_deref())?;
    let home = state.settings().home();
    let guard = BusyGuard::new(&state.busy, FOLDERS_TARGET);
    blocking(move || {
        let _guard = guard;
        let fail = t("폴더를 옮기지 못했습니다");
        move_folder(&home, &id, parent.as_deref()).map_err(|e| map_organize_err(e, &fail))?;
        Ok(core_load_folders(&home).into_iter().map(Folder::from).collect())
    })
    .await
}

/// 폴더를 지운다. 노트는 지우지 않고 상위 폴더로, 하위 폴더는 한 단계 위로 올린다 (코어)
#[tauri::command]
pub async fn folders_delete(state: State<'_, AppState>, id: String) -> Result<Vec<Folder>, String> {
    let id = folder_id(&id)?.to_string();
    let home = state.settings().home();
    let guard = BusyGuard::new(&state.busy, FOLDERS_TARGET);
    blocking(move || {
        let _guard = guard;
        let fail = t("폴더를 삭제하지 못했습니다");
        delete_folder(&home, &id, &doc_words()).map_err(|e| map_organize_err(e, &fail))?;
        Ok(core_load_folders(&home).into_iter().map(Folder::from).collect())
    })
    .await
}

// ── 목록 정렬 설정 ───────────────────────────────────────────────────

/// 설정 파일의 list_sort·list_order만 바꾼다 (rec_mode와 같은 방식: 다른 키·기본값을 파일에 굳히지 않는다)
pub fn merge_list_prefs(raw: Option<&str>, sort: &str, order: &str) -> Result<String, String> {
    if !SORTS.contains(&sort) || !ORDERS.contains(&order) {
        return Err(tv("알 수 없는 목록 순서: {sort} {order}", &[("sort", sort.to_string()), ("order", order.to_string())]));
    }
    let mut v: Value = raw.and_then(|r| serde_json::from_str(r).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    v["list_sort"] = json!(sort);
    v["list_order"] = json!(order);
    serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_list_prefs(state: State<'_, AppState>, sort: String, order: String) -> Result<(), String> {
    crate::patch_settings(&state.config_path, |raw| merge_list_prefs(raw, &sort, &order))?;
    let mut s = state.settings.lock().unwrap();
    s.list_sort = sort;
    s.list_order = order;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meetings;

    fn temp_home(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tractus-organize-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("meetings")).unwrap();
        d
    }

    fn patch(v: Value) -> MetaPatch {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn folders_file_is_read_leniently_like_the_core() {
        assert!(parse_folders("{not json").is_empty());
        assert!(parse_folders(r#"{"folders": "x"}"#).is_empty());
        assert!(parse_folders(r#"[]"#).is_empty());
        let got = parse_folders(
            r#"{"version":1,"folders":[
                {"id":"A","name":"정상","parent":null,"order":2,"created_at":"x"},
                {"id":"B","name":"고아","parent":"NOPE","order":1},
                {"id":"C","name":"고리1","parent":"D"},{"id":"D","name":"고리2","parent":"C"},
                {"id":"A","name":"중복"},{"name":"id 없음"},"문자열",{"id":"E","name":"  "},{"id":"F","name":"자기","parent":"F"}]}"#,
        );
        let ids: Vec<&str> = got.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(got.len(), 5, "{ids:?}");
        let by = |id: &str| got.iter().find(|f| f.id == id).unwrap();
        assert_eq!(by("A").name, "정상");
        assert_eq!((by("B").parent.clone(), by("F").parent.clone()), (None, None));
        assert!(by("C").parent.is_none() || by("D").parent.is_none(), "고리는 끊긴다");
        assert!(by("B").order < by("A").order && ids.iter().position(|i| *i == "B") < ids.iter().position(|i| *i == "A"), "order 순");
    }

    #[test]
    fn load_folders_reads_the_file_and_tolerates_absence() {
        let home = temp_home("folders");
        assert!(load_folders(&home).is_empty());
        fs::write(home.join("folders.json"), r#"{"version":1,"folders":[{"id":"01A","name":"업무","parent":null,"order":1,"created_at":"2026-10-14T09:00:00+09:00"}]}"#).unwrap();
        assert_eq!(load_folders(&home), vec![Folder { id: "01A".into(), name: "업무".into(), parent: None, order: 1, created_at: "2026-10-14T09:00:00+09:00".into() }]);
        fs::write(home.join("folders.json"), "깨짐").unwrap();
        assert!(load_folders(&home).is_empty());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn note_meta_patch_builds_only_given_keys_and_validates() {
        assert_eq!(build_meta_patch("01ABC", &patch(json!({"favorite": true}))).unwrap(), json!({"favorite": true}));
        assert_eq!(build_meta_patch("01ABC", &patch(json!({"folder": null}))).unwrap(), json!({"folder": null}));
        assert_eq!(build_meta_patch("01ABC", &patch(json!({"folder": "01FOLDER"}))).unwrap(), json!({"folder": "01FOLDER"}));
        assert_eq!(
            build_meta_patch("01ABC", &patch(json!({"tags": [" #회의  록 ", "", "-x"], "favorite": false}))).unwrap(),
            json!({"favorite": false, "tags": ["회의 록", "-x"]})
        );
        assert!(build_meta_patch("../x", &patch(json!({"favorite": true}))).is_err());
        assert!(build_meta_patch("01ABC", &patch(json!({}))).is_err(), "바꿀 것이 없다");
        assert!(build_meta_patch("01ABC", &patch(json!({"folder": "a/b"}))).is_err());
        assert_eq!(build_meta_patch("01ABC", &patch(json!({"tags": ["a,b"]}))).unwrap_err(), "태그에 쉼표는 쓸 수 없습니다.");
        assert!(build_meta_patch("01ABC", &patch(json!({"tags": ["가".repeat(30)]}))).is_ok());
        assert_eq!(build_meta_patch("01ABC", &patch(json!({"tags": ["가".repeat(31)]}))).unwrap_err(), "태그는 30자까지 쓸 수 있습니다.");
        let many: Vec<String> = (0..21).map(|i| format!("t{i}")).collect();
        assert_eq!(build_meta_patch("01ABC", &patch(json!({ "tags": many }))).unwrap_err(), "태그는 20개까지 붙일 수 있습니다.");
        assert!(build_meta_patch("01ABC", &patch(json!({"tags": (0..20).map(|i| format!("t{i}")).collect::<Vec<_>>()}))).is_ok());
    }

    #[test]
    fn folder_validation_and_in_process_crud() {
        assert_eq!(validate_create("  업무\n 폴더 ", None).unwrap(), ("업무 폴더".into(), None));
        assert_eq!(validate_create("-x", Some("01P")).unwrap(), ("-x".into(), Some("01P".into())));
        assert_eq!(validate_rename("01F", "새 이름").unwrap(), ("01F".into(), "새 이름".into()));
        assert_eq!(validate_move("01F", Some("01P")).unwrap(), ("01F".into(), Some("01P".into())));
        assert_eq!(validate_move("01F", None).unwrap(), ("01F".into(), None));
        assert_eq!(validate_create(" \n ", None).unwrap_err(), "폴더 이름을 입력하세요.");
        assert_eq!(validate_create("a/b", None).unwrap_err(), "폴더 이름에 /는 쓸 수 없습니다.");
        assert_eq!(validate_create(" None ", None).unwrap_err(), "‘none’은 폴더 이름으로 쓸 수 없습니다.");
        assert!(validate_create(&"가".repeat(40), None).is_ok());
        assert_eq!(validate_create(&"가".repeat(41), None).unwrap_err(), "폴더 이름은 40자까지 쓸 수 있습니다.");
        assert!(validate_create("x", Some("../p")).is_err());
        assert!(validate_rename("a b", "x").is_err());
        assert!(validate_move("01F", Some("a/b")).is_err());
        assert!(folder_id("").is_err());

        let home = temp_home("crud");
        let n_dir = home.join("meetings/2026-10-01_노트_01N1");
        fs::create_dir_all(&n_dir).unwrap();
        fs::write(n_dir.join("transcript.json"), r#"{"meeting_id":"01N1","title":"t","created_at":"2026-10-01T09:00:00+09:00","segments":[]}"#).unwrap();
        let top = create_folder(&home, "프로젝트", None, None).unwrap();
        let sub = create_folder(&home, "Atlas", Some(&top.id), None).unwrap();
        let meta = note_meta_in(&home, "01N1", &patch(json!({"favorite": true, "folder": sub.id}))).unwrap();
        assert!(meta.favorite && meta.folder.as_deref() == Some(sub.id.as_str()));
        let _ = rename_folder(&home, &sub.id, "Atlas 2", &doc_words()).unwrap();
        assert_eq!(load_folders(&home).len(), 2);
        let _ = delete_folder(&home, &top.id, &doc_words()).unwrap();
        assert_eq!(load_folders(&home).len(), 1);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn list_prefs_merge_touches_only_its_keys() {
        let raw = merge_list_prefs(None, "title", "asc").unwrap();
        assert_eq!(serde_json::from_str::<Value>(&raw).unwrap(), json!({"list_sort": "title", "list_order": "asc"}));
        let raw = merge_list_prefs(Some(r#"{"home": "~/x", "rec_mode": "hybrid"}"#), "created", "desc").unwrap();
        assert_eq!(serde_json::from_str::<Value>(&raw).unwrap(), json!({"home": "~/x", "rec_mode": "hybrid", "list_sort": "created", "list_order": "desc"}));
        assert!(merge_list_prefs(Some("깨짐"), "updated", "desc").is_ok());
        assert!(merge_list_prefs(None, "size", "asc").is_err());
        assert!(merge_list_prefs(None, "title", "up").is_err());
    }

    #[test]
    fn meeting_list_reads_organisation_keys_leniently() {
        let home = temp_home("list");
        let write = |name: &str, extra: &str| {
            let d = home.join("meetings").join(name);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("transcript.json"), format!(r#"{{"meeting_id":"{name}","title":"t","created_at":"2026-10-01T09:00:00+09:00","segments":[]{extra}}}"#)).unwrap();
        };
        write("N1", r#","favorite":true,"tags":["회의","Q3"],"folder":"01F","updated_at":"2026-10-05T10:00:00+09:00""#);
        write("N2", "");
        write("N3", r#","favorite":"yes","tags":"x","folder":5,"updated_at":7"#);
        write("N4", r#","tags":["a",3,null,"b"]"#);
        let list = meetings::list(&home);
        let by = |id: &str| list.iter().find(|m| m.id == id).unwrap();
        assert!(by("N1").favorite && by("N1").tags == ["회의", "Q3"] && by("N1").folder.as_deref() == Some("01F") && by("N1").updated_at == "2026-10-05T10:00:00+09:00");
        assert!(!by("N2").favorite && by("N2").tags.is_empty() && by("N2").folder.is_none() && by("N2").updated_at == "2026-10-01T09:00:00+09:00", "옛 노트: 수정 시각은 만든 시각");
        assert!(!by("N3").favorite && by("N3").tags.is_empty() && by("N3").folder.is_none() && by("N3").updated_at == "2026-10-01T09:00:00+09:00", "이상한 값은 없는 것으로");
        assert_eq!(by("N4").tags, ["a", "b"]);
        let _ = fs::remove_dir_all(&home);
    }

    /// 노트 2,000개 목록 읽기 (사이드바가 처음 뜰 때). 작은 노트 기준이라 느슨한 상한만 둔다
    #[test]
    fn two_thousand_tiny_notes_list_quickly() {
        let home = temp_home("perf");
        for i in 0..2000 {
            let id = format!("01N{i:04}");
            let d = home.join("meetings").join(format!("2026-10-01_노트_{id}"));
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("transcript.json"), format!(r#"{{"meeting_id":"{id}","title":"노트 {i}","created_at":"2026-10-01T09:00:00+09:00","kind":"memo","tags":["a","b"],"favorite":{},"segments":[]}}"#, i % 7 == 0)).unwrap();
        }
        let t0 = std::time::Instant::now();
        let list = meetings::list(&home);
        let ms = t0.elapsed().as_millis();
        eprintln!("2,000개 목록 읽기: {ms} ms");
        assert_eq!(list.len(), 2000);
        assert!(ms < 3000, "{ms} ms");
        let _ = fs::remove_dir_all(&home);
    }
}
