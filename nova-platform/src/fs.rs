//! Private filesystem helpers.
//!
//! Shared logic uses these helpers so POSIX permission decisions stay in one
//! platform-specific place. Windows behavior is deliberately unchanged; this
//! module only hardens secret paths on Unix-like systems.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

#[cfg(unix)]
const PRIVATE_DIR_MODE: u32 = 0o700;
#[cfg(unix)]
const PRIVATE_FILE_MODE: u32 = 0o600;

fn permission_error(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

#[cfg(unix)]
fn metadata_for(path: &Path) -> io::Result<Metadata> {
    // Do not follow a symlink when validating a sensitive path.
    fs::symlink_metadata(path)
}

#[cfg(not(unix))]
fn metadata_for(path: &Path) -> io::Result<Metadata> {
    // Windows keeps its existing reparse-point and ACL behavior.
    fs::metadata(path)
}

#[cfg(unix)]
fn mode_of(metadata: &Metadata) -> u32 {
    use std::os::unix::fs::MetadataExt;
    metadata.mode() & 0o7777
}

#[cfg(unix)]
fn mode_error(path: &Path, kind: &str, expected: u32, actual: u32) -> io::Error {
    permission_error(format!(
        "insecure permissions on {kind} {}: mode {:04o}, expected {:04o}; fix with chmod {:04o} {}",
        path.display(),
        actual,
        expected,
        expected,
        path.display()
    ))
}

#[cfg(unix)]
fn check_private_dir_metadata(path: &Path, metadata: &Metadata) -> io::Result<()> {
    if metadata.file_type().is_symlink() {
        return Err(permission_error(format!(
            "refusing symlink for private directory {}",
            path.display()
        )));
    }
    if !metadata.is_dir() {
        return Err(permission_error(format!(
            "private directory path is not a directory: {}",
            path.display()
        )));
    }
    let actual = mode_of(metadata);
    if actual != PRIVATE_DIR_MODE {
        return Err(mode_error(path, "directory", PRIVATE_DIR_MODE, actual));
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_private_dir_metadata(path: &Path, metadata: &Metadata) -> io::Result<()> {
    if !metadata.is_dir() {
        return Err(permission_error(format!(
            "private directory path is not a directory: {}",
            path.display()
        )));
    }
    Ok(())
}

#[cfg(unix)]
fn check_private_file_metadata(path: &Path, metadata: &Metadata) -> io::Result<()> {
    if metadata.file_type().is_symlink() {
        return Err(permission_error(format!(
            "refusing symlink for private file {}",
            path.display()
        )));
    }
    if !metadata.is_file() {
        return Err(permission_error(format!(
            "private file path is not a regular file: {}",
            path.display()
        )));
    }
    let actual = mode_of(metadata);
    if actual != PRIVATE_FILE_MODE {
        return Err(mode_error(path, "file", PRIVATE_FILE_MODE, actual));
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_private_file_metadata(path: &Path, metadata: &Metadata) -> io::Result<()> {
    if !metadata.is_file() {
        return Err(permission_error(format!(
            "private file path is not a regular file: {}",
            path.display()
        )));
    }
    Ok(())
}

/// Create a directory tree with private permissions.
///
/// On Unix every newly created component is requested as `0700`. On Windows
/// this is exactly `create_dir_all`; profile ACLs remain authoritative.
#[cfg(unix)]
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    // Create one component at a time so the exact mode is restored immediately
    // after mkdir. A restrictive umask would otherwise leave the directory
    // unsearchable before its children could be created.
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        match fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(permission_error(format!(
                        "refusing symlink in private directory path: {}",
                        current.display()
                    )));
                }
                if !metadata.is_dir() {
                    return Err(permission_error(format!(
                        "private directory path is not a directory: {}",
                        current.display()
                    )));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let mut builder = fs::DirBuilder::new();
                builder.mode(PRIVATE_DIR_MODE);
                match builder.create(&current) {
                    Ok(()) => {
                        fs::set_permissions(
                            &current,
                            fs::Permissions::from_mode(PRIVATE_DIR_MODE),
                        )?;
                    }
                    // Another thread may have created the same component between
                    // our metadata check and mkdir. Validate that winner instead
                    // of treating a safe concurrent create as a failure.
                    Err(race) if race.kind() == io::ErrorKind::AlreadyExists => {
                        let metadata = fs::symlink_metadata(&current)?;
                        check_private_dir_metadata(&current, &metadata)?;
                    }
                    Err(error) => return Err(error),
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Create a directory tree. Windows relies on existing profile ACLs.
#[cfg(not(unix))]
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

/// Validate an existing directory and create it with private permissions when
/// missing. An existing directory with loose permissions is rejected.
pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    let metadata = match metadata_for(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            create_private_dir(path)?;
            metadata_for(path)?
        }
        Err(error) => return Err(error),
    };
    check_private_dir_metadata(path, &metadata)
}

/// Options for opening a private file with restrictive creation permissions.
///
/// Callers should normally use [`write_private_file`], [`read_private_file`],
/// [`ensure_private_file`] or [`open_private_lock_file`] instead of using these
/// options directly.
pub fn private_file_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(PRIVATE_FILE_MODE);
        options.custom_flags(libc::O_NOFOLLOW);
    }

    options
}

fn private_read_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }

    options
}

fn private_create_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(PRIVATE_FILE_MODE);
        options.custom_flags(libc::O_NOFOLLOW);
    }

    options
}

fn private_lock_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(false);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(PRIVATE_FILE_MODE);
        options.custom_flags(libc::O_NOFOLLOW);
    }

    options
}

fn validate_private_file(path: &Path, allow_missing: bool) -> io::Result<()> {
    match metadata_for(path) {
        Ok(metadata) => check_private_file_metadata(path, &metadata),
        Err(error) if error.kind() == io::ErrorKind::NotFound && allow_missing => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn check_private_handle(path: &Path, file: &File) -> io::Result<()> {
    check_private_file_metadata(path, &file.metadata()?)
}

#[cfg(not(unix))]
fn check_private_handle(_path: &Path, _file: &File) -> io::Result<()> {
    Ok(())
}

/// Force exact private mode on a descriptor we opened for writing.
///
/// `OpenOptionsExt::mode` is masked by the process umask; an explicit chmod on
/// the descriptor makes creation deterministic even under `umask 0777`.
#[cfg(unix)]
fn finish_private_write(path: &Path, file: File) -> io::Result<File> {
    use std::os::unix::fs::PermissionsExt;

    file.set_permissions(fs::Permissions::from_mode(PRIVATE_FILE_MODE))?;
    check_private_handle(path, &file)?;
    Ok(file)
}

#[cfg(not(unix))]
fn finish_private_write(path: &Path, file: File) -> io::Result<File> {
    check_private_handle(path, &file)?;
    Ok(file)
}

/// Create an empty private file if missing; validate it if it already exists.
///
/// This is used for SQLite database files so SQLite opens an already-private
/// inode instead of creating one under the process umask.
pub fn ensure_private_file(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }

    let exists = match metadata_for(path) {
        Ok(_) => true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error),
    };
    if exists {
        return validate_private_file(path, false);
    }

    match private_create_options().open(path) {
        Ok(file) => finish_private_write(path, file).map(|_| ()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            validate_private_file(path, false)
        }
        Err(error) => Err(error),
    }
}

/// Validate an existing sensitive file without creating it.
///
/// Used for operator-supplied TLS keys and certificates: NOVA must never
/// silently accept a world-readable private key.
pub fn require_private_file(path: &Path) -> io::Result<()> {
    validate_private_file(path, false)
}

/// Write a private file, creating its parent directory privately if needed.
///
/// Existing files are validated before any write. A symlink or loose mode is
/// an explicit error, never a reason to write through or recreate. On Unix the
/// replacement is staged in the same private directory and renamed into place,
/// so a failed write leaves the previous file intact and removes the staging
/// file. Windows keeps its existing direct-write behavior and ACL semantics.
pub fn write_private_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    validate_private_file(path, true)?;
    write_private_file_impl(path, contents)
}

#[cfg(unix)]
fn write_private_file_impl(path: &Path, contents: &[u8]) -> io::Result<()> {
    use std::ffi::OsString;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

    let file_name = path
        .file_name()
        .ok_or_else(|| permission_error("private file path has no file name".to_string()))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let sequence = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut staging_name = OsString::from(".");
    staging_name.push(file_name);
    staging_name.push(format!(
        ".nova-tmp-{}-{nanos}-{sequence}",
        std::process::id()
    ));
    let staging = path.with_file_name(staging_name);

    write_private_file_staged(path, contents, &staging, |from, to| fs::rename(from, to))
}

#[cfg(unix)]
fn write_private_file_staged<F>(
    path: &Path,
    contents: &[u8],
    staging: &Path,
    rename: F,
) -> io::Result<()>
where
    F: FnOnce(&Path, &Path) -> io::Result<()>,
{
    let result = (|| {
        let opened = private_create_options().open(staging)?;
        let mut file = finish_private_write(staging, opened)?;
        file.write_all(contents)?;
        file.flush()?;
        drop(file);
        rename(staging, path)
    })();

    if result.is_err() {
        let _ = fs::remove_file(staging);
    }
    result
}

#[cfg(not(unix))]
fn write_private_file_impl(path: &Path, contents: &[u8]) -> io::Result<()> {
    let opened = private_file_options().open(path)?;
    let mut file = finish_private_write(path, opened)?;
    file.write_all(contents)?;
    file.flush()
}

/// Read a private file, rejecting symlinks and loose permissions first.
pub fn read_private_file(path: &Path) -> io::Result<Vec<u8>> {
    validate_private_file(path, false)?;
    let mut file = private_read_options().open(path)?;
    check_private_handle(path, &file)?;
    let mut contents = Vec::new();
    file.read_to_end(&mut contents)?;
    Ok(contents)
}

/// Open a private lock file without truncating it.
pub fn open_private_lock_file(path: &Path) -> io::Result<File> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    validate_private_file(path, true)?;
    let opened = private_lock_options().open(path)?;
    finish_private_write(path, opened)
}

/// Prepare a SQLite database path so the database and its directory are
/// private before SQLite creates or opens the file.
pub fn prepare_private_database(path: &Path) -> io::Result<()> {
    ensure_private_file(path)
}

fn sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(format!("-{suffix}"));
    path.with_file_name(name)
}

/// Validate SQLite journal/WAL/SHM files when present.
///
/// SQLite derives these modes from the database file, but the derivation is
/// checked explicitly so a legacy or externally modified sidecar cannot widen
/// access to credential data.
pub fn secure_sqlite_sidecars(path: &Path) -> io::Result<()> {
    for suffix in ["journal", "wal", "shm"] {
        let sidecar = sidecar_path(path, suffix);
        match metadata_for(&sidecar) {
            Ok(_) => validate_private_file(&sidecar, false)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TestRoot(PathBuf);

    impl TestRoot {
        fn new(label: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "nova-platform-{}-{}-{nanos}",
                std::process::id(),
                label
            ));
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn write_private_file_creates_parent_and_file() {
        let root = TestRoot::new("private-write");
        let path = root.path().join("nested").join("secret");
        write_private_file(&path, b"value").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"value");
    }

    #[cfg(unix)]
    #[test]
    fn unix_private_paths_use_restricted_modes() {
        use std::os::unix::fs::MetadataExt;

        let root = TestRoot::new("private-modes");
        let file = root.path().join("nested").join("secret");
        write_private_file(&file, b"value").unwrap();

        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
        assert_eq!(
            fs::metadata(file.parent().unwrap()).unwrap().mode() & 0o777,
            0o700
        );
        assert_eq!(fs::metadata(root.path()).unwrap().mode() & 0o777, 0o700);
    }

    #[cfg(unix)]
    #[test]
    fn unix_existing_private_file_can_be_rewritten_and_read() {
        let root = TestRoot::new("private-existing");
        let file = root.path().join("secret");
        write_private_file(&file, b"first").unwrap();
        write_private_file(&file, b"second").unwrap();
        assert_eq!(read_private_file(&file).unwrap(), b"second");
    }

    #[cfg(unix)]
    #[test]
    fn unix_insecure_existing_file_is_rejected() {
        use std::os::unix::fs::PermissionsExt;

        let root = TestRoot::new("private-insecure-file");
        ensure_private_dir(root.path()).unwrap();
        let file = root.path().join("secret");
        fs::write(&file, b"value").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();

        let write_error = write_private_file(&file, b"new").unwrap_err();
        let read_error = read_private_file(&file).unwrap_err();
        let ensure_error = ensure_private_file(&file).unwrap_err();

        for error in [write_error, read_error, ensure_error] {
            let message = error.to_string();
            assert!(message.contains("0644"), "{message}");
            assert!(message.contains("0600"), "{message}");
        }
        assert_eq!(fs::read(&file).unwrap(), b"value");
    }

    #[cfg(unix)]
    #[test]
    fn unix_insecure_existing_directory_is_rejected() {
        use std::os::unix::fs::PermissionsExt;

        let root = TestRoot::new("private-insecure-dir");
        fs::create_dir_all(root.path()).unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755)).unwrap();

        let error = ensure_private_dir(root.path()).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("0755"), "{message}");
        assert!(message.contains("0700"), "{message}");
    }

    #[cfg(unix)]
    #[test]
    fn unix_symlinks_are_rejected_for_private_paths() {
        let root = TestRoot::new("private-symlink");
        ensure_private_dir(root.path()).unwrap();
        let target = root.path().join("real-secret");
        write_private_file(&target, b"value").unwrap();

        let file_link = root.path().join("secret-link");
        std::os::unix::fs::symlink(&target, &file_link).unwrap();
        assert!(read_private_file(&file_link).is_err());
        assert!(write_private_file(&file_link, b"new").is_err());
        assert!(ensure_private_file(&file_link).is_err());

        let dir_link = root.path().join("dir-link");
        std::os::unix::fs::symlink(root.path(), &dir_link).unwrap();
        assert!(ensure_private_dir(&dir_link).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn unix_private_lock_file_is_created_with_restricted_mode() {
        use std::os::unix::fs::MetadataExt;

        let root = TestRoot::new("private-lock");
        let lock = root.path().join("agent.lock");
        let file = open_private_lock_file(&lock).unwrap();
        drop(file);
        assert_eq!(fs::metadata(&lock).unwrap().mode() & 0o777, 0o600);
        assert!(open_private_lock_file(&lock).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn unix_private_lock_file_is_close_on_exec() {
        use std::os::unix::io::AsRawFd;

        // A lock descriptor inherited across exec would keep the singleton
        // lock alive in restart/status child processes.
        let root = TestRoot::new("private-lock-cloexec");
        let file = open_private_lock_file(&root.path().join("agent.lock")).unwrap();
        let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFD) };
        assert!(flags >= 0);
        assert_ne!(flags & libc::FD_CLOEXEC, 0);
    }

    #[cfg(unix)]
    #[test]
    fn unix_sqlite_sidecars_are_private_when_database_is_prepared() {
        use rusqlite::Connection;
        use std::os::unix::fs::MetadataExt;

        let root = TestRoot::new("private-sqlite");
        let db = root.path().join("credentials.sqlite3");
        prepare_private_database(&db).unwrap();

        let connection = Connection::open(&db).unwrap();
        connection
            .execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE secrets (value TEXT); INSERT INTO secrets VALUES ('x');")
            .unwrap();
        secure_sqlite_sidecars(&db).unwrap();

        for path in [
            db.clone(),
            sidecar_path(&db, "wal"),
            sidecar_path(&db, "shm"),
        ] {
            assert_eq!(
                fs::metadata(&path).unwrap().mode() & 0o777,
                0o600,
                "{}",
                path.display()
            );
        }
        drop(connection);
    }

    #[cfg(unix)]
    #[test]
    fn unix_rollback_journal_is_private_when_database_is_prepared() {
        use rusqlite::Connection;
        use std::os::unix::fs::MetadataExt;

        let root = TestRoot::new("private-journal");
        let db = root.path().join("state.sqlite3");
        prepare_private_database(&db).unwrap();

        let mut connection = Connection::open(&db).unwrap();
        connection
            .execute_batch("CREATE TABLE state (value TEXT);")
            .unwrap();
        let transaction = connection.transaction().unwrap();
        transaction
            .execute("INSERT INTO state VALUES ('x')", [])
            .unwrap();
        secure_sqlite_sidecars(&db).unwrap();
        let journal = sidecar_path(&db, "journal");
        assert!(
            journal.exists(),
            "rollback journal should exist inside transaction"
        );
        assert_eq!(fs::metadata(&journal).unwrap().mode() & 0o777, 0o600);
        transaction.rollback().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn unix_insecure_existing_database_is_rejected() {
        use std::os::unix::fs::PermissionsExt;

        let root = TestRoot::new("private-insecure-db");
        ensure_private_dir(root.path()).unwrap();
        let db = root.path().join("credentials.sqlite3");
        fs::write(&db, b"sqlite-placeholder").unwrap();
        fs::set_permissions(&db, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(prepare_private_database(&db).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn unix_concurrent_private_writes_keep_restricted_mode() {
        use std::os::unix::fs::MetadataExt;
        use std::thread;

        let root = TestRoot::new("private-concurrent");
        let file = root.path().join("secret");
        let handles: Vec<_> = (0..4)
            .map(|index| {
                let file = file.clone();
                thread::spawn(move || {
                    write_private_file(&file, format!("value-{index}").as_bytes())
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap().unwrap();
        }
        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn unix_private_write_replaces_atomically_without_staging_files() {
        use std::os::unix::fs::MetadataExt;

        let root = TestRoot::new("private-atomic-write");
        let file = root.path().join("secret");
        write_private_file(&file, b"first").unwrap();
        write_private_file(&file, b"second").unwrap();

        assert_eq!(fs::read(&file).unwrap(), b"second");
        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn unix_private_write_cleans_staging_after_failure() {
        let root = TestRoot::new("private-write-cleanup");
        ensure_private_dir(root.path()).unwrap();
        let file = root.path().join("secret");
        write_private_file(&file, b"original").unwrap();

        let staging = root.path().join(".secret.nova-tmp-test");
        let error = write_private_file_staged(&file, b"replacement", &staging, |_, _| {
            Err(io::Error::new(
                io::ErrorKind::Other,
                "forced rename failure",
            ))
        })
        .unwrap_err();

        assert!(error.to_string().contains("forced rename failure"));
        assert_eq!(fs::read(&file).unwrap(), b"original");
        assert!(!staging.exists());
    }

    #[cfg(unix)]
    #[test]
    fn unix_unwritable_directory_is_rejected_explicitly() {
        use std::os::unix::fs::PermissionsExt;

        // Root bypasses mode checks; skip there rather than assert a failure
        // the OS will not produce.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }

        let root = TestRoot::new("private-unwritable-dir");
        let locked = root.path().join("locked");
        ensure_private_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();

        let error = write_private_file(&locked.join("secret"), b"value").unwrap_err();
        let message = error.to_string();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(message.contains("0700"), "{message}");
        assert!(message.contains("0500"), "{message}");

        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn unix_restrictive_umask_helper() {
        if std::env::var_os("NOVA_UMASK_HELPER").is_none() {
            return;
        }
        unsafe {
            libc::umask(0o777);
        }

        use std::os::unix::fs::MetadataExt;

        let root = TestRoot::new("private-umask-helper");
        let file = root.path().join("nested").join("secret");
        write_private_file(&file, b"value").unwrap();

        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
        assert_eq!(
            fs::metadata(file.parent().unwrap()).unwrap().mode() & 0o777,
            0o700
        );
        assert_eq!(fs::metadata(root.path()).unwrap().mode() & 0o777, 0o700);
    }

    #[cfg(unix)]
    #[test]
    fn unix_private_paths_survive_restrictive_umask() {
        let executable = std::env::current_exe().expect("test executable path");
        let output = std::process::Command::new(executable)
            .arg("--exact")
            .arg("fs::tests::unix_restrictive_umask_helper")
            .arg("--nocapture")
            .env("NOVA_UMASK_HELPER", "1")
            .output()
            .expect("spawn restrictive umask helper");
        assert!(
            output.status.success(),
            "restrictive umask helper failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
