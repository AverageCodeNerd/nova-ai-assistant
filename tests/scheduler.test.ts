import assert from "node:assert/strict";
import test from "node:test";

import {
  formatTimestamp,
  isSchedulerEventKind,
  missedRunPolicyLabel,
  recurrenceLabel,
  scheduleStatusLabel,
  type ScheduleWire,
} from "../src/types/scheduler.ts";

const schedule: ScheduleWire = {
  id: "schedule-1",
  name: "Weekly review",
  objective: "Review local changes",
  project_id: "project-a",
  model: "local-model",
  recurrence: { type: "interval", interval_seconds: 7200, start_at: null },
  timezone: "UTC",
  enabled: true,
  missed_run_policy: "run_once",
  max_missed_runs: 3,
  max_retries: 0,
  retry_delay_seconds: 60,
  auto_start: false,
  created_at: "2026-01-01T00:00:00.000Z",
  updated_at: "2026-01-01T00:00:00.000Z",
  last_run_at: null,
  next_run_at: "2026-01-02T03:04:05.000Z",
  run_count: 0,
  failure_count: 0,
  claim_owner: null,
  claim_expires_at: null,
};

test("isSchedulerEventKind only matches scheduler events", () => {
  assert.equal(isSchedulerEventKind("scheduler"), true);
  assert.equal(isSchedulerEventKind("scheduler.run_completed"), true);
  assert.equal(isSchedulerEventKind("automation.paused"), false);
  assert.equal(isSchedulerEventKind("task_created"), false);
});

test("formatTimestamp uses a stable UTC representation", () => {
  assert.equal(formatTimestamp("2026-01-02T03:04:05.000Z"), "2026-01-02 03:04 UTC");
  assert.equal(formatTimestamp(null), "—");
  assert.equal(formatTimestamp("not-a-date"), "—");
});

test("recurrenceLabel covers every recurrence kind", () => {
  assert.equal(recurrenceLabel({ type: "one_time", run_at: "2026-01-02T03:04:05.000Z" }), "Once at 2026-01-02 03:04 UTC");
  assert.equal(recurrenceLabel({ type: "delayed", delay_ms: 90_000 }), "After 2m");
  assert.equal(recurrenceLabel({ type: "interval", interval_seconds: 7200 }), "Every 2h");
  assert.equal(recurrenceLabel({ type: "daily", hour: 9, minute: 5 }, "America/New_York"), "Daily 09:05 America/New_York");
});

test("scheduleStatusLabel derives status from persisted fields", () => {
  assert.equal(scheduleStatusLabel(schedule), "Scheduled");
  assert.equal(scheduleStatusLabel({ ...schedule, enabled: false }), "Disabled");
  assert.equal(scheduleStatusLabel({ ...schedule, claim_owner: "owner-a" }), "Claimed");
  assert.equal(scheduleStatusLabel({ ...schedule, failure_count: 1 }), "Failing");
});

test("missedRunPolicyLabel is explicit", () => {
  assert.equal(missedRunPolicyLabel("skip"), "Skip missed runs");
  assert.equal(missedRunPolicyLabel("run_once"), "Run once after restart");
  assert.equal(missedRunPolicyLabel("run_all_capped"), "Run missed up to cap");
});
