use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

/// Names exposed by the capability API. These are stable identifiers; renaming
/// one would require a migration because they are persisted as JSON keys.
pub const CAPABILITY_NAMES: &[&str] = &[
    "background_operation",
    "scheduled_tasks",
    "file_monitoring",
    "git_monitoring",
    "autonomous_suggestions",
    "automatic_workflow_execution",
    "improvement_analysis",
    "notifications",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperatingMode {
    OnDemand,
    Background,
    Autonomous,
}

impl OperatingMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OnDemand => "on_demand",
            Self::Background => "background",
            Self::Autonomous => "autonomous",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::OnDemand => "On-demand",
            Self::Background => "Background",
            Self::Autonomous => "Autonomous",
        }
    }

    /// Mode gate for a runtime component. This never mutates capability flags.
    pub fn allows(self, component: AutomationComponent) -> bool {
        match component {
            AutomationComponent::Notifications => true,
            AutomationComponent::BackgroundOperation
            | AutomationComponent::ScheduledTasks
            | AutomationComponent::FileMonitoring
            | AutomationComponent::GitMonitoring
            | AutomationComponent::ImprovementAnalysis => {
                matches!(self, Self::Background | Self::Autonomous)
            }
            AutomationComponent::AutonomousSuggestions
            | AutomationComponent::AutomaticWorkflowExecution => self == Self::Autonomous,
        }
    }
}

impl Default for OperatingMode {
    fn default() -> Self {
        Self::OnDemand
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutomationComponent {
    BackgroundOperation,
    ScheduledTasks,
    FileMonitoring,
    GitMonitoring,
    AutonomousSuggestions,
    AutomaticWorkflowExecution,
    ImprovementAnalysis,
    Notifications,
}

impl AutomationComponent {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BackgroundOperation => "background_operation",
            Self::ScheduledTasks => "scheduled_tasks",
            Self::FileMonitoring => "file_monitoring",
            Self::GitMonitoring => "git_monitoring",
            Self::AutonomousSuggestions => "autonomous_suggestions",
            Self::AutomaticWorkflowExecution => "automatic_workflow_execution",
            Self::ImprovementAnalysis => "improvement_analysis",
            Self::Notifications => "notifications",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "background_operation" => Some(Self::BackgroundOperation),
            "scheduled_tasks" => Some(Self::ScheduledTasks),
            "file_monitoring" => Some(Self::FileMonitoring),
            "git_monitoring" => Some(Self::GitMonitoring),
            "autonomous_suggestions" => Some(Self::AutonomousSuggestions),
            "automatic_workflow_execution" => Some(Self::AutomaticWorkflowExecution),
            "improvement_analysis" => Some(Self::ImprovementAnalysis),
            "notifications" => Some(Self::Notifications),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Capabilities {
    pub background_operation: bool,
    pub scheduled_tasks: bool,
    pub file_monitoring: bool,
    pub git_monitoring: bool,
    pub autonomous_suggestions: bool,
    pub automatic_workflow_execution: bool,
    pub improvement_analysis: bool,
    pub notifications: bool,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            background_operation: false,
            scheduled_tasks: false,
            file_monitoring: false,
            git_monitoring: false,
            autonomous_suggestions: false,
            automatic_workflow_execution: false,
            improvement_analysis: false,
            // Notifications are not external contributions and are useful for
            // manual tasks; every automation capability remains off by default.
            notifications: true,
        }
    }
}

impl Capabilities {
    pub fn enabled(&self, component: AutomationComponent) -> bool {
        match component {
            AutomationComponent::BackgroundOperation => self.background_operation,
            AutomationComponent::ScheduledTasks => self.scheduled_tasks,
            AutomationComponent::FileMonitoring => self.file_monitoring,
            AutomationComponent::GitMonitoring => self.git_monitoring,
            AutomationComponent::AutonomousSuggestions => self.autonomous_suggestions,
            AutomationComponent::AutomaticWorkflowExecution => self.automatic_workflow_execution,
            AutomationComponent::ImprovementAnalysis => self.improvement_analysis,
            AutomationComponent::Notifications => self.notifications,
        }
    }

    pub fn set(&mut self, component: AutomationComponent, enabled: bool) {
        match component {
            AutomationComponent::BackgroundOperation => self.background_operation = enabled,
            AutomationComponent::ScheduledTasks => self.scheduled_tasks = enabled,
            AutomationComponent::FileMonitoring => self.file_monitoring = enabled,
            AutomationComponent::GitMonitoring => self.git_monitoring = enabled,
            AutomationComponent::AutonomousSuggestions => self.autonomous_suggestions = enabled,
            AutomationComponent::AutomaticWorkflowExecution => {
                self.automatic_workflow_execution = enabled
            }
            AutomationComponent::ImprovementAnalysis => self.improvement_analysis = enabled,
            AutomationComponent::Notifications => self.notifications = enabled,
        }
    }

    pub fn as_map(&self) -> std::collections::BTreeMap<String, bool> {
        CAPABILITY_NAMES
            .iter()
            .map(|name| {
                let component = AutomationComponent::parse(name).expect("constant capability name");
                ((*name).to_string(), self.enabled(component))
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EffectiveCapabilities {
    pub background_operation: bool,
    pub scheduled_tasks: bool,
    pub file_monitoring: bool,
    pub git_monitoring: bool,
    pub autonomous_suggestions: bool,
    pub automatic_workflow_execution: bool,
    pub improvement_analysis: bool,
    pub notifications: bool,
}

impl EffectiveCapabilities {
    pub fn enabled(&self, component: AutomationComponent) -> bool {
        match component {
            AutomationComponent::BackgroundOperation => self.background_operation,
            AutomationComponent::ScheduledTasks => self.scheduled_tasks,
            AutomationComponent::FileMonitoring => self.file_monitoring,
            AutomationComponent::GitMonitoring => self.git_monitoring,
            AutomationComponent::AutonomousSuggestions => self.autonomous_suggestions,
            AutomationComponent::AutomaticWorkflowExecution => self.automatic_workflow_execution,
            AutomationComponent::ImprovementAnalysis => self.improvement_analysis,
            AutomationComponent::Notifications => self.notifications,
        }
    }

    pub fn set(&mut self, component: AutomationComponent, enabled: bool) {
        match component {
            AutomationComponent::BackgroundOperation => self.background_operation = enabled,
            AutomationComponent::ScheduledTasks => self.scheduled_tasks = enabled,
            AutomationComponent::FileMonitoring => self.file_monitoring = enabled,
            AutomationComponent::GitMonitoring => self.git_monitoring = enabled,
            AutomationComponent::AutonomousSuggestions => self.autonomous_suggestions = enabled,
            AutomationComponent::AutomaticWorkflowExecution => {
                self.automatic_workflow_execution = enabled
            }
            AutomationComponent::ImprovementAnalysis => self.improvement_analysis = enabled,
            AutomationComponent::Notifications => self.notifications = enabled,
        }
    }
}

impl Default for EffectiveCapabilities {
    fn default() -> Self {
        Self {
            background_operation: false,
            scheduled_tasks: false,
            file_monitoring: false,
            git_monitoring: false,
            autonomous_suggestions: false,
            automatic_workflow_execution: false,
            improvement_analysis: false,
            notifications: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationConfig {
    pub mode: OperatingMode,
    pub capabilities: Capabilities,
    pub paused: bool,
}

impl Default for AutomationConfig {
    fn default() -> Self {
        Self {
            mode: OperatingMode::OnDemand,
            capabilities: Capabilities::default(),
            paused: false,
        }
    }
}

/// Startup defaults loaded from `nova-agent.toml`. Runtime changes are stored
/// in SQLite and take precedence after the first launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationStartupConfig {
    pub directory: Option<String>,
    pub mode: OperatingMode,
    pub capabilities: Capabilities,
}

impl Default for AutomationStartupConfig {
    fn default() -> Self {
        Self {
            directory: None,
            mode: OperatingMode::OnDemand,
            capabilities: Capabilities::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationStatus {
    pub mode: OperatingMode,
    pub mode_label: String,
    pub capabilities: Capabilities,
    pub effective_capabilities: EffectiveCapabilities,
    pub paused: bool,
    pub active_components: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationEvent {
    pub kind: String,
    pub message: String,
    pub timestamp: u64,
    pub payload: Value,
}

impl AutomationEvent {
    pub fn new(kind: impl Into<String>, message: impl Into<String>, payload: Value) -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default();
        Self {
            kind: kind.into(),
            message: message.into(),
            timestamp,
            payload,
        }
    }
}
