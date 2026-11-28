export type TaskStatus =
  | "draft"
  | "awaiting_approval"
  | "queued"
  | "running"
  | "paused"
  | "completed"
  | "failed"
  | "cancelled";

export type StepStatus =
  | "pending"
  | "queued"
  | "running"
  | "awaiting_approval"
  | "completed"
  | "failed"
  | "skipped"
  | "cancelled";

export type PermissionDecision = "allow" | "require_approval" | "deny";

export interface TaskStepWire {
  id: string;
  title: string;
  description?: string;
  tool?: string | null;
  input?: Record<string, unknown>;
  expected_result?: string;
  failure_conditions?: string[];
  depends_on?: string[];
  required_permissions?: string[];
  required_tools?: string[];
  status: StepStatus;
  result?: unknown;
  error?: string | null;
  attempt?: number;
  max_attempts?: number;
  started_at?: number | null;
  completed_at?: number | null;
}

export interface TaskPlanWire {
  objective: string;
  expected_outcome?: string;
  steps: TaskStepWire[];
  required_tools?: string[];
  required_permissions?: string[];
  revision_of?: string | null;
  created_at?: number;
  model?: string;
}

export interface TaskApprovalWire {
  id: string;
  task_id: string;
  step_id: string;
  tool: string;
  action_hash: string;
  reason: string;
  affected_paths: string[];
  expected_result: string;
  reversible: boolean;
  input: Record<string, unknown>;
  required_permissions: string[];
  created_at: number;
}

export interface TaskErrorWire {
  id: string;
  task_id: string;
  step_id?: string | null;
  message: string;
  timestamp: number;
  retryable?: boolean;
}

export interface TaskResultWire {
  tool: string;
  input: Record<string, unknown>;
  output: Record<string, unknown>;
  started_at: number;
  completed_at: number;
  duration_ms: number;
  stdout?: string | null;
  stderr?: string | null;
  exit_code?: number | null;
  cancelled?: boolean;
}

export interface TaskWire {
  id: string;
  objective: string;
  plan?: TaskPlanWire | null;
  status: TaskStatus;
  created_at: number;
  updated_at: number;
  started_at?: number | null;
  completed_at?: number | null;
  steps?: TaskStepWire[];
  results?: TaskResultWire[];
  errors?: TaskErrorWire[];
  cancel_requested?: boolean;
  project_id?: string | null;
  current_step_id?: string | null;
  approval?: TaskApprovalWire | null;
  model?: string;
  revision_count?: number;
}

export interface TaskEventWire {
  id: string;
  task_id: string;
  timestamp: number;
  kind: string;
  message: string;
  payload?: Record<string, unknown>;
}

export interface TaskStep {
  id: string;
  label: string;
  description: string;
  status: StepStatus;
  detail?: string;
  tool?: string | null;
  input: Record<string, unknown>;
  expectedResult: string;
  failureConditions: string[];
  dependsOn: string[];
  requiredPermissions: string[];
  requiredTools: string[];
  attempt: number;
}

export interface TaskApproval {
  id: string;
  stepId: string;
  tool: string;
  reason: string;
  affectedPaths: string[];
  expectedResult: string;
  reversible: boolean;
  input: Record<string, unknown>;
  requiredPermissions: string[];
  message: string;
  requestedAt: number;
}

export interface TaskErrorRecord {
  id: string;
  stepId?: string | null;
  message: string;
  timestamp: number;
  retryable: boolean;
}

export interface TaskResult {
  tool: string;
  output: Record<string, unknown>;
  stdout?: string;
  stderr?: string;
  exitCode?: number | null;
  durationMs: number;
  completedAt: number;
}

export interface Task {
  id: string;
  title: string;
  description: string;
  objective: string;
  status: TaskStatus;
  progress: number;
  stage: string;
  createdAt: number;
  updatedAt: number;
  startedAt?: number;
  completedAt?: number;
  steps: TaskStep[];
  approval?: TaskApproval;
  results: TaskResult[];
  errors: TaskErrorRecord[];
  expectedOutcome: string;
  projectId?: string;
  model: string;
  revisionCount: number;
}

export const TASK_STATUS_LABEL: Record<TaskStatus, string> = {
  draft: "Draft",
  awaiting_approval: "Needs approval",
  queued: "Queued",
  running: "Running",
  paused: "Paused",
  completed: "Completed",
  failed: "Failed",
  cancelled: "Cancelled",
};

export const STEP_STATUS_LABEL: Record<StepStatus, string> = {
  pending: "Pending",
  queued: "Queued",
  running: "Running",
  awaiting_approval: "Awaiting approval",
  completed: "Completed",
  failed: "Failed",
  skipped: "Skipped",
  cancelled: "Cancelled",
};

export function secondsToMillis(value: number | null | undefined): number {
  if (!value) return 0;
  return value < 100_000_000_000 ? value * 1000 : value;
}

export function mapTaskStep(step: TaskStepWire): TaskStep {
  const detail =
    step.error ??
    (typeof step.result === "string"
      ? step.result
      : step.result
        ? JSON.stringify(step.result)
        : undefined);
  return {
    id: step.id,
    label: step.title,
    description: step.description ?? "",
    status: step.status,
    detail: detail && detail.length > 0 ? detail.slice(0, 400) : undefined,
    tool: step.tool ?? null,
    input: step.input ?? {},
    expectedResult: step.expected_result ?? "",
    failureConditions: step.failure_conditions ?? [],
    dependsOn: step.depends_on ?? [],
    requiredPermissions: step.required_permissions ?? [],
    requiredTools: step.required_tools ?? [],
    attempt: step.attempt ?? 0,
  };
}

export function mapTaskWire(task: TaskWire): Task {
  const steps = (task.steps ?? task.plan?.steps ?? []).map(mapTaskStep);
  const completed = steps.filter(
    (s) => s.status === "completed" || s.status === "skipped",
  ).length;
  const progress = steps.length
    ? Math.round((completed / steps.length) * 100)
    : task.status === "completed"
      ? 100
      : 0;
  const approval = task.approval
    ? {
        id: task.approval.id,
        stepId: task.approval.step_id,
        tool: task.approval.tool,
        reason: task.approval.reason,
        affectedPaths: task.approval.affected_paths ?? [],
        expectedResult: task.approval.expected_result,
        reversible: Boolean(task.approval.reversible),
        input: task.approval.input ?? {},
        requiredPermissions: task.approval.required_permissions ?? [],
        message: `${task.approval.tool}: ${task.approval.reason}`,
        requestedAt: secondsToMillis(task.approval.created_at),
      }
    : undefined;
  const current = task.current_step_id
    ? steps.find((s) => s.id === task.current_step_id)
    : undefined;
  return {
    id: task.id,
    title: task.objective.split("\n")[0]?.trim() || "Untitled task",
    description: task.objective,
    objective: task.objective,
    status: task.status,
    progress,
    stage: current?.label ?? TASK_STATUS_LABEL[task.status],
    createdAt: secondsToMillis(task.created_at),
    updatedAt: secondsToMillis(task.updated_at),
    startedAt: task.started_at ? secondsToMillis(task.started_at) : undefined,
    completedAt: task.completed_at ? secondsToMillis(task.completed_at) : undefined,
    steps,
    approval,
    results: (task.results ?? []).map((r) => ({
      tool: r.tool,
      output: r.output ?? {},
      stdout: r.stdout ?? undefined,
      stderr: r.stderr ?? undefined,
      exitCode: r.exit_code ?? null,
      durationMs: r.duration_ms ?? 0,
      completedAt: secondsToMillis(r.completed_at),
    })),
    errors: (task.errors ?? []).map((e) => ({
      id: e.id,
      stepId: e.step_id ?? null,
      message: e.message,
      timestamp: secondsToMillis(e.timestamp),
      retryable: Boolean(e.retryable),
    })),
    expectedOutcome: task.plan?.expected_outcome ?? "",
    projectId: task.project_id ?? undefined,
    model: task.model ?? "",
    revisionCount: task.revision_count ?? 0,
  };
}

export function parseTaskEventMessage(event: TaskEventWire): Record<string, unknown> {
  try {
    const parsed = JSON.parse(event.message) as Record<string, unknown>;
    return { ...parsed, ...(event.payload ?? {}) };
  } catch {
    return event.payload ?? {};
  }
}

export function isTaskEventKind(kind: string): boolean {
  return (
    kind.startsWith("task_") ||
    kind.startsWith("step_") ||
    kind.startsWith("plan_") ||
    kind.startsWith("approval_")
  );
}

export function replaceTask(tasks: Task[], id: string, updated: Task): Task[] {
  return tasks.map((task) => (task.id === id ? updated : task));
}
