use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

pub fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Draft,
    AwaitingApproval,
    Queued,
    Running,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl TaskStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::AwaitingApproval => "awaiting_approval",
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    Queued,
    Running,
    AwaitingApproval,
    Completed,
    Failed,
    Skipped,
    Cancelled,
}

impl StepStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Queued => "queued",
            Self::Running => "running",
            Self::AwaitingApproval => "awaiting_approval",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Permission {
    #[serde(rename = "fs.read")]
    FsRead,
    #[serde(rename = "fs.list")]
    FsList,
    #[serde(rename = "fs.search")]
    FsSearch,
    #[serde(rename = "fs.create")]
    FsCreate,
    #[serde(rename = "fs.edit")]
    FsEdit,
    #[serde(rename = "fs.move")]
    FsMove,
    #[serde(rename = "fs.delete")]
    FsDelete,
    #[serde(rename = "system.info")]
    SystemInfo,
    #[serde(rename = "system.disk")]
    SystemDisk,
    #[serde(rename = "system.process")]
    SystemProcess,
    #[serde(rename = "project.inspect")]
    ProjectInspect,
    #[serde(rename = "command.execute")]
    CommandExecute,
}

impl Permission {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FsRead => "fs.read",
            Self::FsList => "fs.list",
            Self::FsSearch => "fs.search",
            Self::FsCreate => "fs.create",
            Self::FsEdit => "fs.edit",
            Self::FsMove => "fs.move",
            Self::FsDelete => "fs.delete",
            Self::SystemInfo => "system.info",
            Self::SystemDisk => "system.disk",
            Self::SystemProcess => "system.process",
            Self::ProjectInspect => "project.inspect",
            Self::CommandExecute => "command.execute",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "fs.read" => Some(Self::FsRead),
            "fs.list" => Some(Self::FsList),
            "fs.search" => Some(Self::FsSearch),
            "fs.create" => Some(Self::FsCreate),
            "fs.edit" => Some(Self::FsEdit),
            "fs.move" => Some(Self::FsMove),
            "fs.delete" => Some(Self::FsDelete),
            "system.info" => Some(Self::SystemInfo),
            "system.disk" => Some(Self::SystemDisk),
            "system.process" => Some(Self::SystemProcess),
            "project.inspect" => Some(Self::ProjectInspect),
            "command.execute" => Some(Self::CommandExecute),
            _ => None,
        }
    }

    pub fn default_requires_approval(self) -> bool {
        matches!(
            self,
            Self::FsCreate | Self::FsEdit | Self::FsMove | Self::FsDelete | Self::CommandExecute
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
    pub output_schema: serde_json::Value,
    pub required_permissions: Vec<Permission>,
    pub approval_required: bool,
    pub timeout_ms: u64,
    pub cancellable: bool,
}

impl ToolDefinition {
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema: serde_json::json!({ "type": "object" }),
            output_schema: serde_json::json!({ "type": "object" }),
            required_permissions: Vec::new(),
            approval_required: false,
            timeout_ms: 30_000,
            cancellable: true,
        }
    }

    pub fn permissions(mut self, permissions: Vec<Permission>) -> Self {
        self.required_permissions = permissions;
        self
    }

    pub fn approval(mut self, required: bool) -> Self {
        self.approval_required = required;
        self
    }

    pub fn timeout(mut self, ms: u64) -> Self {
        self.timeout_ms = ms;
        self
    }

    pub fn schemas(mut self, input: serde_json::Value, output: serde_json::Value) -> Self {
        self.input_schema = input;
        self.output_schema = output;
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolExecution {
    pub tool: String,
    pub input: serde_json::Value,
    pub output: serde_json::Value,
    pub started_at: i64,
    pub completed_at: i64,
    pub duration_ms: u64,
    #[serde(default)]
    pub stdout: Option<String>,
    #[serde(default)]
    pub stderr: Option<String>,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratedStep {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default = "serde_json::Value::default")]
    pub input: serde_json::Value,
    #[serde(default)]
    pub expected_result: String,
    #[serde(default)]
    pub failure_conditions: Vec<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub required_permissions: Vec<Permission>,
    #[serde(default)]
    pub required_tools: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub objective: String,
    #[serde(default)]
    pub expected_outcome: String,
    pub steps: Vec<GeneratedStep>,
    #[serde(default)]
    pub required_tools: Vec<String>,
    #[serde(default)]
    pub required_permissions: Vec<Permission>,
    #[serde(default)]
    pub revision_of: Option<String>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub model: String,
}

impl Plan {
    pub fn is_circular(&self) -> bool {
        let mut by_id: HashMap<&str, &GeneratedStep> = HashMap::new();
        for step in &self.steps {
            by_id.insert(step.id.as_str(), step);
        }
        let mut visiting = std::collections::HashSet::new();
        let mut visited = std::collections::HashSet::new();
        fn visit(
            id: &str,
            by_id: &HashMap<&str, &GeneratedStep>,
            visiting: &mut std::collections::HashSet<String>,
            visited: &mut std::collections::HashSet<String>,
        ) -> bool {
            if visiting.contains(id) {
                return true;
            }
            if visited.contains(id) {
                return false;
            }
            visiting.insert(id.to_string());
            if let Some(step) = by_id.get(id) {
                for dep in &step.depends_on {
                    if visit(dep, by_id, visiting, visited) {
                        return true;
                    }
                }
            }
            visiting.remove(id);
            visited.insert(id.to_string());
            false
        }
        self.steps
            .iter()
            .any(|s| visit(&s.id, &by_id, &mut visiting, &mut visited))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskStep {
    #[serde(flatten)]
    pub plan: GeneratedStep,
    pub status: StepStatus,
    #[serde(default)]
    pub result: Option<serde_json::Value>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub attempt: u32,
    #[serde(default = "default_max_attempts")]
    pub max_attempts: u32,
    #[serde(default)]
    pub started_at: Option<i64>,
    #[serde(default)]
    pub completed_at: Option<i64>,
}

fn default_max_attempts() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorRecord {
    pub id: String,
    pub task_id: String,
    pub step_id: Option<String>,
    pub message: String,
    pub timestamp: i64,
    #[serde(default)]
    pub retryable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionRequest {
    pub id: String,
    pub task_id: String,
    pub step_id: String,
    pub tool: String,
    pub action_hash: String,
    pub reason: String,
    pub affected_paths: Vec<String>,
    pub expected_result: String,
    pub reversible: bool,
    pub input: serde_json::Value,
    pub required_permissions: Vec<Permission>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    Pending,
    Approved,
    Rejected,
    Consumed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredApproval {
    pub request: ActionRequest,
    pub status: ApprovalStatus,
    pub resolved_at: Option<i64>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub objective: String,
    #[serde(default)]
    pub plan: Option<Plan>,
    pub status: TaskStatus,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default)]
    pub started_at: Option<i64>,
    #[serde(default)]
    pub completed_at: Option<i64>,
    pub steps: Vec<TaskStep>,
    #[serde(default)]
    pub results: Vec<ToolExecution>,
    #[serde(default)]
    pub errors: Vec<ErrorRecord>,
    #[serde(default)]
    pub cancel_requested: bool,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub current_step_id: Option<String>,
    #[serde(default)]
    pub approval: Option<ActionRequest>,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub revision_count: u32,
    #[serde(default)]
    pub execution_owner: Option<String>,
    #[serde(default)]
    pub execution_claimed_at: Option<i64>,
}

impl Task {
    pub fn title(&self) -> String {
        let first = self
            .objective
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("Untitled task")
            .trim();
        first.chars().take(120).collect()
    }

    pub fn stage(&self) -> String {
        if let Some(step) = self
            .current_step_id
            .as_ref()
            .and_then(|id| self.steps.iter().find(|s| &s.plan.id == id))
        {
            return step.plan.title.clone();
        }
        match self.status {
            TaskStatus::Draft => "Draft".to_string(),
            TaskStatus::AwaitingApproval => "Awaiting approval".to_string(),
            TaskStatus::Queued => "Queued".to_string(),
            TaskStatus::Running => "Starting".to_string(),
            TaskStatus::Paused => "Paused".to_string(),
            TaskStatus::Completed => "Completed".to_string(),
            TaskStatus::Failed => "Failed".to_string(),
            TaskStatus::Cancelled => "Cancelled".to_string(),
        }
    }

    pub fn progress(&self) -> u8 {
        if self.steps.is_empty() {
            return if self.status == TaskStatus::Completed {
                100
            } else {
                0
            };
        }
        let done = self
            .steps
            .iter()
            .filter(|s| matches!(s.status, StepStatus::Completed | StepStatus::Skipped))
            .count();
        ((done as f32 / self.steps.len() as f32) * 100.0).round() as u8
    }

    /// Returns the next step whose prerequisites all completed, in plan order.
    pub fn next_executable_step(&self) -> Option<String> {
        let completed: std::collections::HashSet<&str> = self
            .steps
            .iter()
            .filter(|s| s.status == StepStatus::Completed)
            .map(|s| s.plan.id.as_str())
            .collect();
        self.steps
            .iter()
            .find(|s| {
                matches!(s.status, StepStatus::Pending | StepStatus::Queued)
                    && s.plan
                        .depends_on
                        .iter()
                        .all(|d| completed.contains(d.as_str()))
            })
            .map(|s| s.plan.id.clone())
    }

    pub fn all_steps_finished(&self) -> bool {
        self.steps.iter().all(|s| {
            matches!(
                s.status,
                StepStatus::Completed
                    | StepStatus::Skipped
                    | StepStatus::Failed
                    | StepStatus::Cancelled
            )
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskEvent {
    pub id: String,
    pub task_id: String,
    pub timestamp: i64,
    pub kind: String,
    pub message: String,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionSettings {
    pub trusted_directories: Vec<PathBuf>,
    #[serde(default)]
    pub overrides: HashMap<String, PermissionDecision>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDecision {
    Allow,
    RequireApproval,
    Deny,
}

impl PermissionDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::RequireApproval => "require_approval",
            Self::Deny => "deny",
        }
    }
}
