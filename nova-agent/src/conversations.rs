//! Saved chat conversations, kept in one owner-only SQLite database inside
//! NOVA's data folder. The text is stored as is, not encrypted.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

/// Longest accepted title, in characters.
const MAX_TITLE_CHARS: usize = 200;

/// Name and date of a saved conversation, without its messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConversationSummary {
    pub id: String,
    pub title: String,
    /// Milliseconds since the Unix epoch, set by the app.
    pub updated_at: i64,
}

/// The part of a conversation the app sends to be saved. Messages are kept as
/// the app wrote them, so new message fields need no database change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConversationContent {
    pub title: String,
    pub updated_at: i64,
    #[serde(default)]
    pub messages: Vec<Value>,
    /// Cloud providers the user already agreed to send this chat to.
    #[serde(default)]
    pub cloud_confirmed: Vec<String>,
}

#[derive(Debug)]
pub enum ConversationError {
    Invalid(String),
    /// The user turned saving off.
    SavingOff,
    NotFound,
    Storage(String),
}

impl std::fmt::Display for ConversationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(reason) => write!(f, "{reason}"),
            Self::SavingOff => write!(f, "saving chats is turned off"),
            Self::NotFound => write!(f, "conversation not found"),
            Self::Storage(reason) => write!(f, "conversation storage failed: {reason}"),
        }
    }
}

impl From<rusqlite::Error> for ConversationError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Storage(error.to_string())
    }
}

impl From<serde_json::Error> for ConversationError {
    fn from(error: serde_json::Error) -> Self {
        Self::Storage(error.to_string())
    }
}

pub struct ConversationStore {
    conn: Mutex<Connection>,
}

impl ConversationStore {
    pub fn open(path: &Path) -> Result<Self, ConversationError> {
        let conn = Connection::open(path)?;
        // secure_delete overwrites deleted chats instead of leaving their text
        // in free pages of the file.
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000;
             PRAGMA secure_delete = ON;
             CREATE TABLE IF NOT EXISTS conversations (
                 id TEXT PRIMARY KEY,
                 title TEXT NOT NULL,
                 updated_at INTEGER NOT NULL,
                 content_json TEXT NOT NULL,
                 search_text TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_conversations_updated
                 ON conversations(updated_at DESC);
             CREATE TABLE IF NOT EXISTS conversation_settings (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, ConversationError> {
        self.conn
            .lock()
            .map_err(|_| ConversationError::Storage("lock poisoned".to_string()))
    }

    /// Whether chats are saved. On until the user turns it off.
    pub fn saving(&self) -> Result<bool, ConversationError> {
        read_saving(&*self.lock()?)
    }

    /// Turn saving on or off. Chats already saved stay until they are deleted.
    pub fn set_saving(&self, on: bool) -> Result<(), ConversationError> {
        self.lock()?.execute(
            "INSERT OR REPLACE INTO conversation_settings(key, value) VALUES('saving', ?1)",
            params![if on { "on" } else { "off" }],
        )?;
        Ok(())
    }

    /// Every saved conversation, most recent first.
    pub fn list(&self) -> Result<Vec<ConversationSummary>, ConversationError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, title, updated_at FROM conversations ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ConversationSummary {
                id: row.get(0)?,
                title: row.get(1)?,
                updated_at: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Ids of conversations whose title or messages contain `query`,
    /// ignoring case, most recent first.
    pub fn search(&self, query: &str) -> Result<Vec<String>, ConversationError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id FROM conversations WHERE instr(search_text, ?1) > 0
             ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = stmt.query_map(params![query.trim().to_lowercase()], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn get(&self, id: &str) -> Result<ConversationContent, ConversationError> {
        let json: Option<String> = self
            .lock()?
            .query_row(
                "SELECT content_json FROM conversations WHERE id=?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(serde_json::from_str(
            &json.ok_or(ConversationError::NotFound)?,
        )?)
    }

    /// Create or replace a conversation. Refused while saving is off.
    pub fn save(&self, id: &str, content: &ConversationContent) -> Result<(), ConversationError> {
        validate_id(id)?;
        if content.title.chars().count() > MAX_TITLE_CHARS {
            return Err(ConversationError::Invalid(format!(
                "title is longer than {MAX_TITLE_CHARS} characters"
            )));
        }
        let json = serde_json::to_string(content)?;
        let search_text = search_text(content);
        let conn = self.lock()?;
        if !read_saving(&conn)? {
            return Err(ConversationError::SavingOff);
        }
        conn.execute(
            "INSERT OR REPLACE INTO conversations(id, title, updated_at, content_json, search_text)
             VALUES(?1, ?2, ?3, ?4, ?5)",
            params![id, content.title, content.updated_at, json, search_text],
        )?;
        Ok(())
    }

    /// Delete one conversation. Deleting a missing one is not an error.
    pub fn delete(&self, id: &str) -> Result<(), ConversationError> {
        self.lock()?
            .execute("DELETE FROM conversations WHERE id=?1", params![id])?;
        Ok(())
    }

    /// Delete every conversation and return how many there were.
    pub fn delete_all(&self) -> Result<usize, ConversationError> {
        Ok(self.lock()?.execute("DELETE FROM conversations", [])?)
    }
}

fn read_saving(conn: &Connection) -> Result<bool, ConversationError> {
    let value: Option<String> = conn
        .query_row(
            "SELECT value FROM conversation_settings WHERE key='saving'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(value.as_deref() != Some("off"))
}

fn validate_id(id: &str) -> Result<(), ConversationError> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if valid {
        Ok(())
    } else {
        Err(ConversationError::Invalid(
            "invalid conversation id".to_string(),
        ))
    }
}

/// Lowercased title and message text. SQLite only folds ASCII case, so this is
/// done here to make letters such as Å and Ö match too.
fn search_text(content: &ConversationContent) -> String {
    let mut text = content.title.clone();
    for message in &content.messages {
        if let Some(body) = message.get("content").and_then(Value::as_str) {
            text.push('\n');
            text.push_str(body);
        }
    }
    text.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn chat(title: &str, updated_at: i64, text: &str) -> ConversationContent {
        ConversationContent {
            title: title.to_string(),
            updated_at,
            messages: vec![json!({ "id": "m1", "role": "user", "content": text })],
            cloud_confirmed: vec!["anthropic".to_string()],
        }
    }

    fn store() -> ConversationStore {
        ConversationStore::open(Path::new(":memory:")).unwrap()
    }

    #[test]
    fn saves_replaces_lists_and_deletes() {
        let store = store();
        store.save("c1", &chat("First", 10, "hello")).unwrap();
        store.save("c2", &chat("Second", 20, "world")).unwrap();
        store
            .save("c1", &chat("Renamed", 30, "hello again"))
            .unwrap();

        let titles: Vec<_> = store.list().unwrap().into_iter().map(|c| c.title).collect();
        assert_eq!(titles, ["Renamed", "Second"]);
        assert_eq!(store.get("c1").unwrap(), chat("Renamed", 30, "hello again"));

        store.delete("c1").unwrap();
        store.delete("c1").unwrap();
        assert!(matches!(store.get("c1"), Err(ConversationError::NotFound)));
        assert_eq!(store.delete_all().unwrap(), 1);
        assert!(store.list().unwrap().is_empty());
    }

    #[test]
    fn search_ignores_case_and_treats_wildcards_as_text() {
        let store = store();
        store
            .save("c1", &chat("Trip", 10, "Åka till ÖREBRO"))
            .unwrap();
        store.save("c2", &chat("Sale", 20, "50% off")).unwrap();
        assert_eq!(store.search("örebro").unwrap(), ["c1"]);
        assert_eq!(store.search("TRIP").unwrap(), ["c1"]);
        assert_eq!(store.search("%").unwrap(), ["c2"]);
        assert!(store.search("missing").unwrap().is_empty());
    }

    #[test]
    fn nothing_is_saved_while_saving_is_off() {
        let store = store();
        assert!(store.saving().unwrap());
        store.save("c1", &chat("Kept", 10, "before")).unwrap();
        store.set_saving(false).unwrap();
        assert!(matches!(
            store.save("c1", &chat("Kept", 20, "after")),
            Err(ConversationError::SavingOff)
        ));
        assert_eq!(store.get("c1").unwrap().messages[0]["content"], "before");
        store.set_saving(true).unwrap();
        store.save("c1", &chat("Kept", 20, "after")).unwrap();
    }

    #[test]
    fn rejects_bad_ids_and_long_titles() {
        let store = store();
        for id in ["", "../x", "a b", &"x".repeat(65)] {
            assert!(matches!(
                store.save(id, &chat("t", 1, "x")),
                Err(ConversationError::Invalid(_))
            ));
        }
        assert!(store.save("c1", &chat(&"å".repeat(200), 1, "x")).is_ok());
        assert!(store.save("c1", &chat(&"å".repeat(201), 1, "x")).is_err());
    }
}
