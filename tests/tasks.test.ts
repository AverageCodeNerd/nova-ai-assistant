import assert from "node:assert/strict";
import test from "node:test";

import {
  isTaskEventKind,
  mapTaskStep,
  mapTaskWire,
  parseTaskEventMessage,
  replaceTask,
  secondsToMillis,
  type TaskEventWire,
  type TaskWire,
} from "../src/types/tasks.ts";

const baseWire: TaskWire = {
  id: "task-1",
  objective: "Inspect local project\nSecond line",
  status: "running",
  created_at: 100,
  updated_at: 200,
  started_at: 150,
  completed_at: null,
  current_step_id: "s2",
  model: "qwen2.5-coder:14b",
  revision_count: 1,
  plan: {
    objective: "Inspect local project",
    expected_outcome: "A local summary is available",
    steps: [
      {
        id: "s1",
        title: "Inspect files",
        description: "Read project structure",
        status: "completed",
        tool: "project.inspect",
        input: { path: "C:/project" },
        expected_result: "Structure recorded",
        depends_on: [],
      },
      {
        id: "s2",
        title: "Summarize",
        description: "Summarize architecture",
        status: "running",
        tool: null,
        input: {},
        expected_result: "Summary recorded",
        depends_on: ["s1"],
      },
    ],
  },
  steps: [
    {
      id: "s1",
      title: "Inspect files",
      description: "Read project structure",
      status: "completed",
      tool: "project.inspect",
      input: { path: "C:/project" },
      expected_result: "Structure recorded",
      depends_on: [],
      result: { files: 12 },
    },
    {
      id: "s2",
      title: "Summarize",
      description: "Summarize architecture",
      status: "running",
      tool: null,
      input: {},
      expected_result: "Summary recorded",
      depends_on: ["s1"],
      attempt: 1,
    },
  ],
  approval: {
    id: "approval-1",
    task_id: "task-1",
    step_id: "s2",
    tool: "fs.create_file",
    action_hash: "abc123",
    reason: "Create a new file inside a trusted directory.",
    affected_paths: ["C:/project/note.txt"],
    expected_result: "The requested file is created and verified.",
    reversible: true,
    input: { path: "C:/project/note.txt", content: "x" },
    required_permissions: ["fs.create"],
    created_at: 300,
  },
  results: [
    {
      tool: "project.inspect",
      input: { path: "C:/project" },
      output: { files: 12 },
      started_at: 160,
      completed_at: 170,
      duration_ms: 25,
      stdout: "ok",
      stderr: null,
      exit_code: null,
    },
  ],
  errors: [
    {
      id: "error-1",
      task_id: "task-1",
      step_id: "s2",
      message: "tool error",
      timestamp: 180,
      retryable: true,
    },
  ],
};

test("mapTaskStep preserves plan metadata and derives detail", () => {
  const mapped = mapTaskStep({
    id: "s1",
    title: "Inspect files",
    status: "completed",
    result: { files: 12 },
    failure_conditions: ["missing path"],
    required_permissions: ["fs.read"],
    required_tools: ["fs.read_file"],
    attempt: 2,
  });

  assert.equal(mapped.id, "s1");
  assert.equal(mapped.label, "Inspect files");
  assert.equal(mapped.status, "completed");
  assert.deepEqual(mapped.failureConditions, ["missing path"]);
  assert.deepEqual(mapped.requiredPermissions, ["fs.read"]);
  assert.deepEqual(mapped.requiredTools, ["fs.read_file"]);
  assert.equal(mapped.attempt, 2);
  assert.match(mapped.detail ?? "", /files/);
});

test("mapTaskWire derives progress, stage, approval, results, and errors", () => {
  const task = mapTaskWire(baseWire);

  assert.equal(task.id, "task-1");
  assert.equal(task.title, "Inspect local project");
  assert.equal(task.status, "running");
  assert.equal(task.progress, 50);
  assert.equal(task.stage, "Summarize");
  assert.equal(task.createdAt, 100_000);
  assert.equal(task.startedAt, 150_000);
  assert.equal(task.expectedOutcome, "A local summary is available");
  assert.equal(task.revisionCount, 1);
  assert.equal(task.steps.length, 2);
  assert.equal(task.results[0]?.stdout, "ok");
  assert.equal(task.results[0]?.completedAt, 170_000);
  assert.equal(task.errors[0]?.message, "tool error");
  assert.equal(task.errors[0]?.retryable, true);

  assert.equal(task.approval?.id, "approval-1");
  assert.equal(task.approval?.stepId, "s2");
  assert.equal(task.approval?.reason, "Create a new file inside a trusted directory.");
  assert.deepEqual(task.approval?.affectedPaths, ["C:/project/note.txt"]);
  assert.equal(task.approval?.reversible, true);
  assert.equal(task.approval?.requestedAt, 300_000);
});

test("mapTaskWire handles completed and approval-free tasks", () => {
  const completed = mapTaskWire({
    ...baseWire,
    status: "completed",
    steps: [],
    plan: null,
    approval: null,
    results: [],
    errors: [],
  });

  assert.equal(completed.progress, 100);
  assert.equal(completed.stage, "Completed");
  assert.equal(completed.approval, undefined);
  assert.deepEqual(completed.steps, []);
});

test("secondsToMillis only scales second timestamps", () => {
  assert.equal(secondsToMillis(undefined), 0);
  assert.equal(secondsToMillis(1700000000), 1700000000000);
  assert.equal(secondsToMillis(1700000000000), 1700000000000);
});

test("parseTaskEventMessage merges JSON event bodies with payloads", () => {
  const event: TaskEventWire = {
    id: "event-1",
    task_id: "task-1",
    timestamp: 200,
    kind: "approval_required",
    message: JSON.stringify({ tool: "fs.create_file", step_id: "s2" }),
    payload: { action_hash: "abc123" },
  };

  assert.deepEqual(parseTaskEventMessage(event), {
    tool: "fs.create_file",
    step_id: "s2",
    action_hash: "abc123",
  });
});

test("parseTaskEventMessage tolerates non-JSON legacy messages", () => {
  const event: TaskEventWire = {
    id: "event-2",
    task_id: "task-1",
    timestamp: 200,
    kind: "task_started",
    message: "Task started",
    payload: { reason: "manual" },
  };

  assert.deepEqual(parseTaskEventMessage(event), { reason: "manual" });
});

test("isTaskEventKind filters unrelated agent events", () => {
  assert.equal(isTaskEventKind("task_completed"), true);
  assert.equal(isTaskEventKind("step_failed"), true);
  assert.equal(isTaskEventKind("plan_updated"), true);
  assert.equal(isTaskEventKind("approval_rejected"), true);
  assert.equal(isTaskEventKind("memory_saved"), false);
  assert.equal(isTaskEventKind("chat_chunk"), false);
});

test("replaceTask updates only the matching task in state", () => {
  const first = mapTaskWire(baseWire);
  const second = mapTaskWire({ ...baseWire, id: "task-2", status: "draft", steps: [] });
  const updated = mapTaskWire({ ...baseWire, status: "completed", steps: [] });

  const next = replaceTask([first, second], "task-1", updated);
  assert.equal(next[0]?.status, "completed");
  assert.equal(next[1]?.status, "draft");

  const unchanged = replaceTask([first, second], "missing", updated);
  assert.equal(unchanged[0]?.status, "running");
  assert.equal(unchanged[1]?.status, "draft");
});
