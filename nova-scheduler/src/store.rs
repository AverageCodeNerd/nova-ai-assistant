use crate::errors::SchedulerError;
use crate::types::{RunStatus, Schedule, ScheduleRun};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::Mutex;

fn parse_datetime(raw: Option<String>) -> Result<Option<DateTime<Utc>>, SchedulerError> {
    match raw {
        Some(value) => Ok(Some(
            DateTime::parse_from_rfc3339(&value)
                .map_err(|e| SchedulerError::Invalid(format!("invalid timestamp: {e}")))?
                .with_timezone(&Utc),
        )),
        None => Ok(None),
    }
}

fn datetime_string(value: Option<DateTime<Utc>>) -> Option<String> {
    value.map(|v| v.to_rfc3339())
}

/// SQLite persistence for schedules and their run history.
pub struct SchedulerStore {
    conn: Mutex<Connection>,
}

impl SchedulerStore {
    pub fn open(path: &Path) -> Result<Self, SchedulerError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS schedules (
                 id TEXT PRIMARY KEY,
                 name TEXT NOT NULL,
                 enabled INTEGER NOT NULL,
                 next_run_at TEXT,
                 schedule_json TEXT NOT NULL,
                 claim_owner TEXT,
                 claim_expires_at TEXT
             );
             CREATE TABLE IF NOT EXISTS runs (
                 id TEXT PRIMARY KEY,
                 schedule_id TEXT NOT NULL REFERENCES schedules(id) ON DELETE CASCADE,
                 scheduled_for TEXT NOT NULL,
                 status TEXT NOT NULL,
                 run_json TEXT NOT NULL,
                 UNIQUE(schedule_id, scheduled_for)
             );
             CREATE INDEX IF NOT EXISTS idx_schedules_due
                 ON schedules(enabled, next_run_at);
             CREATE INDEX IF NOT EXISTS idx_runs_schedule
                 ON runs(schedule_id, scheduled_for DESC);",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn insert_schedule(&self, schedule: &Schedule) -> Result<(), SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        let json = serde_json::to_string(schedule)?;
        let enabled = i64::from(schedule.enabled);
        let next_run_at = datetime_string(schedule.next_run_at);
        let claim_owner = schedule.claim_owner.clone();
        let claim_expires_at = datetime_string(schedule.claim_expires_at);
        conn.execute(
            "INSERT INTO schedules(id, name, enabled, next_run_at, schedule_json,
                                   claim_owner, claim_expires_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                schedule.id,
                schedule.name,
                enabled,
                next_run_at,
                json,
                claim_owner,
                claim_expires_at
            ],
        )?;
        Ok(())
    }

    pub fn update_schedule(&self, schedule: &Schedule) -> Result<(), SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        let json = serde_json::to_string(schedule)?;
        let enabled = i64::from(schedule.enabled);
        let next_run_at = datetime_string(schedule.next_run_at);
        let claim_owner = schedule.claim_owner.clone();
        let claim_expires_at = datetime_string(schedule.claim_expires_at);
        conn.execute(
            "UPDATE schedules SET name=?2, enabled=?3, next_run_at=?4,
                                  schedule_json=?5, claim_owner=?6, claim_expires_at=?7
             WHERE id=?1",
            params![
                schedule.id,
                schedule.name,
                enabled,
                next_run_at,
                json,
                claim_owner,
                claim_expires_at
            ],
        )?;
        Ok(())
    }

    pub fn get_schedule(&self, id: &str) -> Result<Option<Schedule>, SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        let json: Option<String> = conn
            .query_row(
                "SELECT schedule_json FROM schedules WHERE id=?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        json.map(|value| serde_json::from_str(&value))
            .transpose()
            .map_err(SchedulerError::from)
    }

    pub fn list_schedules(&self) -> Result<Vec<Schedule>, SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        let mut stmt = conn.prepare("SELECT schedule_json FROM schedules ORDER BY id ASC")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str::<Schedule>(&row?)?);
        }
        Ok(out)
    }

    pub fn delete_schedule(&self, id: &str) -> Result<bool, SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        Ok(conn.execute("DELETE FROM schedules WHERE id=?1", params![id])? > 0)
    }

    pub fn list_due_schedules(
        &self,
        now: DateTime<Utc>,
        owner: &str,
    ) -> Result<Vec<Schedule>, SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        let now = now.to_rfc3339();
        let mut stmt = conn.prepare(
            "SELECT schedule_json FROM schedules
             WHERE enabled=1 AND next_run_at IS NOT NULL AND next_run_at <= ?1
               AND (claim_owner IS NULL OR claim_owner=?2
                    OR claim_expires_at IS NULL OR claim_expires_at <= ?1)
             ORDER BY next_run_at ASC LIMIT 100",
        )?;
        let rows = stmt.query_map(params![now, owner], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str::<Schedule>(&row?)?);
        }
        Ok(out)
    }

    /// Atomically claim a schedule for one owner. Expired claims may be stolen.
    pub fn claim_schedule(
        &self,
        id: &str,
        owner: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<bool, SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        let now = Utc::now().to_rfc3339();
        let expires_at = expires_at.to_rfc3339();
        let changed = conn.execute(
            "UPDATE schedules SET claim_owner=?2, claim_expires_at=?3
             WHERE id=?1 AND (claim_owner IS NULL OR claim_owner=?2
                              OR claim_expires_at IS NULL OR claim_expires_at <= ?4)",
            params![id, owner, expires_at, now],
        )?;
        Ok(changed > 0)
    }

    pub fn release_claim(&self, id: &str, owner: &str) -> Result<(), SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        conn.execute(
            "UPDATE schedules SET claim_owner=NULL, claim_expires_at=NULL
             WHERE id=?1 AND claim_owner=?2",
            params![id, owner],
        )?;
        Ok(())
    }

    pub fn clear_expired_claims(&self, now: DateTime<Utc>) -> Result<(), SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        let now = now.to_rfc3339();
        conn.execute(
            "UPDATE schedules SET claim_owner=NULL, claim_expires_at=NULL
             WHERE claim_expires_at IS NOT NULL AND claim_expires_at <= ?1",
            params![now],
        )?;
        Ok(())
    }

    pub fn release_claims_for_owner(&self, owner: &str) -> Result<(), SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        conn.execute(
            "UPDATE schedules SET claim_owner=NULL, claim_expires_at=NULL
             WHERE claim_owner=?1",
            params![owner],
        )?;
        Ok(())
    }

    /// Returns false when an identical schedule/run pair already exists.
    pub fn insert_run(&self, run: &ScheduleRun) -> Result<bool, SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        let json = serde_json::to_string(run)?;
        let scheduled_for = run.scheduled_for.to_rfc3339();
        let changed = conn.execute(
            "INSERT OR IGNORE INTO runs(id, schedule_id, scheduled_for, status, run_json)
             VALUES(?1, ?2, ?3, ?4, ?5)",
            params![
                run.id,
                run.schedule_id,
                scheduled_for,
                run.status.as_str(),
                json
            ],
        )?;
        Ok(changed > 0)
    }

    pub fn update_run(&self, run: &ScheduleRun) -> Result<(), SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        let json = serde_json::to_string(run)?;
        conn.execute(
            "UPDATE runs SET status=?2, run_json=?3 WHERE id=?1",
            params![run.id, run.status.as_str(), json],
        )?;
        Ok(())
    }

    pub fn get_run(&self, id: &str) -> Result<Option<ScheduleRun>, SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        let json: Option<String> = conn
            .query_row("SELECT run_json FROM runs WHERE id=?1", params![id], |row| {
                row.get(0)
            })
            .optional()?;
        json.map(|value| serde_json::from_str(&value))
            .transpose()
            .map_err(SchedulerError::from)
    }

    pub fn list_runs(
        &self,
        schedule_id: Option<&str>,
        limit: i64,
    ) -> Result<Vec<ScheduleRun>, SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        let limit = limit.clamp(1, 500);
        let mut out = Vec::new();
        if let Some(id) = schedule_id {
            let mut stmt = conn.prepare(
                "SELECT run_json FROM runs WHERE schedule_id=?1
                 ORDER BY scheduled_for DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![id, limit], |row| row.get::<_, String>(0))?;
            for row in rows {
                out.push(serde_json::from_str::<ScheduleRun>(&row?)?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT run_json FROM runs ORDER BY scheduled_for DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit], |row| row.get::<_, String>(0))?;
            for row in rows {
                out.push(serde_json::from_str::<ScheduleRun>(&row?)?);
            }
        }
        Ok(out)
    }

    pub fn list_runs_by_status(
        &self,
        status: RunStatus,
    ) -> Result<Vec<ScheduleRun>, SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        let mut stmt =
            conn.prepare("SELECT run_json FROM runs WHERE status=?1 ORDER BY scheduled_for ASC")?;
        let rows = stmt.query_map(params![status.as_str()], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str::<ScheduleRun>(&row?)?);
        }
        Ok(out)
    }

    pub fn next_run_at(&self) -> Result<Option<DateTime<Utc>>, SchedulerError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT next_run_at FROM schedules
                 WHERE enabled=1 AND next_run_at IS NOT NULL
                 ORDER BY next_run_at ASC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        parse_datetime(raw)
    }
}
