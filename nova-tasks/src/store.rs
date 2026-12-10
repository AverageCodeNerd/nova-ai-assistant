use crate::errors::TaskError;
use crate::types::{now_seconds, ApprovalStatus, StoredApproval, Task, TaskEvent, TaskStatus};
use rusqlite::{params, Connection, OptionalExtension};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub struct TaskStore {
    conn: Mutex<Connection>,
}

impl TaskStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, TaskError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS tasks (
                 id TEXT PRIMARY KEY,
                 status TEXT NOT NULL,
                 project_id TEXT,
                 created_at INTEGER NOT NULL,
                 updated_at INTEGER NOT NULL,
                 task_json TEXT NOT NULL,
                 execution_owner TEXT,
                 execution_claimed_at INTEGER
             );
             CREATE INDEX IF NOT EXISTS idx_tasks_status ON tasks(status);
             CREATE INDEX IF NOT EXISTS idx_tasks_project ON tasks(project_id);
             CREATE TABLE IF NOT EXISTS task_events (
                 id TEXT PRIMARY KEY,
                 task_id TEXT NOT NULL,
                 timestamp INTEGER NOT NULL,
                 kind TEXT NOT NULL,
                 message TEXT NOT NULL,
                 payload_json TEXT NOT NULL,
                 FOREIGN KEY(task_id) REFERENCES tasks(id) ON DELETE CASCADE
             );
             CREATE INDEX IF NOT EXISTS idx_task_events_task ON task_events(task_id, timestamp);
             CREATE TABLE IF NOT EXISTS task_approvals (
                 id TEXT PRIMARY KEY,
                 task_id TEXT NOT NULL,
                 step_id TEXT NOT NULL,
                 status TEXT NOT NULL,
                 request_json TEXT NOT NULL,
                 created_at INTEGER NOT NULL,
                 resolved_at INTEGER,
                 note TEXT,
                 FOREIGN KEY(task_id) REFERENCES tasks(id) ON DELETE CASCADE
             );
             CREATE INDEX IF NOT EXISTS idx_task_approvals_task ON task_approvals(task_id, status);
             CREATE TABLE IF NOT EXISTS task_settings (
                 key TEXT PRIMARY KEY,
                 value_json TEXT NOT NULL
             );",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn path(&self) -> Result<PathBuf, TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        let path: String = conn.query_row("PRAGMA database_list", [], |row| row.get(2))?;
        Ok(PathBuf::from(path))
    }

    pub fn insert_task(&self, task: &Task) -> Result<(), TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        conn.execute(
            "INSERT INTO tasks (id, status, project_id, created_at, updated_at, task_json, execution_owner, execution_claimed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                task.id,
                task.status.as_str(),
                task.project_id,
                task.created_at,
                task.updated_at,
                serde_json::to_string(task)?,
                task.execution_owner,
                task.execution_claimed_at,
            ],
        )?;
        Ok(())
    }

    pub fn update_task(&self, task: &Task) -> Result<(), TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        conn.execute(
            "UPDATE tasks SET status=?2, project_id=?3, updated_at=?4, task_json=?5,
                    execution_owner=?6, execution_claimed_at=?7 WHERE id=?1",
            params![
                task.id,
                task.status.as_str(),
                task.project_id,
                task.updated_at,
                serde_json::to_string(task)?,
                task.execution_owner,
                task.execution_claimed_at,
            ],
        )?;
        Ok(())
    }

    fn decode_task(
        json: &str,
        execution_owner: Option<String>,
        execution_claimed_at: Option<i64>,
    ) -> Result<Task, TaskError> {
        let mut task: Task = serde_json::from_str(json)?;
        // Claim columns are authoritative. task_json can lag behind an atomic
        // claim, so hydrate it before callers save the task again.
        task.execution_owner = execution_owner;
        task.execution_claimed_at = execution_claimed_at;
        Ok(task)
    }

    pub fn get_task(&self, id: &str) -> Result<Option<Task>, TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        let row: Option<(String, Option<String>, Option<i64>)> = conn
            .query_row(
                "SELECT task_json, execution_owner, execution_claimed_at FROM tasks WHERE id=?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        row.map(|(json, owner, claimed_at)| Self::decode_task(&json, owner, claimed_at))
            .transpose()
    }

    pub fn list_tasks(&self, project_id: Option<&str>) -> Result<Vec<Task>, TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        let mut stmt = if project_id.is_some() {
            conn.prepare(
                "SELECT task_json, execution_owner, execution_claimed_at FROM tasks
                 WHERE project_id=?1 ORDER BY created_at DESC",
            )?
        } else {
            conn.prepare(
                "SELECT task_json, execution_owner, execution_claimed_at FROM tasks
                 ORDER BY created_at DESC",
            )?
        };
        let mut out = Vec::new();
        if let Some(project) = project_id {
            let rows = stmt.query_map(params![project], |row| {
                Ok((row.get::<_, String>(0)?, row.get(1)?, row.get(2)?))
            })?;
            for row in rows {
                let (json, owner, claimed_at) = row?;
                out.push(Self::decode_task(&json, owner, claimed_at)?);
            }
        } else {
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get(1)?, row.get(2)?))
            })?;
            for row in rows {
                let (json, owner, claimed_at) = row?;
                out.push(Self::decode_task(&json, owner, claimed_at)?);
            }
        }
        Ok(out)
    }

    pub fn delete_task(&self, id: &str) -> Result<bool, TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        Ok(conn.execute("DELETE FROM tasks WHERE id=?1", params![id])? > 0)
    }

    /// Atomically claims a task for one execution owner. Returns false if another
    /// live owner already holds the claim.
    pub fn claim_task(
        &self,
        id: &str,
        owner: &str,
        stale_after_seconds: i64,
    ) -> Result<bool, TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        let now = now_seconds();
        let changed = conn.execute(
            "UPDATE tasks SET execution_owner=?2, execution_claimed_at=?3
             WHERE id=?1 AND (
                 execution_owner IS NULL OR execution_owner=?2 OR
                 execution_claimed_at IS NULL OR execution_claimed_at < ?4
             )",
            params![id, owner, now, now.saturating_sub(stale_after_seconds)],
        )?;
        Ok(changed > 0)
    }

    pub fn release_task(&self, id: &str, owner: &str) -> Result<(), TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        conn.execute(
            "UPDATE tasks SET execution_owner=NULL, execution_claimed_at=NULL
             WHERE id=?1 AND execution_owner=?2",
            params![id, owner],
        )?;
        Ok(())
    }

    /// Marks interrupted work as paused so a user explicitly resumes it.
    pub fn recover_interrupted(&self, stale_after_seconds: i64) -> Result<Vec<String>, TaskError> {
        let tasks = self.list_tasks(None)?;
        let mut recovered = Vec::new();
        for mut task in tasks {
            let was_running = task.status == TaskStatus::Running;
            let had_claim = task.execution_owner.is_some();
            task.execution_owner = None;
            task.execution_claimed_at = None;
            task.cancel_requested = false;
            for step in &mut task.steps {
                if step.status == crate::types::StepStatus::Running {
                    step.status = crate::types::StepStatus::Queued;
                }
            }
            if was_running || had_claim {
                task.status = TaskStatus::Paused;
                task.current_step_id = None;
                task.updated_at = now_seconds();
                self.update_task(&task)?;
                recovered.push(task.id);
            }
        }
        let _ = stale_after_seconds;
        Ok(recovered)
    }

    pub fn append_event(&self, event: &TaskEvent) -> Result<(), TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        conn.execute(
            "INSERT INTO task_events (id, task_id, timestamp, kind, message, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                event.id,
                event.task_id,
                event.timestamp,
                event.kind,
                event.message,
                serde_json::to_string(&event.payload)?,
            ],
        )?;
        Ok(())
    }

    pub fn list_events(&self, task_id: &str, limit: i64) -> Result<Vec<TaskEvent>, TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, task_id, timestamp, kind, message, payload_json FROM task_events
             WHERE task_id=?1 ORDER BY timestamp DESC, rowid DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![task_id, limit], |row| {
            Ok(TaskEvent {
                id: row.get(0)?,
                task_id: row.get(1)?,
                timestamp: row.get(2)?,
                kind: row.get(3)?,
                message: row.get(4)?,
                payload: serde_json::from_str(&row.get::<_, String>(5)?).unwrap_or_default(),
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        out.reverse();
        Ok(out)
    }

    pub fn insert_approval(&self, approval: &StoredApproval) -> Result<(), TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        conn.execute(
            "INSERT OR REPLACE INTO task_approvals
             (id, task_id, step_id, status, request_json, created_at, resolved_at, note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                approval.request.id,
                approval.request.task_id,
                approval.request.step_id,
                status_string(approval.status),
                serde_json::to_string(&approval.request)?,
                approval.request.created_at,
                approval.resolved_at,
                approval.note,
            ],
        )?;
        Ok(())
    }

    pub fn get_approval(&self, id: &str) -> Result<Option<StoredApproval>, TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        let value: Option<(String, String, Option<i64>, Option<String>)> = conn
            .query_row(
                "SELECT request_json, status, resolved_at, note FROM task_approvals WHERE id=?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        value
            .map(|(request_json, status, resolved_at, note)| {
                Ok(StoredApproval {
                    request: serde_json::from_str(&request_json)?,
                    status: parse_status(&status),
                    resolved_at,
                    note,
                })
            })
            .transpose()
    }

    pub fn resolve_approval(
        &self,
        id: &str,
        status: ApprovalStatus,
        note: Option<&str>,
    ) -> Result<Option<StoredApproval>, TaskError> {
        let mut approval = match self.get_approval(id)? {
            Some(a) => a,
            None => return Ok(None),
        };
        if approval.status != ApprovalStatus::Pending {
            return Err(TaskError::Conflict(
                "approval is already resolved".to_string(),
            ));
        }
        approval.status = status;
        approval.resolved_at = Some(now_seconds());
        approval.note = note.map(str::to_string);
        let conn = self.conn.lock().expect("task store lock poisoned");
        conn.execute(
            "UPDATE task_approvals SET status=?2, resolved_at=?3, note=?4 WHERE id=?1",
            params![
                id,
                status_string(status),
                approval.resolved_at,
                approval.note
            ],
        )?;
        Ok(Some(approval))
    }

    pub fn mark_approval_consumed(&self, id: &str) -> Result<(), TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        conn.execute(
            "UPDATE task_approvals SET status='consumed', resolved_at=?2 WHERE id=?1 AND status='approved'",
            params![id, now_seconds()],
        )?;
        Ok(())
    }

    pub fn approved_action_exists(
        &self,
        task_id: &str,
        step_id: &str,
        action_hash: &str,
    ) -> Result<bool, TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT request_json FROM task_approvals
             WHERE task_id=?1 AND step_id=?2 AND status='approved'",
        )?;
        let rows = stmt.query_map(params![task_id, step_id], |row| row.get::<_, String>(0))?;
        for row in rows {
            let request: crate::types::ActionRequest = serde_json::from_str(&row?)?;
            if request.action_hash == action_hash {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Consumes an approved action after it has executed once. This prevents a
    /// later retry from silently reusing the same approval.
    pub fn consume_approved_action(
        &self,
        task_id: &str,
        step_id: &str,
        action_hash: &str,
    ) -> Result<(), TaskError> {
        let candidates = self.approved_action_ids(task_id, step_id, action_hash)?;
        let conn = self.conn.lock().expect("task store lock poisoned");
        for id in candidates {
            conn.execute(
                "UPDATE task_approvals SET status='consumed', resolved_at=?2
                 WHERE id=?1 AND status='approved'",
                params![id, now_seconds()],
            )?;
        }
        Ok(())
    }

    fn approved_action_ids(
        &self,
        task_id: &str,
        step_id: &str,
        action_hash: &str,
    ) -> Result<Vec<String>, TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, request_json FROM task_approvals
             WHERE task_id=?1 AND step_id=?2 AND status='approved'",
        )?;
        let rows = stmt.query_map(params![task_id, step_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, request_json) = row?;
            let request: crate::types::ActionRequest = serde_json::from_str(&request_json)?;
            if request.action_hash == action_hash {
                out.push(id);
            }
        }
        Ok(out)
    }

    pub fn pending_approvals(&self) -> Result<Vec<StoredApproval>, TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT request_json, status, resolved_at, note FROM task_approvals
             WHERE status='pending' ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2).ok(),
                row.get::<_, String>(3).ok(),
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (request_json, status, resolved_at, note) = row?;
            let request: crate::types::ActionRequest = serde_json::from_str(&request_json)?;
            out.push(StoredApproval {
                request,
                status: parse_status(&status),
                resolved_at,
                note,
            });
        }
        Ok(out)
    }

    pub fn set_setting<T: Serialize>(&self, key: &str, value: &T) -> Result<(), TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        conn.execute(
            "INSERT INTO task_settings (key, value_json) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json",
            params![key, serde_json::to_string(value)?],
        )?;
        Ok(())
    }

    pub fn get_setting<T: DeserializeOwned>(&self, key: &str, default: T) -> Result<T, TaskError> {
        let conn = self.conn.lock().expect("task store lock poisoned");
        let value: Option<String> = conn
            .query_row(
                "SELECT value_json FROM task_settings WHERE key=?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        match value {
            Some(json) => Ok(serde_json::from_str(&json)?),
            None => Ok(default),
        }
    }
}

fn status_string(status: ApprovalStatus) -> &'static str {
    match status {
        ApprovalStatus::Pending => "pending",
        ApprovalStatus::Approved => "approved",
        ApprovalStatus::Rejected => "rejected",
        ApprovalStatus::Consumed => "consumed",
    }
}

fn parse_status(value: &str) -> ApprovalStatus {
    match value {
        "approved" => ApprovalStatus::Approved,
        "rejected" => ApprovalStatus::Rejected,
        "consumed" => ApprovalStatus::Consumed,
        _ => ApprovalStatus::Pending,
    }
}
