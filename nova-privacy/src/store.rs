use crate::errors::PrivacyError;
use crate::types::ALL_CATEGORIES;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

pub struct PrivacyStore {
    conn: Mutex<Connection>,
}

impl PrivacyStore {
    pub fn open(path: &Path) -> Result<Self, PrivacyError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS consents (
                 category TEXT PRIMARY KEY,
                 enabled INTEGER NOT NULL,
                 updated_at TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS privacy_state (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn enabled(&self, category: &str) -> Result<bool, PrivacyError> {
        let conn = self.conn.lock().map_err(|_| PrivacyError::LockPoisoned)?;
        let value: Option<i64> = conn
            .query_row(
                "SELECT enabled FROM consents WHERE category=?1",
                params![category],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value.unwrap_or(0) != 0)
    }

    pub fn setup_complete(&self) -> Result<bool, PrivacyError> {
        let conn = self.conn.lock().map_err(|_| PrivacyError::LockPoisoned)?;
        let value: Option<String> = conn
            .query_row(
                "SELECT value FROM privacy_state WHERE key='setup_complete'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value.as_deref() == Some("true"))
    }

    pub fn set(&self, category: &str, enabled: bool) -> Result<(), PrivacyError> {
        let conn = self.conn.lock().map_err(|_| PrivacyError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO consents(category, enabled, updated_at) VALUES(?1, ?2, ?3)
             ON CONFLICT(category) DO UPDATE SET enabled=excluded.enabled, updated_at=excluded.updated_at",
            params![category, i64::from(enabled), Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn complete_setup(
        &self,
        choices: &HashMap<String, bool>,
    ) -> Result<(), PrivacyError> {
        let mut conn = self.conn.lock().map_err(|_| PrivacyError::LockPoisoned)?;
        let tx = conn.transaction()?;
        let updated_at = Utc::now().to_rfc3339();
        for category in ALL_CATEGORIES {
            let enabled = choices.get(category).copied().unwrap_or(false);
            tx.execute(
                "INSERT INTO consents(category, enabled, updated_at) VALUES(?1, ?2, ?3)
                 ON CONFLICT(category) DO UPDATE SET enabled=excluded.enabled, updated_at=excluded.updated_at",
                params![category, i64::from(enabled), updated_at],
            )?;
        }
        tx.execute(
            "INSERT INTO privacy_state(key, value) VALUES('setup_complete', 'true')
             ON CONFLICT(key) DO UPDATE SET value='true'",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn withdraw_all(&self) -> Result<(), PrivacyError> {
        let mut conn = self.conn.lock().map_err(|_| PrivacyError::LockPoisoned)?;
        let tx = conn.transaction()?;
        let updated_at = Utc::now().to_rfc3339();
        for category in ALL_CATEGORIES {
            tx.execute(
                "UPDATE consents SET enabled=0, updated_at=?2 WHERE category=?1",
                params![category, updated_at],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}
