import assert from "node:assert/strict";
import test from "node:test";
import { validateServerUrl } from "../src/services/connectionValidation.ts";

test("accepts HTTPS remote server URL", () => {
  const result = validateServerUrl("https://192.168.1.4:8765");
  assert.deepEqual(result, { ok: true, url: "https://192.168.1.4:8765" });
});

test("accepts loopback HTTP and HTTPS URLs", () => {
  assert.deepEqual(validateServerUrl("http://127.0.0.1:8765"), {
    ok: true,
    url: "http://127.0.0.1:8765",
  });
  assert.equal(validateServerUrl("https://localhost:8765").ok, true);
});

test("rejects plaintext HTTP for a remote host", () => {
  const result = validateServerUrl("http://192.168.1.4:8765");
  assert.equal(result.ok, false);
  assert.match(result.ok ? "" : result.error, /HTTPS/);
});

test("rejects credentials embedded in the URL", () => {
  const result = validateServerUrl("https://user:token@192.168.1.4:8765");
  assert.equal(result.ok, false);
  assert.match(result.ok ? "" : result.error, /credentials/i);
});

test("rejects paths, queries, and fragments", () => {
  for (const value of [
    "https://192.168.1.4:8765/v1",
    "https://192.168.1.4:8765/?token=abc",
    "https://192.168.1.4:8765/#x",
  ]) {
    assert.equal(validateServerUrl(value).ok, false, value);
  }
});

test("rejects malformed and non-http URLs", () => {
  assert.equal(validateServerUrl("not-a-url").ok, false);
  assert.equal(validateServerUrl("ws://192.168.1.4:8765").ok, false);
  assert.equal(validateServerUrl("").ok, false);
});
