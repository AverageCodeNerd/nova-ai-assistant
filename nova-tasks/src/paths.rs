use crate::errors::TaskError;
use sha2_lite::hash_text;
use std::path::{Component, Path, PathBuf};

pub fn normalize_trusted_dir(path: &str) -> Result<PathBuf, TaskError> {
    normalize_trusted_dir_path(Path::new(path))
}

/// Path-based variant for callers that already own a `PathBuf`. On Unix this
/// preserves non-UTF-8 bytes instead of routing them through a string.
pub fn normalize_trusted_dir_path(path: &Path) -> Result<PathBuf, TaskError> {
    let raw = path.to_path_buf();
    if !raw.is_absolute() {
        return Err(TaskError::Invalid(
            "trusted directory must be an absolute path".to_string(),
        ));
    }
    reject_traversal(&raw)?;
    if !raw.is_dir() {
        return Err(TaskError::Invalid(format!(
            "trusted directory does not exist: {}",
            path_label(path)
        )));
    }
    let canonical = raw
        .canonicalize()
        .map(strip_verbatim_prefix)
        .map_err(|e| TaskError::Invalid(format!("cannot resolve trusted directory: {e}")))?;
    reject_protected_dir(&canonical)?;
    Ok(canonical)
}

/// Folders too broad or too sensitive to hand to NOVA: the filesystem root,
/// the home folder itself, and operating-system folders. Subfolders of home
/// (Documents, Projects, …) are fine.
pub fn reject_protected_dir(canonical: &Path) -> Result<(), TaskError> {
    let refuse = |why: &str| {
        Err(TaskError::PermissionDenied(format!(
            "{} can't be shared with NOVA: {why}. Pick a more specific folder.",
            path_label(canonical)
        )))
    };
    if canonical.parent().is_none() {
        return refuse("it is the whole drive");
    }
    for var in ["HOME", "USERPROFILE"] {
        if let Some(home) = std::env::var_os(var) {
            let home = PathBuf::from(home);
            let home = home.canonicalize().map(strip_verbatim_prefix).unwrap_or(home);
            if canonical == home {
                return refuse("it is your whole home folder");
            }
        }
    }
    // System trees: the folder and everything inside it.
    #[cfg(unix)]
    const TREES: &[&str] = &[
        "/bin", "/boot", "/dev", "/etc", "/lib", "/lib32", "/lib64", "/proc", "/sbin", "/sys",
        "/usr", "/System",
    ];
    #[cfg(windows)]
    const TREES: &[&str] = &[
        "C:\\Windows",
        "C:\\Program Files",
        "C:\\Program Files (x86)",
    ];
    // Broad folders: refused themselves, but their subfolders are allowed.
    #[cfg(unix)]
    const EXACT: &[&str] = &[
        "/home", "/Users", "/root", "/opt", "/run", "/var", "/tmp", "/private", "/Library",
        "/Applications", "/mnt", "/media", "/srv",
    ];
    #[cfg(windows)]
    const EXACT: &[&str] = &["C:\\Users", "C:\\ProgramData"];
    #[cfg(not(any(unix, windows)))]
    const TREES: &[&str] = &[];
    #[cfg(not(any(unix, windows)))]
    const EXACT: &[&str] = &[];

    let same = |a: &Path, b: &Path| {
        if cfg!(windows) {
            a.to_string_lossy()
                .eq_ignore_ascii_case(&b.to_string_lossy())
        } else {
            a == b
        }
    };
    for tree in TREES {
        let tree = Path::new(tree);
        let inside = if cfg!(windows) {
            let lower = canonical.to_string_lossy().to_ascii_lowercase();
            let prefix = tree.to_string_lossy().to_ascii_lowercase();
            lower == prefix || lower.starts_with(&format!("{prefix}\\"))
        } else {
            canonical.starts_with(tree)
        };
        if inside {
            return refuse("it is a system folder");
        }
    }
    if EXACT.iter().any(|dir| same(canonical, Path::new(dir))) {
        return refuse("it holds other users' or system files");
    }
    Ok(())
}

pub fn reject_traversal(path: &Path) -> Result<(), TaskError> {
    if path.as_os_str().is_empty() {
        return Err(TaskError::Invalid("path must not be empty".to_string()));
    }
    for component in path.components() {
        if matches!(component, Component::ParentDir) {
            return Err(TaskError::Invalid(
                "path traversal is not allowed".to_string(),
            ));
        }
    }
    Ok(())
}

/// Resolves a path even when the final component does not exist, then verifies
/// it stays inside one of the canonical trusted directories.
pub fn authorize_path(path: &str, trusted: &[PathBuf]) -> Result<PathBuf, TaskError> {
    authorize_path_buf(Path::new(path), trusted)
}

/// Byte-preserving authorization for paths discovered from the filesystem.
/// Ancestor symlinks are resolved by canonicalization before the trusted-root
/// check, so a link pointing outside the trusted tree is rejected.
pub fn authorize_path_buf(path: &Path, trusted: &[PathBuf]) -> Result<PathBuf, TaskError> {
    let raw = path.to_path_buf();
    if !raw.is_absolute() {
        return Err(TaskError::Invalid(
            "path must be absolute and inside a trusted directory".to_string(),
        ));
    }
    reject_traversal(&raw)?;
    let resolved = strip_verbatim_prefix(resolve_existing_prefix(&raw)?);
    for root in trusted {
        if path_is_within(&resolved, root) {
            return Ok(resolved);
        }
    }
    Err(TaskError::PermissionDenied(format!(
        "path is outside authorized directories: {}",
        path_label(path)
    )))
}

fn resolve_existing_prefix(path: &Path) -> Result<PathBuf, TaskError> {
    if let Ok(canonical) = path.canonicalize() {
        return Ok(canonical);
    }
    // Resolve symlink components before falling back to lexical suffix
    // appending. Dangling links are rejected; resolvable links (including
    // links inside the trusted tree with a missing final component) are
    // replaced by their canonical targets.
    let normalized = resolve_symlinks_for_missing_suffix(path)?;
    let mut suffix = Vec::new();
    let mut cursor = normalized.as_path();
    loop {
        if let Some(name) = cursor.file_name() {
            suffix.push(name.to_os_string());
        }
        let Some(parent) = cursor.parent() else {
            break;
        };
        if let Ok(canonical_parent) = parent.canonicalize() {
            let mut resolved = canonical_parent;
            for part in suffix.iter().rev() {
                resolved.push(part);
            }
            return Ok(resolved);
        }
        cursor = parent;
    }
    Err(TaskError::Invalid(format!(
        "cannot resolve path: {}",
        path_label(path)
    )))
}

fn resolve_symlinks_for_missing_suffix(path: &Path) -> Result<PathBuf, TaskError> {
    let mut resolved = PathBuf::new();
    for component in path.components() {
        if matches!(component, Component::ParentDir) {
            return Err(TaskError::Invalid(
                "path traversal is not allowed".to_string(),
            ));
        }
        if matches!(
            component,
            Component::Prefix(_) | Component::RootDir | Component::CurDir
        ) {
            resolved.push(component.as_os_str());
            continue;
        }
        resolved.push(component.as_os_str());
        match std::fs::symlink_metadata(&resolved) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                let canonical = resolved.canonicalize().map_err(|error| {
                    TaskError::Invalid(format!(
                        "unresolved symlink is not allowed at {}: {error}",
                        path_label(&resolved)
                    ))
                })?;
                resolved = strip_verbatim_prefix(canonical);
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(TaskError::Invalid(format!(
                    "cannot validate path component {}: {error}",
                    path_label(&resolved)
                )));
            }
        }
    }
    Ok(resolved)
}

#[cfg(windows)]
fn path_is_within(path: &Path, root: &Path) -> bool {
    let normalize = |value: &Path| {
        strip_verbatim_prefix(value.to_path_buf())
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase()
    };
    let path = normalize(path);
    let root = normalize(root);
    let prefix = format!("{root}/");
    path == root || path.starts_with(&prefix)
}

#[cfg(not(windows))]
fn path_is_within(path: &Path, root: &Path) -> bool {
    path.starts_with(root)
}

/// Windows canonicalization returns verbatim paths (`\\?\C:\...`). Keep the
/// normal drive/UNC form internally because Rust file APIs can behave
/// inconsistently when checking existence on verbatim paths with a missing
/// final component. Unix paths are returned unchanged: backslashes are legal
/// filename characters there and must not be interpreted as a prefix.
#[cfg(windows)]
fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };
    let Some(rest) = text.strip_prefix(r"\\?\") else {
        return path;
    };
    if let Some(unc) = rest.strip_prefix("UNC\\") {
        return PathBuf::from(format!("\\\\{unc}"));
    }
    PathBuf::from(rest)
}

#[cfg(not(windows))]
fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    path
}

/// Display label that never collapses distinct non-UTF-8 Unix paths into the
/// same replacement character.
pub fn path_label(path: &Path) -> String {
    #[cfg(unix)]
    {
        path.to_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("<non-utf8:{}>", unix_path_hex(path)))
    }
    #[cfg(not(unix))]
    {
        path.to_string_lossy().into_owned()
    }
}

/// Stable identity used for approval hashes. UTF-8 paths keep their existing
/// representation; non-UTF-8 Unix paths add a NUL-delimited byte fingerprint
/// that cannot be produced by a filesystem path string.
pub fn path_identity(path: &Path) -> String {
    #[cfg(unix)]
    {
        path.to_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("\0non-utf8:{}", unix_path_hex(path)))
    }
    #[cfg(not(unix))]
    {
        path.to_string_lossy().into_owned()
    }
}

pub fn path_strings(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().map(|path| path_label(path)).collect()
}

pub fn path_identities(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().map(|path| path_identity(path)).collect()
}

#[cfg(unix)]
fn unix_path_hex(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut output = String::new();
    for byte in path.as_os_str().as_bytes() {
        output.push_str(&format!("{byte:02x}"));
    }
    output
}

pub fn hash_action(parts: &[&str]) -> String {
    hash_text(&parts.join("\u{1f}"))
}

/// Tiny FNV-1a helper avoids adding a hashing dependency for action identity.
mod sha2_lite {
    pub fn hash_text(text: &str) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in text.as_bytes() {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        format!("{hash:016x}")
    }
}

#[cfg(test)]
mod protected_dir_tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn refuses_root_system_and_home_folders() {
        assert!(reject_protected_dir(Path::new("/")).is_err());
        assert!(reject_protected_dir(Path::new("/etc")).is_err());
        assert!(reject_protected_dir(Path::new("/usr/share")).is_err());
        assert!(reject_protected_dir(Path::new("/home")).is_err());
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            if let Ok(home) = home.canonicalize() {
                assert!(reject_protected_dir(&home).is_err());
                assert!(reject_protected_dir(&home.join("Documents")).is_ok());
            }
        }
    }

    #[test]
    fn allows_temp_subfolders() {
        let dir = std::env::temp_dir().join("nova-protected-check");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(normalize_trusted_dir_path(&dir).is_ok());
        let _ = std::fs::remove_dir(&dir);
    }
}
