use crate::errors::AutomationError;
use rusqlite::{params, Connection};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;

const SCHEMA_VERSION: &str = "1";

/// Small key/value SQLite store for persisted automation settings.
pub struct AutomationStore {
    conn: Mutex<Connection>,
}

impl AutomationStore {
    pub fn open(path: &Path) -> Result<Self, AutomationError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS automation_settings (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS automation_meta (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );",
        )?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.set_meta("schema_version", SCHEMA_VERSION)?;
        Ok(store)
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, AutomationError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AutomationError::LockPoisoned)?;
        let mut stmt = conn.prepare("SELECT value FROM automation_settings WHERE key = ?1")?;
        let mut rows = stmt.query(params![key])?;
        if let Some(row) = rows.next()? {
            let raw: String = row.get(0)?;
            let value = serde_json::from_str(&raw)?;
            Ok(Some(value))
        } else {
            Ok(None)
        }
    }

    pub fn set<T: Serialize>(&self, key: &str, value: &T) -> Result<(), AutomationError> {
        let raw = serde_json::to_string(value)?;
        let conn = self
            .conn
            .lock()
            .map_err(|_| AutomationError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO automation_settings(key, value) VALUES(?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, raw],
        )?;
        Ok(())
    }

    pub fn schema_version(&self) -> Result<String, AutomationError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AutomationError::LockPoisoned)?;
        let mut stmt =
            conn.prepare("SELECT value FROM automation_meta WHERE key = 'schema_version'")?;
        let mut rows = stmt.query([])?;
        if let Some(row) = rows.next()? {
            Ok(row.get(0)?)
        } else {
            Ok(SCHEMA_VERSION.to_string())
        }
    }

    fn set_meta(&self, key: &str, value: &str) -> Result<(), AutomationError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AutomationError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO automation_meta(key, value) VALUES(?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}
