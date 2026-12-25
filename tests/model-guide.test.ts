import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  detectedGpuBytes,
  gpuMemoryUnknown,
  memoryBudget,
  parseGpuGb,
  rateFit,
  rateModels,
  suggestedModel,
} from "../src/services/modelGuide.ts";
import type { GpuWire, GuideModelWire, HardwareWire } from "../src/types/modelGuide.ts";

const GIB = 1024 ** 3;
const catalog = (
  JSON.parse(readFileSync(new URL("../nova-agent/src/model_guide/catalog.json", import.meta.url), "utf8")) as GuideModelWire[]
).map((m) => ({ ...m, installed_as: null, needs_ollama_update: false }));
const size = (id: string) => catalog.find((m) => m.id === id)!.size_bytes;

const gpu = (gb: number | null, extra: Partial<GpuWire> = {}): GpuWire => ({
  name: "Card",
  vendor: "nvidia",
  memory_bytes: gb === null ? null : gb * GIB,
  integrated: false,
  ...extra,
});
const pc = (ramGb: number | null, gpus: GpuWire[], unified = false): HardwareWire => ({
  cpu: null,
  ram_bytes: ramGb === null ? null : ramGb * GIB,
  unified_memory: unified,
  gpus,
});

test("ratings match what was measured on a 16 GB card with 32 GB of RAM", () => {
  const budget = memoryBudget(pc(31.2, [gpu(15.92, { vendor: "amd" })]), null);
  assert.equal(rateFit(size("qwen3.5:9b"), budget), "great");
  assert.equal(rateFit(size("deepseek-r1:14b"), budget), "great");
  assert.equal(rateFit(size("gpt-oss:20b"), budget), "tight");
  assert.equal(rateFit(size("qwen4:latest"), budget), "slow");
  assert.equal(rateFit(size("gpt-oss:120b"), budget), "too_big");
});

test("without a graphics card, models are slow or too big", () => {
  const budget = memoryBudget(pc(8, [gpu(0.5, { vendor: "intel", integrated: true })]), null);
  assert.equal(budget.gpu, 0);
  const rated = rateModels(catalog, budget, null);
  assert.ok(rated.every((r) => r.fit === "slow" || r.fit === "too_big"));
  assert.equal(suggestedModel(rated), "lfm3:1.7b");
});

test("cards of one brand add up, different brands don't", () => {
  assert.equal(detectedGpuBytes(pc(32, [gpu(12), gpu(12), gpu(16, { vendor: "amd" })])), 24 * GIB);
});

test("Apple memory is not counted twice", () => {
  const budget = memoryBudget(pc(16, [], true), null);
  assert.ok(budget.gpu + budget.ram! <= 12 * GIB + 1);
});

test("an unreadable card can be entered by hand", () => {
  const hardware = pc(32, [gpu(null)]);
  assert.equal(gpuMemoryUnknown(hardware), true);
  assert.equal(memoryBudget(hardware, 24).gpu, 24 * GIB);
  assert.equal(parseGpuGb("7,5"), 7.5);
  assert.equal(parseGpuGb("0"), 0);
  for (const bad of ["", "abc", "-1", "99999"]) assert.equal(parseGpuGb(bad), null);
  assert.equal(rateFit(1e9, memoryBudget(pc(null, []), null)), "unknown");
});

test("the suggestion fits the use and skips models Ollama is too old for", () => {
  const budget = memoryBudget(pc(32, [gpu(16)]), null);
  assert.equal(suggestedModel(rateModels(catalog, budget, null)), "gemma4:12b");
  const old = catalog.map((m) => ({ ...m, needs_ollama_update: m.id === "gemma4:12b" }));
  assert.notEqual(suggestedModel(rateModels(old, budget, null)), "gemma4:12b");
  assert.ok(rateModels(catalog, budget, "images").every((r) => r.model.uses.includes("images")));
});
