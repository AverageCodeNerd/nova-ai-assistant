//! Private filesystem helpers.
//!
//! Shared logic uses these helpers so POSIX permission decisions stay in one
//! platform-specific place. Windows behavior is deliberately unchanged; this
//! module only prepares the abstraction used by secret hardening in L2.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

/// Create a directory tree with private permissions.
#[cfg(unix)]
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;

    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder.create(path)
}

/// Create a directory tree. Windows relies on existing profile ACLs.
#[cfg(not(unix))]
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

/// Options for creating a private, newly written file with restricted mode.
pub fn private_file_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    options
}

/// Write a private file, creating its parent directory privately if needed.
pub fn write_private_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        create_private_dir(parent)?;
    }
    let mut file = private_file_options().open(path)?;
    file.write_all(contents)?;
    file.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "nova-platform-{}-{}-{nanos}",
            std::process::id(),
            label
        ))
    }

    #[test]
    fn write_private_file_creates_parent_and_file() {
        let path = unique_path("private-write").join("nested").join("secret");
        write_private_file(&path, b"value").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"value");
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn unix_private_paths_use_restricted_modes() {
        use std::os::unix::fs::MetadataExt;

        let root = unique_path("private-modes");
        let file = root.join("nested").join("secret");
        write_private_file(&file, b"value").unwrap();

        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
        assert_eq!(
            fs::metadata(file.parent().unwrap()).unwrap().mode() & 0o777,
            0o700
        );
        assert_eq!(fs::metadata(&root).unwrap().mode() & 0o777, 0o700);

        let _ = fs::remove_dir_all(&root);
    }
}
