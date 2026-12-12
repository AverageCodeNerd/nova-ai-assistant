import assert from "node:assert/strict";
import test from "node:test";

import {
  choicesFromStatus,
  defaultConsentChoices,
  enabledConsentCount,
  isPrivacyEventKind,
  type PrivacyStatusWire,
} from "../src/types/privacy.ts";
import {
  isImprovementEventKind,
  metricLabel,
  proposalStatusLabel,
  proposalSummary,
  proposalTone,
  targetLabel,
  type ImprovementProposalWire,
} from "../src/types/improvement.ts";

const privacy: PrivacyStatusWire = {
  setup_complete: true,
  categories: [
    {
      id: "local_memory",
      label: "Local memory",
      description: "",
      external: false,
      enabled: true,
      effective: true,
    },
    {
      id: "improvement_analysis",
      label: "Local improvement analysis",
      description: "",
      external: false,
      enabled: true,
      effective: true,
    },
    {
      id: "external_bug_reports",
      label: "Bug reports",
      description: "",
      external: true,
      enabled: false,
      effective: false,
    },
    {
      id: "external_usage_analytics",
      label: "Usage analytics",
      description: "",
      external: true,
      enabled: false,
      effective: false,
    },
    {
      id: "external_model_feedback",
      label: "Model feedback",
      description: "",
      external: true,
      enabled: false,
      effective: false,
    },
    {
      id: "external_improvement_sharing",
      label: "Improvement sharing",
      description: "",
      external: true,
      enabled: false,
      effective: false,
    },
  ],
};

const proposal: ImprovementProposalWire = {
  id: "p1",
  title: "Longer timeout",
  rationale: "Local evidence",
  target: "tasks.command_timeout_ms",
  proposed_value: 60_000,
  current_value: 30_000,
  status: "approved",
  snapshot_before: null,
  snapshot_after: null,
  created_at: "2026-01-01T00:00:00.000Z",
  reviewed_at: "2026-01-01T00:01:00.000Z",
  applied_at: null,
  rolled_back_at: null,
};

test("privacy helpers default external consent off", () => {
  const choices = defaultConsentChoices();
  assert.equal(choices.local_memory, false);
  assert.equal(choices.improvement_analysis, false);
  assert.equal(choices.external_bug_reports, false);
  assert.equal(choices.external_improvement_sharing, false);
  assert.equal(enabledConsentCount(privacy), 2);
  assert.equal(enabledConsentCount({ ...privacy, setup_complete: false }), 0);
  assert.equal(choicesFromStatus(privacy).local_memory, true);
  assert.equal(choicesFromStatus(privacy).external_bug_reports, false);
  assert.equal(defaultConsentChoices().cloud_models, false);
  assert.equal(defaultConsentChoices().cloud_memory_context, false);
  assert.equal(choicesFromStatus(privacy).cloud_models, false);
});

test("privacy event filter only matches privacy events", () => {
  assert.equal(isPrivacyEventKind("privacy.setup_completed"), true);
  assert.equal(isPrivacyEventKind("privacy"), true);
  assert.equal(isPrivacyEventKind("improvement.proposal_created"), false);
});

test("improvement helpers expose explicit proposal state", () => {
  assert.equal(isImprovementEventKind("improvement.proposal_applied"), true);
  assert.equal(isImprovementEventKind("task_completed"), false);
  assert.equal(proposalStatusLabel("rolled_back"), "Rolled back");
  assert.equal(proposalTone("rejected"), "error");
  assert.equal(proposalTone("approved"), "success");
  assert.equal(targetLabel("tasks.command_timeout_ms"), "tasks · command timeout ms");
  assert.equal(proposalSummary(proposal), "tasks · command timeout ms · 30000 → 60000");
  assert.equal(metricLabel("task_failure_count"), "Task Failure Count");
});
