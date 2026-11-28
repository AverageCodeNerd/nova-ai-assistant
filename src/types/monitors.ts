export type MonitorKind = "file_changed" | "git_changed";
export type TriggerStatus = "triggered" | "suppressed" | "failed";

export interface MonitorRuleWire {
  id: string;
  name: string;
  kind: MonitorKind;
  paths: string[];
  objective: string;
  model: string | null;
  auto_start: boolean;
  enabled: boolean;
  debounce_ms: number;
  cooldown_ms: number;
  dedupe_window_ms: number;
  max_triggers_per_hour: number;
  loop_prevention: boolean;
  max_scan_depth: number;
  created_at: string;
  updated_at: string;
  last_trigger_at: string | null;
  last_signature: string | null;
  trigger_count: number;
}

export interface MonitorTriggerWire {
  id: string;
  rule_id: string;
  signature: string;
  detected_at: string;
  status: TriggerStatus;
  reason: string | null;
  task_id: string | null;
}

export interface MonitorStatusWire {
  running: boolean;
  gate_open: boolean;
  rule_count: number;
  enabled_count: number;
  last_scan_at: string | null;
}

export function isMonitorEventKind(kind: string): boolean {
  return kind === "events" || kind.startsWith("events.");
}

export function monitorKindLabel(kind: MonitorKind): string {
  return kind === "file_changed" ? "File changes" : "Git changes";
}

export function triggerStatusLabel(status: TriggerStatus): string {
  switch (status) {
    case "triggered":
      return "Triggered";
    case "suppressed":
      return "Suppressed";
    case "failed":
      return "Failed";
    default:
      return "Unknown";
  }
}

export function formatDurationMs(ms: number): string {
  if (ms < 1_000) return `${ms}ms`;
  if (ms < 60_000) return `${Math.round(ms / 1_000)}s`;
  if (ms < 3_600_000) return `${Math.round(ms / 60_000)}m`;
  return `${Math.round(ms / 3_600_000)}h`;
}

export function monitorSummary(rule: MonitorRuleWire): string {
  const paths = rule.paths.length === 1 ? rule.paths[0] : `${rule.paths.length} explicit paths`;
  return `${monitorKindLabel(rule.kind)} · ${paths} · debounce ${formatDurationMs(rule.debounce_ms)} · cooldown ${formatDurationMs(rule.cooldown_ms)}`;
}
