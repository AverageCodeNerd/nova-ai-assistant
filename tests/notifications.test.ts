import assert from "node:assert/strict";
import test from "node:test";

import {
  notificationTime,
  notificationTone,
  type NotificationSeverity,
} from "../src/types/notifications.ts";

test("notificationTone maps severities to badge tones", () => {
  const expected: Record<NotificationSeverity, string> = {
    info: "accent",
    success: "success",
    warning: "warning",
    error: "error",
  };
  for (const [severity, tone] of Object.entries(expected)) {
    assert.equal(notificationTone(severity as NotificationSeverity), tone);
  }
});

test("notificationTime renders a stable short UTC value", () => {
  assert.equal(notificationTime("2026-11-28T00:11:38.854Z"), "11-28 00:11");
  assert.equal(notificationTime("not-a-date"), "—");
});
