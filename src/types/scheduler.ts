export type MissedRunPolicy = "skip" | "run_once" | "run_all_capped";

export type RecurrenceWire =
  | { type: "one_time"; run_at: string }
  | { type: "delayed"; delay_ms: number }
  | { type: "interval"; interval_seconds: number; start_at?: string | null }
  | { type: "daily"; hour: number; minute: number; start_at?: string | null };

export interface ScheduleWire {
  id: string;
  name: string;
  objective: string;
  project_id: string | null;
  model: string | null;
  recurrence: RecurrenceWire;
  timezone: string;
  enabled: boolean;
  missed_run_policy: MissedRunPolicy;
  max_missed_runs: number;
  max_retries: number;
  retry_delay_seconds: number;
  auto_start: boolean;
  created_at: string;
  updated_at: string;
  last_run_at: string | null;
  next_run_at: string | null;
  run_count: number;
  failure_count: number;
  claim_owner: string | null;
  claim_expires_at: string | null;
}

export interface ScheduleRunWire {
  id: string;
  schedule_id: string;
  scheduled_for: string;
  started_at: string | null;
  completed_at: string | null;
  status: "pending" | "running" | "completed" | "failed" | "missed";
  task_id: string | null;
  error: string | null;
  attempt: number;
  claimed_by: string | null;
}

export interface SchedulerStatusWire {
  running: boolean;
  gate_open: boolean;
  schedule_count: number;
  enabled_count: number;
  next_run_at: string | null;
  last_tick_at: string | null;
}

export function isSchedulerEventKind(kind: string): boolean {
  return kind === "scheduler" || kind.startsWith("scheduler.");
}

export function formatTimestamp(value: string | null | undefined): string {
  if (!value) return "—";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "—";
  return `${date.toISOString().slice(0, 16).replace("T", " ")} UTC`;
}

function durationLabel(seconds: number): string {
  if (seconds < 60) return `${seconds}s`;
  if (seconds < 3600) return `${Math.round(seconds / 60)}m`;
  if (seconds < 86_400) return `${Math.round(seconds / 3600)}h`;
  return `${Math.round(seconds / 86_400)}d`;
}

export function recurrenceLabel(recurrence: RecurrenceWire, timezone = "UTC"): string {
  switch (recurrence.type) {
    case "one_time":
      return `Once at ${formatTimestamp(recurrence.run_at)}`;
    case "delayed":
      return `After ${durationLabel(Math.round(recurrence.delay_ms / 1000))}`;
    case "interval":
      return `Every ${durationLabel(recurrence.interval_seconds)}`;
    case "daily":
      return `Daily ${String(recurrence.hour).padStart(2, "0")}:${String(recurrence.minute).padStart(2, "0")} ${timezone}`.trim();
    default:
      return "Unknown recurrence";
  }
}

export function scheduleStatusLabel(schedule: ScheduleWire): string {
  if (!schedule.enabled) return "Disabled";
  if (schedule.claim_owner) return "Claimed";
  if (schedule.failure_count > 0 && schedule.run_count === 0) return "Failing";
  return schedule.next_run_at ? "Scheduled" : "Idle";
}

export function missedRunPolicyLabel(policy: MissedRunPolicy): string {
  switch (policy) {
    case "skip":
      return "Skip missed runs";
    case "run_once":
      return "Run once after restart";
    case "run_all_capped":
      return "Run missed up to cap";
    default:
      return "Unknown policy";
  }
}
