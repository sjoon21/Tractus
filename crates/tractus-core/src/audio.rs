//! FFmpeg 호출 (`src/tractus/audio.py` 1:1 이식).
//! 링크하지 않고 별도 실행 파일로 호출한다 (LGPL/GPL을 Apache-2.0 배포물과 분리).

use sha2::{Digest, Sha256};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const SR: usize = 16_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioError {
    Missing,
    NoAudioStream(String),
    EmptyAudio(String),
    Failed(String),
    Io(String),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => write!(f, "ffmpeg not found"),
            Self::NoAudioStream(files) => write!(f, "no audio stream in: {files}"),
            Self::EmptyAudio(files) => write!(f, "empty audio in: {files}"),
            Self::Failed(msg) => write!(f, "ffmpeg failed: {msg}"),
            Self::Io(msg) => write!(f, "audio I/O error: {msg}"),
        }
    }
}

impl std::error::Error for AudioError {}

impl From<std::io::Error> for AudioError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// 지정한 `bundled_hint`, `PATH`, 그리고 `extra_dirs` 순서로 ffmpeg 실행 파일을 찾는다.
pub fn find_ffmpeg_in(
    bundled_hint: Option<&Path>,
    path_env: Option<&OsStr>,
    extra_dirs: &[&Path],
) -> Option<PathBuf> {
    if let Some(hint) = bundled_hint {
        if is_executable_file(hint) {
            return Some(hint.to_path_buf());
        }
    }
    let bin_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    if let Some(env_val) = path_env {
        for dir in std::env::split_paths(env_val) {
            let cand = dir.join(bin_name);
            if is_executable_file(&cand) {
                return Some(cand);
            }
        }
    }
    for dir in extra_dirs {
        let cand = dir.join(bin_name);
        if is_executable_file(&cand) {
            return Some(cand);
        }
    }
    None
}

/// 시스템에서 ffmpeg 실행 파일 경로를 찾는다.
/// macOS GUI 앱은 `PATH`에 Homebrew 경로가 없으므로 `/opt/homebrew/bin`·`/usr/local/bin`도 확인한다.
pub fn find_ffmpeg(bundled_hint: Option<&Path>) -> Option<PathBuf> {
    let extra: &[&Path] = if cfg!(target_os = "macos") {
        &[Path::new("/opt/homebrew/bin"), Path::new("/usr/local/bin")]
    } else {
        &[]
    };
    find_ffmpeg_in(bundled_hint, std::env::var_os("PATH").as_deref(), extra)
}

pub fn require_ffmpeg(bundled_hint: Option<&Path>) -> Result<PathBuf, AudioError> {
    find_ffmpeg(bundled_hint).ok_or(AudioError::Missing)
}

fn run_ffmpeg(bin: &Path, args: &[OsString]) -> Result<Vec<u8>, AudioError> {
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    cmd.arg("-nostdin").arg("-v").arg("error").args(args);
    let out = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            AudioError::Missing
        } else {
            AudioError::Failed(e.to_string())
        }
    })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if stderr.is_empty() {
            let code = out.status.code().unwrap_or(-1);
            return Err(AudioError::Failed(format!("ffmpeg failed (exit {code})")));
        }
        return Err(AudioError::Failed(stderr));
    }
    Ok(out.stdout)
}

fn append_inputs(args: &mut Vec<OsString>, paths: &[PathBuf]) {
    for p in paths {
        args.push(OsString::from("-i"));
        args.push(p.as_os_str().to_os_string());
    }
    if paths.len() > 1 {
        args.push(OsString::from("-filter_complex"));
        args.push(OsString::from(format!(
            "amix=inputs={}:duration=longest:normalize=0",
            paths.len()
        )));
    }
}

fn join_names(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .filter_map(|p| p.file_name().and_then(|n| n.to_str()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// 임의 오디오·동영상 파일을 16kHz mono float32 PCM으로 디코딩한다. 여러 파일이면 `amix`로 섞는다.
pub fn decode(bin: &Path, paths: &[PathBuf]) -> Result<Vec<f32>, AudioError> {
    if paths.is_empty() {
        return Err(AudioError::EmptyAudio(String::new()));
    }
    let mut args = Vec::new();
    append_inputs(&mut args, paths);
    for a in ["-vn", "-ac", "1", "-ar", "16000", "-f", "f32le", "-"] {
        args.push(OsString::from(a));
    }
    let raw = run_ffmpeg(bin, &args).map_err(|e| match &e {
        AudioError::Failed(msg) if msg.contains("does not contain any stream") => {
            AudioError::NoAudioStream(join_names(paths))
        }
        _ => e,
    })?;
    if raw.len() < 4 {
        return Err(AudioError::EmptyAudio(join_names(paths)));
    }
    let samples: Vec<f32> = raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    if samples.is_empty() {
        return Err(AudioError::EmptyAudio(join_names(paths)));
    }
    Ok(samples)
}

/// 보관용 mono Opus 32kbps 인코딩. `.ogg` 확장자면 Ogg 컨테이너로 쓴다.
pub fn encode_opus(bin: &Path, srcs: &[PathBuf], dst: &Path) -> Result<(), AudioError> {
    if srcs.is_empty() {
        return Err(AudioError::EmptyAudio(String::new()));
    }
    let mut args = vec![OsString::from("-y")];
    append_inputs(&mut args, srcs);
    for a in ["-vn", "-ac", "1", "-c:a", "libopus", "-b:a", "32k", "-application", "voip"] {
        args.push(OsString::from(a));
    }
    args.push(dst.as_os_str().to_os_string());
    let _ = run_ffmpeg(bin, &args)?;
    Ok(())
}

/// 파일 목록을 순서대로 이어 SHA-256 16진수 해시를 계산한다.
pub fn sha256_files(paths: &[PathBuf]) -> Result<String, AudioError> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    for p in paths {
        let mut f = File::open(p)?;
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    Ok(hex)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn find_ffmpeg_respects_empty_path_when_no_fallbacks() {
        assert_eq!(find_ffmpeg_in(None, None, &[]), None);
        assert_eq!(find_ffmpeg_in(Some(Path::new("/no/such/ffmpeg")), None, &[]), None);
    }

    #[test]
    fn sha256_files_hashes_across_multiple_files() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("tractus_audio_test_{uniq}"));
        std::fs::create_dir_all(&dir).unwrap();
        let p1 = dir.join("a.bin");
        let p2 = dir.join("b.bin");
        let p12 = dir.join("ab.bin");
        std::fs::write(&p1, b"hello ").unwrap();
        std::fs::write(&p2, b"world").unwrap();
        std::fs::write(&p12, b"hello world").unwrap();
        assert_eq!(
            sha256_files(&[p1, p2]).unwrap(),
            sha256_files(&[p12]).unwrap()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
