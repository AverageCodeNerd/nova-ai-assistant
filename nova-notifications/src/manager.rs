use crate::errors::NotificationError;
use crate::store::NotificationStore;
use crate::types::{
    severity_for, should_notify, title_for, Notification, NotificationSeverity, NotificationStatus,
};
use chrono::Utc;
use serde_json::Value;
use std::path::Path;
use uuid::Uuid;

pub struct NotificationManager {
    store: NotificationStore,
}

impl NotificationManager {
    pub fn new(path: &Path, retention: usize) -> Result<Self, NotificationError> {
        Ok(Self {
            store: NotificationStore::open(path, retention)?,
        })
    }

    pub fn list(&self, limit: i64) -> Result<Vec<Notification>, NotificationError> {
        self.store.list(limit)
    }

    pub fn status(&self) -> Result<NotificationStatus, NotificationError> {
        let (total, unread) = self.store.status()?;
        Ok(NotificationStatus { total, unread })
    }

    pub fn record(
        &self,
        title: impl Into<String>,
        message: impl Into<String>,
        severity: NotificationSeverity,
        source_kind: impl Into<String>,
    ) -> Result<Notification, NotificationError> {
        let notification = Notification {
            id: Uuid::new_v4().to_string(),
            title: title.into(),
            message: message.into(),
            severity,
            source_kind: source_kind.into(),
            read: false,
            created_at: Utc::now(),
        };
        self.store.insert(&notification)?;
        Ok(notification)
    }

    /// Records a meaningful agent event. Returns None for routine events or
    /// when notifications are disabled by the caller.
    pub fn record_event(
        &self,
        kind: &str,
        message: &str,
    ) -> Result<Option<Notification>, NotificationError> {
        if !should_notify(kind) {
            return Ok(None);
        }
        let text = extract_message(message).unwrap_or_else(|| message.to_string());
        if text.trim().is_empty() {
            return Ok(None);
        }
        self.record(
            title_for(kind),
            text,
            severity_for(kind),
            kind,
        )
        .map(Some)
    }

    pub fn mark_read(&self, id: &str) -> Result<(), NotificationError> {
        self.store.set_read(id, true)?;
        Ok(())
    }

    pub fn mark_all_read(&self) -> Result<usize, NotificationError> {
        self.store.mark_all_read()
    }

    pub fn dismiss(&self, id: &str) -> Result<bool, NotificationError> {
        self.store.dismiss(id)
    }

    pub fn clear(&self) -> Result<usize, NotificationError> {
        self.store.clear()
    }
}

fn extract_message(raw: &str) -> Option<String> {
    let value: Value = serde_json::from_str(raw).ok()?;
    if let Some(message) = value.get("message").and_then(Value::as_str) {
        return Some(message.to_string());
    }
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        return Some(error.to_string());
    }
    value.as_str().map(|value| value.to_string())
}
