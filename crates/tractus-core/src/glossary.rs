//! 사전(`$TRACTUS_HOME/glossary.md`) 읽기·추가·삭제·수정.
//! Python `src/tractus/store.py`(47–152행)의 1:1 이식이며 같은 `.glossary.lock`으로 공존한다.

use crate::fs_compat::{lock_exclusive, write_atomic};
use crate::pytext::{is_py_space, py_collapse_ws, py_splitlines, py_strip};
use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

pub const FILE: &str = "glossary.md";
pub const LOCK: &str = ".glossary.lock";
/// 단어 글자 수 상한 (`store.GLOSSARY_TERM_MAX`).
pub const TERM_MAX: usize = 40;
/// 저장 가능한 전체 단어 수 상한 (`store.GLOSSARY_MAX`).
pub const MAX: usize = 300;
/// 변환 1회에 hotwords로 쓰는 최대 개수 (`asr.HOTWORDS_MAX`).
pub const HOTWORDS_MAX: usize = 50;

/// `add` 결과: 실제 추가한 단어와 한도(글자 수·전체 개수)에 걸려 건너뛴 단어.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddOutcome {
    pub added: Vec<String>,
    pub skipped: Vec<String>,
}

/// `rename` 오류: 새 단어가 1~`TERM_MAX`자가 아니거나 파일 입출력 실패.
#[derive(Debug)]
pub enum RenameError {
    InvalidTerm,
    Io(io::Error),
}

impl fmt::Display for RenameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenameError::InvalidTerm => write!(f, "invalid glossary term"),
            RenameError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for RenameError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            RenameError::InvalidTerm => None,
            RenameError::Io(e) => Some(e),
        }
    }
}

impl From<io::Error> for RenameError {
    fn from(e: io::Error) -> Self {
        RenameError::Io(e)
    }
}

/// Python `_GLOSSARY_ITEM = re.compile(r"^(\s*[-*]\s+)(.+?)\s*$")`와 같은 항목 파서.
/// 반환: `(prefix 바이트 길이, strip된 용어)`. `- `는 `None`, `-  `는 `Some((2, ""))`.
fn item(line: &str) -> Option<(usize, &str)> {
    let mut iter = line.char_indices().peekable();
    while let Some(&(_, ch)) = iter.peek() {
        if is_py_space(ch) {
            iter.next();
        } else {
            break;
        }
    }
    let (_, marker) = iter.next()?;
    if marker != '-' && marker != '*' {
        return None;
    }
    let mut ws_count = 0usize;
    let mut last_ws_start = 0usize;
    let mut after_ws = match iter.peek() {
        Some(&(idx, _)) => idx,
        None => line.len(),
    };
    while let Some(&(idx, ch)) = iter.peek() {
        if is_py_space(ch) {
            ws_count += 1;
            last_ws_start = idx;
            iter.next();
            after_ws = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if ws_count == 0 {
        return None;
    }
    let rest = &line[after_ws..];
    if !rest.is_empty() {
        Some((after_ws, py_strip(rest)))
    } else if ws_count >= 2 {
        Some((last_ws_start, ""))
    } else {
        None
    }
}

/// Markdown 목록 항목(`- 용어`, `* 용어`)만 용어로 읽는다. 파일이 없으면 빈 목록.
pub fn load(path: &Path) -> io::Result<Vec<String>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(path)?;
    Ok(py_splitlines(&raw)
        .into_iter()
        .filter_map(|line| item(line).map(|(_, t)| t))
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect())
}

fn edit<F>(path: &Path, header: Option<&str>, f: F) -> io::Result<bool>
where
    F: FnOnce(Vec<String>) -> Vec<String>,
{
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let _guard = lock_exclusive(&parent.join(LOCK))?;
    let lines: Vec<String> = if path.exists() {
        let raw = fs::read_to_string(path)?;
        py_splitlines(&raw).into_iter().map(str::to_string).collect()
    } else {
        py_splitlines(header.unwrap_or(""))
            .into_iter()
            .map(str::to_string)
            .collect()
    };
    let out = f(lines.clone());
    if out == lines {
        return Ok(false);
    }
    let mut text = out.join("\n");
    text.push('\n');
    write_atomic(path, &text)?;
    Ok(true)
}

/// 용어를 `- 용어` 줄로 덧붙인다. 중복·빈 값은 건너뛰고 글자 수·개수 한도 초과는 `skipped`에 모은다.
pub fn add(path: &Path, terms: &[String], header: &str) -> io::Result<AddOutcome> {
    let mut added = Vec::new();
    let mut skipped = Vec::new();
    edit(path, Some(header), |mut lines| {
        let mut have: HashSet<String> = lines
            .iter()
            .filter_map(|ln| item(ln).map(|(_, t)| t))
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .collect();
        let mut seen = HashSet::new();
        for raw in terms {
            let term = py_collapse_ws(raw);
            if !seen.insert(term.clone()) {
                continue;
            }
            if term.is_empty() || have.contains(&term) {
                continue;
            }
            if term.chars().count() > TERM_MAX || have.len() >= MAX {
                skipped.push(term);
                continue;
            }
            have.insert(term.clone());
            added.push(term);
        }
        for term in &added {
            lines.push(format!("- {term}"));
        }
        lines
    })?;
    Ok(AddOutcome { added, skipped })
}

/// 용어가 적힌 줄을 지운다(같은 용어가 여러 줄이면 모두). 파일이 없으면 만들지 않는다.
pub fn remove(path: &Path, terms: &[String]) -> io::Result<usize> {
    if !path.exists() {
        return Ok(0);
    }
    let drop: HashSet<String> = terms.iter().map(|t| py_collapse_ws(t)).collect();
    let mut removed = 0usize;
    edit(path, None, |lines| {
        let total = lines.len();
        let keep: Vec<String> = lines
            .into_iter()
            .filter(|ln| item(ln).is_none_or(|(_, t)| !drop.contains(t)))
            .collect();
        removed = total - keep.len();
        keep
    })?;
    Ok(removed)
}

/// `old` 줄의 용어를 `new`로 바꾼다(표지·들여쓰기 유지). `new`가 이미 있으면 `old` 줄만 지운다.
pub fn rename(path: &Path, old: &str, new: &str) -> Result<bool, RenameError> {
    let old = py_collapse_ws(old);
    let new = py_collapse_ws(new);
    if new.is_empty() || new.chars().count() > TERM_MAX {
        return Err(RenameError::InvalidTerm);
    }
    if !path.exists() || old == new {
        return Ok(false);
    }
    let changed = edit(path, None, |lines| {
        let mut exists = lines
            .iter()
            .filter_map(|ln| item(ln).map(|(_, t)| t))
            .any(|t| !t.is_empty() && t == new);
        let mut out = Vec::with_capacity(lines.len());
        for ln in lines {
            match item(&ln) {
                Some((prefix_len, term)) if term == old => {
                    if !exists {
                        out.push(format!("{}{}", &ln[..prefix_len], new));
                        exists = true;
                    }
                }
                _ => out.push(ln),
            }
        }
        out
    })?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_dir() -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "tractus-core-{}-{nanos}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn concurrent_writers_lose_nothing() {
        let dir = temp_dir();
        let path = Arc::new(dir.join(FILE));
        let handles: Vec<_> = (0..40)
            .map(|i| {
                let p = Arc::clone(&path);
                thread::spawn(move || {
                    add(&p, &[format!("t{i}")], "# Header\n\n").unwrap();
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let mut got = load(&path).unwrap();
        got.sort();
        let mut want: Vec<String> = (0..40).map(|i| format!("t{i}")).collect();
        want.sort();
        assert_eq!(got, want);
        let _ = fs::remove_dir_all(&dir);
    }
}
