use crate::config::AgentConfig;
use crate::restart::{ChildSpawner, RestartError, RestartProcess};
use fs2::FileExt;
use nova_platform::{
    fs::{ensure_private_dir, open_private_lock_file},
    startup::{spawn_detached, StartupDescriptor, StartupManager, StartupMechanism},
};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::PathBuf;
use std::process::Child;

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
            config.providers_dir(),
        ];
        let mut locks = Vec::new();
        for directory in directories {
            let dir = directory?;
            ensure_private_dir(&dir)
                .map_err(|e| format!("cannot secure data directory {}: {e}", dir.display()))?;
            let path = dir.join("agent.lock");
            let file = open_private_lock_file(&path)
                .map_err(|e| format!("cannot open private agent lock {}: {e}", path.display()))?;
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

impl Drop for InstanceGuard {
    /// Release explicitly instead of relying on `close`. A child spawned on
    /// another thread briefly shares this process's descriptor table between
    /// fork and exec; closing our descriptor would leave the flock held by
    /// that transient copy. `LOCK_UN` acts on the open file description, so
    /// the lock is released immediately regardless of such copies.
    fn drop(&mut self) {
        for lock in &self._locks {
            let _ = FileExt::unlock(lock);
        }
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

/// Public startup facade. Platform-specific service-manager behavior lives in
/// `nova-platform::startup`; this type preserves the established API shape and
/// Windows task identity while adding Linux user-level startup support.
#[derive(Debug, Clone)]
pub struct ServiceManager {
    task_name: String,
    headless_executable: PathBuf,
    config_path: PathBuf,
    startup: StartupManager,
}

impl ServiceManager {
    pub fn new(config: &AgentConfig) -> Result<Self, String> {
        let current =
            std::env::current_exe().map_err(|e| format!("cannot resolve agent executable: {e}"))?;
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
        let task_name = format!("NOVA Agent {hash:016x}");
        let startup = StartupManager::new(StartupDescriptor {
            id: task_name.clone(),
            label: "NOVA Agent".to_string(),
            executable: headless_executable.clone(),
            config_path: config_path.clone(),
        });
        Ok(Self {
            task_name,
            headless_executable,
            config_path,
            startup,
        })
    }

    pub fn status(&self) -> ServiceStatus {
        let startup_status = self.startup.status();
        let message = startup_status.message.map(|message| {
            if startup_status.mechanism == StartupMechanism::WindowsTaskScheduler {
                message
            } else {
                format!("{}: {message}", startup_status.mechanism)
            }
        });
        ServiceStatus {
            installed: startup_status.installed,
            running: startup_status.running,
            startup_enabled: startup_status.enabled,
            task_name: self.task_name.clone(),
            headless_executable: self.headless_executable.to_string_lossy().to_string(),
            config_path: self.config_path.to_string_lossy().to_string(),
            message,
        }
    }

    /// Install user-level automatic startup. Repeating this operation is safe
    /// and preserves the existing Windows Task Scheduler identity/commands.
    pub fn install(&self) -> Result<ServiceStatus, String> {
        self.startup.register().map(|_| self.status())
    }

    pub fn uninstall(&self) -> Result<ServiceStatus, String> {
        self.startup.unregister().map(|_| self.status())
    }

    pub fn enable(&self) -> Result<ServiceStatus, String> {
        self.startup.enable().map(|_| self.status())
    }

    pub fn disable(&self) -> Result<ServiceStatus, String> {
        self.startup.disable().map(|_| self.status())
    }

    /// Spawn a detached headless agent and return its handle for bounded startup
    /// liveness checks. Dropping the handle does not stop the child.
    pub fn start_process(&self) -> Result<Child, String> {
        if !self.headless_executable.is_file() {
            return Err(format!(
                "headless executable not found: {}",
                self.headless_executable.display()
            ));
        }
        spawn_detached(&self.headless_executable, &self.config_path)
    }

    /// Start a detached headless agent immediately using the same config.
    pub fn start(&self) -> Result<ServiceStatus, String> {
        let _child = self.start_process()?;
        Ok(self.status())
    }
}

impl ChildSpawner for ServiceManager {
    fn spawn(&self) -> Result<Box<dyn RestartProcess>, RestartError> {
        let child = self.start_process().map_err(RestartError::Spawn)?;
        Ok(Box::new(child))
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

#[cfg(test)]
mod tests {
    use super::fnv1a64;

    #[test]
    fn task_identity_hash_is_stable() {
        let identity = b"127.0.0.1|8787|C:/Users/Ada/.nova/tasks";
        assert_eq!(fnv1a64(identity), 0x96195b5fd5bc3ba5);
    }
}
