use crate::errors::EventError;
use crate::types::{EventRule, EventTrigger};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::Mutex;

#[derive(Debug, Clone)]
pub struct EventRuleState {
    pub rule_id: String,
    pub pending_signature: Option<String>,
    pub pending_since: Option<DateTime<Utc>>,
    pub last_signature: Option<String>,
    pub suppressed_signature: Option<String>,
    pub last_trigger_at: Option<DateTime<Utc>>,
    pub window_start: Option<DateTime<Utc>>,
    pub window_count: u32,
}

impl Default for EventRuleState {
    fn default() -> Self {
        Self {
            rule_id: String::new(),
            pending_signature: None,
            pending_since: None,
            last_signature: None,
            suppressed_signature: None,
            last_trigger_at: None,
            window_start: None,
            window_count: 0,
        }
    }
}

fn parse_datetime(raw: Option<String>) -> Result<Option<DateTime<Utc>>, EventError> {
    match raw {
        Some(value) => Ok(Some(
            DateTime::parse_from_rfc3339(&value)
                .map_err(|e| EventError::Invalid(format!("invalid timestamp: {e}")))?
                .with_timezone(&Utc),
        )),
        None => Ok(None),
    }
}

fn datetime_string(value: Option<DateTime<Utc>>) -> Option<String> {
    value.map(|v| v.to_rfc3339())
}

pub struct EventStore {
    conn: Mutex<Connection>,
}

impl EventStore {
    pub fn open(path: &Path) -> Result<Self, EventError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS event_rules (
                 id TEXT PRIMARY KEY,
                 name TEXT NOT NULL,
                 kind TEXT NOT NULL,
                 enabled INTEGER NOT NULL,
                 rule_json TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS event_triggers (
                 id TEXT PRIMARY KEY,
                 rule_id TEXT NOT NULL REFERENCES event_rules(id) ON DELETE CASCADE,
                 detected_at TEXT NOT NULL,
                 status TEXT NOT NULL,
                 trigger_json TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS event_rule_state (
                 rule_id TEXT PRIMARY KEY REFERENCES event_rules(id) ON DELETE CASCADE,
                 pending_signature TEXT,
                 pending_since TEXT,
                 last_signature TEXT,
                 suppressed_signature TEXT,
                 last_trigger_at TEXT,
                 window_start TEXT,
                 window_count INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS idx_event_triggers_rule
                 ON event_triggers(rule_id, detected_at DESC);",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn insert_rule(&self, rule: &EventRule) -> Result<(), EventError> {
        let conn = self.conn.lock().map_err(|_| EventError::LockPoisoned)?;
        let json = serde_json::to_string(rule)?;
        let enabled = i64::from(rule.enabled);
        conn.execute(
            "INSERT INTO event_rules(id, name, kind, enabled, rule_json)
             VALUES(?1, ?2, ?3, ?4, ?5)",
            params![rule.id, rule.name, rule.kind.as_str(), enabled, json],
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO event_rule_state(rule_id, window_count) VALUES(?1, 0)",
            params![rule.id],
        )?;
        Ok(())
    }

    pub fn update_rule(&self, rule: &EventRule) -> Result<(), EventError> {
        let conn = self.conn.lock().map_err(|_| EventError::LockPoisoned)?;
        let json = serde_json::to_string(rule)?;
        let enabled = i64::from(rule.enabled);
        conn.execute(
            "UPDATE event_rules SET name=?2, kind=?3, enabled=?4, rule_json=?5 WHERE id=?1",
            params![rule.id, rule.name, rule.kind.as_str(), enabled, json],
        )?;
        Ok(())
    }

    pub fn get_rule(&self, id: &str) -> Result<Option<EventRule>, EventError> {
        let conn = self.conn.lock().map_err(|_| EventError::LockPoisoned)?;
        let json: Option<String> = conn
            .query_row(
                "SELECT rule_json FROM event_rules WHERE id=?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        json.map(|value| serde_json::from_str(&value))
            .transpose()
            .map_err(EventError::from)
    }

    pub fn list_rules(&self) -> Result<Vec<EventRule>, EventError> {
        let conn = self.conn.lock().map_err(|_| EventError::LockPoisoned)?;
        let mut stmt = conn.prepare("SELECT rule_json FROM event_rules ORDER BY id ASC")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str::<EventRule>(&row?)?);
        }
        Ok(out)
    }

    pub fn delete_rule(&self, id: &str) -> Result<bool, EventError> {
        let conn = self.conn.lock().map_err(|_| EventError::LockPoisoned)?;
        Ok(conn.execute("DELETE FROM event_rules WHERE id=?1", params![id])? > 0)
    }

    pub fn get_state(&self, rule_id: &str) -> Result<EventRuleState, EventError> {
        let conn = self.conn.lock().map_err(|_| EventError::LockPoisoned)?;
        let row: Option<(
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            i64,
        )> = conn
            .query_row(
                "SELECT pending_signature, pending_since, last_signature,
                        suppressed_signature, last_trigger_at, window_start, window_count
                 FROM event_rule_state WHERE rule_id=?1",
                params![rule_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                },
            )
            .optional()?;
        match row {
            Some((
                pending,
                pending_since,
                last,
                suppressed,
                last_trigger,
                window_start,
                count,
            )) => {
                Ok(EventRuleState {
                    rule_id: rule_id.to_string(),
                    pending_signature: pending,
                    pending_since: parse_datetime(pending_since)?,
                    last_signature: last,
                    suppressed_signature: suppressed,
                    last_trigger_at: parse_datetime(last_trigger)?,
                    window_start: parse_datetime(window_start)?,
                    window_count: count.max(0) as u32,
                })
            }
            None => {
                let mut state = EventRuleState::default();
                state.rule_id = rule_id.to_string();
                Ok(state)
            }
        }
    }

    pub fn set_state(&self, state: &EventRuleState) -> Result<(), EventError> {
        let conn = self.conn.lock().map_err(|_| EventError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO event_rule_state(rule_id, pending_signature, pending_since,
                                          last_signature, suppressed_signature, last_trigger_at,
                                          window_start, window_count)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(rule_id) DO UPDATE SET
                 pending_signature=excluded.pending_signature,
                 pending_since=excluded.pending_since,
                 last_signature=excluded.last_signature,
                 suppressed_signature=excluded.suppressed_signature,
                 last_trigger_at=excluded.last_trigger_at,
                 window_start=excluded.window_start,
                 window_count=excluded.window_count",
            params![
                state.rule_id,
                state.pending_signature,
                datetime_string(state.pending_since),
                state.last_signature,
                state.suppressed_signature,
                datetime_string(state.last_trigger_at),
                datetime_string(state.window_start),
                i64::from(state.window_count)
            ],
        )?;
        Ok(())
    }

    pub fn insert_trigger(&self, trigger: &EventTrigger) -> Result<bool, EventError> {
        let conn = self.conn.lock().map_err(|_| EventError::LockPoisoned)?;
        let json = serde_json::to_string(trigger)?;
        let changed = conn.execute(
            "INSERT OR IGNORE INTO event_triggers(id, rule_id, detected_at, status, trigger_json)
             VALUES(?1, ?2, ?3, ?4, ?5)",
            params![
                trigger.id,
                trigger.rule_id,
                trigger.detected_at.to_rfc3339(),
                trigger.status.as_str(),
                json
            ],
        )?;
        Ok(changed > 0)
    }

    pub fn update_trigger(&self, trigger: &EventTrigger) -> Result<(), EventError> {
        let conn = self.conn.lock().map_err(|_| EventError::LockPoisoned)?;
        let json = serde_json::to_string(trigger)?;
        conn.execute(
            "UPDATE event_triggers SET status=?2, trigger_json=?3 WHERE id=?1",
            params![trigger.id, trigger.status.as_str(), json],
        )?;
        Ok(())
    }

    pub fn list_triggers(
        &self,
        rule_id: Option<&str>,
        limit: i64,
    ) -> Result<Vec<EventTrigger>, EventError> {
        let conn = self.conn.lock().map_err(|_| EventError::LockPoisoned)?;
        let limit = limit.clamp(1, 500);
        let mut out = Vec::new();
        if let Some(id) = rule_id {
            let mut stmt = conn.prepare(
                "SELECT trigger_json FROM event_triggers WHERE rule_id=?1
                 ORDER BY detected_at DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![id, limit], |row| row.get::<_, String>(0))?;
            for row in rows {
                out.push(serde_json::from_str::<EventTrigger>(&row?)?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT trigger_json FROM event_triggers ORDER BY detected_at DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit], |row| row.get::<_, String>(0))?;
            for row in rows {
                out.push(serde_json::from_str::<EventTrigger>(&row?)?);
            }
        }
        Ok(out)
    }

    pub fn has_recent_signature(
        &self,
        rule_id: &str,
        signature: &str,
        since: DateTime<Utc>,
    ) -> Result<bool, EventError> {
        let conn = self.conn.lock().map_err(|_| EventError::LockPoisoned)?;
        let mut stmt = conn.prepare(
            "SELECT 1 FROM event_triggers
             WHERE rule_id=?1 AND trigger_json LIKE ?2 AND detected_at >= ?3
             LIMIT 1",
        )?;
        let pattern = format!("%\"signature\":\"{}\"%", signature);
        let found = stmt
            .exists(params![rule_id, pattern, since.to_rfc3339()])
            .map_err(EventError::from)?;
        Ok(found)
    }
}
