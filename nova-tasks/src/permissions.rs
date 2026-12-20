use crate::errors::TaskError;
#[cfg(unix)]
use crate::paths::path_identities;
use crate::paths::{
    authorize_path, hash_action, normalize_trusted_dir, normalize_trusted_dir_path, path_strings,
};
use crate::store::TaskStore;
use crate::types::{
    now_seconds, ActionRequest, Permission, PermissionDecision, PermissionSettings,
};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Component, PathBuf};
use std::sync::RwLock;

const TRUSTED_SETTING: &str = "trusted_directories";
const OVERRIDES_SETTING: &str = "permission_overrides";
const SAFE_PROGRAMS: &[&str] = &["git", "cargo", "npm", "node", "python", "python3", "pwsh"];

pub struct PermissionCheck {
    pub decision: PermissionDecision,
    pub action_hash: String,
    /// True when a matching approved action for this exact input already exists.
    pub approved_action: bool,
    pub reason: String,
    pub affected_paths: Vec<String>,
    pub expected_result: String,
    pub reversible: bool,
}

pub struct PermissionManager {
    store: std::sync::Arc<TaskStore>,
    state: RwLock<PermissionSettings>,
}

impl PermissionManager {
    pub fn new(
        store: std::sync::Arc<TaskStore>,
        initial_directories: Vec<PathBuf>,
    ) -> Result<Self, TaskError> {
        let mut trusted: Vec<PathBuf> = store.get_setting(TRUSTED_SETTING, Vec::new())?;
        if trusted.is_empty() {
            for dir in initial_directories {
                if dir.is_dir() {
                    if let Ok(canonical) = normalize_trusted_dir_path(&dir) {
                        if !trusted.contains(&canonical) {
                            trusted.push(canonical);
                        }
                    }
                }
            }
            store.set_setting(TRUSTED_SETTING, &trusted)?;
        }
        let overrides: HashMap<String, PermissionDecision> =
            store.get_setting(OVERRIDES_SETTING, HashMap::new())?;
        Ok(Self {
            store,
            state: RwLock::new(PermissionSettings {
                trusted_directories: trusted,
                overrides,
            }),
        })
    }

    pub fn settings(&self) -> PermissionSettings {
        self.state.read().expect("permission lock poisoned").clone()
    }

    pub fn trusted_directories(&self) -> Vec<PathBuf> {
        self.state
            .read()
            .expect("permission lock poisoned")
            .trusted_directories
            .clone()
    }

    pub fn add_trusted_directory(&self, path: &str) -> Result<PathBuf, TaskError> {
        let canonical = normalize_trusted_dir(path)?;
        let mut state = self.state.write().expect("permission lock poisoned");
        if !state.trusted_directories.contains(&canonical) {
            state.trusted_directories.push(canonical.clone());
            self.store
                .set_setting(TRUSTED_SETTING, &state.trusted_directories)?;
        }
        Ok(canonical)
    }

    pub fn remove_trusted_directory(&self, path: &str) -> Result<bool, TaskError> {
        let target = normalize_trusted_dir(path)?;
        let mut state = self.state.write().expect("permission lock poisoned");
        let before = state.trusted_directories.len();
        state.trusted_directories.retain(|p| p != &target);
        let removed = state.trusted_directories.len() != before;
        if removed {
            self.store
                .set_setting(TRUSTED_SETTING, &state.trusted_directories)?;
        }
        Ok(removed)
    }

    pub fn set_decisions(
        &self,
        decisions: HashMap<String, PermissionDecision>,
    ) -> Result<(), TaskError> {
        for permission in decisions.keys() {
            if Permission::from_str(permission).is_none() {
                return Err(TaskError::Invalid(format!(
                    "unknown permission: {permission}"
                )));
            }
        }
        let mut state = self.state.write().expect("permission lock poisoned");
        state.overrides = decisions;
        self.store.set_setting(OVERRIDES_SETTING, &state.overrides)
    }

    pub fn check(
        &self,
        tool: &str,
        input: &Value,
        task_id: &str,
        step_id: &str,
        required_permissions: &[Permission],
    ) -> Result<PermissionCheck, TaskError> {
        let state = self.state.read().expect("permission lock poisoned");
        let trusted = &state.trusted_directories;
        let affected = affected_paths(tool, input, trusted)?;
        if !affected.is_empty() && trusted.is_empty() {
            return Err(TaskError::PermissionDenied(
                "no trusted directories are configured".to_string(),
            ));
        }

        let mut decision = PermissionDecision::Allow;
        for permission in required_permissions {
            let current = state
                .overrides
                .get(permission.as_str())
                .copied()
                .unwrap_or_else(|| {
                    if permission.default_requires_approval() {
                        PermissionDecision::RequireApproval
                    } else {
                        PermissionDecision::Allow
                    }
                });
            decision = stricter(decision, current);
        }

        let hash = action_hash(tool, input, required_permissions, &affected);
        let mut approved_action = false;
        if decision == PermissionDecision::RequireApproval
            && self.store.approved_action_exists(task_id, step_id, &hash)?
        {
            decision = PermissionDecision::Allow;
            approved_action = true;
        }

        Ok(PermissionCheck {
            decision,
            action_hash: hash,
            approved_action,
            reason: reason_for(tool),
            affected_paths: path_strings(&affected),
            expected_result: expected_result(tool).to_string(),
            reversible: matches!(tool, "fs.create_file" | "fs.move_file" | "fs.delete_file"),
        })
    }

    pub fn build_action_request(
        &self,
        tool: &str,
        input: &Value,
        task_id: &str,
        step_id: &str,
        required_permissions: &[Permission],
        check: &PermissionCheck,
    ) -> ActionRequest {
        ActionRequest {
            id: crate::types::now_seconds().to_string() + "-" + &check.action_hash,
            task_id: task_id.to_string(),
            step_id: step_id.to_string(),
            tool: tool.to_string(),
            action_hash: check.action_hash.clone(),
            reason: check.reason.clone(),
            affected_paths: check.affected_paths.clone(),
            expected_result: check.expected_result.clone(),
            reversible: check.reversible,
            input: input.clone(),
            required_permissions: required_permissions.to_vec(),
            created_at: now_seconds(),
        }
    }
}

fn stricter(current: PermissionDecision, next: PermissionDecision) -> PermissionDecision {
    match (current, next) {
        (PermissionDecision::Deny, _) | (_, PermissionDecision::Deny) => PermissionDecision::Deny,
        (PermissionDecision::RequireApproval, _) | (_, PermissionDecision::RequireApproval) => {
            PermissionDecision::RequireApproval
        }
        _ => PermissionDecision::Allow,
    }
}

/// Relative programs must be a bare allowlisted executable name. Absolute
/// programs are allowed only when they resolve inside a trusted directory.
pub fn validate_program(program: &str) -> Result<(), TaskError> {
    let path = PathBuf::from(program);
    if path.is_absolute() {
        return Ok(());
    }
    let mut components = path.components();
    let name = match (components.next(), components.next()) {
        (Some(Component::Normal(name)), None) => match name.to_str() {
            Some(name) => name.to_string(),
            None => {
                return Err(TaskError::PermissionDenied(format!(
                    "program name is not valid UTF-8: {program}"
                )))
            }
        },
        _ => {
            return Err(TaskError::PermissionDenied(format!(
                "program must be a bare allowlisted name or an absolute trusted path: {program}"
            )))
        }
    };
    if SAFE_PROGRAMS.contains(&name.as_str()) {
        Ok(())
    } else {
        Err(TaskError::PermissionDenied(format!(
            "program is not in the safe allowlist: {program}"
        )))
    }
}

pub fn action_hash(
    tool: &str,
    input: &Value,
    permissions: &[Permission],
    affected: &[PathBuf],
) -> String {
    let permission_text = permissions
        .iter()
        .map(|p| p.as_str())
        .collect::<Vec<_>>()
        .join(",");
    // Windows keeps the historic hash shape so existing approvals remain
    // valid. Unix length-prefixes each byte-preserving identity so distinct
    // non-UTF-8 names, comma-containing names and \x1f-containing names cannot
    // collide through delimiter joining.
    #[cfg(unix)]
    let path_text = path_identities(affected)
        .iter()
        .map(|identity| format!("{}:{identity}", identity.len()))
        .collect::<Vec<_>>()
        .join("\u{1f}");
    #[cfg(not(unix))]
    let path_text = path_strings(affected).join(",");
    hash_action(&[
        tool,
        &serde_json::to_string(input).unwrap_or_default(),
        &permission_text,
        &path_text,
    ])
}

fn affected_paths(
    tool: &str,
    input: &Value,
    trusted: &[PathBuf],
) -> Result<Vec<PathBuf>, TaskError> {
    let mut paths = Vec::new();
    let string_fields: &[&str] = match tool {
        "fs.list_directory" | "fs.read_file" | "fs.search_files" | "fs.stat" | "fs.create_file"
        | "fs.edit_file" | "fs.delete_file" => &["path"],
        "fs.move_file" => &["from", "to"],
        "project.inspect" | "project.git_status" | "project.summarize" => &["path"],
        "command.execute" => &["cwd"],
        _ => &[],
    };
    for field in string_fields {
        if let Some(value) = input.get(*field).and_then(Value::as_str) {
            paths.push(authorize_path(value, trusted)?);
        }
    }

    if tool == "command.execute" {
        if let Some(program) = input.get("program").and_then(Value::as_str) {
            validate_program(program)?;
            if PathBuf::from(program).is_absolute() {
                paths.push(authorize_path(program, trusted)?);
            }
        }
        if let Some(args) = input.get("args").and_then(Value::as_array) {
            for arg in args.iter().filter_map(Value::as_str) {
                let arg_path = PathBuf::from(arg);
                if arg_path.is_absolute() {
                    paths.push(authorize_path(arg, trusted)?);
                } else if arg_path
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    return Err(TaskError::PermissionDenied(
                        "command arguments must not traverse outside trusted directories"
                            .to_string(),
                    ));
                }
            }
        }
    }
    Ok(paths)
}

fn reason_for(tool: &str) -> String {
    match tool {
        "fs.create_file" => "Create a new file inside a trusted directory.".to_string(),
        "fs.edit_file" => "Modify an existing file inside a trusted directory.".to_string(),
        "fs.move_file" => "Move or rename a file inside trusted directories.".to_string(),
        "fs.delete_file" => "Move a file inside a trusted directory to the trash.".to_string(),
        "command.execute" => {
            "Run a fixed, non-shell command with recorded arguments and output.".to_string()
        }
        _ => format!("Execute the registered tool {tool}."),
    }
}

fn expected_result(tool: &str) -> &'static str {
    match tool {
        "fs.create_file" => "The requested file is created and verified.",
        "fs.edit_file" => "The requested replacement is applied and verified.",
        "fs.move_file" => "The source is moved to the approved destination.",
        "fs.delete_file" => "The approved file is moved to the trash.",
        "command.execute" => "Stdout, stderr, and exit code are captured.",
        _ => "The requested read-only operation returns structured data.",
    }
}
