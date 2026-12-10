use crate::errors::IntelligenceError;
use crate::types::{DecisionCounts, DelegationCounts};
use rusqlite::{params, Connection, OptionalExtension};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy)]
enum Table {
    Decisions,
    Routes,
    Contexts,
    Verifications,
    Delegations,
    Experiences,
}

impl Table {
    fn as_str(self) -> &'static str {
        match self {
            Self::Decisions => "decisions",
            Self::Routes => "routes",
            Self::Contexts => "contexts",
            Self::Verifications => "verifications",
            Self::Delegations => "delegations",
            Self::Experiences => "experiences",
        }
    }
}

pub struct IntelligenceStore {
    conn: Mutex<Connection>,
}

impl IntelligenceStore {
    pub fn open(path: &Path) -> Result<Self, IntelligenceError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS decisions (
                 id TEXT PRIMARY KEY,
                 status TEXT NOT NULL,
                 created_at TEXT NOT NULL,
                 data TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_decisions_status_created
                 ON decisions(status, created_at DESC);
             CREATE TABLE IF NOT EXISTS routes (
                 id TEXT PRIMARY KEY,
                 created_at TEXT NOT NULL,
                 data TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS contexts (
                 id TEXT PRIMARY KEY,
                 created_at TEXT NOT NULL,
                 data TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS verifications (
                 id TEXT PRIMARY KEY,
                 task_id TEXT,
                 stage TEXT NOT NULL,
                 created_at TEXT NOT NULL,
                 data TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_verifications_task
                 ON verifications(task_id, created_at DESC);
             CREATE TABLE IF NOT EXISTS delegations (
                 id TEXT PRIMARY KEY,
                 status TEXT NOT NULL,
                 created_at TEXT NOT NULL,
                 data TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS experiences (
                 id TEXT PRIMARY KEY,
                 subject TEXT NOT NULL,
                 kind TEXT NOT NULL,
                 created_at TEXT NOT NULL,
                 updated_at TEXT NOT NULL,
                 occurrences INTEGER NOT NULL,
                 data TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS settings (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn put<T: Serialize>(
        &self,
        table: Table,
        id: &str,
        status: Option<&str>,
        task_id: Option<&str>,
        stage: Option<&str>,
        created_at: &str,
        updated_at: Option<&str>,
        occurrences: i64,
        value: &T,
    ) -> Result<(), IntelligenceError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| IntelligenceError::LockPoisoned)?;
        let json = serde_json::to_string(value)?;
        match table {
            Table::Decisions => {
                conn.execute(
                    "INSERT OR REPLACE INTO decisions(id,status,created_at,data) VALUES(?1,?2,?3,?4)",
                    params![id, status.unwrap_or("open"), created_at, json],
                )?;
            }
            Table::Routes | Table::Contexts => {
                conn.execute(
                    "INSERT OR REPLACE INTO <table>(id,created_at,data) VALUES(?1,?2,?3)"
                        .replace("<table>", table.as_str())
                        .as_str(),
                    params![id, created_at, json],
                )?;
            }
            Table::Verifications => {
                conn.execute(
                    "INSERT OR REPLACE INTO verifications(id,task_id,stage,created_at,data)
                     VALUES(?1,?2,?3,?4,?5)",
                    params![id, task_id, stage.unwrap_or("after"), created_at, json],
                )?;
            }
            Table::Delegations => {
                conn.execute(
                    "INSERT OR REPLACE INTO delegations(id,status,created_at,data) VALUES(?1,?2,?3,?4)",
                    params![id, status.unwrap_or("queued"), created_at, json],
                )?;
            }
            Table::Experiences => {
                conn.execute(
                    "INSERT OR REPLACE INTO experiences(id,subject,kind,created_at,updated_at,occurrences,data)
                     VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![
                        id,
                        "",
                        status.unwrap_or("successful_approach"),
                        created_at,
                        updated_at.unwrap_or(created_at),
                        occurrences,
                        json
                    ],
                )?;
            }
        }
        Ok(())
    }

    fn get<T: DeserializeOwned>(
        &self,
        table: Table,
        id: &str,
    ) -> Result<Option<T>, IntelligenceError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| IntelligenceError::LockPoisoned)?;
        let query = format!("SELECT data FROM {} WHERE id=?1", table.as_str());
        let json: Option<String> = conn
            .query_row(&query, params![id], |row| row.get(0))
            .optional()?;
        json.map(|value| serde_json::from_str(&value))
            .transpose()
            .map_err(IntelligenceError::from)
    }

    fn list<T: DeserializeOwned>(
        &self,
        table: Table,
        limit: i64,
    ) -> Result<Vec<T>, IntelligenceError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| IntelligenceError::LockPoisoned)?;
        let limit = limit.clamp(1, 500);
        let query = format!(
            "SELECT data FROM {} ORDER BY created_at DESC LIMIT ?1",
            table.as_str()
        );
        let mut statement = conn.prepare(&query)?;
        let rows = statement.query_map(params![limit], |row| row.get::<_, String>(0))?;
        let mut output = Vec::new();
        for row in rows {
            output.push(serde_json::from_str::<T>(&row?)?);
        }
        Ok(output)
    }

    pub fn save_decision<T: Serialize>(
        &self,
        id: &str,
        status: &str,
        created_at: &str,
        value: &T,
    ) -> Result<(), IntelligenceError> {
        self.put(
            Table::Decisions,
            id,
            Some(status),
            None,
            None,
            created_at,
            None,
            0,
            value,
        )
    }

    pub fn decision<T: DeserializeOwned>(&self, id: &str) -> Result<Option<T>, IntelligenceError> {
        self.get(Table::Decisions, id)
    }

    pub fn decisions<T: DeserializeOwned>(&self, limit: i64) -> Result<Vec<T>, IntelligenceError> {
        self.list(Table::Decisions, limit)
    }

    pub fn decision_counts(&self) -> Result<DecisionCounts, IntelligenceError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| IntelligenceError::LockPoisoned)?;
        let count = |status: &str| -> Result<usize, IntelligenceError> {
            let value: i64 = conn.query_row(
                "SELECT COUNT(*) FROM decisions WHERE status=?1",
                params![status],
                |row| row.get(0),
            )?;
            Ok(value.max(0) as usize)
        };
        Ok(DecisionCounts {
            total: count("open")? + count("resolved")? + count("cancelled")?,
            outstanding: count("open")?,
            needs_user_choice: {
                let value: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM decisions d WHERE d.status='open' AND d.data LIKE '%needs_user_choice%'",
                    [],
                    |row| row.get(0),
                )?;
                value.max(0) as usize
            },
            needs_information: {
                let value: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM decisions d WHERE d.status='open' AND d.data LIKE '%needs_information%'",
                    [],
                    |row| row.get(0),
                )?;
                value.max(0) as usize
            },
            blocked: {
                let value: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM decisions d WHERE d.status='open' AND d.data LIKE '%blocked%'",
                    [],
                    |row| row.get(0),
                )?;
                value.max(0) as usize
            },
        })
    }

    pub fn save_route<T: Serialize>(
        &self,
        id: &str,
        created_at: &str,
        value: &T,
    ) -> Result<(), IntelligenceError> {
        self.put(
            Table::Routes,
            id,
            None,
            None,
            None,
            created_at,
            None,
            0,
            value,
        )
    }

    pub fn routes<T: DeserializeOwned>(&self, limit: i64) -> Result<Vec<T>, IntelligenceError> {
        self.list(Table::Routes, limit)
    }

    pub fn save_context<T: Serialize>(
        &self,
        id: &str,
        created_at: &str,
        value: &T,
    ) -> Result<(), IntelligenceError> {
        self.put(
            Table::Contexts,
            id,
            None,
            None,
            None,
            created_at,
            None,
            0,
            value,
        )
    }

    pub fn contexts<T: DeserializeOwned>(&self, limit: i64) -> Result<Vec<T>, IntelligenceError> {
        self.list(Table::Contexts, limit)
    }

    pub fn save_verification<T: Serialize>(
        &self,
        id: &str,
        task_id: Option<&str>,
        stage: &str,
        created_at: &str,
        value: &T,
    ) -> Result<(), IntelligenceError> {
        self.put(
            Table::Verifications,
            id,
            None,
            task_id,
            Some(stage),
            created_at,
            None,
            0,
            value,
        )
    }

    pub fn verifications<T: DeserializeOwned>(
        &self,
        limit: i64,
    ) -> Result<Vec<T>, IntelligenceError> {
        self.list(Table::Verifications, limit)
    }

    pub fn verifications_for_task<T: DeserializeOwned>(
        &self,
        task_id: &str,
        limit: i64,
    ) -> Result<Vec<T>, IntelligenceError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| IntelligenceError::LockPoisoned)?;
        let limit = limit.clamp(1, 200);
        let mut statement = conn.prepare(
            "SELECT data FROM verifications WHERE task_id=?1 ORDER BY created_at DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![task_id, limit], |row| row.get::<_, String>(0))?;
        let mut output = Vec::new();
        for row in rows {
            output.push(serde_json::from_str::<T>(&row?)?);
        }
        Ok(output)
    }

    pub fn save_delegation<T: Serialize>(
        &self,
        id: &str,
        status: &str,
        created_at: &str,
        value: &T,
    ) -> Result<(), IntelligenceError> {
        self.put(
            Table::Delegations,
            id,
            Some(status),
            None,
            None,
            created_at,
            None,
            0,
            value,
        )
    }

    pub fn delegation<T: DeserializeOwned>(
        &self,
        id: &str,
    ) -> Result<Option<T>, IntelligenceError> {
        self.get(Table::Delegations, id)
    }

    pub fn delegations<T: DeserializeOwned>(
        &self,
        limit: i64,
    ) -> Result<Vec<T>, IntelligenceError> {
        self.list(Table::Delegations, limit)
    }

    pub fn delegation_counts(&self) -> Result<DelegationCounts, IntelligenceError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| IntelligenceError::LockPoisoned)?;
        let count = |status: &str| -> Result<usize, IntelligenceError> {
            let value: i64 = conn.query_row(
                "SELECT COUNT(*) FROM delegations WHERE status=?1",
                params![status],
                |row| row.get(0),
            )?;
            Ok(value.max(0) as usize)
        };
        Ok(DelegationCounts {
            total: count("queued")?
                + count("running")?
                + count("completed")?
                + count("failed")?
                + count("cancelled")?,
            active: count("queued")? + count("running")?,
            completed: count("completed")?,
            failed: count("failed")? + count("cancelled")?,
        })
    }

    pub fn save_experience<T: Serialize>(
        &self,
        id: &str,
        _subject: &str,
        kind: &str,
        created_at: &str,
        updated_at: &str,
        occurrences: i64,
        value: &T,
    ) -> Result<(), IntelligenceError> {
        self.put(
            Table::Experiences,
            id,
            Some(kind),
            None,
            None,
            created_at,
            Some(updated_at),
            occurrences,
            value,
        )
    }

    pub fn experiences<T: DeserializeOwned>(
        &self,
        limit: i64,
    ) -> Result<Vec<T>, IntelligenceError> {
        self.list(Table::Experiences, limit)
    }

    pub fn set_setting<T: Serialize>(&self, key: &str, value: &T) -> Result<(), IntelligenceError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| IntelligenceError::LockPoisoned)?;
        let json = serde_json::to_string(value)?;
        conn.execute(
            "INSERT OR REPLACE INTO settings(key,value) VALUES(?1,?2)",
            params![key, json],
        )?;
        Ok(())
    }

    pub fn setting<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, IntelligenceError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| IntelligenceError::LockPoisoned)?;
        let value: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key=?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        value
            .map(|json| serde_json::from_str(&json))
            .transpose()
            .map_err(IntelligenceError::from)
    }
}
