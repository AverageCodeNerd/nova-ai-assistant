use crate::errors::NotificationError;
use crate::types::Notification;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::Mutex;

pub struct NotificationStore {
    conn: Mutex<Connection>,
}

impl NotificationStore {
    pub fn open(path: &Path, retention: usize) -> Result<Self, NotificationError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS notifications (
                 id TEXT PRIMARY KEY,
                 severity TEXT NOT NULL,
                 source_kind TEXT NOT NULL,
                 read INTEGER NOT NULL DEFAULT 0,
                 created_at TEXT NOT NULL,
                 notification_json TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_notifications_created
                 ON notifications(created_at DESC);",
        )?;
        let max = retention.max(1);
        let count: i64 =
            conn.query_row("SELECT COUNT(*) FROM notifications", [], |row| row.get(0))?;
        if count > max as i64 {
            conn.execute(
                "DELETE FROM notifications WHERE id IN (
                     SELECT id FROM notifications ORDER BY created_at DESC LIMIT -1 OFFSET ?1
                 )",
                params![max],
            )?;
        }
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn insert(&self, notification: &Notification) -> Result<(), NotificationError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| NotificationError::LockPoisoned)?;
        let json = serde_json::to_string(notification)?;
        conn.execute(
            "INSERT OR REPLACE INTO notifications(id, severity, source_kind, read, created_at, notification_json)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                notification.id,
                notification.severity.as_str(),
                notification.source_kind,
                i64::from(notification.read),
                notification.created_at.to_rfc3339(),
                json
            ],
        )?;
        Ok(())
    }

    pub fn list(&self, limit: i64) -> Result<Vec<Notification>, NotificationError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| NotificationError::LockPoisoned)?;
        let limit = limit.clamp(1, 500);
        let mut stmt = conn.prepare(
            "SELECT notification_json FROM notifications ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str::<Notification>(&row?)?);
        }
        Ok(out)
    }

    pub fn status(&self) -> Result<(usize, usize), NotificationError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| NotificationError::LockPoisoned)?;
        let total: i64 =
            conn.query_row("SELECT COUNT(*) FROM notifications", [], |row| row.get(0))?;
        let unread: i64 = conn.query_row(
            "SELECT COUNT(*) FROM notifications WHERE read=0",
            [],
            |row| row.get(0),
        )?;
        Ok((total.max(0) as usize, unread.max(0) as usize))
    }

    pub fn set_read(&self, id: &str, read: bool) -> Result<bool, NotificationError> {
        let mut notification = self
            .get(id)?
            .ok_or_else(|| NotificationError::NotFound(id.to_string()))?;
        notification.read = read;
        self.insert(&notification)?;
        Ok(true)
    }

    pub fn mark_all_read(&self) -> Result<usize, NotificationError> {
        let notifications = self.list(500)?;
        let mut changed = 0;
        for mut notification in notifications {
            if !notification.read {
                notification.read = true;
                self.insert(&notification)?;
                changed += 1;
            }
        }
        Ok(changed)
    }

    pub fn dismiss(&self, id: &str) -> Result<bool, NotificationError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| NotificationError::LockPoisoned)?;
        Ok(conn.execute("DELETE FROM notifications WHERE id=?1", params![id])? > 0)
    }

    pub fn clear(&self) -> Result<usize, NotificationError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| NotificationError::LockPoisoned)?;
        Ok(conn.execute("DELETE FROM notifications", [])?)
    }

    fn get(&self, id: &str) -> Result<Option<Notification>, NotificationError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| NotificationError::LockPoisoned)?;
        let json: Option<String> = conn
            .query_row(
                "SELECT notification_json FROM notifications WHERE id=?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        json.map(|value| serde_json::from_str(&value))
            .transpose()
            .map_err(NotificationError::from)
    }
}
