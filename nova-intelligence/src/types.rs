use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

fn now() -> DateTime<Utc> {
    Utc::now()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    Decided,
    NeedsUserChoice,
    NeedsInformation,
    Unknown,
    Blocked,
}

impl DecisionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Decided => "decided",
            Self::NeedsUserChoice => "needs_user_choice",
            Self::NeedsInformation => "needs_information",
            Self::Unknown => "unknown",
            Self::Blocked => "blocked",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "needs_user_choice" => Self::NeedsUserChoice,
            "needs_information" => Self::NeedsInformation,
            "unknown" => Self::Unknown,
            "blocked" => Self::Blocked,
            _ => Self::Decided,
        }
    }

    /// True when the decision must remain in the outstanding decision center.
    pub fn is_outstanding(self) -> bool {
        matches!(
            self,
            Self::NeedsUserChoice
                | Self::NeedsInformation
                | Self::Unknown
                | Self::Blocked
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DecisionStatus {
    #[default]
    Open,
    Resolved,
    Cancelled,
}

impl DecisionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Resolved => "resolved",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "resolved" => Self::Resolved,
            "cancelled" => Self::Cancelled,
            _ => Self::Open,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    #[default]
    Inference,
    VerifiedFact,
    Assumption,
    UserPreference,
    RetrievedMemory,
    ToolResult,
    PermissionBoundary,
}

impl EvidenceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inference => "inference",
            Self::VerifiedFact => "verified_fact",
            Self::Assumption => "assumption",
            Self::UserPreference => "user_preference",
            Self::RetrievedMemory => "retrieved_memory",
            Self::ToolResult => "tool_result",
            Self::PermissionBoundary => "permission_boundary",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub kind: EvidenceKind,
    pub text: String,
    #[serde(default)]
    pub source_reference: Option<String>,
    /// Whether this evidence was checked against an authoritative source.
    #[serde(default)]
    pub verified: bool,
}

impl Evidence {
    pub fn new(kind: EvidenceKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
            source_reference: None,
            verified: matches!(kind, EvidenceKind::VerifiedFact | EvidenceKind::ToolResult),
        }
    }

    pub fn with_source(mut self, source: impl Into<String>) -> Self {
        self.source_reference = Some(source.into());
        self
    }
}

/// Heuristic factor scores. Each value is deliberately ordinal (-3..=3),
/// not a calibrated probability. The basis strings explain the scoring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct FactorScores {
    #[serde(default)]
    pub alignment: i8,
    #[serde(default)]
    pub feasibility: i8,
    #[serde(default)]
    pub information: i8,
    #[serde(default)]
    pub outcome: i8,
    #[serde(default)]
    pub cost: i8,
    #[serde(default)]
    pub time: i8,
    #[serde(default)]
    pub risk: i8,
    #[serde(default)]
    pub reversibility: i8,
    #[serde(default)]
    pub preference: i8,
    #[serde(default)]
    pub permissions: i8,
}

impl FactorScores {
    pub fn clamp(&mut self) {
        for value in [
            &mut self.alignment,
            &mut self.feasibility,
            &mut self.information,
            &mut self.outcome,
            &mut self.cost,
            &mut self.time,
            &mut self.risk,
            &mut self.reversibility,
            &mut self.preference,
            &mut self.permissions,
        ] {
            *value = (*value).clamp(-3, 3);
        }
    }

    pub fn total(self) -> i32 {
        self.alignment as i32
            + self.feasibility as i32
            + self.information as i32
            + self.outcome as i32
            + self.cost as i32
            + self.time as i32
            + self.risk as i32
            + self.reversibility as i32
            + self.preference as i32
            + self.permissions as i32
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alternative {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub advantages: Vec<String>,
    #[serde(default)]
    pub disadvantages: Vec<String>,
    #[serde(default)]
    pub scores: FactorScores,
    #[serde(default)]
    pub evidence: Vec<Evidence>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DecisionInput {
    pub question: String,
    #[serde(default)]
    pub context: Vec<String>,
    #[serde(default)]
    pub alternatives: Vec<Alternative>,
    #[serde(default)]
    pub verified_facts: Vec<String>,
    #[serde(default)]
    pub assumptions: Vec<String>,
    #[serde(default)]
    pub missing_information: Vec<String>,
    #[serde(default)]
    pub user_preferences: Vec<String>,
    #[serde(default)]
    pub preferred_alternative_ids: Vec<String>,
    #[serde(default)]
    pub blocked_reason: Option<String>,
    #[serde(default)]
    pub permission_denied: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecisionEvaluation {
    pub kind: DecisionKind,
    #[serde(default)]
    pub selected_alternative_id: Option<String>,
    pub rationale: String,
    #[serde(default)]
    pub basis: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecisionResolution {
    pub choice_id: Option<String>,
    #[serde(default)]
    pub free_text: Option<String>,
    pub decided_by: String,
    #[serde(default)]
    pub note: Option<String>,
    pub resolved_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecisionRequest {
    pub id: String,
    pub kind: DecisionKind,
    pub status: DecisionStatus,
    pub question: String,
    #[serde(default)]
    pub context: Vec<String>,
    #[serde(default)]
    pub alternatives: Vec<Alternative>,
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    #[serde(default)]
    pub recommendation: Option<String>,
    #[serde(default)]
    pub why_user_input_required: Option<String>,
    #[serde(default)]
    pub after_choice: Option<String>,
    pub evaluation: DecisionEvaluation,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub resolved_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub resolution: Option<DecisionResolution>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolveDecisionInput {
    #[serde(default)]
    pub choice_id: Option<String>,
    #[serde(default)]
    pub free_text: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecisionCounts {
    pub total: usize,
    pub outstanding: usize,
    pub needs_user_choice: usize,
    pub needs_information: usize,
    pub blocked: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutingTaskKind {
    Programming,
    GeneralReasoning,
    Summarization,
    ComplexPlanning,
    Classification,
    Unknown,
}

impl RoutingTaskKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Programming => "programming",
            Self::GeneralReasoning => "general_reasoning",
            Self::Summarization => "summarization",
            Self::ComplexPlanning => "complex_planning",
            Self::Classification => "classification",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "programming" => Self::Programming,
            "general_reasoning" => Self::GeneralReasoning,
            "summarization" => Self::Summarization,
            "complex_planning" => Self::ComplexPlanning,
            "classification" => Self::Classification,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RoutingPreferences {
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default)]
    pub preferred_models: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteCandidate {
    pub name: String,
    pub score: i32,
    pub reason: String,
    #[serde(default)]
    pub context_window_estimate: u64,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelRoute {
    pub id: String,
    pub task_kind: RoutingTaskKind,
    pub selected_model: Option<String>,
    pub reason: String,
    #[serde(default)]
    pub candidates: Vec<RouteCandidate>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub fallback_used: bool,
    #[serde(default)]
    pub requested_context_tokens: u64,
    #[serde(default)]
    pub available_memory_mb: Option<u64>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ContextSource {
    #[default]
    Conversation,
    Objective,
    Project,
    Memory,
    TaskHistory,
    Decision,
    ToolResult,
    Constraint,
}

impl ContextSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Conversation => "conversation",
            Self::Objective => "objective",
            Self::Project => "project",
            Self::Memory => "memory",
            Self::TaskHistory => "task_history",
            Self::Decision => "decision",
            Self::ToolResult => "tool_result",
            Self::Constraint => "constraint",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ContextOrigin {
    #[default]
    User,
    Inferred,
    System,
    Tool,
    Memory,
}

impl ContextOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Inferred => "inferred",
            Self::System => "system",
            Self::Tool => "tool",
            Self::Memory => "memory",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextItem {
    pub id: String,
    pub content: String,
    pub source: ContextSource,
    #[serde(default)]
    pub origin: ContextOrigin,
    #[serde(default)]
    pub relevance: u8,
    #[serde(default)]
    pub provenance: Option<String>,
    /// Critical items are never silently dropped, even when over budget.
    #[serde(default)]
    pub critical: bool,
    /// Older, low-priority items may be reduced to an extractive summary.
    #[serde(default)]
    pub summarizable: bool,
    #[serde(default)]
    pub was_summarized: bool,
    #[serde(default)]
    pub tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextAssemblyRequest {
    pub objective: String,
    #[serde(default = "default_context_budget")]
    pub budget_tokens: u64,
    #[serde(default)]
    pub items: Vec<ContextItem>,
}

fn default_context_budget() -> u64 {
    8_192
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextAssembly {
    pub id: String,
    pub included: Vec<ContextItem>,
    #[serde(default)]
    pub omitted: Vec<ContextItem>,
    pub estimated_tokens: u64,
    pub budget_tokens: u64,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanValidationRequest {
    pub plan_json: String,
    #[serde(default)]
    pub available_permissions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanAssessment {
    pub valid: bool,
    #[serde(default)]
    pub issues: Vec<String>,
    #[serde(default)]
    pub missing_permissions: Vec<String>,
    #[serde(default)]
    pub prerequisites: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub step_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStage {
    Before,
    During,
    After,
}

impl VerificationStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Before => "before",
            Self::During => "during",
            Self::After => "after",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "before" => Self::Before,
            "during" => Self::During,
            _ => Self::After,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationOutcome {
    ActionCompleted,
    ActionAttempted,
    ActionFailed,
    ResultVerified,
    ResultNotVerified,
}

impl VerificationOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ActionCompleted => "action_completed",
            Self::ActionAttempted => "action_attempted",
            Self::ActionFailed => "action_failed",
            Self::ResultVerified => "result_verified",
            Self::ResultNotVerified => "result_not_verified",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VerificationEvidence {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub errors: Vec<String>,
    #[serde(default)]
    pub results_count: usize,
    #[serde(default)]
    pub steps_completed: usize,
    #[serde(default)]
    pub steps_total: usize,
    #[serde(default)]
    pub expected_outcome: String,
    #[serde(default)]
    pub observed_outcome: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerificationRecord {
    pub id: String,
    #[serde(default)]
    pub task_id: Option<String>,
    pub stage: VerificationStage,
    pub outcome: VerificationOutcome,
    pub summary: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub retry_recommended: bool,
    #[serde(default)]
    pub limits_exhausted: bool,
    pub created_at: DateTime<Utc>,
}

pub const KNOWN_AGENT_ROLES: [&str; 6] = [
    "researcher",
    "programmer",
    "code_reviewer",
    "planner",
    "analyst",
    "tester",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DelegationLimits {
    #[serde(default = "default_max_concurrent")]
    pub max_concurrent: usize,
    #[serde(default = "default_max_depth")]
    pub max_depth: u32,
    #[serde(default = "default_max_duration_ms")]
    pub max_duration_ms: u64,
    #[serde(default = "default_max_model_calls")]
    pub max_model_calls: u32,
}

fn default_max_concurrent() -> usize {
    3
}
fn default_max_depth() -> u32 {
    2
}
fn default_max_duration_ms() -> u64 {
    600_000
}
fn default_max_model_calls() -> u32 {
    8
}

impl Default for DelegationLimits {
    fn default() -> Self {
        Self {
            max_concurrent: default_max_concurrent(),
            max_depth: default_max_depth(),
            max_duration_ms: default_max_duration_ms(),
            max_model_calls: default_max_model_calls(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DelegationStatus {
    #[default]
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
}

impl DelegationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "running" => Self::Running,
            "queued" => Self::Queued,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => Self::Queued,
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DelegationResult {
    pub summary: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub outcome: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Delegation {
    pub id: String,
    pub role: String,
    pub objective: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub context_item_ids: Vec<String>,
    /// Only the minimal context passed to this assignment.
    #[serde(default)]
    pub context: Vec<String>,
    #[serde(default)]
    pub coordinator_task_id: Option<String>,
    #[serde(default)]
    pub parent_delegation_id: Option<String>,
    #[serde(default)]
    pub depth: u32,
    pub status: DelegationStatus,
    #[serde(default)]
    pub assigned_task_id: Option<String>,
    #[serde(default)]
    pub inherited_permissions: Vec<String>,
    #[serde(default)]
    pub limits: DelegationLimits,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub completed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub result: Option<DelegationResult>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DelegationRequest {
    pub role: String,
    pub objective: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub context_item_ids: Vec<String>,
    /// Only the minimal context needed for this assignment.
    #[serde(default)]
    pub context: Vec<String>,
    #[serde(default)]
    pub coordinator_task_id: Option<String>,
    #[serde(default)]
    pub parent_delegation_id: Option<String>,
    #[serde(default)]
    pub requested_permissions: Vec<String>,
    #[serde(default)]
    pub token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DelegationTaskStatus {
    pub status: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DelegationCounts {
    pub total: usize,
    pub active: usize,
    pub completed: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExperienceKind {
    SuccessfulApproach,
    FailedApproach,
    UserPreference,
    RepeatedCorrection,
    ProjectConvention,
    ProblemSolution,
}

impl ExperienceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SuccessfulApproach => "successful_approach",
            Self::FailedApproach => "failed_approach",
            Self::UserPreference => "user_preference",
            Self::RepeatedCorrection => "repeated_correction",
            Self::ProjectConvention => "project_convention",
            Self::ProblemSolution => "problem_solution",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "failed_approach" => Self::FailedApproach,
            "user_preference" => Self::UserPreference,
            "repeated_correction" => Self::RepeatedCorrection,
            "project_convention" => Self::ProjectConvention,
            "problem_solution" => Self::ProblemSolution,
            _ => Self::SuccessfulApproach,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExperienceRecord {
    pub id: String,
    pub kind: ExperienceKind,
    pub subject: String,
    pub outcome: String,
    pub lesson: String,
    #[serde(default)]
    pub source_reference: Option<String>,
    #[serde(default)]
    pub occurrences: u32,
    #[serde(default)]
    pub memory_pending_id: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedbackRequest {
    pub kind: ExperienceKind,
    pub subject: String,
    pub outcome: String,
    pub lesson: String,
    #[serde(default)]
    pub source_reference: Option<String>,
    /// When true and consent/capability gates allow it, the agent creates a
    /// pending memory for explicit user approval. Nothing is stored silently.
    #[serde(default)]
    pub propose_memory: bool,
    #[serde(default)]
    pub token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryCandidateProposal {
    pub content: String,
    pub category: String,
    pub tags: Vec<String>,
    pub source: String,
    pub confidence: f64,
    pub sensitivity: String,
    pub persistence: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IntelligenceSettingsPatch {
    #[serde(default)]
    pub routing_enabled: Option<bool>,
    #[serde(default)]
    pub default_model: Option<Option<String>>,
    #[serde(default)]
    pub preferred_models: Option<HashMap<String, String>>,
    #[serde(default)]
    pub context_budget_tokens: Option<u64>,
    #[serde(default)]
    pub context_reserve_tokens: Option<u64>,
    #[serde(default)]
    pub max_concurrent_agents: Option<usize>,
    #[serde(default)]
    pub max_delegation_depth: Option<u32>,
    #[serde(default)]
    pub max_delegation_duration_ms: Option<u64>,
    #[serde(default)]
    pub max_model_calls_per_task: Option<u32>,
    #[serde(default)]
    pub verification_retry_limit: Option<u32>,
    #[serde(default)]
    pub verification_timeout_ms: Option<u64>,
    #[serde(default)]
    pub learning_enabled: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IntelligenceStartupConfig {
    pub directory: Option<String>,
    pub routing_enabled: bool,
    pub default_model: Option<String>,
    pub preferred_models: HashMap<String, String>,
    pub context_budget_tokens: u64,
    pub context_reserve_tokens: u64,
    pub max_concurrent_agents: usize,
    pub max_delegation_depth: u32,
    pub max_delegation_duration_ms: u64,
    pub max_model_calls_per_task: u32,
    pub verification_retry_limit: u32,
    pub verification_timeout_ms: u64,
    pub learning_enabled: bool,
}

impl Default for IntelligenceStartupConfig {
    fn default() -> Self {
        Self {
            directory: None,
            routing_enabled: true,
            default_model: None,
            preferred_models: HashMap::new(),
            context_budget_tokens: 8_192,
            context_reserve_tokens: 1_024,
            max_concurrent_agents: 3,
            max_delegation_depth: 2,
            max_delegation_duration_ms: 600_000,
            max_model_calls_per_task: 8,
            verification_retry_limit: 2,
            verification_timeout_ms: 30_000,
            learning_enabled: true,
        }
    }
}

impl IntelligenceStartupConfig {
    pub fn validated(&self) -> Self {
        let mut config = self.clone();
        config.context_budget_tokens = config.context_budget_tokens.clamp(2_048, 262_144);
        config.context_reserve_tokens = config
            .context_reserve_tokens
            .min(config.context_budget_tokens.saturating_sub(1_024));
        config.max_concurrent_agents = config.max_concurrent_agents.clamp(1, 16);
        config.max_delegation_depth = config.max_delegation_depth.clamp(0, 5);
        config.max_delegation_duration_ms = config.max_delegation_duration_ms.clamp(1_000, 3_600_000);
        config.max_model_calls_per_task = config.max_model_calls_per_task.clamp(1, 100);
        config.verification_retry_limit = config.verification_retry_limit.clamp(0, 10);
        config.verification_timeout_ms = config.verification_timeout_ms.clamp(1_000, 600_000);
        config
    }

    pub fn apply_patch(&mut self, patch: IntelligenceSettingsPatch) {
        if let Some(value) = patch.routing_enabled {
            self.routing_enabled = value;
        }
        if let Some(value) = patch.default_model {
            self.default_model = value;
        }
        if let Some(value) = patch.preferred_models {
            self.preferred_models = value;
        }
        if let Some(value) = patch.context_budget_tokens {
            self.context_budget_tokens = value;
        }
        if let Some(value) = patch.context_reserve_tokens {
            self.context_reserve_tokens = value;
        }
        if let Some(value) = patch.max_concurrent_agents {
            self.max_concurrent_agents = value;
        }
        if let Some(value) = patch.max_delegation_depth {
            self.max_delegation_depth = value;
        }
        if let Some(value) = patch.max_delegation_duration_ms {
            self.max_delegation_duration_ms = value;
        }
        if let Some(value) = patch.max_model_calls_per_task {
            self.max_model_calls_per_task = value;
        }
        if let Some(value) = patch.verification_retry_limit {
            self.verification_retry_limit = value;
        }
        if let Some(value) = patch.verification_timeout_ms {
            self.verification_timeout_ms = value;
        }
        if let Some(value) = patch.learning_enabled {
            self.learning_enabled = value;
        }
        *self = self.validated();
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IntelligenceStatus {
    pub config: IntelligenceStartupConfig,
    pub decisions: DecisionCounts,
    pub delegations: DelegationCounts,
    pub verification_records: usize,
    pub route_decisions: usize,
    pub context_assemblies: usize,
    pub experience_records: usize,
    pub provider_available: bool,
    pub provider_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IntelligenceEvent {
    pub kind: String,
    pub message: String,
    pub payload: serde_json::Value,
}

impl IntelligenceEvent {
    pub fn new(
        kind: impl Into<String>,
        message: impl Into<String>,
        payload: serde_json::Value,
    ) -> Self {
        Self {
            kind: kind.into(),
            message: message.into(),
            payload,
        }
    }
}

pub fn now_utc() -> DateTime<Utc> {
    now()
}
