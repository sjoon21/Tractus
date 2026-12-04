//! 운영체제별 파일 잠금·원자적 쓰기·프로세스·디스크/메모리 조회.
//! Python 코어의 `platform_compat` · `store._write_atomic`과 같은 파일·같은 규칙으로 공존한다.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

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

/// 모델 내려받기/관리 전용 비차단 잠금 핸들 (PID를 기록하고 종료 시 비운다).
pub struct DownloadLock {
    file: File,
}

impl Drop for DownloadLock {
    fn drop(&mut self) {
        let _ = self.file.set_len(0);
        let _ = self.file.flush();
        let _ = self.file.unlock();
    }
}

/// 비차단 배타 잠금을 잡고 PID를 기록한다. 이미 다른 프로세스가 잠갔으면 `Ok(None)`.
pub fn try_lock_exclusive_pid(path: &Path) -> io::Result<Option<DownloadLock>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Error(e)) => return Err(e),
    }
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    write!(file, "{}", std::process::id())?;
    file.flush()?;
    Ok(Some(DownloadLock { file }))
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

/// 소유자 전용(`0o600`) 권한으로 원자적 저장한다 (`voices.json` 등 생체정보 파일용).
/// 기존에 같은 이름의 임시 파일이 남아 있더라도 Unix에서는 권한을 `0o600`으로 강제한다.
pub fn write_atomic_restricted(path: &Path, text: &str) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing file name"))?;
    let mut tmp_name = name.to_os_string();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(tmp_name);
    let res: io::Result<()> = (|| {
        let mut opts = OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

/// 실행 파일 여부 (`PATH`/도구 점검용). Unix는 실행 비트(`0o111`)까지 확인한다.
pub fn is_executable(path: &Path) -> bool {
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

/// 존재하는 가장 가까운 상위 경로 (아직 생성되지 않은 모델 폴더의 남은 용량/볼륨 확인용).
pub fn nearest_existing(p: &Path) -> PathBuf {
    let mut cur = p.to_path_buf();
    while !cur.exists() {
        let Some(parent) = cur.parent() else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent.to_path_buf();
    }
    cur
}

/// 모델 잠금 파일이 활성 프로세스에 의해 잡혀 있는지 잠그지 않고 확인한다.
pub fn lock_held(path: &Path) -> bool {
    match fs::read_to_string(path) {
        Ok(content) => content.trim().parse::<u32>().is_ok_and(pid_alive),
        Err(e) => {
            #[cfg(windows)]
            {
                if e.raw_os_error() == Some(33) {
                    return true;
                }
            }
            e.kind() == io::ErrorKind::PermissionDenied
        }
    }
}

/// 주어진 PID의 프로세스가 살아 있는지 확인한다 (`platform_compat.pid_alive`와 동일).
pub fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        let Ok(raw_pid) = libc::pid_t::try_from(pid) else {
            return false;
        };
        let rc = unsafe { libc::kill(raw_pid, 0) };
        if rc == 0 {
            return true;
        }
        matches!(
            io::Error::last_os_error().raw_os_error(),
            Some(libc::EPERM)
        )
    }
    #[cfg(windows)]
    {
        win_ffi::pid_alive(pid)
    }
}

/// 경로가 놓인 파일시스템의 사용 가능 바이트 수.
pub fn disk_free(path: &Path) -> u64 {
    let target = nearest_existing(path);
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let Ok(cpath) = CString::new(target.as_os_str().as_bytes()) else {
            return 0;
        };
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(cpath.as_ptr(), &mut st) } != 0 {
            return 0;
        }
        let unit = if st.f_frsize > 0 {
            st.f_frsize as u64
        } else {
            st.f_bsize as u64
        };
        (st.f_bavail as u64).saturating_mul(unit)
    }
    #[cfg(windows)]
    {
        win_ffi::disk_free(&target)
    }
}

/// 물리 메모리 바이트 수 (`platform_compat.physical_memory`와 동일).
pub fn physical_memory() -> u64 {
    #[cfg(unix)]
    {
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
        if page > 0 && pages > 0 {
            return (page as u64).saturating_mul(pages as u64);
        }
        0
    }
    #[cfg(windows)]
    {
        win_ffi::physical_memory()
    }
}

/// 두 경로(또는 가장 가까운 기존 경로)가 같은 볼륨(장치) 위에 있는지 확인한다.
pub fn same_volume(a: &Path, b: &Path) -> bool {
    let ea = nearest_existing(a);
    let eb = nearest_existing(b);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (fs::metadata(&ea), fs::metadata(&eb)) {
            (Ok(ma), Ok(mb)) => ma.dev() == mb.dev(),
            _ => false,
        }
    }
    #[cfg(windows)]
    {
        win_ffi::same_volume(&ea, &eb)
    }
}

/// macOS 제품 버전 문자열 (`platform.mac_ver()[0]`, 예: `"26.6"`). 그 외 OS는 빈 문자열.
pub fn macos_version() -> String {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::CStr;
        let mut buf = [0u8; 64];
        let mut len = buf.len();
        let rc = unsafe {
            libc::sysctlbyname(
                c"kern.osproductversion".as_ptr(),
                buf.as_mut_ptr().cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if rc == 0 && len > 0 {
            let slice = &buf[..len.min(buf.len())];
            if let Ok(cstr) = CStr::from_bytes_until_nul(slice) {
                return cstr.to_string_lossy().into_owned();
            }
            let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
            return String::from_utf8_lossy(&slice[..end]).into_owned();
        }
        String::new()
    }
    #[cfg(not(target_os = "macos"))]
    {
        String::new()
    }
}

/// Windows (major, minor, build) 튜플 (`RtlGetVersion`). 비-Windows에서는 `(0, 0, 0)`.
pub fn windows_build() -> (u32, u32, u32) {
    #[cfg(windows)]
    {
        win_ffi::windows_build()
    }
    #[cfg(not(windows))]
    {
        (0, 0, 0)
    }
}

/// Python `platform.machine()` 규격 아키텍처 이름 (`arm64` · `x86_64` · `AMD64` · `ARM64`).
pub fn os_arch() -> &'static str {
    #[cfg(windows)]
    {
        match std::env::consts::ARCH {
            "x86_64" => "AMD64",
            "aarch64" => "ARM64",
            other => other,
        }
    }
    #[cfg(not(windows))]
    {
        match std::env::consts::ARCH {
            "aarch64" => "arm64",
            other => other,
        }
    }
}

/// Python `platform.system()` 규격 OS 이름 (`Darwin` · `Windows` · `Linux`).
pub fn os_name() -> &'static str {
    if cfg!(windows) {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "Darwin"
    } else {
        "Linux"
    }
}

#[cfg(windows)]
mod win_ffi {
    use core::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const ERROR_ACCESS_DENIED: u32 = 5;
    const STILL_ACTIVE: u32 = 259;

    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    #[repr(C)]
    struct OsVersionInfoW {
        dw_os_version_info_size: u32,
        dw_major_version: u32,
        dw_minor_version: u32,
        dw_build_number: u32,
        dw_platform_id: u32,
        sz_csd_version: [u16; 128],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handles: i32, process_id: u32) -> *mut c_void;
        fn GetExitCodeProcess(process: *mut c_void, exit_code: *mut u32) -> i32;
        fn CloseHandle(object: *mut c_void) -> i32;
        fn GetLastError() -> u32;
        fn GetPhysicallyInstalledSystemMemory(total_memory_in_kilobytes: *mut u64) -> i32;
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
        fn GetDiskFreeSpaceExW(
            directory_name: *const u16,
            free_bytes_available_to_caller: *mut u64,
            total_number_of_bytes: *mut u64,
            total_number_of_free_bytes: *mut u64,
        ) -> i32;
        fn GetVolumePathNameW(
            file_name: *const u16,
            volume_path_name: *mut u16,
            buffer_length: u32,
        ) -> i32;
    }

    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(version_information: *mut OsVersionInfoW) -> i32;
    }

    fn to_wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    pub fn pid_alive(pid: u32) -> bool {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return unsafe { GetLastError() } == ERROR_ACCESS_DENIED;
        }
        let mut code: u32 = 0;
        let ok = unsafe { GetExitCodeProcess(handle, &mut code) };
        unsafe { CloseHandle(handle) };
        ok != 0 && code == STILL_ACTIVE
    }

    pub fn disk_free(path: &Path) -> u64 {
        let wide = to_wide(path);
        let mut avail: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut avail,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok != 0 { avail } else { 0 }
    }

    pub fn physical_memory() -> u64 {
        let mut kb: u64 = 0;
        if unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) } != 0 && kb > 0 {
            return kb.saturating_mul(1024);
        }
        let mut status = MemoryStatusEx {
            dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
            dw_memory_load: 0,
            ull_total_phys: 0,
            ull_avail_phys: 0,
            ull_total_page_file: 0,
            ull_avail_page_file: 0,
            ull_total_virtual: 0,
            ull_avail_virtual: 0,
            ull_avail_extended_virtual: 0,
        };
        if unsafe { GlobalMemoryStatusEx(&mut status) } != 0 {
            status.ull_total_phys
        } else {
            0
        }
    }

    pub fn same_volume(a: &Path, b: &Path) -> bool {
        let wa = to_wide(a);
        let wb = to_wide(b);
        let mut va = [0u16; 260];
        let mut vb = [0u16; 260];
        let oka = unsafe { GetVolumePathNameW(wa.as_ptr(), va.as_mut_ptr(), va.len() as u32) };
        let okb = unsafe { GetVolumePathNameW(wb.as_ptr(), vb.as_mut_ptr(), vb.len() as u32) };
        if oka == 0 || okb == 0 {
            return false;
        }
        let lena = va.iter().position(|&c| c == 0).unwrap_or(va.len());
        let lenb = vb.iter().position(|&c| c == 0).unwrap_or(vb.len());
        String::from_utf16_lossy(&va[..lena]).eq_ignore_ascii_case(&String::from_utf16_lossy(&vb[..lenb]))
    }

    pub fn windows_build() -> (u32, u32, u32) {
        let mut info = OsVersionInfoW {
            dw_os_version_info_size: std::mem::size_of::<OsVersionInfoW>() as u32,
            dw_major_version: 0,
            dw_minor_version: 0,
            dw_build_number: 0,
            dw_platform_id: 0,
            sz_csd_version: [0; 128],
        };
        if unsafe { RtlGetVersion(&mut info) } == 0 {
            (info.dw_major_version, info.dw_minor_version, info.dw_build_number)
        } else {
            (0, 0, 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn uniq_dir(tag: &str) -> PathBuf {
        let ns = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("tractus_fs_{tag}_{ns}"));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn pid_alive_and_download_lock_work() {
        assert!(pid_alive(std::process::id()));
        assert!(!pid_alive(0));
        assert!(physical_memory() > 0);

        let d = uniq_dir("lock");
        let lock_path = d.join(".tractus-models.lock");
        assert!(!lock_held(&lock_path));
        {
            let guard = try_lock_exclusive_pid(&lock_path).unwrap().unwrap();
            assert!(lock_held(&lock_path));
            #[cfg(not(windows))]
            {
                let pid_str = fs::read_to_string(&lock_path).unwrap();
                assert_eq!(pid_str.trim(), std::process::id().to_string());
            }
            drop(guard);
        }
        assert!(!lock_held(&lock_path));
        assert!(disk_free(&d.join("missing-sub")) > 0);
        assert!(same_volume(&d, &d.join("missing-sub")));
        let _ = fs::remove_dir_all(&d);
    }
}
