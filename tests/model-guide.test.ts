import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import test from "node:test";
import { fileURLToPath } from "node:url";
import {
  detectedGpuBytes,
  filterModels,
  gpuMemoryUnknown,
  groupFamilies,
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
).map((m) => ({
  ...m,
  installed_as: null,
  needs_ollama_update: false,
  family: m.id.split(":")[0],
  family_name: m.name,
  pick: true,
}));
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

test("a family shows the largest size that runs well, or the smallest when none does", () => {
  const sizes = [4, 9, 14, 40].map((gb) => ({ ...catalog[0], id: `fam:${gb}b`, family: "fam", size_bytes: gb * 1e9 }));
  const best = (hardware: HardwareWire) =>
    groupFamilies(rateModels(sizes, memoryBudget(hardware, null), null))[0].best.model.id;
  assert.equal(best(pc(32, [gpu(16)])), "fam:9b");
  assert.equal(best(pc(32, [gpu(4)])), "fam:4b");
  assert.equal(best(pc(6, [])), "fam:4b");
});

test("search needs every word, and shelves narrow the list", () => {
  const rated = rateModels(
    catalog.map((m) => ({ ...m, pick: m.id !== "llama3.2:3b", installed_as: m.id === "lfm3:1.7b" ? m.id : null })),
    memoryBudget(pc(32, [gpu(16)]), null),
    null,
  );
  const ids = (shelf: Parameters<typeof filterModels>[1], search = "") =>
    filterModels(rated, shelf, search).map((r) => r.model.id);
  assert.deepEqual(ids("installed"), ["lfm3:1.7b"]);
  assert.ok(!ids("picks").includes("llama3.2:3b"));
  assert.deepEqual(ids("all", "meta  LLAMA"), ["llama3.2:3b"]);
  assert.deepEqual(ids("all", "no such model"), []);
  assert.ok(!ids("fits").includes("gpt-oss:120b"));
});

test("only hand-picked models are suggested", () => {
  const others = catalog.map((m) => ({ ...m, pick: m.id === "lfm3:1.7b" }));
  assert.equal(suggestedModel(rateModels(others, memoryBudget(pc(32, [gpu(16)]), null), null)), "lfm3:1.7b");
});

test("the website lists the same models as the app", () => {
  const script = fileURLToPath(new URL("../scripts/build-site-models.mjs", import.meta.url));
  const result = spawnSync(process.execPath, [script, "--check"], { encoding: "utf8" });
  assert.equal(result.status, 0, result.stderr);
});
