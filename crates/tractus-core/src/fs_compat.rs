//! 운영체제별 파일 잠금과 원자적 쓰기.
//! Python 코어의 `platform_compat.lock_file` · `store._write_atomic`과 같은 파일·같은 규칙으로 공존한다.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

/// 열린 잠금 파일 핸들. 드롭되면 파일이 닫히면서 OS가 잠금을 푼다.
pub struct LockGuard {
    _file: File,
}

/// 배타 파일 잠금을 잡는다(블로킹).
/// macOS/Linux는 `flock`(Python `fcntl.flock`과 같은 잠금)을 쓰고,
/// Windows의 `std::fs::File::lock`은 파일 전체를 `LockFileEx`로 잠가 Python `msvcrt.locking`(0번째 바이트)과 겹쳐 서로 막는다.
pub fn lock_exclusive(path: &Path) -> io::Result<LockGuard> {
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(path)?;
    file.lock()?;
    Ok(LockGuard { _file: file })
}

/// 임시 파일(`{이름}.{pid}.tmp`)에 UTF-8 바이트를 쓰고 `sync_all` 뒤 이름 바꾸기로 원자적 저장한다.
/// 줄바꿈을 변환하지 않으므로 Windows에서도 `\n` 바이트가 macOS와 같다.
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing file name"))?;
    let mut tmp_name = name.to_os_string();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(tmp_name);
    {
        let mut f = File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}
