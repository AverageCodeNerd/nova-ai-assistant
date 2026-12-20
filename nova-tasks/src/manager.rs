use crate::cancellation::CancellationToken;
use crate::errors::TaskError;
use crate::permissions::{PermissionCheck, PermissionManager};
use crate::planner::Planner;
use crate::store::TaskStore;
use crate::tools::{register_builtin_tools, ToolContext, ToolHandler, ToolRegistry};
use crate::types::{
    now_seconds, ActionRequest, ApprovalStatus, ErrorRecord, GeneratedStep, PermissionDecision,
    PermissionSettings,
    Plan, StepStatus, StoredApproval, Task, TaskEvent, TaskStatus, ToolExecution,
};
use nova_models::ModelProvider;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};
use tokio::task::JoinHandle;
use uuid::Uuid;

pub trait TaskEventSink: Send + Sync {
    fn emit(&self, event: TaskEvent);
}

pub struct NoopEventSink;
impl TaskEventSink for NoopEventSink {
    fn emit(&self, _event: TaskEvent) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeState {
    Idle,
    Busy,
    Paused,
}

pub trait RuntimeStateSink: Send + Sync {
    fn set_state(&self, state: RuntimeState);
}

pub struct NoopRuntimeStateSink;
impl RuntimeStateSink for NoopRuntimeStateSink {
    fn set_state(&self, _state: RuntimeState) {}
}

/// Result of checking a chat tool call.
#[derive(Debug, Clone)]
pub struct ChatToolCheck {
    pub decision: PermissionDecision,
    pub affected_paths: Vec<String>,
    pub reason: String,
    pub reversible: bool,
}

#[derive(Clone)]
pub struct TaskManagerConfig {
    pub db_path: PathBuf,
    pub owner_id: String,
    pub command_timeout_ms: u64,
    pub max_plan_revisions: u32,
    pub trusted_directories: Vec<PathBuf>,
    pub default_model: Option<String>,
}

impl Default for TaskManagerConfig {
    fn default() -> Self {
        Self {
            db_path: PathBuf::from("tasks.db"),
            owner_id: Uuid::new_v4().to_string(),
            command_timeout_ms: 30_000,
            max_plan_revisions: 3,
            trusted_directories: Vec::new(),
            default_model: None,
        }
    }
}

pub struct TaskManager {
    store: Arc<TaskStore>,
    tools: Arc<ToolRegistry>,
    permissions: Arc<PermissionManager>,
    provider: Arc<dyn ModelProvider>,
    config: TaskManagerConfig,
    events: Arc<dyn TaskEventSink>,
    runtime: Arc<dyn RuntimeStateSink>,
    handles: Mutex<HashMap<String, JoinHandle<()>>>,
    cancellations: Mutex<HashMap<String, CancellationToken>>,
    planning: RwLock<()>,
}

impl TaskManager {
    pub async fn new(
        config: TaskManagerConfig,
        provider: Arc<dyn ModelProvider>,
        events: Arc<dyn TaskEventSink>,
        runtime: Arc<dyn RuntimeStateSink>,
    ) -> Result<Self, TaskError> {
        let store = Arc::new(TaskStore::open(&config.db_path)?);
        let tools = Arc::new(ToolRegistry::new());
        register_builtin_tools(&tools)?;
        let permissions = Arc::new(PermissionManager::new(
            Arc::clone(&store),
            config.trusted_directories.clone(),
        )?);
        store.recover_interrupted(300)?;
        Ok(Self {
            store,
            tools,
            permissions,
            provider,
            config,
            events,
            runtime,
            handles: Mutex::new(HashMap::new()),
            cancellations: Mutex::new(HashMap::new()),
            planning: RwLock::new(()),
        })
    }

    pub async fn start_recovered_tasks(self: &Arc<Self>) -> Result<Vec<String>, TaskError> {
        let queued: Vec<String> = self
            .store
            .list_tasks(None)?
            .into_iter()
            .filter(|t| t.status == TaskStatus::Queued)
            .map(|t| t.id)
            .collect();
        for id in &queued {
            self.spawn_execution(id.clone()).await?;
        }
        Ok(queued)
    }

    pub async fn create_task(
        &self,
        objective: &str,
        model: String,
        project_id: Option<String>,
    ) -> Result<Task, TaskError> {
        let objective = objective.trim();
        if objective.len() < 3 {
            return Err(TaskError::Invalid(
                "objective must be at least 3 characters".to_string(),
            ));
        }
        if objective.len() > 12_000 {
            return Err(TaskError::Invalid("objective is too long".to_string()));
        }
        let now = now_seconds();
        let task = Task {
            id: Uuid::new_v4().to_string(),
            objective: objective.to_string(),
            plan: None,
            status: TaskStatus::Draft,
            created_at: now,
            updated_at: now,
            started_at: None,
            completed_at: None,
            steps: Vec::new(),
            results: Vec::new(),
            errors: Vec::new(),
            cancel_requested: false,
            project_id,
            current_step_id: None,
            approval: None,
            model,
            revision_count: 0,
            execution_owner: None,
            execution_claimed_at: None,
        };
        self.store.insert_task(&task)?;
        self.emit_event(
            &task.id,
            "task_created",
            "Task created",
            serde_json::json!({
                "id": task.id,
                "objective": task.objective,
            }),
        );
        Ok(task)
    }

    pub async fn plan_task(&self, id: &str, memory_context: &[String]) -> Result<Task, TaskError> {
        let _guard = self.planning.write().await;
        let mut task = self.require_task(id)?;
        if task.model.trim().is_empty() {
            return Err(TaskError::Invalid(
                "no model selected for this task".to_string(),
            ));
        }
        let planner = Planner::new(
            Arc::clone(&self.provider),
            Arc::clone(&self.tools),
            task.model.clone(),
        );
        let plan = planner
            .generate(&task.objective, memory_context, task.project_id.as_deref())
            .await?;
        task.plan = Some(plan.clone());
        task.steps = steps_from_plan(&plan);
        task.status = TaskStatus::Draft;
        task.updated_at = now_seconds();
        self.save_task(&task)?;
        self.emit_event(
            id,
            "plan_generated",
            "Execution plan generated",
            serde_json::json!({
                "steps": task.steps.len(),
                "model": task.model,
            }),
        );
        Ok(task)
    }

    pub async fn start_task(self: &Arc<Self>, id: &str) -> Result<Task, TaskError> {
        let mut task = self.require_task(id)?;
        if task.plan.is_none() {
            return Err(TaskError::Invalid(
                "task has no plan; generate one before starting".to_string(),
            ));
        }
        if matches!(
            task.status,
            TaskStatus::Completed | TaskStatus::Failed | TaskStatus::Cancelled
        ) {
            return Err(TaskError::Conflict(format!(
                "task is already {}",
                task.status.as_str()
            )));
        }
        task.status = TaskStatus::Queued;
        task.cancel_requested = false;
        task.updated_at = now_seconds();
        self.save_task(&task)?;
        self.spawn_execution(id.to_string()).await?;
        Ok(task)
    }

    pub async fn pause_task(&self, id: &str) -> Result<Task, TaskError> {
        let mut task = self.require_task(id)?;
        if task.status.is_terminal() {
            return Err(TaskError::Conflict("task is already finished".to_string()));
        }
        task.status = TaskStatus::Paused;
        task.updated_at = now_seconds();
        self.save_task(&task)?;
        if let Some(token) = self.cancellations.lock().await.get(id).cloned() {
            token.cancel();
        }
        if let Some(handle) = self.handles.lock().await.remove(id) {
            handle.abort();
        }
        self.store.release_task(id, &self.config.owner_id)?;
        self.emit_event(id, "task_paused", "Task paused", serde_json::json!({}));
        self.refresh_runtime_state();
        Ok(task)
    }

    pub async fn resume_task(self: &Arc<Self>, id: &str) -> Result<Task, TaskError> {
        let mut task = self.require_task(id)?;
        if task.status != TaskStatus::Paused {
            return Err(TaskError::Conflict(
                "only paused tasks can be resumed".to_string(),
            ));
        }
        task.status = TaskStatus::Queued;
        task.cancel_requested = false;
        task.updated_at = now_seconds();
        self.save_task(&task)?;
        self.emit_event(id, "task_resumed", "Task resumed", serde_json::json!({}));
        self.spawn_execution(id.to_string()).await?;
        Ok(task)
    }

    pub async fn cancel_task(&self, id: &str) -> Result<Task, TaskError> {
        let mut task = self.require_task(id)?;
        if task.status.is_terminal() {
            return Err(TaskError::Conflict("task is already finished".to_string()));
        }
        task.cancel_requested = true;
        task.status = TaskStatus::Cancelled;
        task.completed_at = Some(now_seconds());
        task.updated_at = now_seconds();
        for step in &mut task.steps {
            if !matches!(
                step.status,
                StepStatus::Completed | StepStatus::Failed | StepStatus::Skipped
            ) {
                step.status = StepStatus::Cancelled;
            }
        }
        self.save_task(&task)?;
        if let Some(token) = self.cancellations.lock().await.get(id).cloned() {
            token.cancel();
        }
        self.store.release_task(id, &self.config.owner_id)?;
        self.emit_event(
            id,
            "task_cancelled",
            "Task cancelled",
            serde_json::json!({}),
        );
        self.refresh_runtime_state();
        Ok(task)
    }

    /// Number of task executions currently tracked by this manager.
    pub async fn active_execution_count(&self) -> usize {
        self.handles.lock().await.len()
    }

    /// Gracefully stop all work owned by this process without destroying tasks.
    /// Active and queued tasks are paused so they can be resumed explicitly.
    /// Aborted executions are awaited before their instance claims are released.
    pub async fn shutdown(&self) {
        let handles: Vec<JoinHandle<()>> = self
            .handles
            .lock()
            .await
            .drain()
            .map(|(_, handle)| handle)
            .collect();
        let cancellations: Vec<CancellationToken> =
            self.cancellations.lock().await.values().cloned().collect();

        for token in &cancellations {
            token.cancel();
        }
        for handle in &handles {
            handle.abort();
        }
        for handle in handles {
            let _ = handle.await;
        }

        let active = match self.list_tasks(None) {
            Ok(tasks) => tasks,
            Err(_) => Vec::new(),
        };
        for task in active {
            let owned = task
                .execution_owner
                .as_deref()
                .map(|owner| owner == self.config.owner_id)
                .unwrap_or(false);
            if owned && matches!(task.status, TaskStatus::Queued | TaskStatus::Running) {
                let _ = self.pause_task(&task.id).await;
            }
        }
        self.refresh_runtime_state();
    }

    pub async fn approve_action(
        self: &Arc<Self>,
        approval_id: &str,
        note: Option<&str>,
    ) -> Result<Task, TaskError> {
        let approval = self
            .store
            .get_approval(approval_id)?
            .ok_or_else(|| TaskError::NotFound("approval".to_string()))?;
        if approval.status != ApprovalStatus::Pending {
            return Err(TaskError::Conflict(
                "approval is already resolved".to_string(),
            ));
        }
        let mut task = self.require_task(&approval.request.task_id)?;
        if task
            .approval
            .as_ref()
            .map(|a| a.id != approval_id)
            .unwrap_or(true)
        {
            return Err(TaskError::Conflict(
                "approval does not match the current pending action".to_string(),
            ));
        }
        self.store
            .resolve_approval(approval_id, ApprovalStatus::Approved, note)?;
        task.approval = None;
        if let Some(step) = task
            .steps
            .iter_mut()
            .find(|s| s.plan.id == approval.request.step_id)
        {
            step.status = StepStatus::Queued;
        }
        task.status = TaskStatus::Queued;
        task.updated_at = now_seconds();
        self.save_task(&task)?;
        self.emit_event(
            &task.id,
            "approval_granted",
            "Approval granted",
            serde_json::json!({ "approval_id": approval_id }),
        );
        self.spawn_execution(task.id.clone()).await?;
        Ok(task)
    }

    pub async fn reject_action(
        &self,
        approval_id: &str,
        note: Option<&str>,
    ) -> Result<Task, TaskError> {
        let approval = self
            .store
            .get_approval(approval_id)?
            .ok_or_else(|| TaskError::NotFound("approval".to_string()))?;
        if approval.status != ApprovalStatus::Pending {
            return Err(TaskError::Conflict(
                "approval is already resolved".to_string(),
            ));
        }
        let mut task = self.require_task(&approval.request.task_id)?;
        self.store
            .resolve_approval(approval_id, ApprovalStatus::Rejected, note)?;
        task.approval = None;
        if let Some(step) = task
            .steps
            .iter_mut()
            .find(|s| s.plan.id == approval.request.step_id)
        {
            step.status = StepStatus::Failed;
            step.error = Some("Action rejected by user".to_string());
        }
        task.errors.push(ErrorRecord {
            id: Uuid::new_v4().to_string(),
            task_id: task.id.clone(),
            step_id: Some(approval.request.step_id.clone()),
            message: format!("Action rejected by user: {}", approval.request.tool),
            timestamp: now_seconds(),
            retryable: false,
        });
        task.status = TaskStatus::Failed;
        task.completed_at = Some(now_seconds());
        task.updated_at = now_seconds();
        self.save_task(&task)?;
        self.emit_event(
            &task.id,
            "approval_rejected",
            "Approval rejected",
            serde_json::json!({ "approval_id": approval_id }),
        );
        self.emit_event(
            &task.id,
            "task_failed",
            "Task failed",
            serde_json::json!({
                "reason": "approval rejected"
            }),
        );
        self.refresh_runtime_state();
        Ok(task)
    }

    pub fn get_task(&self, id: &str) -> Result<Task, TaskError> {
        self.require_task(id)
    }

    pub fn list_tasks(&self, project_id: Option<&str>) -> Result<Vec<Task>, TaskError> {
        self.store.list_tasks(project_id)
    }

    pub fn get_plan(&self, id: &str) -> Result<Plan, TaskError> {
        self.require_task(id)?
            .plan
            .ok_or_else(|| TaskError::NotFound("plan".to_string()))
    }

    pub fn get_events(&self, id: &str, limit: i64) -> Result<Vec<TaskEvent>, TaskError> {
        self.store.list_events(id, limit.clamp(1, 500))
    }

    pub fn get_history(
        &self,
        id: &str,
    ) -> Result<(Vec<ToolExecution>, Vec<ErrorRecord>), TaskError> {
        let task = self.require_task(id)?;
        Ok((task.results, task.errors))
    }

    pub fn pending_approvals(&self) -> Result<Vec<ActionRequest>, TaskError> {
        Ok(self
            .store
            .pending_approvals()?
            .into_iter()
            .map(|a| a.request)
            .collect())
    }

    pub fn permission_settings(&self) -> PermissionSettings {
        self.permissions.settings()
    }

    pub fn add_trusted_directory(&self, path: &str) -> Result<PathBuf, TaskError> {
        self.permissions.add_trusted_directory(path)
    }

    pub fn remove_trusted_directory(&self, path: &str) -> Result<bool, TaskError> {
        self.permissions.remove_trusted_directory(path)
    }

    pub fn set_permission_decisions(
        &self,
        decisions: HashMap<String, crate::types::PermissionDecision>,
    ) -> Result<PermissionSettings, TaskError> {
        self.permissions.set_decisions(decisions)?;
        Ok(self.permissions.settings())
    }

    pub fn tool_definitions(&self) -> Vec<crate::types::ToolDefinition> {
        self.tools.definitions()
    }

    /// Register an additional tool handler. Embedders and lifecycle regressions
    /// use this to exercise deterministic in-flight executions.
    pub fn register_tool(
        &self,
        definition: crate::types::ToolDefinition,
        handler: Box<dyn ToolHandler>,
    ) -> Result<(), TaskError> {
        self.tools.register(definition, handler)
    }

    /// Check a file tool call that comes from chat. Only `fs.*` tools are
    /// allowed; paths must be inside a trusted folder. Destructive tools always
    /// need approval, the same as in tasks.
    pub fn check_chat_tool(&self, tool: &str, input: &Value) -> Result<ChatToolCheck, TaskError> {
        if !tool.starts_with("fs.") {
            return Err(TaskError::PermissionDenied(format!(
                "{tool} is not available in chat"
            )));
        }
        let definition = self
            .tools
            .get(tool)
            .ok_or_else(|| TaskError::Invalid(format!("unregistered tool: {tool}")))?;
        crate::validation::validate_value(&definition.input_schema, input, "input")?;
        if self.permissions.trusted_directories().is_empty() {
            return Err(TaskError::PermissionDenied(
                "no folders are shared with NOVA yet; add one in Settings → Files".to_string(),
            ));
        }
        let step_id = Uuid::new_v4().to_string();
        let check = self.permissions.check(
            tool,
            input,
            "chat",
            &step_id,
            &definition.required_permissions,
        )?;
        let mut decision = check.decision;
        if definition.approval_required && decision != PermissionDecision::Deny {
            decision = PermissionDecision::RequireApproval;
        }
        Ok(ChatToolCheck {
            decision,
            affected_paths: check.affected_paths,
            reason: check.reason,
            reversible: check.reversible,
        })
    }

    /// Run a file tool for chat after `check_chat_tool` allowed it (and the
    /// user approved it when needed). Paths are authorized again by the tool.
    pub async fn run_chat_tool(
        &self,
        tool: &str,
        input: Value,
        cancellation: CancellationToken,
    ) -> Result<Value, TaskError> {
        if !tool.starts_with("fs.") {
            return Err(TaskError::PermissionDenied(format!(
                "{tool} is not available in chat"
            )));
        }
        let trusted = self.permissions.trusted_directories();
        let ctx = ToolContext {
            task_id: "chat".to_string(),
            step_id: Uuid::new_v4().to_string(),
            working_directory: trusted.first().cloned(),
            trusted_directories: trusted,
            command_timeout_ms: self.config.command_timeout_ms,
            cancellation,
        };
        self.tools.execute(tool, ctx, input).await
    }

    pub fn default_model(&self) -> Option<String> {
        self.config.default_model.clone()
    }

    fn require_task(&self, id: &str) -> Result<Task, TaskError> {
        self.store
            .get_task(id)?
            .ok_or_else(|| TaskError::NotFound(id.to_string()))
    }

    fn save_task(&self, task: &Task) -> Result<(), TaskError> {
        self.store.update_task(task)
    }

    fn emit_event(&self, task_id: &str, kind: &str, message: &str, payload: Value) {
        let event = TaskEvent {
            id: Uuid::new_v4().to_string(),
            task_id: task_id.to_string(),
            timestamp: now_seconds(),
            kind: kind.to_string(),
            message: message.to_string(),
            payload,
        };
        let _ = self.store.append_event(&event);
        self.events.emit(event);
    }

    async fn spawn_execution(self: &Arc<Self>, id: String) -> Result<(), TaskError> {
        if let Some(handle) = self.handles.lock().await.remove(&id) {
            handle.abort();
        }
        let token = CancellationToken::default();
        self.cancellations
            .lock()
            .await
            .insert(id.clone(), token.clone());
        let task_id = id.clone();
        let manager = Arc::clone(self);
        let handle = tokio::spawn(async move {
            Arc::clone(&manager)
                .execute_task(task_id.clone(), token)
                .await;
            manager.cancellations.lock().await.remove(&task_id);
            manager.handles.lock().await.remove(&task_id);
        });
        self.handles.lock().await.insert(id, handle);
        Ok(())
    }

    async fn execute_task(self: Arc<Self>, id: String, token: CancellationToken) {
        let owner = self.config.owner_id.clone();
        if !self.store.claim_task(&id, &owner, 300).unwrap_or(false) {
            tracing::debug!("task {id} is already claimed; skipping duplicate execution");
            return;
        }
        self.refresh_runtime_state();
        loop {
            let mut task = match self.store.get_task(&id) {
                Ok(Some(task)) => task,
                Ok(None) => break,
                Err(e) => {
                    tracing::error!("failed to load task {id}: {e}");
                    break;
                }
            };
            if token.is_cancelled() || task.cancel_requested {
                self.finalize_cancelled(&mut task);
                break;
            }
            if task.status == TaskStatus::Paused {
                break;
            }
            if task.status == TaskStatus::Queued {
                task.status = TaskStatus::Running;
                task.started_at = task.started_at.or(Some(now_seconds()));
                task.updated_at = now_seconds();
                if self.save_task(&task).is_err() {
                    break;
                }
                self.emit_event(&id, "task_started", "Task started", serde_json::json!({}));
                self.refresh_runtime_state();
            }
            if task.status != TaskStatus::Running {
                break;
            }

            let Some(step_id) = task.next_executable_step() else {
                if task.all_steps_finished() {
                    if task.steps.iter().any(|s| s.status == StepStatus::Failed) {
                        self.finalize_failed(&mut task, "one or more steps failed");
                    } else {
                        self.finalize_completed(&mut task);
                    }
                } else if task
                    .steps
                    .iter()
                    .any(|s| s.status == StepStatus::AwaitingApproval)
                {
                    task.status = TaskStatus::AwaitingApproval;
                    task.updated_at = now_seconds();
                    let _ = self.save_task(&task);
                    self.refresh_runtime_state();
                } else {
                    self.finalize_failed(&mut task, "no executable step remains");
                }
                break;
            };

            let step_title = task
                .steps
                .iter()
                .find(|s| s.plan.id == step_id)
                .map(|s| s.plan.title.clone())
                .unwrap_or_else(|| step_id.clone());
            let step_input = task
                .steps
                .iter()
                .find(|s| s.plan.id == step_id)
                .map(|s| s.plan.input.clone())
                .unwrap_or_default();
            if let Some(step) = task.steps.iter_mut().find(|s| s.plan.id == step_id) {
                step.status = StepStatus::Running;
                step.started_at = Some(now_seconds());
            }
            task.current_step_id = Some(step_id.clone());
            task.updated_at = now_seconds();
            if self.save_task(&task).is_err() {
                break;
            }
            self.emit_event(
                &id,
                "step_started",
                &format!("Started step: {step_title}"),
                serde_json::json!({ "step_id": step_id }),
            );

            let tool_name = match task
                .steps
                .iter()
                .find(|s| s.plan.id == step_id)
                .and_then(|s| s.plan.tool.clone())
            {
                Some(tool) => tool,
                None => {
                    self.complete_step(
                        &mut task,
                        &step_id,
                        serde_json::json!({ "reason": "reasoning step" }),
                    );
                    continue;
                }
            };
            let definition = match self.tools.get(&tool_name) {
                Some(definition) => definition,
                None => {
                    self.fail_step(
                        &mut task,
                        &step_id,
                        &format!("unavailable tool: {tool_name}"),
                        false,
                    )
                    .await;
                    self.finalize_failed(&mut task, "unavailable tool");
                    break;
                }
            };

            let mut check = match self.permissions.check(
                &tool_name,
                &step_input,
                &id,
                &step_id,
                &definition.required_permissions,
            ) {
                Ok(check) => check,
                Err(e) => {
                    self.fail_step(&mut task, &step_id, &e.to_string(), false)
                        .await;
                    self.finalize_failed(&mut task, &e.to_string());
                    break;
                }
            };
            // Tool-level approval cannot be overridden: command execution and
            // destructive file operations always require a fresh exact approval.
            if definition.approval_required
                && !check.approved_action
                && check.decision != crate::types::PermissionDecision::Deny
            {
                check.decision = crate::types::PermissionDecision::RequireApproval;
            }

            if check.decision == crate::types::PermissionDecision::RequireApproval {
                let request = self.permissions.build_action_request(
                    &tool_name,
                    &step_input,
                    &id,
                    &step_id,
                    &definition.required_permissions,
                    &check,
                );
                let _ = self.store.insert_approval(&StoredApproval {
                    request: request.clone(),
                    status: ApprovalStatus::Pending,
                    resolved_at: None,
                    note: None,
                });
                if let Some(step) = task.steps.iter_mut().find(|s| s.plan.id == step_id) {
                    step.status = StepStatus::AwaitingApproval;
                }
                task.approval = Some(request.clone());
                task.status = TaskStatus::AwaitingApproval;
                task.updated_at = now_seconds();
                let _ = self.save_task(&task);
                self.emit_event(
                    &id,
                    "approval_required",
                    &format!("Approval required for {tool_name}"),
                    serde_json::to_value(&request).unwrap_or_default(),
                );
                let _ = self.store.release_task(&id, &owner);
                self.refresh_runtime_state();
                break;
            }
            if check.decision == crate::types::PermissionDecision::Deny {
                self.fail_step(&mut task, &step_id, "permission denied", false)
                    .await;
                self.finalize_failed(&mut task, "permission denied");
                break;
            }

            let ctx = ToolContext {
                task_id: id.clone(),
                step_id: step_id.clone(),
                trusted_directories: self.permissions.trusted_directories(),
                working_directory: self.permissions.trusted_directories().first().cloned(),
                command_timeout_ms: self.config.command_timeout_ms,
                cancellation: token.clone(),
            };
            let started_at = now_seconds();
            let started = std::time::Instant::now();
            let result = self
                .tools
                .execute(&tool_name, ctx, step_input.clone())
                .await;
            let completed_at = now_seconds();
            // An approval authorizes one invocation only. Consume it even when
            // the tool fails so retries and plan revisions cannot reuse it.
            let _ = self
                .store
                .consume_approved_action(&id, &step_id, &check.action_hash);
            task.approval = None;
            match result {
                Ok(output) => {
                    let execution = ToolExecution {
                        tool: tool_name.clone(),
                        input: step_input.clone(),
                        stdout: output
                            .get("stdout")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        stderr: output
                            .get("stderr")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        exit_code: output
                            .get("exit_code")
                            .and_then(Value::as_i64)
                            .map(|v| v as i32),
                        output: output.clone(),
                        started_at,
                        completed_at,
                        duration_ms: started.elapsed().as_millis() as u64,
                        cancelled: false,
                    };
                    task.results.push(execution);
                    self.complete_step(&mut task, &step_id, output);
                }
                Err(TaskError::Cancelled) => {
                    self.complete_cancelled_step(&mut task, &step_id).await;
                    self.finalize_cancelled(&mut task);
                    break;
                }
                Err(error) => {
                    let retryable = matches!(error, TaskError::Timeout(_) | TaskError::Tool(_));
                    let should_revise = self
                        .handle_step_failure(&mut task, &step_id, &error.to_string(), retryable)
                        .await;
                    if !should_revise {
                        self.finalize_failed(&mut task, &error.to_string());
                        break;
                    }
                }
            }
        }
        let _ = self.store.release_task(&id, &owner);
        self.refresh_runtime_state();
    }

    async fn handle_step_failure(
        &self,
        task: &mut Task,
        step_id: &str,
        error: &str,
        retryable: bool,
    ) -> bool {
        let current_attempt = task
            .steps
            .iter()
            .find(|s| s.plan.id == step_id)
            .map(|s| s.attempt)
            .unwrap_or(0);
        self.fail_step(task, step_id, error, retryable).await;
        self.emit_event(
            &task.id,
            "step_failed",
            &format!("Step failed: {step_id}"),
            serde_json::json!({ "step_id": step_id, "error": error }),
        );
        if !retryable {
            return false;
        }
        if current_attempt < 1 {
            if let Some(step) = task.steps.iter_mut().find(|s| s.plan.id == step_id) {
                step.status = StepStatus::Queued;
            }
            task.status = TaskStatus::Queued;
            return true;
        }
        if task.revision_count >= self.config.max_plan_revisions {
            return false;
        }
        let old_plan = match task.plan.clone() {
            Some(plan) => plan,
            None => return false,
        };
        let planner = Planner::new(
            Arc::clone(&self.provider),
            Arc::clone(&self.tools),
            task.model.clone(),
        );
        match planner.revise(&old_plan, step_id, error, &[]).await {
            Ok(revised) => {
                let preserved: Vec<GeneratedStep> = task
                    .steps
                    .iter()
                    .filter(|s| {
                        s.status == StepStatus::Completed || s.status == StepStatus::Skipped
                    })
                    .map(|s| s.plan.clone())
                    .collect();
                let mut merged = preserved;
                merged.extend(revised.steps.clone());
                let mut merged_plan = revised;
                merged_plan.steps = merged;
                task.plan = Some(merged_plan.clone());
                task.steps = steps_from_plan(&merged_plan);
                task.revision_count += 1;
                task.status = TaskStatus::Queued;
                task.updated_at = now_seconds();
                let _ = self.save_task(task);
                self.emit_event(
                    &task.id,
                    "plan_updated",
                    "Plan revised after failure",
                    serde_json::json!({ "revision": task.revision_count }),
                );
                true
            }
            Err(reason) => {
                task.errors.push(ErrorRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    task_id: task.id.clone(),
                    step_id: Some(step_id.to_string()),
                    message: format!("plan revision failed: {reason}"),
                    timestamp: now_seconds(),
                    retryable: false,
                });
                false
            }
        }
    }

    async fn fail_step(&self, task: &mut Task, step_id: &str, error: &str, retryable: bool) {
        if let Some(step) = task.steps.iter_mut().find(|s| s.plan.id == step_id) {
            step.attempt += 1;
            step.status = StepStatus::Failed;
            step.error = Some(error.to_string());
            step.completed_at = Some(now_seconds());
        }
        task.errors.push(ErrorRecord {
            id: uuid::Uuid::new_v4().to_string(),
            task_id: task.id.clone(),
            step_id: Some(step_id.to_string()),
            message: error.to_string(),
            timestamp: now_seconds(),
            retryable,
        });
        task.updated_at = now_seconds();
        let _ = self.save_task(task);
    }

    fn complete_step(&self, task: &mut Task, step_id: &str, output: Value) {
        if let Some(step) = task.steps.iter_mut().find(|s| s.plan.id == step_id) {
            step.status = StepStatus::Completed;
            step.result = Some(output);
            step.error = None;
            step.completed_at = Some(now_seconds());
        }
        task.current_step_id = None;
        task.updated_at = now_seconds();
        let _ = self.save_task(task);
        self.emit_event(
            &task.id,
            "step_completed",
            &format!("Completed step: {step_id}"),
            serde_json::json!({ "step_id": step_id }),
        );
    }

    async fn complete_cancelled_step(&self, task: &mut Task, step_id: &str) {
        if let Some(step) = task.steps.iter_mut().find(|s| s.plan.id == step_id) {
            step.status = StepStatus::Cancelled;
            step.error = Some("cancelled".to_string());
            step.completed_at = Some(now_seconds());
        }
        task.updated_at = now_seconds();
        let _ = self.save_task(task);
    }

    fn finalize_completed(&self, task: &mut Task) {
        task.status = TaskStatus::Completed;
        task.completed_at = Some(now_seconds());
        task.current_step_id = None;
        task.updated_at = now_seconds();
        let _ = self.save_task(task);
        self.emit_event(
            &task.id,
            "task_completed",
            "Task completed",
            serde_json::json!({}),
        );
    }

    fn finalize_failed(&self, task: &mut Task, reason: &str) {
        task.status = TaskStatus::Failed;
        task.completed_at = Some(now_seconds());
        task.current_step_id = None;
        task.updated_at = now_seconds();
        if !task.errors.iter().any(|e| e.message == reason) {
            task.errors.push(ErrorRecord {
                id: uuid::Uuid::new_v4().to_string(),
                task_id: task.id.clone(),
                step_id: task.current_step_id.clone(),
                message: reason.to_string(),
                timestamp: now_seconds(),
                retryable: false,
            });
        }
        let _ = self.save_task(task);
        self.emit_event(
            &task.id,
            "task_failed",
            "Task failed",
            serde_json::json!({
                "reason": reason
            }),
        );
    }

    fn finalize_cancelled(&self, task: &mut Task) {
        task.status = TaskStatus::Cancelled;
        task.cancel_requested = true;
        task.completed_at = Some(now_seconds());
        task.current_step_id = None;
        task.updated_at = now_seconds();
        let _ = self.save_task(task);
        self.emit_event(
            &task.id,
            "task_cancelled",
            "Task cancelled",
            serde_json::json!({}),
        );
    }

    fn refresh_runtime_state(&self) {
        let Ok(tasks) = self.store.list_tasks(None) else {
            return;
        };
        let state = if tasks.iter().any(|t| t.status == TaskStatus::Running) {
            RuntimeState::Busy
        } else if tasks
            .iter()
            .any(|t| t.status == TaskStatus::AwaitingApproval)
        {
            RuntimeState::Paused
        } else {
            RuntimeState::Idle
        };
        self.runtime.set_state(state);
    }
}

pub fn steps_from_plan(plan: &Plan) -> Vec<crate::types::TaskStep> {
    plan.steps
        .iter()
        .map(|generated| crate::types::TaskStep {
            plan: generated.clone(),
            status: StepStatus::Pending,
            result: None,
            error: None,
            attempt: 0,
            max_attempts: 1,
            started_at: None,
            completed_at: None,
        })
        .collect()
}

pub fn check_from_parts(
    decision: crate::types::PermissionDecision,
    reason: String,
    affected_paths: Vec<String>,
    expected_result: String,
    reversible: bool,
    action_hash: String,
) -> PermissionCheck {
    PermissionCheck {
        decision,
        action_hash,
        approved_action: false,
        reason,
        affected_paths,
        expected_result,
        reversible,
    }
}
