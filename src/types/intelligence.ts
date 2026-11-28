// Wire types and pure helpers for the Phase 6 intelligence core.
// Field names mirror the agent's snake_case JSON contract.

export type DecisionKind =
  | "decided"
  | "needs_user_choice"
  | "needs_information"
  | "unknown"
  | "blocked";

export type DecisionStatus = "open" | "resolved" | "cancelled";

export type EvidenceKind =
  | "inference"
  | "verified_fact"
  | "assumption"
  | "user_preference"
  | "retrieved_memory"
  | "tool_result"
  | "permission_boundary";

export interface Evidence {
  kind: EvidenceKind;
  text: string;
  source_reference?: string | null;
  verified: boolean;
}

export interface FactorScores {
  alignment: number;
  feasibility: number;
  information: number;
  outcome: number;
  cost: number;
  time: number;
  risk: number;
  reversibility: number;
  preference: number;
  permissions: number;
}

export interface Alternative {
  id: string;
  title: string;
  summary?: string;
  advantages: string[];
  disadvantages: string[];
  scores: FactorScores;
  evidence: Evidence[];
}

export interface DecisionInput {
  question: string;
  context?: string[];
  alternatives?: Alternative[];
  verified_facts?: string[];
  assumptions?: string[];
  missing_information?: string[];
  user_preferences?: string[];
  preferred_alternative_ids?: string[];
  blocked_reason?: string | null;
  permission_denied?: boolean;
}

export interface DecisionEvaluation {
  kind: DecisionKind;
  selected_alternative_id?: string | null;
  rationale: string;
  basis: string[];
  warnings: string[];
}

export interface DecisionResolution {
  choice_id?: string | null;
  free_text?: string | null;
  decided_by: string;
  note?: string | null;
  resolved_at: string;
}

export interface ResolveDecisionRequest {
  choice_id?: string | null;
  free_text?: string | null;
  note?: string | null;
}

export interface DecisionRequest extends DecisionInput {
  id: string;
  kind: DecisionKind;
  status: DecisionStatus;
  question: string;
  context: string[];
  alternatives: Alternative[];
  evidence: Evidence[];
  recommendation?: string | null;
  why_user_input_required?: string | null;
  after_choice?: string | null;
  evaluation: DecisionEvaluation;
  created_at: string;
  resolved_at?: string | null;
  resolution?: DecisionResolution | null;
}

export type RoutingTaskKind =
  | "programming"
  | "general_reasoning"
  | "summarization"
  | "complex_planning"
  | "classification"
  | "unknown";

export interface RoutingPreferences {
  default_model: string | null;
  preferred_models: Record<string, string>;
}

export interface RouteCandidate {
  name: string;
  score: number;
  reason: string;
  context_window_estimate?: number;
  warnings?: string[];
}

export interface ModelRoute {
  id: string;
  task_kind: RoutingTaskKind;
  selected_model: string | null;
  reason: string;
  candidates: RouteCandidate[];
  warnings: string[];
  fallback_used: boolean;
  requested_context_tokens: number;
  available_memory_mb?: number | null;
  created_at: string;
}

export interface ModelSelectionRequest {
  task_kind: RoutingTaskKind;
  required_context_tokens: number;
  available_memory_mb?: number | null;
}

export type ContextSource =
  | "conversation"
  | "objective"
  | "project"
  | "memory"
  | "task_history"
  | "decision"
  | "tool_result"
  | "constraint";

export type ContextOrigin = "user" | "inferred" | "system" | "tool" | "memory";

export interface ContextItem {
  id: string;
  content: string;
  source: ContextSource;
  origin?: ContextOrigin;
  relevance?: number;
  provenance?: string | null;
  critical?: boolean;
  summarizable?: boolean;
  was_summarized?: boolean;
  tokens?: number;
}

export interface ContextAssemblyRequest {
  objective: string;
  budget_tokens: number;
  items: ContextItem[];
}

export interface ContextAssembly {
  id: string;
  included: ContextItem[];
  omitted: ContextItem[];
  estimated_tokens: number;
  budget_tokens: number;
  warnings: string[];
  created_at: string;
}

export interface PlanValidationRequest {
  plan_json: string;
  available_permissions?: string[];
}

export interface PlanAssessment {
  valid: boolean;
  issues: string[];
  missing_permissions: string[];
  prerequisites: string[];
  warnings: string[];
  step_count: number;
}

export type VerificationStage = "before" | "during" | "after";

export type VerificationOutcome =
  | "action_completed"
  | "action_attempted"
  | "action_failed"
  | "result_verified"
  | "result_not_verified";

export interface VerificationEvidence {
  status: string;
  errors?: string[];
  results_count?: number;
  steps_completed?: number;
  steps_total?: number;
  expected_outcome?: string;
  observed_outcome?: string;
}

export interface RecordVerificationRequest {
  task_id?: string | null;
  stage: VerificationStage;
  evidence: VerificationEvidence;
  retry_count?: number;
}

export interface VerificationRecord {
  id: string;
  task_id?: string | null;
  stage: VerificationStage;
  outcome: VerificationOutcome;
  summary: string;
  evidence: string[];
  retry_recommended: boolean;
  limits_exhausted: boolean;
  created_at: string;
}

export type DelegationStatus = "queued" | "running" | "completed" | "failed" | "cancelled";

export interface DelegationLimits {
  max_concurrent: number;
  max_depth: number;
  max_duration_ms: number;
  max_model_calls: number;
}

export interface DelegationResult {
  summary: string;
  evidence: string[];
  outcome: string;
}

export interface DelegationRequest {
  role: string;
  objective: string;
  scope?: string;
  context_item_ids?: string[];
  context?: string[];
  coordinator_task_id?: string | null;
  parent_delegation_id?: string | null;
  requested_permissions?: string[];
}

export interface Delegation {
  id: string;
  role: string;
  objective: string;
  scope: string;
  context_item_ids: string[];
  context: string[];
  coordinator_task_id?: string | null;
  parent_delegation_id?: string | null;
  depth: number;
  status: DelegationStatus;
  assigned_task_id?: string | null;
  inherited_permissions: string[];
  limits: DelegationLimits;
  created_at: string;
  started_at?: string | null;
  completed_at?: string | null;
  result?: DelegationResult | null;
  error?: string | null;
}

export type ExperienceKind =
  | "successful_approach"
  | "failed_approach"
  | "user_preference"
  | "repeated_correction"
  | "project_convention"
  | "problem_solution";

export interface ExperienceRecord {
  id: string;
  kind: ExperienceKind;
  subject: string;
  outcome: string;
  lesson: string;
  source_reference?: string | null;
  occurrences: number;
  memory_pending_id?: string | null;
  created_at: string;
  updated_at: string;
}

export interface FeedbackRequest {
  kind: ExperienceKind;
  subject: string;
  outcome: string;
  lesson: string;
  source_reference?: string | null;
  propose_memory?: boolean;
}

export interface MemoryCandidateProposal {
  content: string;
  category: string;
  tags: string[];
  source: string;
  confidence: number;
  sensitivity: string;
  persistence: string;
}

export interface FeedbackResponse {
  record: ExperienceRecord;
  /** When consent is granted, this is the created pending-memory proposal awaiting approval. */
  memory_candidate: (MemoryCandidateProposal & { id?: string; created_at?: number }) | null;
  memory_consent_required?: boolean;
}

export interface IntelligenceConfig {
  directory?: string | null;
  routing_enabled: boolean;
  default_model: string | null;
  preferred_models: Record<string, string>;
  context_budget_tokens: number;
  context_reserve_tokens: number;
  max_concurrent_agents: number;
  max_delegation_depth: number;
  max_delegation_duration_ms: number;
  max_model_calls_per_task: number;
  verification_retry_limit: number;
  verification_timeout_ms: number;
  learning_enabled: boolean;
}

export interface IntelligenceStatus {
  config: IntelligenceConfig;
  decisions: {
    total: number;
    outstanding: number;
    needs_user_choice: number;
    needs_information: number;
    blocked: number;
  };
  delegations: {
    total: number;
    active: number;
    completed: number;
    failed: number;
  };
  verification_records: number;
  route_decisions: number;
  context_assemblies: number;
  experience_records: number;
  provider_available: boolean;
  provider_error: string | null;
}

export interface IntelligenceSettingsPatch {
  routing_enabled?: boolean;
  default_model?: string | null;
  preferred_models?: Record<string, string>;
  context_budget_tokens?: number;
  context_reserve_tokens?: number;
  max_concurrent_agents?: number;
  max_delegation_depth?: number;
  max_delegation_duration_ms?: number;
  max_model_calls_per_task?: number;
  verification_retry_limit?: number;
  verification_timeout_ms?: number;
  learning_enabled?: boolean;
}

export const ROUTING_TASK_KINDS: RoutingTaskKind[] = [
  "programming",
  "general_reasoning",
  "summarization",
  "complex_planning",
  "classification",
];

export const EXPERIENCE_KINDS: ExperienceKind[] = [
  "successful_approach",
  "failed_approach",
  "user_preference",
  "repeated_correction",
  "project_convention",
  "problem_solution",
];

export const DELEGATION_ROLES = [
  "researcher",
  "programmer",
  "code_reviewer",
  "planner",
  "analyst",
  "tester",
];

export function isIntelligenceEventKind(kind: string): boolean {
  if (!kind) return false;
  return (
    kind === "intelligence" ||
    kind.startsWith("intelligence.") ||
    kind === "decision" ||
    kind.startsWith("decision.") ||
    kind === "delegation" ||
    kind.startsWith("delegation.")
  );
}

function snakeLabel(value: string): string {
  const words = value.split("_").filter(Boolean).join(" ");
  return words ? words.charAt(0).toUpperCase() + words.slice(1) : "Unknown";
}

export function decisionKindLabel(kind: DecisionKind): string {
  return snakeLabel(kind);
}

export function decisionStatusLabel(status: DecisionStatus): string {
  return snakeLabel(status);
}

export function verificationOutcomeLabel(outcome: VerificationOutcome): string {
  return snakeLabel(outcome);
}

export function verificationStageLabel(stage: VerificationStage): string {
  return snakeLabel(stage);
}

export function delegationStatusLabel(status: DelegationStatus): string {
  return snakeLabel(status);
}

export function routingTaskKindLabel(kind: RoutingTaskKind): string {
  return snakeLabel(kind);
}

export function experienceKindLabel(kind: ExperienceKind): string {
  return snakeLabel(kind);
}

export function evidenceKindLabel(kind: EvidenceKind): string {
  return snakeLabel(kind);
}

/** Formats any wire timestamp as UTC, independent of the desktop locale. */
export function formatIntelligenceTimestamp(value: string | number | null | undefined): string {
  if (value === null || value === undefined || value === "") return "—";
  const numeric = typeof value === "number" ? value : /^\d+$/.test(value.trim()) ? Number(value) : NaN;
  const date = Number.isFinite(numeric) ? new Date(numeric) : new Date(value);
  if (Number.isNaN(date.getTime())) return "—";
  return `${date.toISOString().slice(0, 19).replace("T", " ")} UTC`;
}
