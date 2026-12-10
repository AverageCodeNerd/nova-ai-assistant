import assert from "node:assert/strict";
import test from "node:test";
import {
  copyTextWithFallback,
  normalizeFolderPickerResult,
} from "../src/services/desktopIntegration.ts";

test("folder picker result preserves selected and cancelled outcomes", () => {
  assert.deepEqual(normalizeFolderPickerResult({ status: "selected", path: "/tmp/nova" }), {
    status: "selected",
    path: "/tmp/nova",
  });
  assert.deepEqual(normalizeFolderPickerResult({ status: "cancelled" }), {
    status: "cancelled",
  });
});

test("folder picker failures are structured and never echo input text", () => {
  assert.deepEqual(
    normalizeFolderPickerResult({
      status: "failed",
      kind: "invalid_path",
      message: "The selected directory path could not be represented as UTF-8.",
    }),
    {
      status: "failed",
      kind: "invalid_path",
      message: "The selected directory path could not be represented as UTF-8.",
    },
  );
  assert.equal(normalizeFolderPickerResult(null).status, "failed");
  assert.equal(normalizeFolderPickerResult({ status: "unknown" }).status, "failed");
});

test("clipboard uses the browser API when it succeeds", async () => {
  let desktopCalls = 0;
  let legacyCalls = 0;
  const result = await copyTextWithFallback("token-abc", {
    browser: async () => undefined,
    desktop: async () => {
      desktopCalls += 1;
      return { status: "copied" };
    },
    legacy: () => {
      legacyCalls += 1;
      return true;
    },
  });
  assert.deepEqual(result, { ok: true, method: "browser" });
  assert.equal(desktopCalls, 0);
  assert.equal(legacyCalls, 0);
});

test("clipboard falls back from browser to desktop command", async () => {
  const result = await copyTextWithFallback("token-abc", {
    browser: async () => {
      throw new Error("clipboard unavailable");
    },
    desktop: async () => ({ status: "copied" }),
    legacy: () => true,
  });
  assert.deepEqual(result, { ok: true, method: "desktop" });
});

test("clipboard falls back to legacy copy after a structured desktop failure", async () => {
  const result = await copyTextWithFallback("token-abc", {
    browser: async () => {
      throw new Error("clipboard unavailable");
    },
    desktop: async () => ({
      status: "failed",
      kind: "clipboard_unavailable",
      message: "The system clipboard could not be opened.",
    }),
    legacy: () => true,
  });
  assert.deepEqual(result, { ok: true, method: "legacy" });
});

test("clipboard gives a manual-copy instruction when every strategy fails", async () => {
  const result = await copyTextWithFallback("token-abc", {
    browser: async () => {
      throw new Error("clipboard unavailable");
    },
    desktop: async () => ({ status: "failed", kind: "clipboard_write_failed" }),
    legacy: () => false,
  });
  assert.equal(result.ok, false);
  if (!result.ok) {
    assert.equal(result.reason, "clipboard_write_failed");
    assert.match(result.message, /manually/i);
    assert.equal(result.message.includes("token-abc"), false);
  }
});
