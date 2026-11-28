import assert from "node:assert/strict";
import test from "node:test";

import {
  formatDurationMs,
  isMonitorEventKind,
  monitorKindLabel,
  monitorSummary,
  triggerStatusLabel,
  type MonitorRuleWire,
} from "../src/types/monitors.ts";

const rule: MonitorRuleWire = {
  id: "rule-1",
  name: "Project changes",
  kind: "file_changed",
  paths: ["C:/Projects/example"],
  objective: "Review local changes",
  model: null,
  auto_start: false,
  enabled: true,
  debounce_ms: 1_500,
  cooldown_ms: 60_000,
  dedupe_window_ms: 300_000,
  max_triggers_per_hour: 12,
  loop_prevention: true,
  max_scan_depth: 3,
  created_at: "2026-01-01T00:00:00.000Z",
  updated_at: "2026-01-01T00:00:00.000Z",
  last_trigger_at: null,
  last_signature: null,
  trigger_count: 0,
};

test("isMonitorEventKind only matches monitor events", () => {
  assert.equal(isMonitorEventKind("events"), true);
  assert.equal(isMonitorEventKind("events.rule_triggered"), true);
  assert.equal(isMonitorEventKind("scheduler.run_completed"), false);
  assert.equal(isMonitorEventKind("task_created"), false);
});

test("monitorKindLabel and triggerStatusLabel are explicit", () => {
  assert.equal(monitorKindLabel("file_changed"), "File changes");
  assert.equal(monitorKindLabel("git_changed"), "Git changes");
  assert.equal(triggerStatusLabel("triggered"), "Triggered");
  assert.equal(triggerStatusLabel("suppressed"), "Suppressed");
  assert.equal(triggerStatusLabel("failed"), "Failed");
});

test("formatDurationMs covers UI timing ranges", () => {
  assert.equal(formatDurationMs(500), "500ms");
  assert.equal(formatDurationMs(90_000), "2m");
  assert.equal(formatDurationMs(7_200_000), "2h");
});

test("monitorSummary displays explicit targets and timings", () => {
  assert.equal(
    monitorSummary(rule),
    "File changes · C:/Projects/example · debounce 2s · cooldown 1m"
  );
  assert.equal(
    monitorSummary({ ...rule, paths: ["/a", "/b"] }),
    "File changes · 2 explicit paths · debounce 2s · cooldown 1m"
  );
});
