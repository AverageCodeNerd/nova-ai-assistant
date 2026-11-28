use crate::config::AgentConfig;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Process-wide singleton guard. The OS releases the lock when the process
/// exits, including after a crash, so no stale PID file can block recovery.
pub struct InstanceGuard {
    _locks: Vec<File>,
}

impl InstanceGuard {
    /// Lock every mutable data directory used by the engine. A second runtime
    /// that shares any one of them fails fast instead of racing SQLite writes.
    pub fn acquire(config: &AgentConfig) -> Result<Self, String> {
        let directories = [
            config.memory_dir(),
            config.tasks_dir(),
            config.automation_dir(),
            config.scheduler_dir(),
            config.events_dir(),
            config.notifications_dir(),
            config.improvement_dir(),
            config.privacy_dir(),
            config.intelligence_dir(),
        ];
        let mut locks = Vec::new();
        for directory in directories {
            let dir = directory?;
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("cannot create data directory {}: {e}", dir.display()))?;
            let path = dir.join("agent.lock");
            let file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(&path)
                .map_err(|e| format!("cannot open agent lock {}: {e}", path.display()))?;
            file.try_lock_exclusive().map_err(|_| {
                format!(
                    "another NOVA instance is already using data directory {}",
                    dir.display()
                )
            })?;
            locks.push(file);
        }
        Ok(Self { _locks: locks })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceStatus {
    pub installed: bool,
    pub running: bool,
    pub startup_enabled: bool,
    pub task_name: String,
    pub headless_executable: String,
    pub config_path: String,
    pub message: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ServiceManager {
    task_name: String,
    headless_executable: PathBuf,
    config_path: PathBuf,
}

impl ServiceManager {
    pub fn new(config: &AgentConfig) -> Result<Self, String> {
        let current = std::env::current_exe()
            .map_err(|e| format!("cannot resolve agent executable: {e}"))?;
        let exe_name = if cfg!(windows) {
            "nova-agent-headless.exe"
        } else {
            "nova-agent-headless"
        };
        let headless_executable = current.with_file_name(exe_name);
        let config_path = AgentConfig::config_path()?;
        let identity = format!(
            "{}|{}|{}",
            config.server.host,
            config.server.port,
            config.tasks_dir_identity()?
        );
        let hash = fnv1a64(identity.as_bytes());
        Ok(Self {
            task_name: format!("NOVA Agent {hash:016x}"),
            headless_executable,
            config_path,
        })
    }

    pub fn status(&self) -> ServiceStatus {
        let output = self.query_task();
        let (installed, running, message) = match output {
            Some(text) => {
                let running = text.lines().any(|line| {
                    let line = line.trim();
                    line.starts_with("Status:")
                        && line.to_lowercase().contains("running")
                });
                (true, running, None)
            }
            None => (
                false,
                false,
                Some("No user-level logon task is installed.".to_string()),
            ),
        };
        ServiceStatus {
            installed,
            running,
            startup_enabled: installed,
            task_name: self.task_name.clone(),
            headless_executable: self.headless_executable.to_string_lossy().to_string(),
            config_path: self.config_path.to_string_lossy().to_string(),
            message,
        }
    }

    /// Install an explicit, user-level logon task. This does not require
    /// administrator privileges and does not change any task permissions.
    pub fn install(&self) -> Result<ServiceStatus, String> {
        if !cfg!(windows) {
            return Err("startup integration is currently Windows-only".to_string());
        }
        if !self.headless_executable.exists() {
            return Err(format!(
                "headless executable not found: {}",
                self.headless_executable.display()
            ));
        }
        let command = format!(
            "{} --config={}",
            quote_windows_arg(&self.headless_executable.to_string_lossy()),
            quote_windows_arg(&self.config_path.to_string_lossy())
        );
        let output = Command::new("schtasks")
            .args([
                "/Create",
                "/SC",
                "ONLOGON",
                "/RL",
                "LIMITED",
                "/TN",
                &self.task_name,
                "/TR",
                &command,
                "/F",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("failed to run schtasks: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "schtasks create failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(self.status())
    }

    pub fn uninstall(&self) -> Result<ServiceStatus, String> {
        if !cfg!(windows) {
            return Err("startup integration is currently Windows-only".to_string());
        }
        let output = Command::new("schtasks")
            .args(["/Delete", "/TN", &self.task_name, "/F"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("failed to run schtasks: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "schtasks delete failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(self.status())
    }

    /// Start a detached headless agent immediately using the same config.
    pub fn start(&self) -> Result<ServiceStatus, String> {
        if !self.headless_executable.exists() {
            return Err(format!(
                "headless executable not found: {}",
                self.headless_executable.display()
            ));
        }
        let mut command = Command::new(&self.headless_executable);
        command.arg(format!("--config={}", self.config_path.display()));
        command.stdout(Stdio::null()).stderr(Stdio::null()).stdin(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        }
        command
            .spawn()
            .map_err(|e| format!("failed to start headless agent: {e}"))?;
        Ok(self.status())
    }

    fn query_task(&self) -> Option<String> {
        if !cfg!(windows) {
            return None;
        }
        let output = Command::new("schtasks")
            .args(["/Query", "/TN", &self.task_name, "/FO", "LIST", "/V"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&output.stdout).to_string())
    }
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3u64);
    }
    hash
}

fn quote_windows_arg(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\\\""))
}
