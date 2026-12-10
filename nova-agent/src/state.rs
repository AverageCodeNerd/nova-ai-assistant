use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Runtime states for the agent. Serialized as SCREAMING_SNAKE_CASE for the API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[allow(dead_code)]
pub enum AgentState {
    Starting,
    Idle,
    Busy,
    Paused,
    Stopping,
    Error,
}

/// Shared, thread-safe agent state container.
pub struct AgentRuntime {
    state: std::sync::RwLock<AgentState>,
    started_at: AtomicU64,
}

impl AgentRuntime {
    pub fn new() -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            state: std::sync::RwLock::new(AgentState::Starting),
            started_at: AtomicU64::new(now),
        }
    }

    pub fn state(&self) -> AgentState {
        *self.state.read().unwrap()
    }

    pub fn set_state(&self, new_state: AgentState) {
        *self.state.write().unwrap() = new_state;
    }

    pub fn uptime_seconds(&self) -> u64 {
        let started = self.started_at.load(Ordering::Relaxed);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(started);
        now.saturating_sub(started)
    }
}

impl Default for AgentRuntime {
    fn default() -> Self {
        Self::new()
    }
}
