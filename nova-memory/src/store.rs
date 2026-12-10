use crate::errors::MemoryError;
use crate::types::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;

pub struct MemoryStore {
    conn: Mutex<Connection>,
}

impl MemoryStore {
    pub fn open(db_path: &str) -> Result<Self, MemoryError> {
        if let Some(parent) = Path::new(db_path).parent() {
            std::fs::create_dir_all(parent).map_err(|e| MemoryError::Io(e.to_string()))?;
        }
        let conn = Connection::open(db_path).map_err(|e| MemoryError::Database(e.to_string()))?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000; PRAGMA journal_mode = WAL;",
        )
        .map_err(|e| MemoryError::Database(e.to_string()))?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<(), MemoryError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        {
            let tx = conn
                .transaction()
                .map_err(|e| MemoryError::Database(e.to_string()))?;
            tx.execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS schema_meta (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS memories (
                    id TEXT PRIMARY KEY,
                    content TEXT NOT NULL,
                    memory_type TEXT NOT NULL,
                    category TEXT NOT NULL,
                    tags TEXT NOT NULL,
                    source TEXT NOT NULL,
                    confidence REAL NOT NULL,
                    sensitivity TEXT NOT NULL,
                    persistence TEXT NOT NULL,
                    project_id TEXT,
                    markdown_path TEXT,
                    embedding_status TEXT NOT NULL,
                    content_hash TEXT NOT NULL DEFAULT '',
                    markdown_hash TEXT NOT NULL DEFAULT '',
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL,
                    last_accessed_at INTEGER NOT NULL,
                    expires_at INTEGER
                );
                CREATE TABLE IF NOT EXISTS pending_memories (
                    id TEXT PRIMARY KEY,
                    content TEXT NOT NULL,
                    memory_type TEXT NOT NULL,
                    category TEXT NOT NULL,
                    tags TEXT NOT NULL,
                    source TEXT NOT NULL,
                    confidence REAL NOT NULL,
                    sensitivity TEXT NOT NULL,
                    persistence TEXT NOT NULL DEFAULT 'persistent',
                    project_id TEXT,
                    content_hash TEXT NOT NULL DEFAULT '',
                    created_at INTEGER NOT NULL
                );
                CREATE TABLE IF NOT EXISTS embeddings (
                    memory_id TEXT PRIMARY KEY,
                    vector TEXT NOT NULL,
                    model TEXT NOT NULL,
                    FOREIGN KEY(memory_id) REFERENCES memories(id) ON DELETE CASCADE
                );
                CREATE TABLE IF NOT EXISTS sync_conflicts (
                    memory_id TEXT PRIMARY KEY,
                    detail TEXT NOT NULL,
                    detected_at INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_memories_type ON memories(memory_type);
                CREATE INDEX IF NOT EXISTS idx_memories_project ON memories(project_id);
                CREATE INDEX IF NOT EXISTS idx_memories_content_hash ON memories(content_hash);
                CREATE INDEX IF NOT EXISTS idx_memories_expires ON memories(expires_at);
                "#,
            )
            .map_err(|e| MemoryError::Database(e.to_string()))?;
            tx.execute(
                "INSERT OR REPLACE INTO schema_meta (key, value) VALUES ('version', '2')",
                [],
            )
            .map_err(|e| MemoryError::Database(e.to_string()))?;
            tx.commit()
                .map_err(|e| MemoryError::Database(e.to_string()))?;
        }

        // Additive upgrades for databases created before content/markdown hashes existed.
        {
            let tx = conn
                .transaction()
                .map_err(|e| MemoryError::Database(e.to_string()))?;
            for (table, column, ddl) in [
                ("memories", "content_hash", "ALTER TABLE memories ADD COLUMN content_hash TEXT NOT NULL DEFAULT ''"),
                ("memories", "markdown_hash", "ALTER TABLE memories ADD COLUMN markdown_hash TEXT NOT NULL DEFAULT ''"),
                ("pending_memories", "persistence", "ALTER TABLE pending_memories ADD COLUMN persistence TEXT NOT NULL DEFAULT 'persistent'"),
                ("pending_memories", "content_hash", "ALTER TABLE pending_memories ADD COLUMN content_hash TEXT NOT NULL DEFAULT ''"),
            ] {
                if !column_exists(&tx, table, column)? {
                    tx.execute(ddl, []).map_err(|e| MemoryError::Database(e.to_string()))?;
                }
            }
            tx.commit()
                .map_err(|e| MemoryError::Database(e.to_string()))?;
        }
        Ok(())
    }

    pub fn checkpoint(&self) -> Result<(), MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        conn.execute_batch("PRAGMA wal_checkpoint(FULL);")
            .map_err(|e| MemoryError::Database(e.to_string()))
    }

    const MEMORY_COLUMNS: &str = "id,content,memory_type,category,tags,source,confidence,sensitivity,persistence,project_id,markdown_path,embedding_status,content_hash,markdown_hash,created_at,updated_at,last_accessed_at,expires_at";

    pub fn insert_memory(&self, m: &Memory) -> Result<(), MemoryError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let tx = conn
            .transaction()
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        tx.execute(
            "INSERT INTO memories (id,content,memory_type,category,tags,source,confidence,sensitivity,persistence,project_id,markdown_path,embedding_status,content_hash,markdown_hash,created_at,updated_at,last_accessed_at,expires_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)",
            params![
                m.id,
                m.content,
                enum_string(&m.memory_type),
                m.category,
                serde_json::to_string(&m.tags).map_err(|e| MemoryError::Invalid(e.to_string()))?,
                enum_string(&m.source),
                m.confidence,
                enum_string(&m.sensitivity),
                enum_string(&m.persistence),
                m.project_id,
                m.markdown_path,
                m.embedding_status,
                m.content_hash,
                m.markdown_hash,
                m.created_at,
                m.updated_at,
                m.last_accessed_at,
                m.expires_at,
            ],
        )
        .map_err(|e| MemoryError::Database(e.to_string()))?;
        tx.commit()
            .map_err(|e| MemoryError::Database(e.to_string()))
    }

    pub fn get_memory(&self, id: &str) -> Result<Memory, MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {} FROM memories WHERE id=?1",
                Self::MEMORY_COLUMNS
            ))
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        stmt.query_row(params![id], |row| row_to_memory(row))
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => MemoryError::NotFound(id.to_string()),
                _ => MemoryError::Database(e.to_string()),
            })
    }

    pub fn list_memories(
        &self,
        project_id: Option<&str>,
        memory_type: Option<MemoryType>,
    ) -> Result<Vec<Memory>, MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {} FROM memories ORDER BY updated_at DESC",
                Self::MEMORY_COLUMNS
            ))
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| row_to_memory(row))
            .map_err(|e| MemoryError::Database(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        Ok(rows
            .into_iter()
            .filter(|m| {
                project_id
                    .map(|p| m.project_id.as_deref() == Some(p))
                    .unwrap_or(true)
            })
            .filter(|m| memory_type.map(|t| m.memory_type == t).unwrap_or(true))
            .collect())
    }

    pub fn update_memory(&self, m: &Memory) -> Result<(), MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let n = conn
            .execute(
                "UPDATE memories SET content=?2,memory_type=?3,category=?4,tags=?5,source=?6,confidence=?7,sensitivity=?8,persistence=?9,project_id=?10,markdown_path=?11,embedding_status=?12,content_hash=?13,markdown_hash=?14,updated_at=?15,last_accessed_at=?16,expires_at=?17 WHERE id=?1",
                params![
                    m.id,
                    m.content,
                    enum_string(&m.memory_type),
                    m.category,
                    serde_json::to_string(&m.tags).map_err(|e| MemoryError::Invalid(e.to_string()))?,
                    enum_string(&m.source),
                    m.confidence,
                    enum_string(&m.sensitivity),
                    enum_string(&m.persistence),
                    m.project_id,
                    m.markdown_path,
                    m.embedding_status,
                    m.content_hash,
                    m.markdown_hash,
                    m.updated_at,
                    m.last_accessed_at,
                    m.expires_at,
                ],
            )
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        if n == 0 {
            return Err(MemoryError::NotFound(m.id.clone()));
        }
        Ok(())
    }

    pub fn touch(&self, id: &str, now: i64) -> Result<(), MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        conn.execute(
            "UPDATE memories SET last_accessed_at=?2 WHERE id=?1",
            params![id, now],
        )
        .map_err(|e| MemoryError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn delete_memory(&self, id: &str) -> Result<(), MemoryError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let tx = conn
            .transaction()
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        tx.execute("DELETE FROM embeddings WHERE memory_id=?1", params![id])
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        tx.execute("DELETE FROM sync_conflicts WHERE memory_id=?1", params![id])
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        let n = tx
            .execute("DELETE FROM memories WHERE id=?1", params![id])
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        tx.commit()
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        if n == 0 {
            return Err(MemoryError::NotFound(id.to_string()));
        }
        Ok(())
    }

    /// Delete expired memories and return their ids plus Markdown paths so the
    /// manager can remove the mirrors after the rows are gone.
    pub fn delete_expired(&self, now: i64) -> Result<Vec<(String, Option<String>)>, MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let mut stmt = conn
            .prepare("SELECT id, markdown_path FROM memories WHERE expires_at IS NOT NULL AND expires_at <= ?1")
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        let expired = stmt
            .query_map(params![now], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })
            .map_err(|e| MemoryError::Database(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        if !expired.is_empty() {
            conn.execute(
                "DELETE FROM memories WHERE expires_at IS NOT NULL AND expires_at <= ?1",
                params![now],
            )
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        }
        Ok(expired)
    }

    pub fn has_duplicate(
        &self,
        content_hash: &str,
        project_id: Option<&str>,
    ) -> Result<bool, MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM memories WHERE content_hash=?1 AND COALESCE(project_id,'')=COALESCE(?2,'')",
                params![content_hash, project_id],
                |row| row.get(0),
            )
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        Ok(count > 0)
    }

    pub fn count(&self) -> Result<usize, MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let c: i64 = conn
            .query_row("SELECT COUNT(*) FROM memories", [], |r| r.get(0))
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        Ok(c as usize)
    }

    pub fn pending_count(&self) -> Result<usize, MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let c: i64 = conn
            .query_row("SELECT COUNT(*) FROM pending_memories", [], |r| r.get(0))
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        Ok(c as usize)
    }

    pub fn insert_pending(&self, p: &PendingMemory) -> Result<(), MemoryError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let tx = conn
            .transaction()
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        let duplicate: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM pending_memories WHERE content_hash=?1 AND COALESCE(project_id,'')=COALESCE(?2,'')",
                params![p.content_hash, p.project_id],
                |row| row.get(0),
            )
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        if duplicate > 0 {
            return Err(MemoryError::Conflict("duplicate pending memory".into()));
        }
        tx.execute(
            "INSERT INTO pending_memories (id,content,memory_type,category,tags,source,confidence,sensitivity,persistence,project_id,content_hash,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                p.id,
                p.content,
                enum_string(&p.memory_type),
                p.category,
                serde_json::to_string(&p.tags).map_err(|e| MemoryError::Invalid(e.to_string()))?,
                enum_string(&p.source),
                p.confidence,
                enum_string(&p.sensitivity),
                enum_string(&p.persistence),
                p.project_id,
                p.content_hash,
                p.created_at,
            ],
        )
        .map_err(|e| MemoryError::Database(e.to_string()))?;
        tx.commit()
            .map_err(|e| MemoryError::Database(e.to_string()))
    }

    pub fn list_pending(&self) -> Result<Vec<PendingMemory>, MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let mut stmt = conn
            .prepare("SELECT id,content,memory_type,category,tags,source,confidence,sensitivity,persistence,project_id,content_hash,created_at FROM pending_memories ORDER BY created_at DESC")
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| row_to_pending(row))
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        let result = rows.collect::<Result<Vec<_>, _>>();
        result.map_err(|e| MemoryError::Database(e.to_string()))
    }

    pub fn get_pending(&self, id: &str) -> Result<PendingMemory, MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let mut stmt = conn
            .prepare("SELECT id,content,memory_type,category,tags,source,confidence,sensitivity,persistence,project_id,content_hash,created_at FROM pending_memories WHERE id=?1")
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        stmt.query_row(params![id], |row| row_to_pending(row))
            .optional()
            .map_err(|e| MemoryError::Database(e.to_string()))?
            .ok_or_else(|| MemoryError::NotFound(id.to_string()))
    }

    pub fn delete_pending(&self, id: &str) -> Result<(), MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let n = conn
            .execute("DELETE FROM pending_memories WHERE id=?1", params![id])
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        if n == 0 {
            return Err(MemoryError::NotFound(id.to_string()));
        }
        Ok(())
    }

    pub fn insert_embedding(
        &self,
        memory_id: &str,
        vector: &[f32],
        model: &str,
    ) -> Result<(), MemoryError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let tx = conn
            .transaction()
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        tx.execute(
            "INSERT OR REPLACE INTO embeddings (memory_id,vector,model) VALUES (?1,?2,?3)",
            params![
                memory_id,
                serde_json::to_string(vector).map_err(|e| MemoryError::Invalid(e.to_string()))?,
                model
            ],
        )
        .map_err(|e| MemoryError::Database(e.to_string()))?;
        tx.commit()
            .map_err(|e| MemoryError::Database(e.to_string()))
    }

    pub fn get_markdown_path(&self, id: &str) -> Result<Option<String>, MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let value: Option<Option<String>> = conn
            .query_row(
                "SELECT markdown_path FROM memories WHERE id=?1",
                params![id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        Ok(value.flatten())
    }

    pub fn delete_embedding(&self, memory_id: &str) -> Result<(), MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        conn.execute(
            "DELETE FROM embeddings WHERE memory_id=?1",
            params![memory_id],
        )
        .map_err(|e| MemoryError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn get_embedding(
        &self,
        memory_id: &str,
    ) -> Result<Option<(Vec<f32>, String)>, MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let mut stmt = conn
            .prepare("SELECT vector,model FROM embeddings WHERE memory_id=?1")
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        let row = stmt
            .query_row(params![memory_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .optional()
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        row.map(|(vector, model)| {
            serde_json::from_str(&vector)
                .map(|v| (v, model))
                .map_err(|e| MemoryError::Database(e.to_string()))
        })
        .transpose()
    }

    pub fn all_embeddings(&self) -> Result<Vec<(String, Vec<f32>)>, MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let mut stmt = conn
            .prepare("SELECT memory_id,vector FROM embeddings")
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| MemoryError::Database(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        rows.into_iter()
            .map(|(id, vector)| {
                serde_json::from_str(&vector)
                    .map(|v| (id, v))
                    .map_err(|e| MemoryError::Database(e.to_string()))
            })
            .collect()
    }

    pub fn clear_embeddings(&self) -> Result<(), MemoryError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let tx = conn
            .transaction()
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        tx.execute("DELETE FROM embeddings", [])
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        tx.execute("UPDATE memories SET embedding_status='pending'", [])
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        tx.commit()
            .map_err(|e| MemoryError::Database(e.to_string()))
    }

    pub fn set_embedding_status(&self, id: &str, status: &str) -> Result<(), MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        conn.execute(
            "UPDATE memories SET embedding_status=?2 WHERE id=?1",
            params![id, status],
        )
        .map_err(|e| MemoryError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn record_conflict(&self, id: &str, detail: &str, now: i64) -> Result<(), MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        conn.execute(
            "INSERT OR REPLACE INTO sync_conflicts (memory_id,detail,detected_at) VALUES (?1,?2,?3)",
            params![id, detail, now],
        )
        .map_err(|e| MemoryError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn clear_conflict(&self, id: &str) -> Result<(), MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        conn.execute("DELETE FROM sync_conflicts WHERE memory_id=?1", params![id])
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn conflict_count(&self) -> Result<usize, MemoryError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| MemoryError::Database("lock poisoned".into()))?;
        let c: i64 = conn
            .query_row("SELECT COUNT(*) FROM sync_conflicts", [], |r| r.get(0))
            .map_err(|e| MemoryError::Database(e.to_string()))?;
        Ok(c as usize)
    }
}

fn column_exists(
    tx: &rusqlite::Transaction<'_>,
    table: &str,
    column: &str,
) -> Result<bool, MemoryError> {
    let sql = format!("PRAGMA table_info({table})");
    let mut stmt = tx
        .prepare(&sql)
        .map_err(|e| MemoryError::Database(e.to_string()))?;
    let names = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| MemoryError::Database(e.to_string()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| MemoryError::Database(e.to_string()))?;
    Ok(names.iter().any(|n| n == column))
}

fn row_to_memory(row: &rusqlite::Row<'_>) -> Result<Memory, rusqlite::Error> {
    Ok(Memory {
        id: row.get(0)?,
        content: row.get(1)?,
        memory_type: parse_enum(&row.get::<_, String>(2)?, MemoryType::Semantic),
        category: row.get(3)?,
        tags: serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or_default(),
        source: parse_enum(&row.get::<_, String>(5)?, MemorySource::User),
        confidence: row.get(6)?,
        sensitivity: parse_enum(&row.get::<_, String>(7)?, Sensitivity::Ordinary),
        persistence: parse_enum(&row.get::<_, String>(8)?, Persistence::Persistent),
        project_id: row.get(9)?,
        markdown_path: row.get(10)?,
        embedding_status: row.get(11)?,
        content_hash: row.get(12)?,
        markdown_hash: row.get(13)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
        last_accessed_at: row.get(16)?,
        expires_at: row.get(17)?,
    })
}

fn row_to_pending(row: &rusqlite::Row<'_>) -> Result<PendingMemory, rusqlite::Error> {
    Ok(PendingMemory {
        id: row.get(0)?,
        content: row.get(1)?,
        memory_type: parse_enum(&row.get::<_, String>(2)?, MemoryType::Semantic),
        category: row.get(3)?,
        tags: serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or_default(),
        source: parse_enum(&row.get::<_, String>(5)?, MemorySource::User),
        confidence: row.get(6)?,
        sensitivity: parse_enum(&row.get::<_, String>(7)?, Sensitivity::Ordinary),
        persistence: parse_enum(&row.get::<_, String>(8)?, Persistence::Persistent),
        project_id: row.get(9)?,
        content_hash: row.get(10)?,
        created_at: row.get(11)?,
    })
}

fn enum_string<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn parse_enum<T: DeserializeOwned>(value: &str, fallback: T) -> T {
    serde_json::from_value(serde_json::Value::String(value.to_string())).unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use super::enum_string;
    use crate::types::MemoryType;

    #[test]
    fn serializes_short_term_as_snake_case() {
        assert_eq!(enum_string(&MemoryType::ShortTerm), "short_term");
    }
}
