use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;

/// A live event emitted by the agent over the WebSocket.
#[derive(Debug, Clone, Serialize)]
pub struct AgentEvent {
    pub kind: String,
    pub message: String,
    pub timestamp: u64,
}

impl AgentEvent {
    pub fn new(kind: impl Into<String>, message: impl Into<String>) -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            kind: kind.into(),
            message: message.into(),
            timestamp,
        }
    }
}

/// Broadcast channel used to fan out events to connected WebSocket clients.
pub type EventSender = broadcast::Sender<AgentEvent>;

pub fn create_channel(capacity: usize) -> (EventSender, broadcast::Receiver<AgentEvent>) {
    broadcast::channel(capacity)
}
