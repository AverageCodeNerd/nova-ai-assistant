#![cfg(test)]

use nova_platform::fs::ensure_private_dir;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// A private temp directory for tests that exercise sensitive-file helpers.
pub struct TempPrivateDir {
    pub root: PathBuf,
}

impl TempPrivateDir {
    pub fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("nova-{label}-{}-{nanos}", std::process::id()));
        ensure_private_dir(&root).expect("private test directory");
        Self { root }
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl Drop for TempPrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
