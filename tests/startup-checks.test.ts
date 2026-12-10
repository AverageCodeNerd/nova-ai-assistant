import assert from "node:assert/strict";
import test from "node:test";
import {
  parseStartupReport,
  startupDecision,
  startupHeadline,
  type StartupReport,
} from "../src/services/startupChecks.ts";

const report = (overall: StartupReport["overall"], statuses: StartupReport["overall"][]) =>
  ({
    overall,
    checks: statuses.map((status, index) => ({
      id: `c${index}`,
      label: `Check ${index}`,
      status,
      detail: "detail",
    })),
  }) satisfies StartupReport;

test("parses a valid startup report and keeps hints", () => {
  const parsed = parseStartupReport(
    JSON.stringify({
      overall: "error",
      checks: [
        { id: "engine", label: "NOVA engine", status: "ok", detail: "Running" },
        {
          id: "ollama",
          label: "Ollama",
          status: "error",
          detail: "Not reachable",
          hint: "Start Ollama",
        },
      ],
    })
  );
  assert.ok(parsed);
  assert.equal(parsed.overall, "error");
  assert.equal(parsed.checks.length, 2);
  assert.equal(parsed.checks[0].hint, undefined);
  assert.equal(parsed.checks[1].hint, "Start Ollama");
});

test("rejects malformed startup reports", () => {
  assert.equal(parseStartupReport("not json"), null);
  assert.equal(parseStartupReport("null"), null);
  assert.equal(parseStartupReport(JSON.stringify({ overall: "great", checks: [] })), null);
  assert.equal(
    parseStartupReport(
      JSON.stringify({ overall: "ok", checks: [{ id: "x", label: "x", status: "fine", detail: "" }] })
    ),
    null
  );
});

test("continues only when everything is ok", () => {
  assert.equal(startupDecision(report("ok", ["ok", "ok"])), "continue");
  assert.equal(startupDecision(report("warning", ["ok", "warning"])), "review");
  assert.equal(startupDecision(report("error", ["error"])), "review");
});

test("headline counts problems", () => {
  assert.equal(startupHeadline(report("ok", ["ok"])), "Everything is ready");
  assert.equal(startupHeadline(report("warning", ["ok", "warning"])), "Ready, with 1 warning");
  assert.equal(
    startupHeadline(report("error", ["error", "warning"])),
    "2 problems need attention"
  );
  assert.equal(startupHeadline(report("error", ["error", "ok"])), "1 problem needs attention");
});
