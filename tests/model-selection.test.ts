import assert from "node:assert/strict";
import test from "node:test";

import { selectDefaultModel } from "../src/services/modelSelection.ts";

const models = [{ name: "gpt-oss:20b" }, { name: "qwen2.5-coder:14b" }];

test("keeps a selected model that is still installed", () => {
  assert.equal(selectDefaultModel(models, "qwen2.5-coder:14b"), "qwen2.5-coder:14b");
});

test("falls back to the first model when the selection is missing or stale", () => {
  assert.equal(selectDefaultModel(models, ""), "gpt-oss:20b");
  assert.equal(selectDefaultModel(models, null), "gpt-oss:20b");
  assert.equal(selectDefaultModel(models, "removed:model"), "gpt-oss:20b");
});

test("returns null when no models are installed", () => {
  assert.equal(selectDefaultModel([], "qwen2.5-coder:14b"), null);
});
