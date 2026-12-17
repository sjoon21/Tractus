use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const PREFIX: &str = ".live-";
const SUFFIX: &str = ".jsonl";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiveLine {
    pub start: f64,
    pub end: f64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
}

pub struct LiveShare {
    path: PathBuf,
    file: File,
}

impl LiveShare {
    pub fn create(home: &Path, recording: &str) -> io::Result<Self> {
        let path = home.join("recordings").join(format!("{PREFIX}{recording}{SUFFIX}"));
        let mut opts = OpenOptions::new();
        opts.append(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let file = opts.open(&path)?;
        let share = Self { path, file };
        share.file.lock()?;
        Ok(share)
    }

    pub fn push(&mut self, line: &LiveLine) -> io::Result<()> {
        let mut raw = serde_json::to_vec(line)?;
        raw.push(b'\n');
        self.file.write_all(&raw)
    }
}

impl Drop for LiveShare {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn shared_files(home: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(home.join("recordings"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(PREFIX) && n.ends_with(SUFFIX)))
        .collect();
    found.sort();
    found
}

fn writer_alive(path: &Path) -> bool {
    File::open(path).is_ok_and(|f| matches!(f.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

pub fn read(home: &Path) -> Option<Vec<LiveLine>> {
    let path = shared_files(home).into_iter().rev().find(|p| writer_alive(p))?;
    let raw = fs::read_to_string(path).ok()?;
    let whole = raw.rfind('\n').map_or("", |end| &raw[..end]);
    Some(whole.lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
}

pub fn remove_leftovers(home: &Path) {
    for path in shared_files(home).iter().filter(|p| !writer_alive(p)) {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> LiveLine {
        LiveLine { start: 1.0, end: 2.0, text: text.into(), speaker: None }
    }

    #[test]
    fn lines_are_readable_only_while_the_writer_lives() {
        let home = std::env::temp_dir().join(format!("tractus-live-share-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join("recordings")).unwrap();
        assert_eq!(read(&home), None);

        let left = home.join("recordings/.live-01OLD.jsonl");
        fs::write(&left, "{\"start\":0,\"end\":1,\"text\":\"old\"}\n").unwrap();
        assert_eq!(read(&home), None);
        remove_leftovers(&home);
        assert!(!left.exists());

        let mut share = LiveShare::create(&home, "01NEW").unwrap();
        assert_eq!(read(&home), Some(vec![]));
        share.push(&line("안녕")).unwrap();
        share.file.write_all(b"{\"start\":3").unwrap();
        assert_eq!(read(&home), Some(vec![line("안녕")]));
        remove_leftovers(&home);
        assert!(share.path.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&share.path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let path = share.path.clone();
        drop(share);
        assert!(!path.exists());
        assert_eq!(read(&home), None);
        fs::remove_dir_all(&home).unwrap();
    }
}
