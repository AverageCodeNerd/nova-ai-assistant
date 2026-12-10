use crate::errors::ImprovementError;
use crate::types::{ImprovementProposal, ImprovementStatus, Metric, ProposalStatus};
use chrono::Utc;
use nova_platform::fs::{prepare_private_database, secure_sqlite_sidecars};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::Mutex;

pub struct ImprovementStore {
    conn: Mutex<Connection>,
}

impl ImprovementStore {
    pub fn open(path: &Path) -> Result<Self, ImprovementError> {
        prepare_private_database(path)?;
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS proposals (
                 id TEXT PRIMARY KEY,
                 status TEXT NOT NULL,
                 created_at TEXT NOT NULL,
                 proposal_json TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_proposals_created
                 ON proposals(created_at DESC);
             CREATE TABLE IF NOT EXISTS metrics (
                 name TEXT PRIMARY KEY,
                 value INTEGER NOT NULL,
                 updated_at TEXT NOT NULL
             );",
        )?;
        secure_sqlite_sidecars(path)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn insert_proposal(&self, proposal: &ImprovementProposal) -> Result<(), ImprovementError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| ImprovementError::LockPoisoned)?;
        let json = serde_json::to_string(proposal)?;
        conn.execute(
            "INSERT OR REPLACE INTO proposals(id, status, created_at, proposal_json)
             VALUES(?1, ?2, ?3, ?4)",
            params![
                proposal.id,
                proposal.status.as_str(),
                proposal.created_at.to_rfc3339(),
                json
            ],
        )?;
        Ok(())
    }

    pub fn update_proposal(&self, proposal: &ImprovementProposal) -> Result<(), ImprovementError> {
        self.insert_proposal(proposal)
    }

    pub fn get_proposal(&self, id: &str) -> Result<Option<ImprovementProposal>, ImprovementError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| ImprovementError::LockPoisoned)?;
        let json: Option<String> = conn
            .query_row(
                "SELECT proposal_json FROM proposals WHERE id=?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        json.map(|value| serde_json::from_str(&value))
            .transpose()
            .map_err(ImprovementError::from)
    }

    pub fn list_proposals(&self, limit: i64) -> Result<Vec<ImprovementProposal>, ImprovementError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| ImprovementError::LockPoisoned)?;
        let limit = limit.clamp(1, 500);
        let mut stmt =
            conn.prepare("SELECT proposal_json FROM proposals ORDER BY created_at DESC LIMIT ?1")?;
        let rows = stmt.query_map(params![limit], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str::<ImprovementProposal>(&row?)?);
        }
        Ok(out)
    }

    pub fn status(&self) -> Result<ImprovementStatus, ImprovementError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| ImprovementError::LockPoisoned)?;
        let count = |status: ProposalStatus| -> Result<usize, ImprovementError> {
            let value: i64 = conn.query_row(
                "SELECT COUNT(*) FROM proposals WHERE status=?1",
                params![status.as_str()],
                |row| row.get(0),
            )?;
            Ok(value.max(0) as usize)
        };
        let total: i64 = conn.query_row("SELECT COUNT(*) FROM proposals", [], |row| row.get(0))?;
        Ok(ImprovementStatus {
            total: total.max(0) as usize,
            proposed: count(ProposalStatus::Proposed)?,
            approved: count(ProposalStatus::Approved)?,
            applied: count(ProposalStatus::Applied)?,
        })
    }

    pub fn record_metric(&self, metric: &Metric) -> Result<(), ImprovementError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| ImprovementError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO metrics(name, value, updated_at) VALUES(?1, ?2, ?3)
             ON CONFLICT(name) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
            params![metric.name, metric.value, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn list_metrics(&self) -> Result<Vec<Metric>, ImprovementError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| ImprovementError::LockPoisoned)?;
        let mut stmt = conn.prepare("SELECT name, value FROM metrics ORDER BY name")?;
        let rows = stmt.query_map([], |row| {
            Ok(Metric {
                name: row.get(0)?,
                value: row.get(1)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn metric(&self, name: &str) -> Result<Option<i64>, ImprovementError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| ImprovementError::LockPoisoned)?;
        let value: Option<i64> = conn
            .query_row(
                "SELECT value FROM metrics WHERE name=?1",
                params![name],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value)
    }
}
