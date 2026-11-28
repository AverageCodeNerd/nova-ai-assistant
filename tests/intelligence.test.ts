import assert from "node:assert/strict";
import test from "node:test";

import {
  decisionKindLabel,
  delegationStatusLabel,
  experienceKindLabel,
  formatIntelligenceTimestamp,
  isIntelligenceEventKind,
  routingTaskKindLabel,
  verificationOutcomeLabel,
  verificationStageLabel,
} from "../src/types/intelligence.ts";

test("intelligence event filter only matches intelligence, decision, and delegation events", () => {
  assert.equal(isIntelligenceEventKind("intelligence"), true);
  assert.equal(isIntelligenceEventKind("intelligence.route_selected"), true);
  assert.equal(isIntelligenceEventKind("decision"), true);
  assert.equal(isIntelligenceEventKind("decision.resolved"), true);
  assert.equal(isIntelligenceEventKind("delegation"), true);
  assert.equal(isIntelligenceEventKind("delegation.completed"), true);
  assert.equal(isIntelligenceEventKind("improvement.proposal_applied"), false);
  assert.equal(isIntelligenceEventKind("task_completed"), false);
  assert.equal(isIntelligenceEventKind("decisionary"), false);
  assert.equal(isIntelligenceEventKind(""), false);
});

test("intelligence labels are human readable", () => {
  assert.equal(decisionKindLabel("needs_user_choice"), "Needs user choice");
  assert.equal(decisionKindLabel("blocked"), "Blocked");
  assert.equal(delegationStatusLabel("running"), "Running");
  assert.equal(verificationOutcomeLabel("result_not_verified"), "Result not verified");
  assert.equal(verificationStageLabel("during"), "During");
  assert.equal(routingTaskKindLabel("complex_planning"), "Complex planning");
  assert.equal(experienceKindLabel("successful_approach"), "Successful approach");
});

test("timestamps are formatted in stable UTC regardless of input form", () => {
  const expected = "2026-01-01 00:00:00 UTC";
  assert.equal(formatIntelligenceTimestamp("2026-01-01T00:00:00.000Z"), expected);
  assert.equal(formatIntelligenceTimestamp("2026-01-01T02:00:00+02:00"), expected);
  assert.equal(formatIntelligenceTimestamp(1767225600000), expected);
  assert.equal(formatIntelligenceTimestamp("1767225600000"), expected);
  assert.equal(formatIntelligenceTimestamp(null), "—");
  assert.equal(formatIntelligenceTimestamp(""), "—");
  assert.equal(formatIntelligenceTimestamp("not-a-date"), "—");
});
