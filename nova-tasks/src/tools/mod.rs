pub mod builtin;

use crate::cancellation::CancellationToken;
use crate::errors::TaskError;
use crate::types::ToolDefinition;
use crate::validation::validate_value;
use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct ToolContext {
    pub task_id: String,
    pub step_id: String,
    pub trusted_directories: Vec<PathBuf>,
    pub working_directory: Option<PathBuf>,
    pub command_timeout_ms: u64,
    pub cancellation: CancellationToken,
}

#[async_trait]
pub trait ToolHandler: Send + Sync {
    async fn execute(&self, ctx: ToolContext, input: Value) -> Result<Value, TaskError>;
}

pub struct RegisteredTool {
    pub definition: ToolDefinition,
    pub handler: Box<dyn ToolHandler>,
}

#[derive(Clone)]
pub struct ToolRegistry {
    tools: Arc<RwLock<HashMap<String, Arc<RegisteredTool>>>>,
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self {
            tools: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn register(
        &self,
        definition: ToolDefinition,
        handler: Box<dyn ToolHandler>,
    ) -> Result<(), TaskError> {
        if definition.name.trim().is_empty() {
            return Err(TaskError::Invalid(
                "tool name must not be empty".to_string(),
            ));
        }
        let mut tools = self.tools.write().expect("tool registry lock poisoned");
        if tools.contains_key(&definition.name) {
            return Err(TaskError::Conflict(format!(
                "tool already registered: {}",
                definition.name
            )));
        }
        tools.insert(
            definition.name.clone(),
            Arc::new(RegisteredTool {
                definition,
                handler,
            }),
        );
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<ToolDefinition> {
        self.tools
            .read()
            .expect("tool registry lock poisoned")
            .get(name)
            .map(|tool| tool.definition.clone())
    }

    pub fn definitions(&self) -> Vec<ToolDefinition> {
        let mut values: Vec<ToolDefinition> = self
            .tools
            .read()
            .expect("tool registry lock poisoned")
            .values()
            .map(|tool| tool.definition.clone())
            .collect();
        values.sort_by(|a, b| a.name.cmp(&b.name));
        values
    }

    pub fn contains(&self, name: &str) -> bool {
        self.tools
            .read()
            .expect("tool registry lock poisoned")
            .contains_key(name)
    }

    pub async fn execute(
        &self,
        name: &str,
        ctx: ToolContext,
        input: Value,
    ) -> Result<Value, TaskError> {
        let tool = {
            let tools = self.tools.read().expect("tool registry lock poisoned");
            tools
                .get(name)
                .cloned()
                .ok_or_else(|| TaskError::Invalid(format!("unregistered tool: {name}")))?
        };
        validate_value(&tool.definition.input_schema, &input, "input")?;
        let timeout = Duration::from_millis(tool.definition.timeout_ms.max(1));
        let future = tool.handler.execute(ctx.clone(), input);
        if ctx.cancellation.is_cancelled() {
            return Err(TaskError::Cancelled);
        }
        if tool.definition.cancellable {
            tokio::select! {
                _ = ctx.cancellation.cancelled() => Err(TaskError::Cancelled),
                result = tokio::time::timeout(timeout, future) => {
                    result.map_err(|_| TaskError::Timeout(tool.definition.timeout_ms))?
                }
            }
        } else {
            tokio::time::timeout(timeout, future)
                .await
                .map_err(|_| TaskError::Timeout(tool.definition.timeout_ms))?
        }
    }
}

pub fn register_builtin_tools(registry: &ToolRegistry) -> Result<(), TaskError> {
    builtin::register_all(registry)
}
