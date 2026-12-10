use crate::permissions::ClientPermissions;
use nova_platform::fs::{prepare_private_database, secure_sqlite_sidecars};
use rand::RngCore;
use rusqlite::{params, Connection};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Mutex;
use subtle::ConstantTimeEq;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize)]
pub struct ClientRecord {
    pub id: String,
    pub name: String,
    pub permissions: ClientPermissions,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub revoked: bool,
    pub last_used_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreatedClient {
    pub record: ClientRecord,
    /// Returned exactly once. Never stored in plaintext and never logged.
    pub token: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AuthError {
    Invalid,
    Revoked,
    Expired,
}

pub struct ClientStore {
    connection: Mutex<Connection>,
}

impl ClientStore {
    pub fn new(path: &Path) -> Result<Self, String> {
        prepare_private_database(path)
            .map_err(|e| format!("cannot secure client store {}: {e}", path.display()))?;
        let connection = Connection::open(path)
            .map_err(|e| format!("cannot open client store {}: {e}", path.display()))?;
        connection
            .execute_batch(
                "PRAGMA busy_timeout = 5000;
                 CREATE TABLE IF NOT EXISTS clients (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    token_hash TEXT NOT NULL,
                    salt TEXT NOT NULL,
                    permissions TEXT NOT NULL,
                    created_at INTEGER NOT NULL,
                    expires_at INTEGER,
                    revoked INTEGER NOT NULL DEFAULT 0,
                    last_used_at INTEGER
                 );",
            )
            .map_err(|e| format!("cannot initialize client store: {e}"))?;
        secure_sqlite_sidecars(path)
            .map_err(|e| format!("cannot verify client store sidecars: {e}"))?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    pub fn create(
        &self,
        name: &str,
        permissions: &ClientPermissions,
        ttl_seconds: Option<i64>,
    ) -> Result<CreatedClient, String> {
        let name = name.trim();
        if name.is_empty() || name.len() > 120 {
            return Err("client name must be 1-120 characters".to_string());
        }
        let token = random_hex(32);
        let salt = random_hex(16);
        let hash = hash_token(&salt, &token);
        let id = Uuid::new_v4().to_string();
        let now = now_seconds();
        let expires_at = ttl_seconds.map(|ttl| now + ttl);
        let permissions_json = serde_json::to_string(permissions)
            .map_err(|e| format!("cannot encode permissions: {e}"))?;
        let connection = self.lock()?;
        connection
            .execute(
                "INSERT INTO clients (id, name, token_hash, salt, permissions, created_at, expires_at, revoked, last_used_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, NULL)",
                params![id, name, hash, salt, permissions_json, now, expires_at],
            )
            .map_err(|e| format!("cannot create client: {e}"))?;
        drop(connection);
        Ok(CreatedClient {
            record: self.get(&id)?.expect("just-created client must exist"),
            token,
        })
    }

    pub fn get(&self, id: &str) -> Result<Option<ClientRecord>, String> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT id, name, permissions, created_at, expires_at, revoked, last_used_at
                 FROM clients WHERE id = ?1",
            )
            .map_err(|e| e.to_string())?;
        let mut rows = statement.query([id]).map_err(|e| e.to_string())?;
        match rows.next().map_err(|e| e.to_string())? {
            Some(row) => Ok(Some(read_record(row).map_err(|error| error.to_string())?)),
            None => Ok(None),
        }
    }

    pub fn list(&self) -> Result<Vec<ClientRecord>, String> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT id, name, permissions, created_at, expires_at, revoked, last_used_at
                 FROM clients ORDER BY created_at, id",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |row| read_record(row))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("cannot list clients: {e}"))
    }

    pub fn set_permissions(&self, id: &str, permissions: &ClientPermissions) -> Result<(), String> {
        let json = serde_json::to_string(permissions)
            .map_err(|e| format!("cannot encode permissions: {e}"))?;
        let connection = self.lock()?;
        let changed = connection
            .execute(
                "UPDATE clients SET permissions = ?2 WHERE id = ?1",
                params![id, json],
            )
            .map_err(|e| e.to_string())?;
        if changed == 0 {
            return Err(format!("client '{id}' not found"));
        }
        Ok(())
    }

    /// Atomically replaces the token. The previous token stops working on the
    /// next request because authentication always reads the current hash.
    pub fn rotate(&self, id: &str) -> Result<String, String> {
        let token = random_hex(32);
        let salt = random_hex(16);
        let hash = hash_token(&salt, &token);
        let connection = self.lock()?;
        let changed = connection
            .execute(
                "UPDATE clients SET token_hash = ?2, salt = ?3 WHERE id = ?1 AND revoked = 0",
                params![id, hash, salt],
            )
            .map_err(|e| e.to_string())?;
        if changed == 0 {
            return Err(format!("active client '{id}' not found"));
        }
        Ok(token)
    }

    pub fn revoke(&self, id: &str) -> Result<(), String> {
        let connection = self.lock()?;
        let changed = connection
            .execute(
                "UPDATE clients SET revoked = 1, token_hash = '', salt = '' WHERE id = ?1",
                [id],
            )
            .map_err(|e| e.to_string())?;
        if changed == 0 {
            return Err(format!("client '{id}' not found"));
        }
        Ok(())
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        let connection = self.lock()?;
        let changed = connection
            .execute("DELETE FROM clients WHERE id = ?1", [id])
            .map_err(|e| e.to_string())?;
        if changed == 0 {
            return Err(format!("client '{id}' not found"));
        }
        Ok(())
    }

    /// Used by long-lived WebSocket streams so a revoked, rotated, or expired
    /// credential cannot keep receiving events after its next HTTP request
    /// would fail. The token is held only in process memory by the guard.
    pub fn is_credential_current(&self, id: &str, token: &str) -> bool {
        let current: Option<(String, String, Option<i64>, i64)> = {
            let connection = match self.lock() {
                Ok(connection) => connection,
                Err(_) => return false,
            };
            connection
                .query_row(
                    "SELECT token_hash, salt, expires_at, revoked FROM clients WHERE id = ?1",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get::<_, i64>(3)?)),
                )
                .ok()
        };
        match current {
            Some((stored_hash, salt, expires_at, revoked)) => {
                revoked == 0
                    && expires_at
                        .map(|expires| now_seconds() < expires)
                        .unwrap_or(true)
                    && bool::from(
                        hash_token(&salt, token)
                            .as_bytes()
                            .ct_eq(stored_hash.as_bytes()),
                    )
            }
            None => false,
        }
    }

    pub fn authenticate(
        &self,
        token: &str,
    ) -> Result<(ClientRecord, ClientPermissions), AuthError> {
        let salt_rows: Vec<(String, String, String)> = {
            let connection = match self.lock() {
                Ok(connection) => connection,
                Err(_) => return Err(AuthError::Invalid),
            };
            let mut statement = match connection
                .prepare("SELECT id, token_hash, salt FROM clients WHERE revoked = 0")
            {
                Ok(statement) => statement,
                Err(_) => return Err(AuthError::Invalid),
            };
            let rows = match statement.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            }) {
                Ok(rows) => rows,
                Err(_) => return Err(AuthError::Invalid),
            };
            let mut result = Vec::new();
            for row in rows.flatten() {
                result.push(row);
            }
            result
        };

        let mut matched_id: Option<String> = None;
        for (id, stored_hash, salt) in salt_rows {
            let hash = hash_token(&salt, token);
            if bool::from(stored_hash.as_bytes().ct_eq(hash.as_bytes())) {
                matched_id = Some(id);
                break;
            }
        }
        let id = match matched_id {
            Some(id) => id,
            None => return Err(AuthError::Invalid),
        };

        let record = match self.get(&id) {
            Ok(Some(record)) => record,
            _ => return Err(AuthError::Invalid),
        };
        if record.revoked {
            return Err(AuthError::Revoked);
        }
        if let Some(expires_at) = record.expires_at {
            if now_seconds() >= expires_at {
                return Err(AuthError::Expired);
            }
        }
        if let Ok(connection) = self.lock() {
            let _ = connection.execute(
                "UPDATE clients SET last_used_at = ?2 WHERE id = ?1",
                params![id, now_seconds()],
            );
        }
        let permissions = {
            let connection = match self.lock() {
                Ok(connection) => connection,
                Err(_) => return Err(AuthError::Invalid),
            };
            let value: String = match connection.query_row(
                "SELECT permissions FROM clients WHERE id = ?1",
                [&id],
                |row| row.get(0),
            ) {
                Ok(value) => value,
                Err(_) => return Err(AuthError::Invalid),
            };
            match serde_json::from_str(&value) {
                Ok(permissions) => permissions,
                Err(_) => return Err(AuthError::Invalid),
            }
        };
        Ok((record, permissions))
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, String> {
        self.connection
            .lock()
            .map_err(|_| "client store lock poisoned".to_string())
    }
}

fn read_record(row: &rusqlite::Row<'_>) -> Result<ClientRecord, rusqlite::Error> {
    let permissions_json: String = row.get(2)?;
    let permissions = serde_json::from_str(&permissions_json).unwrap_or_default();
    Ok(ClientRecord {
        id: row.get(0)?,
        name: row.get(1)?,
        permissions,
        created_at: row.get(3)?,
        expires_at: row.get(4)?,
        revoked: row.get::<_, i64>(5)? != 0,
        last_used_at: row.get(6)?,
    })
}

fn hash_token(salt: &str, token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(b":");
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}

fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    rand::rngs::OsRng.fill_bytes(&mut buffer);
    hex::encode(buffer)
}

pub fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permissions::ClientPermissions;
    use crate::test_support::TempPrivateDir;

    fn temp_store() -> (ClientStore, TempPrivateDir) {
        let dir = TempPrivateDir::new("client-store");
        let store = ClientStore::new(&dir.file("clients.sqlite3")).unwrap();
        (store, dir)
    }

    #[test]
    fn created_token_is_returned_once_and_authenticates() {
        let (store, path) = temp_store();
        let permissions = ClientPermissions {
            status: true,
            chat: true,
            ..ClientPermissions::default()
        };
        let created = store.create("test", &permissions, None).unwrap();
        assert_eq!(created.token.len(), 64);
        let (record, granted) = store.authenticate(&created.token).unwrap();
        assert_eq!(record.id, created.record.id);
        assert!(granted.chat);
        assert!(!granted.clients);
        drop(path);
    }

    #[test]
    fn rotation_invalidates_old_token() {
        let (store, path) = temp_store();
        let created = store
            .create("test", &ClientPermissions::default(), None)
            .unwrap();
        let rotated = store.rotate(&created.record.id).unwrap();
        assert_ne!(rotated, created.token);
        assert!(matches!(
            store.authenticate(&created.token),
            Err(AuthError::Invalid)
        ));
        assert!(store.authenticate(&rotated).is_ok());
        drop(path);
    }

    #[test]
    fn delete_reports_unknown_clients() {
        let (store, path) = temp_store();
        assert!(store.delete("missing-client").is_err());
        let created = store
            .create("test", &ClientPermissions::default(), None)
            .unwrap();
        assert!(store.delete(&created.record.id).is_ok());
        drop(path);
    }

    #[test]
    fn credential_guard_tracks_rotation_and_revocation() {
        let (store, path) = temp_store();
        let created = store
            .create("test", &ClientPermissions::default(), None)
            .unwrap();
        assert!(store.is_credential_current(&created.record.id, &created.token));
        let rotated = store.rotate(&created.record.id).unwrap();
        assert!(!store.is_credential_current(&created.record.id, &created.token));
        assert!(store.is_credential_current(&created.record.id, &rotated));
        store.revoke(&created.record.id).unwrap();
        assert!(!store.is_credential_current(&created.record.id, &rotated));
        drop(path);
    }

    #[test]
    fn revocation_blocks_authentication() {
        let (store, path) = temp_store();
        let created = store
            .create("test", &ClientPermissions::default(), None)
            .unwrap();
        store.revoke(&created.record.id).unwrap();
        // Revocation clears the stored hash, so the token is simply invalid.
        assert!(store.authenticate(&created.token).is_err());
        assert!(store.get(&created.record.id).unwrap().unwrap().revoked);
        drop(path);
    }

    #[cfg(unix)]
    #[test]
    fn insecure_existing_credential_store_is_rejected() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempPrivateDir::new("insecure-client-store");
        let path = dir.file("clients.sqlite3");
        std::fs::write(&path, b"not-a-database").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

        let error = ClientStore::new(&path)
            .err()
            .expect("insecure credential store must be rejected");
        assert!(error.contains("0600"), "{error}");
        assert!(error.contains("0644"), "{error}");
    }
}
