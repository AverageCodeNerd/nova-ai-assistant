use super::{ToolContext, ToolHandler, ToolRegistry};
use crate::errors::TaskError;
use crate::paths::{authorize_path, authorize_path_buf, path_label};
use crate::permissions::validate_program;
use crate::system_info::{DiskSpace, NativeSystemInfo, ProcessSnapshot, SystemInfoBackend};
use crate::types::{Permission, ToolDefinition};
use crate::validation::{object_schema, string_schema};
use async_trait::async_trait;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

struct FsList;
struct FsRead;
struct FsSearch;
struct FsStat;
struct FsCreate;
struct FsEdit;
struct FsMove;
struct FsDelete;
struct SystemInfo;
struct SystemDisk {
    backend: Arc<dyn SystemInfoBackend>,
}
struct SystemDateTime;
struct SystemProcesses {
    backend: Arc<dyn SystemInfoBackend>,
}
struct ProjectInspect;
struct ProjectGitStatus;
struct ProjectSummarize;
struct CommandExecute;

pub fn register_all(registry: &ToolRegistry) -> Result<(), TaskError> {
    let path_property = string_schema(1);
    let from_property = string_schema(1);
    let to_property = string_schema(1);

    registry.register(
        ToolDefinition::new(
            "fs.list_directory",
            "List entries in an authorized directory.",
        )
        .permissions(vec![Permission::FsList])
        .schemas(
            object_schema(properties([("path", path_property.clone())]), vec!["path"]),
            json!({ "type": "object", "required": ["entries"] }),
        ),
        Box::new(FsList),
    )?;
    registry.register(
        ToolDefinition::new(
            "fs.read_file",
            "Read a UTF-8 file from an authorized directory.",
        )
        .permissions(vec![Permission::FsRead])
        .schemas(
            object_schema(
                properties([
                    ("path", path_property.clone()),
                    ("max_bytes", json!({ "type": "integer" })),
                ]),
                vec!["path"],
            ),
            json!({ "type": "object", "required": ["content"] }),
        ),
        Box::new(FsRead),
    )?;
    registry.register(
        ToolDefinition::new(
            "fs.search_files",
            "Search file paths inside an authorized directory.",
        )
        .permissions(vec![Permission::FsSearch])
        .schemas(
            object_schema(
                properties([
                    ("path", path_property.clone()),
                    ("pattern", string_schema(1)),
                    ("max_results", json!({ "type": "integer" })),
                    ("max_depth", json!({ "type": "integer" })),
                ]),
                vec!["path", "pattern"],
            ),
            json!({ "type": "object", "required": ["matches"] }),
        ),
        Box::new(FsSearch),
    )?;
    registry.register(
        ToolDefinition::new("fs.stat", "Inspect metadata for an authorized path.")
            .permissions(vec![Permission::FsRead])
            .schemas(
                object_schema(properties([("path", path_property.clone())]), vec!["path"]),
                json!({ "type": "object", "required": ["metadata"] }),
            ),
        Box::new(FsStat),
    )?;
    registry.register(
        ToolDefinition::new(
            "fs.create_file",
            "Create a file inside a trusted directory.",
        )
        .permissions(vec![Permission::FsCreate])
        .approval(true)
        .schemas(
            object_schema(
                properties([
                    ("path", path_property.clone()),
                    ("content", json!({ "type": "string" })),
                    ("overwrite", json!({ "type": "boolean" })),
                ]),
                vec!["path", "content"],
            ),
            json!({ "type": "object", "required": ["created"] }),
        ),
        Box::new(FsCreate),
    )?;
    registry.register(
        ToolDefinition::new(
            "fs.edit_file",
            "Replace text in a file inside a trusted directory.",
        )
        .permissions(vec![Permission::FsEdit])
        .approval(true)
        .schemas(
            object_schema(
                properties([
                    ("path", path_property.clone()),
                    ("find", string_schema(1)),
                    ("replace", json!({ "type": "string" })),
                ]),
                vec!["path", "find", "replace"],
            ),
            json!({ "type": "object", "required": ["edited"] }),
        ),
        Box::new(FsEdit),
    )?;
    registry.register(
        ToolDefinition::new(
            "fs.move_file",
            "Move or rename a file inside trusted directories.",
        )
        .permissions(vec![Permission::FsMove])
        .approval(true)
        .schemas(
            object_schema(
                properties([
                    ("from", from_property),
                    ("to", to_property),
                    ("overwrite", json!({ "type": "boolean" })),
                ]),
                vec!["from", "to"],
            ),
            json!({ "type": "object", "required": ["moved"] }),
        ),
        Box::new(FsMove),
    )?;
    registry.register(
        ToolDefinition::new(
            "fs.delete_file",
            "Move a file inside a trusted directory to the system trash.",
        )
        .permissions(vec![Permission::FsDelete])
        .approval(true)
        .schemas(
            object_schema(properties([("path", path_property)]), vec!["path"]),
            json!({ "type": "object", "required": ["deleted"] }),
        ),
        Box::new(FsDelete),
    )?;

    registry.register(
        ToolDefinition::new(
            "system.os_info",
            "Report local operating system information.",
        )
        .permissions(vec![Permission::SystemInfo]),
        Box::new(SystemInfo),
    )?;
    registry.register(
        ToolDefinition::new(
            "system.disk_space",
            "Report available disk space for a path.",
        )
        .permissions(vec![Permission::SystemDisk])
        .schemas(
            object_schema(properties([("path", string_schema(1))]), vec!["path"]),
            json!({ "type": "object" }),
        ),
        Box::new(SystemDisk {
            backend: Arc::new(NativeSystemInfo::default()),
        }),
    )?;
    registry.register(
        ToolDefinition::new("system.date_time", "Report the current local system time.")
            .permissions(vec![Permission::SystemInfo]),
        Box::new(SystemDateTime),
    )?;
    registry.register(
        ToolDefinition::new(
            "system.processes",
            "List a limited number of running applications.",
        )
        .permissions(vec![Permission::SystemProcess])
        .schemas(
            object_schema(
                properties([("limit", json!({ "type": "integer" }))]),
                vec![],
            ),
            json!({ "type": "object" }),
        ),
        Box::new(SystemProcesses {
            backend: Arc::new(NativeSystemInfo::default()),
        }),
    )?;

    registry.register(
        ToolDefinition::new("project.inspect", "Inspect a project directory structure.")
            .permissions(vec![Permission::ProjectInspect])
            .schemas(
                object_schema(properties([("path", string_schema(1))]), vec!["path"]),
                json!({ "type": "object" }),
            ),
        Box::new(ProjectInspect),
    )?;
    registry.register(
        ToolDefinition::new("project.git_status", "Read local Git status for a project.")
            .permissions(vec![Permission::ProjectInspect])
            .schemas(
                object_schema(properties([("path", string_schema(1))]), vec!["path"]),
                json!({ "type": "object" }),
            ),
        Box::new(ProjectGitStatus),
    )?;
    registry.register(
        ToolDefinition::new(
            "project.summarize",
            "Summarize project contents and structure.",
        )
        .permissions(vec![Permission::ProjectInspect])
        .schemas(
            object_schema(properties([("path", string_schema(1))]), vec!["path"]),
            json!({ "type": "object" }),
        ),
        Box::new(ProjectSummarize),
    )?;

    registry.register(
        ToolDefinition::new(
            "command.execute",
            "Run a fixed non-shell command with explicit approval for every invocation.",
        )
        .permissions(vec![Permission::CommandExecute])
        .approval(true)
        .timeout(30_000)
        .schemas(
            object_schema(
                properties([
                    ("program", string_schema(1)),
                    (
                        "args",
                        json!({ "type": "array", "items": { "type": "string" } }),
                    ),
                    ("cwd", string_schema(1)),
                ]),
                vec!["program", "cwd"],
            ),
            json!({ "type": "object", "required": ["stdout", "stderr", "exit_code"] }),
        ),
        Box::new(CommandExecute),
    )?;

    Ok(())
}

fn properties(values: impl IntoIterator<Item = (&'static str, Value)>) -> Map<String, Value> {
    values
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
}

fn path_arg(input: &Value, field: &str, ctx: &ToolContext) -> Result<PathBuf, TaskError> {
    let value = input
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| TaskError::Invalid(format!("{field} is required")))?;
    authorize_path(value, &ctx.trusted_directories)
}

#[async_trait]
impl ToolHandler for FsList {
    async fn execute(&self, ctx: ToolContext, input: Value) -> Result<Value, TaskError> {
        let path = path_arg(&input, "path", &ctx)?;
        if !path.is_dir() {
            return Err(TaskError::Invalid("path is not a directory".to_string()));
        }
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(&path)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            if file_type.is_symlink() {
                continue;
            }
            let metadata = entry.metadata()?;
            entries.push(json!({
                "name": path_label(Path::new(&entry.file_name())),
                "path": path_label(&entry.path()),
                "kind": if file_type.is_dir() { "directory" } else if file_type.is_file() { "file" } else { "other" },
                "size": metadata.len(),
            }));
        }
        entries.sort_by(|a, b| {
            a["path"]
                .as_str()
                .unwrap_or_default()
                .cmp(b["path"].as_str().unwrap_or_default())
        });
        Ok(json!({ "path": path_label(&path), "entries": entries }))
    }
}

#[async_trait]
impl ToolHandler for FsRead {
    async fn execute(&self, ctx: ToolContext, input: Value) -> Result<Value, TaskError> {
        let path = path_arg(&input, "path", &ctx)?;
        if !path.is_file() {
            return Err(TaskError::Invalid("path is not a file".to_string()));
        }
        let max_bytes = input
            .get("max_bytes")
            .and_then(Value::as_u64)
            .unwrap_or(1_048_576)
            .min(4_194_304);
        let bytes = std::fs::read(&path)?;
        let truncated = bytes.len() as u64 > max_bytes;
        let bytes = &bytes[..(bytes.len().min(max_bytes as usize))];
        Ok(json!({
            "path": path_label(&path),
            "content": String::from_utf8_lossy(bytes),
            "truncated": truncated,
        }))
    }
}

#[async_trait]
impl ToolHandler for FsSearch {
    async fn execute(&self, ctx: ToolContext, input: Value) -> Result<Value, TaskError> {
        let root = path_arg(&input, "path", &ctx)?;
        let pattern = input
            .get("pattern")
            .and_then(Value::as_str)
            .ok_or_else(|| TaskError::Invalid("pattern is required".to_string()))?;
        let max_results = input
            .get("max_results")
            .and_then(Value::as_u64)
            .unwrap_or(100)
            .min(500);
        let max_depth = input
            .get("max_depth")
            .and_then(Value::as_u64)
            .unwrap_or(6)
            .min(12);
        let mut matches = Vec::new();
        search_dir(
            &root,
            pattern,
            0,
            max_depth,
            max_results as usize,
            &mut matches,
            &ctx.trusted_directories,
        )?;
        Ok(json!({ "root": path_label(&root), "matches": matches }))
    }
}

fn search_dir(
    dir: &Path,
    pattern: &str,
    depth: u64,
    max_depth: u64,
    max_results: usize,
    out: &mut Vec<Value>,
    trusted: &[PathBuf],
) -> Result<(), TaskError> {
    if depth > max_depth || out.len() >= max_results {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        if out.len() >= max_results {
            break;
        }
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        let Ok(authorized) = authorize_path_buf(&path, trusted) else {
            continue;
        };
        if path_label(&authorized).contains(pattern) {
            out.push(json!({
                "path": path_label(&authorized),
                "kind": if file_type.is_dir() { "directory" } else { "file" },
            }));
        }
        if file_type.is_dir() {
            search_dir(
                &authorized,
                pattern,
                depth + 1,
                max_depth,
                max_results,
                out,
                trusted,
            )?;
        }
    }
    Ok(())
}

#[async_trait]
impl ToolHandler for FsStat {
    async fn execute(&self, ctx: ToolContext, input: Value) -> Result<Value, TaskError> {
        let path = path_arg(&input, "path", &ctx)?;
        let metadata = std::fs::symlink_metadata(&path)?;
        let modified = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64);
        Ok(json!({
            "path": path_label(&path),
            "metadata": {
                "exists": true,
                "is_file": metadata.is_file(),
                "is_dir": metadata.is_dir(),
                "is_symlink": metadata.file_type().is_symlink(),
                "size": metadata.len(),
                "modified_unix": modified,
            }
        }))
    }
}

#[async_trait]
impl ToolHandler for FsCreate {
    async fn execute(&self, ctx: ToolContext, input: Value) -> Result<Value, TaskError> {
        let path = path_arg(&input, "path", &ctx)?;
        let content = input
            .get("content")
            .and_then(Value::as_str)
            .ok_or_else(|| TaskError::Invalid("content is required".to_string()))?;
        let overwrite = input
            .get("overwrite")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if path.exists() && !overwrite {
            return Err(TaskError::Conflict("file already exists".to_string()));
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, content)?;
        Ok(json!({ "created": true, "path": path_label(&path) }))
    }
}

#[async_trait]
impl ToolHandler for FsEdit {
    async fn execute(&self, ctx: ToolContext, input: Value) -> Result<Value, TaskError> {
        let path = path_arg(&input, "path", &ctx)?;
        let find = input
            .get("find")
            .and_then(Value::as_str)
            .ok_or_else(|| TaskError::Invalid("find is required".to_string()))?;
        let replace = input
            .get("replace")
            .and_then(Value::as_str)
            .ok_or_else(|| TaskError::Invalid("replace is required".to_string()))?;
        let original = std::fs::read_to_string(&path)?;
        if !original.contains(find) {
            return Err(TaskError::Invalid("find text was not present".to_string()));
        }
        let updated = original.replacen(find, replace, 1);
        std::fs::write(&path, updated)?;
        Ok(json!({ "edited": true, "path": path_label(&path) }))
    }
}

#[async_trait]
impl ToolHandler for FsMove {
    async fn execute(&self, ctx: ToolContext, input: Value) -> Result<Value, TaskError> {
        let from = path_arg(&input, "from", &ctx)?;
        let to = path_arg(&input, "to", &ctx)?;
        let overwrite = input
            .get("overwrite")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if to.exists() && !overwrite {
            return Err(TaskError::Conflict(
                "destination already exists".to_string(),
            ));
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(&from, &to)?;
        Ok(json!({
            "moved": true,
            "from": path_label(&from),
            "to": path_label(&to),
        }))
    }
}

#[async_trait]
impl ToolHandler for FsDelete {
    async fn execute(&self, ctx: ToolContext, input: Value) -> Result<Value, TaskError> {
        let path = path_arg(&input, "path", &ctx)?;
        if path.is_dir() {
            return Err(TaskError::Invalid(
                "directory deletion is not supported".to_string(),
            ));
        }
        // Move to the system trash so the user can restore it. If the trash
        // is unavailable, fail rather than delete permanently.
        let target = path.clone();
        tokio::task::spawn_blocking(move || trash::delete(&target))
            .await
            .map_err(|e| TaskError::Tool(format!("trash task failed: {e}")))?
            .map_err(|e| TaskError::Tool(format!("could not move the file to the trash: {e}")))?;
        Ok(json!({ "deleted": true, "trashed": true, "path": path_label(&path) }))
    }
}

#[async_trait]
impl ToolHandler for SystemInfo {
    async fn execute(&self, _ctx: ToolContext, _input: Value) -> Result<Value, TaskError> {
        Ok(json!({
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "family": std::env::consts::FAMILY,
            "pointer_width": std::mem::size_of::<usize>() * 8,
            "endian": if cfg!(target_endian = "little") { "little" } else { "big" },
        }))
    }
}

#[async_trait]
impl ToolHandler for SystemDisk {
    async fn execute(&self, _ctx: ToolContext, input: Value) -> Result<Value, TaskError> {
        let path = input
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| TaskError::Invalid("path is required".to_string()))?;
        let space = disk_space(path, self.backend.as_ref())?;
        Ok(json!({
            "path": path,
            "available_bytes": space.available_bytes,
            "total_bytes": space.total_bytes,
            "free_bytes": space.free_bytes,
        }))
    }
}

fn disk_space(path: &str, backend: &dyn SystemInfoBackend) -> Result<DiskSpace, TaskError> {
    backend.disk_space(Path::new(path))
}

#[async_trait]
impl ToolHandler for SystemDateTime {
    async fn execute(&self, _ctx: ToolContext, _input: Value) -> Result<Value, TaskError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Ok(json!({
            "unix_seconds": now,
            "utc": format_utc(now),
        }))
    }
}

fn format_utc(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let seconds_of_day = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds_of_day / 3600,
        (seconds_of_day % 3600) / 60,
        seconds_of_day % 60
    )
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    (year, month, day)
}

#[async_trait]
impl ToolHandler for SystemProcesses {
    async fn execute(&self, _ctx: ToolContext, input: Value) -> Result<Value, TaskError> {
        let limit = input
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(25)
            .min(100) as usize;
        let snapshot = process_snapshot(limit, self.backend.as_ref())?;
        Ok(json!({
            "processes": snapshot.processes.iter().map(|process| json!({
                "name": process.name,
                "pid": process.pid,
            })).collect::<Vec<_>>(),
            "truncated": snapshot.truncated,
        }))
    }
}

fn process_snapshot(
    limit: usize,
    backend: &dyn SystemInfoBackend,
) -> Result<ProcessSnapshot, TaskError> {
    backend.processes(limit)
}

#[async_trait]
impl ToolHandler for ProjectInspect {
    async fn execute(&self, ctx: ToolContext, input: Value) -> Result<Value, TaskError> {
        let path = path_arg(&input, "path", &ctx)?;
        if !path.is_dir() {
            return Err(TaskError::Invalid(
                "project path is not a directory".to_string(),
            ));
        }
        let markers = [
            "Cargo.toml",
            "package.json",
            "pyproject.toml",
            "go.mod",
            "README.md",
            "README",
            ".git",
            "src",
            "tests",
        ];
        let detected: Vec<String> = markers
            .iter()
            .filter(|m| path.join(m).exists())
            .map(|m| m.to_string())
            .collect();
        let mut name = None;
        let package_json = path.join("package.json");
        if package_json.is_file() {
            if let Ok(value) =
                serde_json::from_str::<Value>(&std::fs::read_to_string(package_json)?)
            {
                name = value
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string);
            }
        }
        Ok(json!({
            "path": path_label(&path),
            "markers": detected,
            "package_name": name,
            "top_level": top_level_entries(&path)?,
        }))
    }
}

fn top_level_entries(path: &Path) -> Result<Vec<Value>, TaskError> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_symlink() {
            continue;
        }
        entries.push(json!({
            "name": path_label(Path::new(&entry.file_name())),
            "kind": if entry.file_type()?.is_dir() { "directory" } else { "file" },
        }));
    }
    entries.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or_default()
            .cmp(b["name"].as_str().unwrap_or_default())
    });
    Ok(entries)
}

#[async_trait]
impl ToolHandler for ProjectGitStatus {
    async fn execute(&self, ctx: ToolContext, input: Value) -> Result<Value, TaskError> {
        let path = path_arg(&input, "path", &ctx)?;
        if !path.join(".git").exists() {
            return Err(TaskError::Invalid(
                "path is not a Git repository".to_string(),
            ));
        }
        let output = tokio::process::Command::new("git")
            .args(["status", "--porcelain=v1", "--branch"])
            .current_dir(&path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await?;
        if !output.status.success() {
            return Err(TaskError::Tool(
                String::from_utf8_lossy(&output.stderr).to_string(),
            ));
        }
        Ok(json!({
            "path": path_label(&path),
            "status": String::from_utf8_lossy(&output.stdout),
        }))
    }
}

#[async_trait]
impl ToolHandler for ProjectSummarize {
    async fn execute(&self, ctx: ToolContext, input: Value) -> Result<Value, TaskError> {
        let path = path_arg(&input, "path", &ctx)?;
        let mut extensions: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        let mut file_count = 0usize;
        count_extensions(&path, &path, 0, 5, &mut extensions, &mut file_count)?;
        let top = top_level_entries(&path)?;
        Ok(json!({
            "path": path_label(&path),
            "file_count": file_count,
            "extensions": extensions,
            "top_level": top,
        }))
    }
}

fn count_extensions(
    root: &Path,
    dir: &Path,
    depth: u64,
    max_depth: u64,
    extensions: &mut std::collections::BTreeMap<String, usize>,
    file_count: &mut usize,
) -> Result<(), TaskError> {
    if depth > max_depth || *file_count >= 2_000 {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            count_extensions(root, &path, depth + 1, max_depth, extensions, file_count)?;
        } else if file_type.is_file() {
            *file_count += 1;
            let ext = path
                .extension()
                .map(|e| format!(".{}", path_label(Path::new(e))))
                .unwrap_or_else(|| "(none)".to_string());
            *extensions.entry(ext).or_insert(0) += 1;
        }
    }
    let _ = root;
    Ok(())
}

#[async_trait]
impl ToolHandler for CommandExecute {
    async fn execute(&self, ctx: ToolContext, input: Value) -> Result<Value, TaskError> {
        let program = input
            .get("program")
            .and_then(Value::as_str)
            .ok_or_else(|| TaskError::Invalid("program is required".to_string()))?;
        validate_program(program)?;
        if std::path::PathBuf::from(program).is_absolute() {
            authorize_path(program, &ctx.trusted_directories)?;
        }
        let args: Vec<String> =
            serde_json::from_value(input.get("args").cloned().unwrap_or_else(|| json!([])))?;
        let cwd = path_arg(&input, "cwd", &ctx)?;
        if !cwd.is_dir() {
            return Err(TaskError::Invalid("cwd is not a directory".to_string()));
        }
        let mut command = tokio::process::Command::new(program);
        command.args(&args).current_dir(&cwd);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|e| TaskError::Tool(format!("failed to start {program}: {e}")))?;
        use tokio::io::AsyncReadExt;
        let mut stdout_pipe = child
            .stdout
            .take()
            .ok_or_else(|| TaskError::Tool("missing stdout pipe".to_string()))?;
        let mut stderr_pipe = child
            .stderr
            .take()
            .ok_or_else(|| TaskError::Tool("missing stderr pipe".to_string()))?;
        let timeout = std::time::Duration::from_millis(ctx.command_timeout_ms.max(1));
        let run = async {
            let status = child.wait().await?;
            let mut stdout_bytes = Vec::new();
            let mut stderr_bytes = Vec::new();
            stdout_pipe.read_to_end(&mut stdout_bytes).await?;
            stderr_pipe.read_to_end(&mut stderr_bytes).await?;
            Ok::<_, std::io::Error>((status, stdout_bytes, stderr_bytes))
        };
        let (status, stdout_bytes, stderr_bytes) = tokio::select! {
            _ = ctx.cancellation.cancelled() => {
                let _ = child.start_kill();
                return Err(TaskError::Cancelled);
            }
            result = tokio::time::timeout(timeout, run) => {
                match result {
                    Ok(result) => result.map_err(|e| TaskError::Io(e.to_string()))?,
                    Err(_) => {
                        let _ = child.start_kill();
                        return Err(TaskError::Timeout(ctx.command_timeout_ms));
                    }
                }
            }
        };
        Ok(json!({
            "command": [{ "program": program, "args": args }],
            "cwd": path_label(&cwd),
            "stdout": String::from_utf8_lossy(&stdout_bytes),
            "stderr": String::from_utf8_lossy(&stderr_bytes),
            "exit_code": status.code(),
            "success": status.success(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::{SystemDisk, SystemProcesses, ToolContext, ToolHandler};
    use crate::errors::TaskError;
    use crate::system_info::{DiskSpace, ProcessSnapshot, SystemInfoBackend};
    use serde_json::json;
    use std::path::Path;
    use std::sync::Arc;

    struct FailingBackend;

    impl SystemInfoBackend for FailingBackend {
        fn disk_space(&self, _path: &Path) -> Result<DiskSpace, TaskError> {
            Err(TaskError::Unavailable("injected disk failure".to_string()))
        }

        fn processes(&self, _limit: usize) -> Result<ProcessSnapshot, TaskError> {
            Err(TaskError::Unavailable(
                "injected process failure".to_string(),
            ))
        }
    }

    fn context() -> ToolContext {
        ToolContext {
            task_id: "task".to_string(),
            step_id: "step".to_string(),
            trusted_directories: Vec::new(),
            working_directory: None,
            command_timeout_ms: 1_000,
            cancellation: Default::default(),
        }
    }

    #[tokio::test]
    async fn system_disk_tool_propagates_backend_failure_without_zero_values() {
        let tool = SystemDisk {
            backend: Arc::new(FailingBackend),
        };
        let error = tool
            .execute(context(), json!({ "path": "/tmp" }))
            .await
            .expect_err("backend failure must not become zero disk space");
        assert!(error.to_string().contains("injected disk failure"));
    }

    #[tokio::test]
    async fn system_processes_tool_propagates_backend_failure_without_empty_success() {
        let tool = SystemProcesses {
            backend: Arc::new(FailingBackend),
        };
        let error = tool
            .execute(context(), json!({ "limit": 5 }))
            .await
            .expect_err("backend failure must not become an empty process list");
        assert!(error.to_string().contains("injected process failure"));
    }
}
