import assert from "node:assert/strict";
import test from "node:test";
import { applyToolEvent, approvalDetails, isToolEvent, settleSteps } from "../src/services/chatTools.ts";
import type { ToolStep } from "../src/types/chat.ts";

const run = (events: Record<string, unknown>[]): ToolStep[] =>
  events.reduce<ToolStep[]>((steps, event) => applyToolEvent(steps, event), []);

test("a read step runs and finishes", () => {
  const steps = run([
    { type: "tool_call", id: "c1", tool: "read_file", summary: "Reading notes.txt" },
    { type: "tool_result", id: "c1", ok: true, summary: "Reading notes.txt" },
  ]);
  assert.equal(steps.length, 1);
  assert.equal(steps[0].status, "done");
  assert.equal(steps[0].summary, "Reading notes.txt");
});

test("an edit waits for approval, then runs once approved", () => {
  const waiting = run([
    { type: "tool_call", id: "c2", tool: "edit_file", summary: "Editing notes.txt" },
    {
      type: "approval_required",
      id: "c2",
      approval_id: "a1",
      input: { path: "/s/notes.txt", find: "milk", replace: "oat milk" },
      paths: ["/s/notes.txt"],
      reason: "Editing changes a file",
      reversible: false,
    },
  ]);
  assert.equal(waiting[0].status, "waiting");
  assert.equal(waiting[0].approval?.approvalId, "a1");
  assert.deepEqual(approvalDetails(waiting[0]), [
    { label: "File", value: "/s/notes.txt" },
    { label: "Replace", value: "milk" },
    { label: "With", value: "oat milk" },
  ]);

  const approved = applyToolEvent(waiting, { type: "approval_resolved", approval_id: "a1", approved: true });
  assert.equal(approved[0].status, "running");
  assert.equal(approved[0].approval, undefined);
  const done = applyToolEvent(approved, { type: "tool_result", id: "c2", ok: true });
  assert.equal(done[0].status, "done");
});

test("a declined change stays declined, without an error line", () => {
  const steps = run([
    { type: "tool_call", id: "c3", tool: "delete_file", summary: "Moving a.txt to the trash" },
    { type: "approval_required", id: "c3", approval_id: "a2", input: { path: "/s/a.txt" } },
    { type: "approval_resolved", approval_id: "a2", approved: false },
    { type: "tool_result", id: "c3", ok: false, error: "Declined" },
  ]);
  assert.equal(steps[0].status, "declined");
  assert.equal(steps[0].error, undefined);
});

test("failed steps keep the engine's error, unfinished steps stop", () => {
  const steps = run([
    { type: "tool_call", id: "c4", tool: "read_file", summary: "Reading x" },
    { type: "tool_result", id: "c4", ok: false, error: "path is outside trusted directories" },
    { type: "tool_call", id: "c5", tool: "create_file", summary: "Creating y" },
    { type: "approval_required", id: "c5", approval_id: "a3", input: {} },
  ]);
  assert.equal(steps[0].status, "error");
  assert.match(steps[0].error ?? "", /outside/);
  const settled = settleSteps(steps);
  assert.equal(settled[1].status, "stopped");
  assert.equal(settled[1].approval, undefined);
  assert.equal(settled[0].status, "error");
});

test("only tool events are tool events", () => {
  assert.equal(isToolEvent({ type: "tool_call" }), true);
  assert.equal(isToolEvent({ type: "approval_resolved" }), true);
  assert.equal(isToolEvent({ type: "memory_context" }), false);
  assert.equal(isToolEvent({ type: "chunk" }), false);
});
