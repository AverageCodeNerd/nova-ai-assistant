import assert from "node:assert/strict";
import test from "node:test";

import {
  CAPABILITY_KEYS,
  applyAutomationStatus,
  isAutomationEventKind,
  isOperatingMode,
  mapAutomationWire,
  normalizeCapabilityMap,
  type AutomationWire,
} from "../src/types/automation.ts";

const wire: AutomationWire = {
  mode: "background",
  mode_label: "Background",
  capabilities: {
    background_operation: true,
    scheduled_tasks: true,
    file_monitoring: false,
    git_monitoring: false,
    autonomous_suggestions: false,
    automatic_workflow_execution: false,
    improvement_analysis: false,
    notifications: true,
  },
  effective_capabilities: {
    background_operation: true,
    scheduled_tasks: true,
    notifications: true,
  },
  paused: false,
  active_components: ["background_operation", "scheduled_tasks", "notifications"],
};

test("normalizeCapabilityMap fills missing keys with false", () => {
  const map = normalizeCapabilityMap({ scheduled_tasks: true });
  assert.equal(map.scheduled_tasks, true);
  assert.equal(map.file_monitoring, false);
  assert.equal(Object.keys(map).length, CAPABILITY_KEYS.length);
});

test("isOperatingMode rejects unknown values", () => {
  assert.equal(isOperatingMode("autonomous"), true);
  assert.equal(isOperatingMode("unrestricted"), false);
});

test("mapAutomationWire derives labels and status", () => {
  const view = mapAutomationWire(wire);
  assert.equal(view.mode, "background");
  assert.equal(view.modeLabel, "Background");
  assert.equal(view.paused, false);
  assert.equal(view.statusLabel, "3 active");
  assert.equal(view.effectiveCapabilities.scheduled_tasks, true);
  assert.equal(view.effectiveCapabilities.git_monitoring, false);
});

test("mapAutomationWire reports paused state", () => {
  const view = mapAutomationWire({ ...wire, paused: true, active_components: ["notifications"] });
  assert.equal(view.statusLabel, "Paused");
  assert.equal(view.activeComponents.length, 1);
});

test("mapAutomationWire falls back for invalid modes", () => {
  const view = mapAutomationWire({ ...wire, mode: "invalid" as AutomationWire["mode"], mode_label: "" });
  assert.equal(view.mode, "on_demand");
  assert.equal(view.modeLabel, "On-demand");
});

test("isAutomationEventKind filters unrelated events", () => {
  assert.equal(isAutomationEventKind("automation.mode_changed"), true);
  assert.equal(isAutomationEventKind("automation"), true);
  assert.equal(isAutomationEventKind("task_completed"), false);
  assert.equal(isAutomationEventKind("chat_chunk"), false);
});

test("applyAutomationStatus replaces the current view", () => {
  const current = mapAutomationWire(wire);
  const next = mapAutomationWire({ ...wire, paused: true });
  assert.equal(applyAutomationStatus(current, next).paused, true);
  assert.equal(applyAutomationStatus(null, next), next);
});
