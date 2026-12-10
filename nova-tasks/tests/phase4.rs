use async_trait::async_trait;
use futures_util::stream::BoxStream;
use nova_models::{
    ChatMessage, ChatRequest, ChatResponse, ModelInfo, ModelProvider, ProviderError,
    ProviderStatus, Role, StreamChunk,
};
use nova_tasks::cancellation::CancellationToken;
use nova_tasks::paths::{authorize_path, authorize_path_buf};
#[cfg(unix)]
use nova_tasks::paths::{path_identities, path_strings};
#[cfg(unix)]
use nova_tasks::permissions::action_hash;
use nova_tasks::permissions::{validate_program, PermissionManager};
use nova_tasks::planner::{parse_plan, validate_plan};
use nova_tasks::store::TaskStore;
use nova_tasks::tools::{register_builtin_tools, ToolContext, ToolHandler, ToolRegistry};
use nova_tasks::types::{
    now_seconds, ActionRequest, ApprovalStatus, GeneratedStep, Permission, PermissionDecision,
    StepStatus, StoredApproval, Task, TaskEvent, TaskStatus, TaskStep, ToolDefinition,
};
use nova_tasks::{
    NoopEventSink, NoopRuntimeStateSink, TaskError, TaskEventSink, TaskManager, TaskManagerConfig,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;

struct MockProvider {
    responses: Mutex<Vec<String>>,
}

impl MockProvider {
    fn new(responses: Vec<String>) -> Self {
        Self {
            responses: Mutex::new(responses),
        }
    }
}

#[async_trait]
impl ModelProvider for MockProvider {
    fn provider_name(&self) -> &'static str {
        "mock"
    }

    fn base_url(&self) -> &str {
        "local"
    }

    async fn status(&self) -> ProviderStatus {
        ProviderStatus {
            available: true,
            provider: "mock".to_string(),
            base_url: "local".to_string(),
            error: None,
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(vec![])
    }

    async fn show_model(&self, name: &str) -> Result<ModelInfo, ProviderError> {
        Ok(ModelInfo {
            name: name.to_string(),
            size: None,
            digest: None,
            modified_at: None,
            details: None,
            capabilities: vec![],
        })
    }

    async fn chat(&self, request: ChatRequest) -> Result<ChatResponse, ProviderError> {
        let content = self
            .responses
            .lock()
            .expect("mock response lock poisoned")
            .remove(0);
        Ok(ChatResponse {
            model: request.model,
            message: ChatMessage {
                role: Role::Assistant,
                content,
            },
            done: true,
        })
    }

    async fn chat_stream(
        &self,
        _request: ChatRequest,
    ) -> Result<BoxStream<'static, Result<StreamChunk, ProviderError>>, ProviderError> {
        Err(ProviderError::Unavailable("not used in tests".to_string()))
    }
}

fn temp_dir(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("nova-phase4-{label}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&path).expect("temp dir");
    path
}

fn sample_task(id: &str, status: TaskStatus) -> Task {
    Task {
        id: id.to_string(),
        objective: "Inspect local state".to_string(),
        plan: None,
        status,
        created_at: 1,
        updated_at: 2,
        started_at: None,
        completed_at: None,
        steps: Vec::new(),
        results: Vec::new(),
        errors: Vec::new(),
        cancel_requested: false,
        project_id: None,
        current_step_id: None,
        approval: None,
        model: "mock".to_string(),
        revision_count: 0,
        execution_owner: None,
        execution_claimed_at: None,
    }
}

fn generated_step(id: &str, depends_on: Vec<&str>) -> GeneratedStep {
    GeneratedStep {
        id: id.to_string(),
        title: format!("Step {id}"),
        description: String::new(),
        tool: None,
        input: json!({}),
        expected_result: String::new(),
        failure_conditions: vec![],
        depends_on: depends_on.into_iter().map(str::to_string).collect(),
        required_permissions: vec![],
        required_tools: vec![],
    }
}

fn plan_json(steps: Value) -> String {
    json!({
        "objective": "Automated test objective",
        "expected_outcome": "Objective completed",
        "required_tools": [],
        "required_permissions": [],
        "steps": steps,
    })
    .to_string()
}

fn tool_plan(tool: &str, input: Value) -> String {
    plan_json(json!([{
        "id": "s1",
        "title": "Run step",
        "description": "Execute one registered tool.",
        "tool": tool,
        "input": input,
        "expected_result": "Step result recorded",
        "failure_conditions": ["tool returns an error"],
        "depends_on": [],
        "required_permissions": [],
        "required_tools": [],
    }]))
}

async fn make_manager(root: &Path, responses: Vec<String>) -> Arc<TaskManager> {
    let trusted = root.join("trusted");
    std::fs::create_dir_all(&trusted).expect("trusted dir");
    let provider = Arc::new(MockProvider::new(responses));
    let config = TaskManagerConfig {
        db_path: root.join("tasks.sqlite3"),
        owner_id: "test-owner".to_string(),
        command_timeout_ms: 1_000,
        max_plan_revisions: 1,
        trusted_directories: vec![trusted],
        default_model: Some("mock".to_string()),
    };
    Arc::new(
        TaskManager::new(
            config,
            provider,
            Arc::new(NoopEventSink),
            Arc::new(NoopRuntimeStateSink),
        )
        .await
        .expect("task manager"),
    )
}

async fn wait_for<F>(mut predicate: F) -> bool
where
    F: FnMut() -> bool,
{
    for _ in 0..200 {
        if predicate() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

#[tokio::test]
async fn task_state_persists_in_sqlite() {
    let root = temp_dir("persistence");
    let db = root.join("tasks.sqlite3");
    let store = TaskStore::open(&db).expect("store");
    let mut task = sample_task("t1", TaskStatus::Draft);
    store.insert_task(&task).expect("insert");

    task.status = TaskStatus::Completed;
    task.updated_at = now_seconds();
    store.update_task(&task).expect("update");

    let loaded = store.get_task("t1").expect("get").expect("task exists");
    assert_eq!(loaded.status, TaskStatus::Completed);
    assert_eq!(store.list_tasks(None).expect("list").len(), 1);

    let event = TaskEvent {
        id: "e1".to_string(),
        task_id: "t1".to_string(),
        timestamp: now_seconds(),
        kind: "task_completed".to_string(),
        message: "done".to_string(),
        payload: json!({}),
    };
    store.append_event(&event).expect("event");
    assert_eq!(store.list_events("t1", 10).expect("events").len(), 1);

    store.set_setting("probe", &"ok").expect("setting");
    assert_eq!(
        store
            .get_setting::<String>("probe", "fallback".to_string())
            .expect("get setting"),
        "ok"
    );
}

#[tokio::test]
async fn plan_validation_rejects_bad_plans() {
    let registry = ToolRegistry::new();
    register_builtin_tools(&registry).expect("tools");

    let valid = parse_plan(&plan_json(json!([{
        "id": "s1",
        "title": "Read system info",
        "description": "Read-only step",
        "tool": "system.os_info",
        "input": {},
        "expected_result": "OS information",
        "failure_conditions": [],
        "depends_on": [],
        "required_permissions": [],
        "required_tools": [],
    }])))
    .expect("valid plan");
    validate_plan(&valid, &registry).expect("validates");

    assert!(parse_plan("not json").is_err());

    let unknown_tool = parse_plan(&tool_plan("tool.not_registered", json!({}))).expect("plan");
    assert!(validate_plan(&unknown_tool, &registry).is_err());

    let invalid_input = parse_plan(&tool_plan("fs.read_file", json!({}))).expect("plan");
    assert!(validate_plan(&invalid_input, &registry).is_err());

    let circular = plan_json(json!([
        {
            "id": "s1", "title": "One", "description": "", "tool": null,
            "input": {}, "expected_result": "", "failure_conditions": [],
            "depends_on": ["s2"], "required_permissions": [], "required_tools": [],
        },
        {
            "id": "s2", "title": "Two", "description": "", "tool": null,
            "input": {}, "expected_result": "", "failure_conditions": [],
            "depends_on": ["s1"], "required_permissions": [], "required_tools": [],
        },
    ]));
    let circular = parse_plan(&circular).expect("circular plan");
    assert!(validate_plan(&circular, &registry).is_err());

    let forward = plan_json(json!([
        {
            "id": "s1", "title": "One", "description": "", "tool": null,
            "input": {}, "expected_result": "", "failure_conditions": [],
            "depends_on": ["s2"], "required_permissions": [], "required_tools": [],
        },
        {
            "id": "s2", "title": "Two", "description": "", "tool": null,
            "input": {}, "expected_result": "", "failure_conditions": [],
            "depends_on": [], "required_permissions": [], "required_tools": [],
        },
    ]));
    let forward = parse_plan(&forward).expect("forward plan");
    assert!(validate_plan(&forward, &registry).is_err());
}

#[tokio::test]
async fn dependency_resolution_selects_only_ready_steps() {
    let mut task = sample_task("deps", TaskStatus::Queued);
    task.steps = vec![
        TaskStep {
            plan: generated_step("s1", vec![]),
            status: StepStatus::Completed,
            result: None,
            error: None,
            attempt: 0,
            max_attempts: 1,
            started_at: None,
            completed_at: None,
        },
        TaskStep {
            plan: generated_step("s2", vec!["s1"]),
            status: StepStatus::Pending,
            result: None,
            error: None,
            attempt: 0,
            max_attempts: 1,
            started_at: None,
            completed_at: None,
        },
        TaskStep {
            plan: generated_step("s3", vec!["s2"]),
            status: StepStatus::Pending,
            result: None,
            error: None,
            attempt: 0,
            max_attempts: 1,
            started_at: None,
            completed_at: None,
        },
    ];
    assert_eq!(task.next_executable_step().as_deref(), Some("s2"));
    task.steps[1].status = StepStatus::Completed;
    assert_eq!(task.next_executable_step().as_deref(), Some("s3"));
}

#[tokio::test]
async fn tool_registry_lookup_and_invalid_args() {
    let registry = ToolRegistry::new();
    register_builtin_tools(&registry).expect("tools");
    assert!(registry.contains("fs.read_file"));
    assert!(registry.get("does.not.exist").is_none());

    let ctx = ToolContext {
        task_id: "t".to_string(),
        step_id: "s".to_string(),
        trusted_directories: vec![],
        working_directory: None,
        command_timeout_ms: 1_000,
        cancellation: CancellationToken::default(),
    };
    let invalid = registry
        .execute("fs.read_file", ctx.clone(), json!({}))
        .await
        .expect_err("invalid args");
    assert!(matches!(invalid, TaskError::Invalid(_)));

    let unknown = registry
        .execute("does.not.exist", ctx, json!({}))
        .await
        .expect_err("unknown tool");
    assert!(matches!(unknown, TaskError::Invalid(_)));
}

#[tokio::test]
async fn permissions_enforce_defaults_boundaries_and_allowlist() {
    let root = temp_dir("permissions");
    let trusted = root.join("trusted");
    std::fs::create_dir_all(&trusted).expect("trusted dir");
    let canonical = trusted.canonicalize().expect("canonical trusted dir");
    let store = Arc::new(TaskStore::open(root.join("tasks.sqlite3")).expect("store"));
    let permissions = PermissionManager::new(Arc::clone(&store), vec![canonical.clone()])
        .expect("permission manager");

    let read = permissions
        .check(
            "fs.read_file",
            &json!({ "path": canonical.join("a.txt").to_string_lossy() }),
            "t",
            "s",
            &[nova_tasks::Permission::FsRead],
        )
        .expect("read check");
    assert_eq!(read.decision, PermissionDecision::Allow);

    let create = permissions
        .check(
            "fs.create_file",
            &json!({ "path": canonical.join("a.txt").to_string_lossy(), "content": "x" }),
            "t",
            "s2",
            &[nova_tasks::Permission::FsCreate],
        )
        .expect("create check");
    assert_eq!(create.decision, PermissionDecision::RequireApproval);

    let mut decisions = HashMap::new();
    decisions.insert("command.execute".to_string(), PermissionDecision::Allow);
    permissions.set_decisions(decisions).expect("set decisions");
    let command = permissions
        .check(
            "command.execute",
            &json!({
                "program": "git",
                "args": ["status"],
                "cwd": canonical.to_string_lossy(),
            }),
            "t",
            "s3",
            &[nova_tasks::Permission::CommandExecute],
        )
        .expect("command check");
    assert_eq!(command.decision, PermissionDecision::Allow);

    assert!(validate_program("git").is_ok());
    assert!(validate_program("cmd.exe").is_err());
    assert!(validate_program("bin/git").is_err());
    assert!(validate_program(&root.join("program.exe").to_string_lossy()).is_ok());
    assert!(authorize_path(
        &root.join("program.exe").to_string_lossy(),
        &[trusted.clone()]
    )
    .is_err());
    assert!(authorize_path("../escape.txt", &[trusted.clone()]).is_err());
    assert!(authorize_path(&canonical.join("ok.txt").to_string_lossy(), &[trusted]).is_ok());
}

#[tokio::test]
async fn approval_is_exact_and_single_use() {
    let root = temp_dir("approval-exact");
    let trusted = root.join("trusted");
    std::fs::create_dir_all(&trusted).expect("trusted dir");
    let canonical = trusted.canonicalize().expect("canonical trusted dir");
    let store = Arc::new(TaskStore::open(root.join("tasks.sqlite3")).expect("store"));
    store
        .insert_task(&sample_task("t", TaskStatus::Draft))
        .expect("insert task");
    let permissions = PermissionManager::new(Arc::clone(&store), vec![canonical.clone()])
        .expect("permission manager");
    let input = json!({
        "path": canonical.join("note.txt").to_string_lossy(),
        "content": "approved content",
    });
    let check = permissions
        .check("fs.create_file", &input, "t", "s", &[Permission::FsCreate])
        .expect("permission check");
    let request: ActionRequest = permissions.build_action_request(
        "fs.create_file",
        &input,
        "t",
        "s",
        &[Permission::FsCreate],
        &check,
    );
    store
        .insert_approval(&StoredApproval {
            request: request.clone(),
            status: ApprovalStatus::Pending,
            resolved_at: None,
            note: None,
        })
        .expect("insert approval");
    store
        .resolve_approval(&request.id, ApprovalStatus::Approved, None)
        .expect("resolve approval");

    let same = permissions
        .check("fs.create_file", &input, "t", "s", &[Permission::FsCreate])
        .expect("same action");
    assert_eq!(same.decision, PermissionDecision::Allow);
    assert!(same.approved_action);

    let changed = permissions
        .check(
            "fs.create_file",
            &json!({
                "path": canonical.join("note.txt").to_string_lossy(),
                "content": "different content",
            }),
            "t",
            "s",
            &[Permission::FsCreate],
        )
        .expect("changed action");
    assert_eq!(changed.decision, PermissionDecision::RequireApproval);
    assert!(!changed.approved_action);

    store
        .consume_approved_action("t", "s", &check.action_hash)
        .expect("consume approval");
    let reused = permissions
        .check("fs.create_file", &input, "t", "s", &[Permission::FsCreate])
        .expect("reused action");
    assert_eq!(reused.decision, PermissionDecision::RequireApproval);
    assert!(!reused.approved_action);
}

#[tokio::test]
async fn approval_flow_creates_only_after_exact_approval() {
    let root = temp_dir("approve");
    let target = root.join("trusted").join("approved.txt");
    let target_text = target.to_string_lossy().to_string();
    let manager = make_manager(
        &root,
        vec![
            tool_plan(
                "fs.create_file",
                json!({ "path": target_text, "content": "approved" }),
            ),
            tool_plan(
                "fs.create_file",
                json!({ "path": target.to_string_lossy(), "content": "rejected" }),
            ),
        ],
    )
    .await;

    let task = manager
        .create_task("Create an approved note", "mock".to_string(), None)
        .await
        .expect("create");
    manager.plan_task(&task.id, &[]).await.expect("plan");
    manager.start_task(&task.id).await.expect("start");
    assert!(
        wait_for(|| manager
            .get_task(&task.id)
            .map(|t| t.status == TaskStatus::AwaitingApproval)
            .unwrap_or(false))
        .await
    );
    assert!(!target.exists());

    let approval_id = manager
        .get_task(&task.id)
        .expect("task")
        .approval
        .expect("approval")
        .id;
    manager
        .approve_action(&approval_id, Some("approved by test"))
        .await
        .expect("approve");
    assert!(
        wait_for(|| manager
            .get_task(&task.id)
            .map(|t| t.status == TaskStatus::Completed)
            .unwrap_or(false))
        .await
    );
    assert_eq!(
        std::fs::read_to_string(&target).expect("created file"),
        "approved"
    );

    let rejected_target = root.join("trusted").join("rejected.txt");
    let task = manager
        .create_task("Create a rejected note", "mock".to_string(), None)
        .await
        .expect("create");
    manager.plan_task(&task.id, &[]).await.expect("plan");
    manager.start_task(&task.id).await.expect("start");
    assert!(
        wait_for(|| manager
            .get_task(&task.id)
            .map(|t| t.status == TaskStatus::AwaitingApproval)
            .unwrap_or(false))
        .await
    );
    let approval_id = manager
        .get_task(&task.id)
        .expect("task")
        .approval
        .expect("approval")
        .id;
    manager
        .reject_action(&approval_id, Some("rejected by test"))
        .await
        .expect("reject");
    let rejected = manager.get_task(&task.id).expect("task");
    assert_eq!(rejected.status, TaskStatus::Failed);
    assert!(!rejected_target.exists());
}

#[tokio::test]
async fn command_approval_cannot_be_overridden() {
    let root = temp_dir("command-approval");
    let plan = tool_plan(
        "command.execute",
        json!({
            "program": "node",
            "args": ["-e", "console.log('ok')"],
            "cwd": root.join("trusted").to_string_lossy(),
        }),
    );
    let manager = make_manager(&root, vec![plan]).await;
    let mut decisions = HashMap::new();
    decisions.insert("command.execute".to_string(), PermissionDecision::Allow);
    manager
        .set_permission_decisions(decisions)
        .expect("set decisions");

    let task = manager
        .create_task("Run a safe command", "mock".to_string(), None)
        .await
        .expect("create");
    manager.plan_task(&task.id, &[]).await.expect("plan");
    manager.start_task(&task.id).await.expect("start");
    assert!(
        wait_for(|| manager
            .get_task(&task.id)
            .map(|t| t.status == TaskStatus::AwaitingApproval)
            .unwrap_or(false))
        .await
    );
}

#[tokio::test]
async fn cancellation_stops_a_running_tool() {
    struct SleepTool;
    #[async_trait]
    impl ToolHandler for SleepTool {
        async fn execute(&self, _ctx: ToolContext, _input: Value) -> Result<Value, TaskError> {
            tokio::time::sleep(Duration::from_secs(2)).await;
            Ok(json!({ "done": true }))
        }
    }

    let registry = ToolRegistry::new();
    registry
        .register(
            ToolDefinition::new("test.sleep", "Sleeps").timeout(2_000),
            Box::new(SleepTool),
        )
        .expect("register");
    let cancellation = CancellationToken::default();
    let ctx = ToolContext {
        task_id: "t".to_string(),
        step_id: "s".to_string(),
        trusted_directories: vec![],
        working_directory: None,
        command_timeout_ms: 2_000,
        cancellation: cancellation.clone(),
    };
    let handle = tokio::spawn(async move { registry.execute("test.sleep", ctx, json!({})).await });
    cancellation.cancel();
    let result = handle.await.expect("join");
    assert!(matches!(result, Err(TaskError::Cancelled)));
}

#[tokio::test]
async fn tool_timeout_is_reported() {
    struct SleepTool;
    #[async_trait]
    impl ToolHandler for SleepTool {
        async fn execute(&self, _ctx: ToolContext, _input: Value) -> Result<Value, TaskError> {
            tokio::time::sleep(Duration::from_millis(500)).await;
            Ok(json!({ "done": true }))
        }
    }

    let registry = ToolRegistry::new();
    registry
        .register(
            ToolDefinition::new("test.slow", "Slow tool").timeout(25),
            Box::new(SleepTool),
        )
        .expect("register");
    let ctx = ToolContext {
        task_id: "t".to_string(),
        step_id: "s".to_string(),
        trusted_directories: vec![],
        working_directory: None,
        command_timeout_ms: 25,
        cancellation: CancellationToken::default(),
    };
    let result = registry.execute("test.slow", ctx, json!({})).await;
    assert!(matches!(result, Err(TaskError::Timeout(_))));
}

#[tokio::test]
async fn failed_steps_are_recorded_and_task_fails() {
    let root = temp_dir("step-failure");
    let missing = root
        .join("trusted")
        .join("missing.txt")
        .to_string_lossy()
        .to_string();
    let plan = tool_plan("fs.read_file", json!({ "path": missing }));
    let manager = make_manager(&root, vec![plan.clone(), plan]).await;

    let task = manager
        .create_task("Read a missing file", "mock".to_string(), None)
        .await
        .expect("create");
    manager.plan_task(&task.id, &[]).await.expect("plan");
    manager.start_task(&task.id).await.expect("start");
    assert!(
        wait_for(|| manager
            .get_task(&task.id)
            .map(|t| t.status == TaskStatus::Failed)
            .unwrap_or(false))
        .await
    );

    let (_, errors) = manager.get_history(&task.id).expect("history");
    assert!(!errors.is_empty());
    assert!(errors
        .iter()
        .any(|e| e.message.contains("path is not a file") || e.message.contains("No such file")));
}

#[tokio::test]
async fn restart_recovery_pauses_interrupted_tasks() {
    let root = temp_dir("recovery");
    let db = root.join("tasks.sqlite3");
    let store = TaskStore::open(&db).expect("store");
    let mut task = sample_task("restart", TaskStatus::Running);
    task.execution_owner = Some("old-owner".to_string());
    task.execution_claimed_at = Some(now_seconds() - 30);
    task.steps.push(TaskStep {
        plan: generated_step("s1", vec![]),
        status: StepStatus::Running,
        result: None,
        error: None,
        attempt: 0,
        max_attempts: 1,
        started_at: Some(now_seconds()),
        completed_at: None,
    });
    store.insert_task(&task).expect("insert");

    let reopened = TaskStore::open(&db).expect("reopen");
    let recovered = reopened.recover_interrupted(0).expect("recover");
    assert!(recovered.contains(&"restart".to_string()));
    let recovered_task = reopened.get_task("restart").expect("get").expect("task");
    assert_eq!(recovered_task.status, TaskStatus::Paused);
    assert_eq!(recovered_task.steps[0].status, StepStatus::Queued);
    assert!(recovered_task.execution_owner.is_none());
}

#[tokio::test]
async fn shutdown_pauses_owned_active_tasks() {
    let root = temp_dir("shutdown");
    let manager = make_manager(&root, Vec::new()).await;
    let mut task = sample_task("running-task", TaskStatus::Running);
    task.execution_owner = Some("test-owner".to_string());
    let store = TaskStore::open(root.join("tasks.sqlite3")).expect("store");
    store.insert_task(&task).expect("insert");

    manager.shutdown().await;

    let updated = manager.get_task("running-task").expect("updated task");
    assert_eq!(updated.status, TaskStatus::Paused);
    // The claim columns are the authoritative duplicate-execution guard.
    assert!(store
        .claim_task("running-task", "another-owner", 300)
        .expect("claim after shutdown"));
}

#[tokio::test]
async fn shutdown_aborts_and_awaits_an_in_flight_execution() {
    struct TerminationMarker(Arc<Mutex<Vec<&'static str>>>);

    impl Drop for TerminationMarker {
        fn drop(&mut self) {
            self.0
                .lock()
                .expect("ordering lock")
                .push("execution_terminated");
        }
    }

    struct BlockingTool {
        started: Mutex<Option<oneshot::Sender<()>>>,
        order: Arc<Mutex<Vec<&'static str>>>,
    }

    #[async_trait]
    impl ToolHandler for BlockingTool {
        async fn execute(&self, ctx: ToolContext, _input: Value) -> Result<Value, TaskError> {
            let _termination = TerminationMarker(self.order.clone());
            if let Some(started) = self.started.lock().expect("start signal").take() {
                let _ = started.send(());
            }
            ctx.cancellation.cancelled().await;
            Err(TaskError::Cancelled)
        }
    }

    struct OrderingEventSink {
        order: Arc<Mutex<Vec<&'static str>>>,
    }

    impl TaskEventSink for OrderingEventSink {
        fn emit(&self, event: TaskEvent) {
            if event.kind == "task_paused" {
                self.order
                    .lock()
                    .expect("ordering lock")
                    .push("claim_released");
            }
        }
    }

    let root = temp_dir("shutdown-in-flight");
    let trusted = root.join("trusted");
    std::fs::create_dir_all(&trusted).expect("trusted directory");
    let order = Arc::new(Mutex::new(Vec::new()));
    let (started_tx, started_rx) = oneshot::channel::<()>();
    let plan = tool_plan("test.blocking", json!({}));
    let config = TaskManagerConfig {
        db_path: root.join("tasks.sqlite3"),
        owner_id: "test-owner".to_string(),
        command_timeout_ms: 10_000,
        max_plan_revisions: 1,
        trusted_directories: vec![trusted],
        default_model: Some("mock".to_string()),
    };
    let manager = Arc::new(
        TaskManager::new(
            config,
            Arc::new(MockProvider::new(vec![plan])),
            Arc::new(OrderingEventSink {
                order: order.clone(),
            }),
            Arc::new(NoopRuntimeStateSink),
        )
        .await
        .expect("task manager"),
    );
    manager
        .register_tool(
            ToolDefinition::new("test.blocking", "Blocks until cancelled").timeout(10_000),
            Box::new(BlockingTool {
                started: Mutex::new(Some(started_tx)),
                order: order.clone(),
            }),
        )
        .expect("blocking tool registration");

    let task = manager
        .create_task("Run an in-flight tool", "mock".to_string(), None)
        .await
        .expect("create");
    manager.plan_task(&task.id, &[]).await.expect("plan");
    manager.start_task(&task.id).await.expect("start");

    tokio::time::timeout(Duration::from_secs(5), started_rx)
        .await
        .expect("tool must start")
        .expect("start signal");
    assert_eq!(manager.active_execution_count().await, 1);
    let running = manager.get_task(&task.id).expect("running task");
    assert_eq!(running.status, TaskStatus::Running);
    assert_eq!(running.execution_owner.as_deref(), Some("test-owner"));
    assert!(running.execution_claimed_at.is_some());
    // Claim columns are authoritative and must also survive task saves.
    let store = TaskStore::open(root.join("tasks.sqlite3")).expect("store");
    assert!(
        !store
            .claim_task(&task.id, "another-owner", 300)
            .expect("claim while in flight must be rejected"),
        "in-flight execution must hold a live claim"
    );

    manager.shutdown().await;

    assert_eq!(manager.active_execution_count().await, 0);
    let paused = manager.get_task(&task.id).expect("paused task");
    assert_eq!(paused.status, TaskStatus::Paused);
    assert!(paused.execution_owner.is_none());
    assert!(paused.execution_claimed_at.is_none());
    assert!(
        store
            .claim_task(&task.id, "another-owner", 300)
            .expect("claim after shutdown must be available"),
        "shutdown must release the execution claim"
    );

    let markers = order.lock().expect("ordering result").clone();
    let terminated = markers
        .iter()
        .position(|marker| *marker == "execution_terminated")
        .expect("execution termination marker");
    let released = markers
        .iter()
        .position(|marker| *marker == "claim_released")
        .expect("claim release marker");
    assert!(
        terminated < released,
        "unexpected shutdown order: {markers:?}"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn duplicate_execution_claims_are_rejected() {
    let root = temp_dir("claims");
    let store = TaskStore::open(root.join("tasks.sqlite3")).expect("store");
    store
        .insert_task(&sample_task("claim", TaskStatus::Queued))
        .expect("insert");
    assert!(store.claim_task("claim", "owner-a", 300).expect("claim a"));
    assert!(!store
        .claim_task("claim", "owner-b", 300)
        .expect("claim b rejected"));
    assert!(store
        .claim_task("claim", "owner-a", 300)
        .expect("reclaim a"));
    store.release_task("claim", "owner-a").expect("release");
    assert!(store
        .claim_task("claim", "owner-b", 300)
        .expect("claim b after release"));
}

#[cfg(unix)]
#[test]
fn unix_authorize_path_blocks_symlink_escape_and_keeps_internal_links() {
    use std::os::unix::fs::symlink;

    let root = temp_dir("symlink-root");
    let outside = temp_dir("symlink-outside");
    std::fs::write(outside.join("secret.txt"), "secret").expect("write outside file");
    symlink(&outside, root.join("escape")).expect("create outside symlink");
    let trusted = vec![root.canonicalize().expect("canonical root")];

    assert!(authorize_path_buf(&root.join("escape").join("secret.txt"), &trusted).is_err());
    assert!(authorize_path_buf(&root.join("escape"), &trusted).is_err());

    let dangling_target = outside.join("not-created-yet.txt");
    symlink(&dangling_target, root.join("dangling")).expect("create dangling symlink");
    assert!(authorize_path_buf(&root.join("dangling"), &trusted).is_err());

    let internal_target = root.join("target");
    std::fs::create_dir_all(&internal_target).expect("create internal target");
    symlink(&internal_target, root.join("inside")).expect("create internal symlink");
    let resolved = authorize_path_buf(&root.join("inside").join("new.txt"), &trusted)
        .expect("resolvable internal symlink must remain authorized");
    assert!(resolved.starts_with(&trusted[0]));

    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(outside);
}

#[cfg(unix)]
#[test]
fn unix_case_variant_siblings_are_distinct() {
    let parent = temp_dir("case-parent");
    let root = parent.join("Root");
    let sibling = parent.join("RootSibling");
    let variant = parent.join("ROOT");
    for path in [&root, &sibling, &variant] {
        std::fs::create_dir_all(path).expect("create case directory");
    }
    let trusted = vec![root.canonicalize().expect("canonical root")];

    let authorized_root =
        authorize_path_buf(&root.join("file.txt"), &trusted).expect("authorize root file");
    assert!(authorized_root.starts_with(&trusted[0]));
    // Unix is case-sensitive: a case-variant sibling is a different directory,
    // not an alias of the trusted root.
    assert!(authorize_path_buf(&variant.join("file.txt"), &trusted).is_err());
    assert!(authorize_path_buf(&sibling.join("file.txt"), &trusted).is_err());

    let _ = std::fs::remove_dir_all(parent);
}

#[cfg(windows)]
#[test]
fn windows_case_variant_paths_resolve_and_siblings_are_denied() {
    use nova_tasks::paths::normalize_trusted_dir_path;

    let parent = temp_dir("case-parent-windows");
    let root = parent.join("Root");
    std::fs::create_dir_all(&root).expect("create root");
    let trusted_root = normalize_trusted_dir_path(&root).expect("trusted root");
    let trusted = vec![trusted_root.clone()];

    let variant = parent.join("ROOT");
    assert!(variant.is_dir(), "Windows paths must be case-insensitive");
    let authorized =
        authorize_path_buf(&variant.join("file.txt"), &trusted).expect("authorize case variant");
    let authorized_text = authorized.to_string_lossy().to_ascii_lowercase();
    let trusted_text = trusted_root.to_string_lossy().to_ascii_lowercase();
    assert!(authorized_text.starts_with(&trusted_text));

    let sibling = parent.join("RootSibling");
    std::fs::create_dir_all(&sibling).expect("create sibling");
    assert!(authorize_path_buf(&sibling.join("file.txt"), &trusted).is_err());

    let _ = std::fs::remove_dir_all(parent);
}

#[cfg(unix)]
#[test]
fn unix_non_utf8_paths_are_preserved_and_hashed_distinctly() {
    use std::ffi::OsString;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    let root = temp_dir("non-utf8");
    let mut bytes_a = vec![b'f', 0xff];
    bytes_a.extend_from_slice(b".txt");
    let mut bytes_b = vec![b'f', 0xfe];
    bytes_b.extend_from_slice(b".txt");
    let name_a = OsString::from_vec(bytes_a);
    let name_b = OsString::from_vec(bytes_b);
    let path_a = root.join(name_a);
    let path_b = root.join(name_b);
    std::fs::write(&path_a, b"a").expect("write non-UTF-8 file a");
    std::fs::write(&path_b, b"b").expect("write non-UTF-8 file b");
    let trusted = vec![root.canonicalize().expect("canonical root")];

    let authorized = authorize_path_buf(&path_a, &trusted).expect("authorize non-UTF-8 path");
    assert_eq!(
        authorized.file_name().expect("file name").as_bytes(),
        path_a.file_name().expect("file name").as_bytes()
    );

    let labels = path_strings(&[path_a.clone(), path_b.clone()]);
    assert_ne!(labels[0], labels[1]);
    let identities = path_identities(&[path_a.clone(), path_b.clone()]);
    assert_ne!(identities[0], identities[1]);

    let input = json!({ "path": "unchanged" });
    let hash_a = action_hash("fs.read_file", &input, &[], &[path_a]);
    let hash_b = action_hash("fs.read_file", &input, &[], &[path_b]);
    assert_ne!(hash_a, hash_b);

    let comma_hash = action_hash("fs.read_file", &input, &[], &[root.join("a,b")]);
    let split_hash = action_hash(
        "fs.read_file",
        &input,
        &[],
        &[root.join("a"), root.join("b")],
    );
    assert_ne!(comma_hash, split_hash);

    let _ = std::fs::remove_dir_all(root);
}
