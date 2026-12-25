use serde::{Deserialize, Serialize};

/// API access granted to one client. These only gate transport access; task
/// permissions, trusted directories, approvals, privacy consent, and
/// delegation limits remain independently authoritative in the engine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientPermissions {
    pub status: bool,
    pub models: bool,
    pub chat: bool,
    pub memory_read: bool,
    pub memory_write: bool,
    pub tasks: bool,
    pub execute: bool,
    pub approvals: bool,
    pub config: bool,
    pub clients: bool,
    pub dashboard: bool,
    pub engine_control: bool,
    /// Cloud provider settings and API keys (write-only).
    pub providers: bool,
}

impl ClientPermissions {
    pub const ALL_NAMES: &'static [&'static str] = &[
        "status",
        "models",
        "chat",
        "memory_read",
        "memory_write",
        "tasks",
        "execute",
        "approvals",
        "config",
        "clients",
        "dashboard",
        "engine_control",
        "providers",
    ];

    pub fn from_names(names: &[String]) -> Result<Self, String> {
        let mut permissions = Self::default();
        for name in names {
            match name.as_str() {
                "status" => permissions.status = true,
                "models" => permissions.models = true,
                "chat" => permissions.chat = true,
                "memory_read" => permissions.memory_read = true,
                "memory_write" => permissions.memory_write = true,
                "tasks" => permissions.tasks = true,
                "execute" => permissions.execute = true,
                "approvals" => permissions.approvals = true,
                "config" => permissions.config = true,
                "clients" => permissions.clients = true,
                "dashboard" => permissions.dashboard = true,
                "engine_control" => permissions.engine_control = true,
                "providers" => permissions.providers = true,
                other => {
                    return Err(format!(
                        "unknown client permission '{other}'; valid values: {}",
                        Self::ALL_NAMES.join(", ")
                    ))
                }
            }
        }
        Ok(permissions)
    }

    pub fn names(&self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.status {
            names.push("status");
        }
        if self.models {
            names.push("models");
        }
        if self.chat {
            names.push("chat");
        }
        if self.memory_read {
            names.push("memory_read");
        }
        if self.memory_write {
            names.push("memory_write");
        }
        if self.tasks {
            names.push("tasks");
        }
        if self.execute {
            names.push("execute");
        }
        if self.approvals {
            names.push("approvals");
        }
        if self.config {
            names.push("config");
        }
        if self.clients {
            names.push("clients");
        }
        if self.dashboard {
            names.push("dashboard");
        }
        if self.engine_control {
            names.push("engine_control");
        }
        if self.providers {
            names.push("providers");
        }
        names
    }
}

/// Sentinel for routes that have no explicit permission mapping. No client can
/// hold this value, so unknown endpoints fail closed until they are reviewed.
pub const DENIED_PERMISSION: &str = "__denied__";

/// Minimum client permission for an API route. Public routes return None.
/// Unknown routes are denied so new endpoints are not exposed accidentally.
pub fn required_permission(method: &str, path: &str) -> Option<&'static str> {
    if path == "/health" || path == "/v1/runtime/health" || path == "/v1/runtime/ready" {
        return None;
    }
    if path == "/v1/status" || path == "/v1/events" {
        return Some("status");
    }
    if path.starts_with("/v1/clients") {
        return Some("clients");
    }
    if path == "/v1/developers/manifest" || path == "/v1/runtime/dashboard" {
        return Some("dashboard");
    }
    if path.starts_with("/v1/service/") {
        return Some("engine_control");
    }
    // Provider settings hold API keys: a dedicated permission that no other
    // permission implies.
    if path == "/v1/providers" || path.starts_with("/v1/providers/") {
        return Some("providers");
    }
    // The model guide describes the host's hardware, and downloads fill its
    // disk.
    if path == "/v1/model-guide" || path.starts_with("/v1/model-guide/") {
        return Some("config");
    }
    if path.starts_with("/v1/models") {
        return Some("models");
    }
    // Chat with file access runs file tools, like a task, and answering its
    // approvals is the same power as answering task approvals.
    if path == "/v1/chat/files" {
        return Some("execute");
    }
    if path == "/v1/chat/approve" {
        return Some("approvals");
    }
    // Saved chats are the owner's private history. They stay unavailable to
    // clients: permission to chat must not reveal earlier conversations.
    if path.starts_with("/v1/conversations") {
        return Some(DENIED_PERMISSION);
    }
    if path.starts_with("/v1/chat") {
        return Some("chat");
    }
    if path.starts_with("/v1/memory") {
        return Some(if method == "GET" {
            "memory_read"
        } else {
            "memory_write"
        });
    }
    if path.starts_with("/v1/tasks") {
        if path == "/v1/tasks/approvals" || path.contains("/approvals/") {
            return Some("approvals");
        }
        // Tool boundaries are server-wide security settings. A task executor
        // must not be able to widen its own permissions or trusted paths.
        if path == "/v1/tasks/permissions" || path.starts_with("/v1/tasks/permissions/") {
            return Some("config");
        }
        return Some(if method == "GET" { "tasks" } else { "execute" });
    }
    if path.starts_with("/v1/intelligence") {
        return Some(if method == "GET" { "status" } else { "config" });
    }
    if path.starts_with("/v1/notifications") {
        return Some("status");
    }
    if path.starts_with("/v1/privacy")
        || path.starts_with("/v1/improvement")
        || path.starts_with("/v1/automation")
        || path.starts_with("/v1/scheduler")
        || path.starts_with("/v1/events/monitors")
    {
        return Some("config");
    }
    Some(DENIED_PERMISSION)
}

pub fn has_permission(permissions: &ClientPermissions, required: &str) -> bool {
    match required {
        "status" => permissions.status,
        "models" => permissions.models,
        "chat" => permissions.chat,
        "memory_read" => permissions.memory_read,
        "memory_write" => permissions.memory_write,
        "tasks" => permissions.tasks,
        "execute" => permissions.execute,
        "approvals" => permissions.approvals,
        "config" => permissions.config,
        "clients" => permissions.clients,
        "dashboard" => permissions.dashboard,
        "engine_control" => permissions.engine_control,
        "providers" => permissions.providers,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_permissions_parse_explicit_names() {
        let names = vec!["status".to_string(), "memory_read".to_string()];
        let permissions = ClientPermissions::from_names(&names).unwrap();
        assert!(permissions.status);
        assert!(permissions.memory_read);
        assert!(!permissions.memory_write);
        assert!(ClientPermissions::from_names(&["unknown".to_string()]).is_err());
    }

    #[test]
    fn routes_are_mapped_to_least_privilege() {
        assert_eq!(required_permission("GET", "/health"), None);
        assert_eq!(required_permission("GET", "/v1/chat"), Some("chat"));
        assert_eq!(required_permission("POST", "/v1/chat/files"), Some("execute"));
        assert_eq!(required_permission("POST", "/v1/chat/approve"), Some("approvals"));
        assert_eq!(required_permission("POST", "/v1/chat/cancel"), Some("chat"));
        for path in ["/v1/model-guide", "/v1/model-guide/downloads"] {
            assert_eq!(required_permission("POST", path), Some("config"));
        }
        for path in ["/v1/conversations", "/v1/conversations/c1"] {
            assert_eq!(required_permission("GET", path), Some(DENIED_PERMISSION));
        }
        assert_eq!(
            required_permission("GET", "/v1/memory"),
            Some("memory_read")
        );
        assert_eq!(
            required_permission("POST", "/v1/memory"),
            Some("memory_write")
        );
        assert_eq!(
            required_permission("GET", "/v1/tasks/approvals"),
            Some("approvals")
        );
        assert_eq!(
            required_permission("POST", "/v1/tasks/id/approvals/a/approve"),
            Some("approvals")
        );
        assert_eq!(
            required_permission("POST", "/v1/tasks/permissions"),
            Some("config")
        );
        assert_eq!(
            required_permission("POST", "/v1/tasks/permissions/trusted"),
            Some("config")
        );
        assert_eq!(required_permission("GET", "/v1/clients"), Some("clients"));
        assert_eq!(
            required_permission("GET", "/v1/providers"),
            Some("providers")
        );
        assert_eq!(
            required_permission("PUT", "/v1/providers/custom:router"),
            Some("providers")
        );
        assert_eq!(
            required_permission("POST", "/v1/providers/openai/test"),
            Some("providers")
        );
        assert_eq!(
            required_permission("GET", "/v1/providersx"),
            Some(DENIED_PERMISSION)
        );
        let config_only = ClientPermissions {
            config: true,
            ..ClientPermissions::default()
        };
        assert!(!has_permission(&config_only, "providers"));
        assert_eq!(
            ClientPermissions::from_names(&["providers".to_string()])
                .unwrap()
                .names(),
            vec!["providers"]
        );
        assert_eq!(
            required_permission("GET", "/v1/unknown/route"),
            Some(DENIED_PERMISSION)
        );
        assert!(!has_permission(
            &ClientPermissions::default(),
            DENIED_PERMISSION
        ));
    }

    #[test]
    fn permissions_do_not_imply_each_other() {
        let permissions = ClientPermissions {
            status: true,
            ..ClientPermissions::default()
        };
        assert!(has_permission(&permissions, "status"));
        assert!(!has_permission(&permissions, "execute"));
        assert!(!has_permission(&permissions, "clients"));
    }
}
