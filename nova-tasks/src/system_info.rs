use crate::errors::TaskError;
use crate::paths::path_label;
use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskSpace {
    pub available_bytes: u64,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    pub name: String,
    pub pid: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSnapshot {
    pub processes: Vec<ProcessInfo>,
    pub truncated: bool,
}

/// Injectable system-information boundary. The built-in tools depend on this
/// trait instead of external utilities so tests can supply deterministic data
/// and so failures propagate instead of becoming synthetic zero values.
pub trait SystemInfoBackend: Send + Sync {
    fn disk_space(&self, path: &Path) -> Result<DiskSpace, TaskError>;
    fn processes(&self, limit: usize) -> Result<ProcessSnapshot, TaskError>;
}

#[derive(Debug, Clone)]
pub struct NativeSystemInfo {
    #[cfg(target_os = "linux")]
    proc_root: PathBuf,
}

impl Default for NativeSystemInfo {
    fn default() -> Self {
        #[cfg(target_os = "linux")]
        {
            Self {
                proc_root: PathBuf::from("/proc"),
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            Self {}
        }
    }
}

impl NativeSystemInfo {
    /// Test constructor for a synthetic `/proc` tree. Production always uses
    /// the real `/proc` mount.
    #[cfg(target_os = "linux")]
    pub fn with_proc_root(proc_root: PathBuf) -> Self {
        Self { proc_root }
    }
}

impl SystemInfoBackend for NativeSystemInfo {
    fn disk_space(&self, path: &Path) -> Result<DiskSpace, TaskError> {
        #[cfg(windows)]
        {
            windows_disk_space(path)
        }

        #[cfg(all(unix, not(windows)))]
        {
            let _ = self;
            unix_disk_space(path)
        }

        #[cfg(not(any(windows, unix)))]
        {
            let _ = path;
            Err(TaskError::Unavailable(
                "native disk inspection is unavailable on this platform".to_string(),
            ))
        }
    }

    fn processes(&self, limit: usize) -> Result<ProcessSnapshot, TaskError> {
        #[cfg(windows)]
        {
            let _ = self;
            windows_processes(limit)
        }

        #[cfg(target_os = "linux")]
        {
            linux_processes(&self.proc_root, limit)
        }

        #[cfg(all(unix, not(windows), not(target_os = "linux")))]
        {
            let _ = self;
            let _ = limit;
            Err(TaskError::Unavailable(
                "native process enumeration requires /proc and is unavailable on this Unix platform".to_string(),
            ))
        }

        #[cfg(not(any(windows, unix)))]
        {
            let _ = self;
            let _ = limit;
            Err(TaskError::Unavailable(
                "native process enumeration is unavailable on this platform".to_string(),
            ))
        }
    }
}

#[cfg(windows)]
fn windows_disk_space(path: &Path) -> Result<DiskSpace, TaskError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut available = 0u64;
    let mut total = 0u64;
    let mut free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, &mut total, &mut free) };
    if ok == 0 {
        return Err(TaskError::Invalid(format!(
            "cannot read disk space for {}",
            path_label(path)
        )));
    }
    Ok(DiskSpace {
        available_bytes: available,
        total_bytes: total,
        free_bytes: free,
    })
}

#[cfg(all(unix, not(windows)))]
fn unix_disk_space(path: &Path) -> Result<DiskSpace, TaskError> {
    use std::ffi::CString;
    use std::os::raw::{c_char, c_int, c_ulong};
    use std::os::unix::ffi::OsStrExt;

    // Only the first fields are needed. The oversized, correctly aligned buffer
    // lets libc write whichever full `statvfs` structure this target uses without
    // duplicating its platform-specific tail layout in Rust.
    #[repr(C)]
    struct StatvfsHeader {
        f_bsize: c_ulong,
        f_frsize: c_ulong,
        f_blocks: u64,
        f_bfree: u64,
        f_bavail: u64,
    }

    extern "C" {
        fn statvfs(path: *const c_char, buf: *mut StatvfsHeader) -> c_int;
    }

    let raw = path.as_os_str().as_bytes();
    if raw.contains(&0) {
        return Err(TaskError::Invalid(
            "cannot read disk space for a path containing NUL".to_string(),
        ));
    }
    let c_path = CString::new(raw).map_err(|_| {
        TaskError::Invalid("cannot read disk space for an invalid path".to_string())
    })?;

    let mut storage = [0u64; 64];
    let header_ptr = storage.as_mut_ptr().cast::<StatvfsHeader>();
    let result = unsafe { statvfs(c_path.as_ptr(), header_ptr) };
    if result != 0 {
        return Err(TaskError::Unavailable(format!(
            "cannot read disk space for {}: {}",
            path_label(path),
            std::io::Error::last_os_error()
        )));
    }

    let header = unsafe { &*header_ptr };
    let block_size = if header.f_frsize != 0 {
        header.f_frsize as u64
    } else {
        header.f_bsize as u64
    };
    if block_size == 0 {
        return Err(TaskError::Unavailable(format!(
            "malformed disk information for {}: zero block size",
            path_label(path)
        )));
    }

    let total = header.f_blocks.checked_mul(block_size).ok_or_else(|| {
        TaskError::Unavailable(format!(
            "malformed disk information for {}: total bytes overflow",
            path_label(path)
        ))
    })?;
    let free = header.f_bfree.checked_mul(block_size).ok_or_else(|| {
        TaskError::Unavailable(format!(
            "malformed disk information for {}: free bytes overflow",
            path_label(path)
        ))
    })?;
    let available = header.f_bavail.checked_mul(block_size).ok_or_else(|| {
        TaskError::Unavailable(format!(
            "malformed disk information for {}: available bytes overflow",
            path_label(path)
        ))
    })?;

    Ok(DiskSpace {
        available_bytes: available,
        total_bytes: total,
        free_bytes: free,
    })
}

#[cfg(windows)]
fn windows_processes(limit: usize) -> Result<ProcessSnapshot, TaskError> {
    let output = std::process::Command::new("tasklist")
        .args(["/FO", "CSV", "/NH"])
        .output()?;
    if !output.status.success() {
        return Err(TaskError::Unavailable(format!(
            "tasklist failed with status {}",
            output.status
        )));
    }
    let text = std::str::from_utf8(&output.stdout).map_err(|error| {
        TaskError::Unavailable(format!("tasklist returned non-UTF-8 output: {error}"))
    })?;
    parse_tasklist_processes(text, limit)
}

#[cfg(windows)]
fn parse_tasklist_processes(text: &str, limit: usize) -> Result<ProcessSnapshot, TaskError> {
    let mut processes = Vec::new();
    for (line_number, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line
            .split(',')
            .map(|value| value.trim().trim_matches('"'))
            .collect();
        let name = fields.first().copied().unwrap_or_default();
        let pid = fields.get(1).copied().unwrap_or_default();
        if name.is_empty() || pid.is_empty() || pid.parse::<u32>().is_err() {
            return Err(TaskError::Unavailable(format!(
                "malformed tasklist output on line {}: expected name and numeric PID",
                line_number + 1
            )));
        }
        processes.push(ProcessInfo {
            name: name.to_string(),
            pid: pid.to_string(),
        });
    }
    let truncated = processes.len() > limit;
    processes.truncate(limit);
    Ok(ProcessSnapshot {
        processes,
        truncated,
    })
}

#[cfg(target_os = "linux")]
fn linux_processes(root: &Path, limit: usize) -> Result<ProcessSnapshot, TaskError> {
    use std::os::unix::ffi::OsStrExt;

    let entries = std::fs::read_dir(root).map_err(|error| {
        TaskError::Unavailable(format!(
            "cannot read process directory {}: {error}",
            path_label(root)
        ))
    })?;
    let mut processes = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let pid_bytes = name.as_bytes();
        if pid_bytes.is_empty() || !pid_bytes.iter().all(u8::is_ascii_digit) {
            continue;
        }
        let pid = std::str::from_utf8(pid_bytes)
            .map_err(|error| TaskError::Unavailable(format!("malformed PID entry: {error}")))?
            .to_string();
        let comm_path = entry.path().join("comm");
        let bytes = match std::fs::read(&comm_path) {
            Ok(bytes) => bytes,
            // A process can exit between read_dir and reading comm. Treat only
            // that race as absent; malformed content still fails closed.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(TaskError::Unavailable(format!(
                    "cannot read process name for PID {pid}: {error}"
                )))
            }
        };
        let process_name = parse_proc_comm(&bytes).map_err(|error| {
            TaskError::Unavailable(format!(
                "malformed process information for PID {pid}: {error}"
            ))
        })?;
        processes.push(ProcessInfo {
            name: process_name,
            pid,
        });
    }
    processes.sort_by_key(|process| process.pid.parse::<u64>().unwrap_or(u64::MAX));
    let truncated = processes.len() > limit;
    processes.truncate(limit);
    Ok(ProcessSnapshot {
        processes,
        truncated,
    })
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_proc_comm(bytes: &[u8]) -> Result<String, String> {
    let name = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    if name.is_empty() {
        return Err("empty process name".to_string());
    }
    if name
        .iter()
        .any(|byte| byte.is_ascii_control() || *byte == 0)
    {
        return Err("process name contains a control character".to_string());
    }
    String::from_utf8(name.to_vec()).map_err(|error| format!("process name is not UTF-8: {error}"))
}

#[cfg(test)]
mod tests {
    use super::{parse_proc_comm, NativeSystemInfo, ProcessInfo, SystemInfoBackend};
    use crate::errors::TaskError;

    struct FailingBackend;

    impl SystemInfoBackend for FailingBackend {
        fn disk_space(&self, _path: &std::path::Path) -> Result<super::DiskSpace, TaskError> {
            Err(TaskError::Unavailable("injected disk failure".to_string()))
        }

        fn processes(&self, _limit: usize) -> Result<super::ProcessSnapshot, TaskError> {
            Err(TaskError::Unavailable(
                "injected process failure".to_string(),
            ))
        }
    }

    #[test]
    fn backend_failures_are_not_replaced_with_zero_values() {
        let backend = FailingBackend;
        assert_eq!(
            backend
                .disk_space(std::path::Path::new("/tmp"))
                .unwrap_err()
                .to_string(),
            "unavailable: injected disk failure"
        );
        assert_eq!(
            backend.processes(1).unwrap_err().to_string(),
            "unavailable: injected process failure"
        );
    }

    #[test]
    fn malformed_process_information_is_rejected() {
        assert!(parse_proc_comm(b"nova\n").is_ok());
        assert!(parse_proc_comm(b"nova").is_ok());
        assert!(parse_proc_comm(b"\n").is_err());
        assert!(parse_proc_comm(b"nova\nmore\n").is_err());
        assert!(parse_proc_comm(b"no\x00va\n").is_err());
        assert!(parse_proc_comm(&[0xff, b'\n']).is_err());
    }

    #[test]
    fn unix_system_info_has_no_df_or_ps_invocations() {
        let builtin = include_str!("tools/builtin.rs");
        let system_info = include_str!("system_info.rs");
        for source in [builtin, system_info] {
            assert!(!source.contains("Command::new(\"df\")"));
            assert!(!source.contains("Command::new(\"ps\")"));
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_tasklist_parsing_preserves_existing_behavior() {
        let text =
            "\"System Idle Process\",\"0\",\"0 KB\"\r\n\"nova.exe\",\"4242\",\"1,024 KB\"\r\n";
        let snapshot = super::parse_tasklist_processes(text, 10).expect("parse tasklist");
        assert!(!snapshot.truncated);
        assert_eq!(
            snapshot.processes,
            vec![
                ProcessInfo {
                    name: "System Idle Process".to_string(),
                    pid: "0".to_string(),
                },
                ProcessInfo {
                    name: "nova.exe".to_string(),
                    pid: "4242".to_string(),
                },
            ]
        );
        let limited = super::parse_tasklist_processes(text, 1).expect("parse limited tasklist");
        assert!(limited.truncated);
        assert_eq!(limited.processes.len(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn windows_tasklist_parsing_rejects_malformed_rows() {
        assert!(super::parse_tasklist_processes("broken\n", 10).is_err());
        assert!(super::parse_tasklist_processes("\"name\",\"not-a-pid\"\n", 10).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_system_info_works_without_df_or_ps() {
        let root = std::env::temp_dir().join(format!(
            "nova-l4-proc-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let pid_dir = root.join("101");
        std::fs::create_dir_all(&pid_dir).expect("create synthetic pid directory");
        std::fs::write(pid_dir.join("comm"), b"nova-worker\n").expect("write comm");
        let other_pid_dir = root.join("202");
        std::fs::create_dir_all(&other_pid_dir).expect("create second pid directory");
        std::fs::write(other_pid_dir.join("comm"), b"shell\n").expect("write comm");
        // Non-pid entries such as /proc/self must not be treated as processes.
        std::fs::write(root.join("self"), b"ignored").expect("write non-pid entry");

        let backend = NativeSystemInfo::with_proc_root(root.clone());
        let snapshot = backend.processes(1).expect("read synthetic processes");
        assert!(snapshot.truncated);
        assert_eq!(
            snapshot.processes,
            vec![ProcessInfo {
                name: "nova-worker".to_string(),
                pid: "101".to_string(),
            }]
        );

        let disk = backend
            .disk_space(&root)
            .expect("read disk space without df");
        assert!(disk.total_bytes > 0);
        assert!(disk.free_bytes > 0);

        std::fs::remove_dir_all(root).expect("remove synthetic proc directory");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_process_enumeration_fails_closed_on_malformed_comm() {
        let root = std::env::temp_dir().join(format!(
            "nova-l4-bad-proc-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let pid_dir = root.join("303");
        std::fs::create_dir_all(&pid_dir).expect("create synthetic pid directory");
        std::fs::write(pid_dir.join("comm"), b"bad\x01name\n").expect("write malformed comm");
        let backend = NativeSystemInfo::with_proc_root(root.clone());
        let error = backend.processes(10).expect_err("malformed comm must fail");
        assert!(error.to_string().contains("malformed process information"));
        std::fs::remove_dir_all(root).expect("remove synthetic proc directory");
    }

    #[test]
    fn native_backend_constructs() {
        let _backend = NativeSystemInfo::default();
    }
}
