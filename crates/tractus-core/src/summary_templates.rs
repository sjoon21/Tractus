//! 요약 유형(템플릿) 관리 (`src/tractus/summary_templates.py` 1:1 순수 Rust 이식).

use crate::fs_compat;
use crate::pytext::py_strip;
use crate::store::one_line;
use chrono::{Local, SecondsFormat};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const MAX_NAME: usize = 40;
pub const MAX_DESC: usize = 100;
pub const MAX_PROMPT: usize = 4000;
pub const MAX_USER_TEMPLATES: usize = 50;

const BUILTINS: [(&str, &str); 6] = [
    ("meeting", include_str!("../../../src/tractus/templates/meeting.md")),
    ("brief", include_str!("../../../src/tractus/templates/brief.md")),
    ("todo", include_str!("../../../src/tractus/templates/todo.md")),
    ("ideas", include_str!("../../../src/tractus/templates/ideas.md")),
    ("interview", include_str!("../../../src/tractus/templates/interview.md")),
    ("lecture", include_str!("../../../src/tractus/templates/lecture.md")),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    pub id: String,
    pub name: String,
    pub description: String,
    pub prompt: String,
    pub builtin: bool,
    pub order: String,
}

impl Template {
    pub fn public_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "description": self.description,
            "prompt": self.prompt,
            "builtin": self.builtin,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateError {
    NameEmpty,
    NameTooLong,
    DescTooLong,
    PromptEmpty,
    PromptTooLong,
    TooManyUserTemplates,
    BuiltinFixed,
    NotFound,
    Io(String),
}

impl From<std::io::Error> for TemplateError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

pub fn is_hex8(s: &str) -> bool {
    s.len() == 8 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn is_user_template_id(id: &str) -> bool {
    id.strip_prefix("u-").is_some_and(is_hex8)
}

pub fn new_hex8() -> String {
    let raw = (ulid::Ulid::new().0 & 0xffff_ffff) as u32;
    format!("{raw:08x}")
}

pub fn new_user_id() -> String {
    format!("u-{}", new_hex8())
}

/// `---` 머리말과 본문을 분리한다. 머리말이 없거나 닫히지 않으면 `Err`.
pub fn parse(text: &str) -> Result<(BTreeMap<String, String>, String), &'static str> {
    let norm = text.replace("\r\n", "\n");
    let Some(rest) = norm.strip_prefix("---\n") else {
        return Err("머리말이 없습니다");
    };
    let Some((header, after_delim)) = rest.split_once("\n---") else {
        return Err("머리말이 없습니다");
    };
    let body_raw = after_delim.strip_prefix('\n').unwrap_or(after_delim);
    let mut meta = BTreeMap::new();
    for line in header.split('\n') {
        let (k, v) = line
            .split_once(':')
            .map(|(k, v)| (py_strip(k), py_strip(v)))
            .unwrap_or_else(|| (py_strip(line), ""));
        if !k.is_empty() {
            meta.insert(k.to_string(), v.to_string());
        }
    }
    Ok((meta, py_strip(body_raw).to_string()))
}

fn from_str_source(
    stem: &str,
    raw: &str,
    builtin: bool,
    lang_en: bool,
) -> Result<Template, &'static str> {
    let (meta, body) = parse(raw)?;
    let tid = meta.get("id").map(String::as_str).unwrap_or("");
    if tid != stem || body.is_empty() {
        return Err("id가 파일 이름과 다르거나 본문이 비었습니다");
    }
    let name_en = meta.get("name_en").filter(|s| !s.is_empty());
    let name = if lang_en {
        name_en.or_else(|| meta.get("name").filter(|s| !s.is_empty()))
    } else {
        meta.get("name").filter(|s| !s.is_empty())
    }
    .map(String::as_str)
    .unwrap_or(tid)
    .to_string();

    let description = if lang_en {
        meta.get("description_en")
            .filter(|s| !s.is_empty())
            .or_else(|| meta.get("description"))
    } else {
        meta.get("description")
    }
    .cloned()
    .unwrap_or_default();

    let order_key = if builtin { "order" } else { "created" };
    let order = meta.get(order_key).cloned().unwrap_or_default();

    Ok(Template {
        id: tid.to_string(),
        name,
        description,
        prompt: body,
        builtin,
        order,
    })
}

pub fn builtin_templates(lang_en: bool) -> Vec<Template> {
    let mut out: Vec<Template> = BUILTINS
        .iter()
        .filter_map(|(stem, raw)| from_str_source(stem, raw, true, lang_en).ok())
        .collect();
    out.sort_by_key(|t| t.order.parse::<i64>().unwrap_or(0));
    out
}

pub fn builtin_ids() -> HashSet<String> {
    BUILTINS.iter().map(|(id, _)| (*id).to_string()).collect()
}

pub fn user_dir(home: &Path) -> PathBuf {
    home.join("templates")
}

pub fn user_templates(home: &Path) -> Vec<Template> {
    let Ok(rd) = fs::read_dir(user_dir(home)) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "md")
                && p.file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(is_user_template_id)
        })
        .collect();
    paths.sort();
    let mut out = Vec::new();
    for p in paths {
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Ok(raw) = fs::read_to_string(&p) else {
            continue;
        };
        if let Ok(tpl) = from_str_source(stem, &raw, false, false) {
            out.push(tpl);
        }
    }
    out.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
    out
}

pub fn all_templates(home: &Path, lang_en: bool) -> Vec<Template> {
    let mut out = builtin_templates(lang_en);
    out.extend(user_templates(home));
    out
}

pub fn get_template(home: &Path, tid: &str, lang_en: bool) -> Result<Template, TemplateError> {
    let items = if is_user_template_id(tid) {
        user_templates(home)
    } else {
        builtin_templates(lang_en)
    };
    items
        .into_iter()
        .find(|t| t.id == tid)
        .ok_or(TemplateError::NotFound)
}

pub fn clean_name(raw: &str) -> Result<String, TemplateError> {
    let name = one_line(raw);
    if name.is_empty() {
        return Err(TemplateError::NameEmpty);
    }
    if name.chars().count() > MAX_NAME {
        return Err(TemplateError::NameTooLong);
    }
    Ok(name)
}

pub fn clean_description(raw: &str) -> Result<String, TemplateError> {
    let desc = one_line(raw);
    if desc.chars().count() > MAX_DESC {
        return Err(TemplateError::DescTooLong);
    }
    Ok(desc)
}

fn is_ctrl_strip(c: char) -> bool {
    let u = c as u32;
    (u <= 0x08) || (0x0b..=0x1f).contains(&u) || (0x7f..=0x9f).contains(&u)
}

pub fn clean_prompt(raw: &str) -> Result<String, TemplateError> {
    let norm = raw.replace("\r\n", "\n").replace('\r', "\n");
    let cleaned: String = norm.chars().filter(|&c| !is_ctrl_strip(c)).collect();
    let prompt = py_strip(&cleaned).to_string();
    if prompt.is_empty() {
        return Err(TemplateError::PromptEmpty);
    }
    if prompt.chars().count() > MAX_PROMPT {
        return Err(TemplateError::PromptTooLong);
    }
    Ok(prompt)
}

pub fn save_user_template(
    home: &Path,
    name: &str,
    prompt: &str,
    description: &str,
    tid: Option<&str>,
) -> Result<Template, TemplateError> {
    let name = clean_name(name)?;
    let description = clean_description(description)?;
    let prompt = clean_prompt(prompt)?;
    let existing = user_templates(home);
    let (id, created) = match tid {
        None => {
            if existing.len() >= MAX_USER_TEMPLATES {
                return Err(TemplateError::TooManyUserTemplates);
            }
            (
                new_user_id(),
                Local::now().to_rfc3339_opts(SecondsFormat::Secs, false),
            )
        }
        Some(id) => {
            if !is_user_template_id(id) {
                return Err(if builtin_ids().contains(id) {
                    TemplateError::BuiltinFixed
                } else {
                    TemplateError::NotFound
                });
            }
            let old = existing
                .into_iter()
                .find(|t| t.id == id)
                .ok_or(TemplateError::NotFound)?;
            (id.to_string(), old.order)
        }
    };
    let dir = user_dir(home);
    fs::create_dir_all(&dir)?;
    let body = format!(
        "---\nid: {id}\nname: {name}\ndescription: {description}\ncreated: {created}\n---\n{prompt}\n"
    );
    fs_compat::write_atomic(&dir.join(format!("{id}.md")), &body)
        .map_err(|e| TemplateError::Io(e.to_string()))?;
    Ok(Template {
        id,
        name,
        description,
        prompt,
        builtin: false,
        order: created,
    })
}

pub fn delete_user_template(home: &Path, tid: &str) -> Result<(), TemplateError> {
    if !is_user_template_id(tid) {
        return Err(if builtin_ids().contains(tid) {
            TemplateError::BuiltinFixed
        } else {
            TemplateError::NotFound
        });
    }
    let path = user_dir(home).join(format!("{tid}.md"));
    if !path.is_file() {
        return Err(TemplateError::NotFound);
    }
    fs::remove_file(path)?;
    Ok(())
}
