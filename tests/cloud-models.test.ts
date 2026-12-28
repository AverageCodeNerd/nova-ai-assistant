import assert from "node:assert/strict";
import test from "node:test";
import {
  chatErrorMessage,
  cloudNotice,
  customProviderId,
  filterModelGroups,
  groupModels,
  isCloudModelId,
  needsCloudConfirmation,
  parseModelId,
  providerLabel,
  selectModel,
} from "../src/services/cloudModels.ts";
import type { ListedModelWire } from "../src/types/providers.ts";

const local = (name: string): ListedModelWire => ({ name, provider: "ollama", location: "local" });
const cloud = (name: string, provider: string): ListedModelWire => ({ name, provider, location: "cloud" });

test("model ids follow the engine's rules", () => {
  assert.deepEqual(parseModelId("qwen2.5:7b"), { location: "local", provider: null, model: "qwen2.5:7b" });
  assert.deepEqual(parseModelId("hf.co/user/model"), { location: "local", provider: null, model: "hf.co/user/model" });
  assert.deepEqual(parseModelId("anthropic/claude-x"), { location: "cloud", provider: "anthropic", model: "claude-x" });
  assert.deepEqual(parseModelId("custom:router/meta/llama"), {
    location: "cloud",
    provider: "custom:router",
    model: "meta/llama",
  });
  assert.deepEqual(parseModelId("openrouter/openai/gpt-5"), {
    location: "cloud",
    provider: "openrouter",
    model: "openai/gpt-5",
  });
  assert.equal(isCloudModelId("openai/"), false);
  assert.equal(isCloudModelId("custom:Bad/x"), false);
  assert.equal(isCloudModelId("openai/gpt-5"), true);
});

test("picker groups put local models first and label cloud providers", () => {
  const groups = groupModels(
    [cloud("openai/gpt-b", "openai"), local("qwen2.5:7b"), cloud("anthropic/claude-a", "anthropic"), cloud("openai/gpt-a", "openai")],
    [{ id: "anthropic", label: "Anthropic (Claude)" }]
  );
  assert.deepEqual(
    groups.map((g) => g.label),
    ["On this computer", "Cloud · Anthropic (Claude)", "Cloud · OpenAI (ChatGPT)"]
  );
  assert.deepEqual(groups[2].options.map((o) => o.name), ["gpt-a", "gpt-b"]);
  assert.equal(groups[2].options[0].id, "openai/gpt-a");
  assert.equal(groupModels([cloud("openai/gpt-a", "openai")])[0].location, "cloud");
});

test("model search narrows the list but keeps the selected model", () => {
  const groups = groupModels([
    local("qwen2.5:7b"),
    cloud("openrouter/anthropic/claude-a", "openrouter"),
    cloud("openrouter/z-ai/glm:free", "openrouter"),
    cloud("openai/gpt-a", "openai"),
  ]);
  const ids = (query: string, selected: string) =>
    filterModelGroups(groups, query, selected).flatMap((g) => g.options.map((o) => o.id));
  assert.equal(ids("  ", "").length, 4);
  assert.deepEqual(ids("CLAUDE", ""), ["openrouter/anthropic/claude-a"]);
  assert.deepEqual(ids("openrouter free", ""), ["openrouter/z-ai/glm:free"]);
  assert.deepEqual(ids("claude", "qwen2.5:7b"), ["qwen2.5:7b", "openrouter/anthropic/claude-a"]);
  assert.deepEqual(ids("nothing-like-this", ""), []);
});

test("NOVA never switches to a cloud model on its own", () => {
  const list = [cloud("anthropic/claude-a", "anthropic"), local("qwen2.5:7b")];
  assert.equal(selectModel(list, null), "qwen2.5:7b");
  assert.equal(selectModel(list, "anthropic/claude-a"), "anthropic/claude-a");
  assert.equal(selectModel(list, "anthropic/removed"), "qwen2.5:7b");
  assert.equal(selectModel([cloud("anthropic/claude-a", "anthropic")], null), null);
});

test("cloud notice and first-send confirmation", () => {
  assert.equal(cloudNotice("qwen2.5:7b"), null);
  assert.equal(cloudNotice("anthropic/claude-a"), "Messages in this chat are sent to Anthropic (Claude).");
  assert.equal(
    cloudNotice("custom:router/x", [{ id: "custom:router", label: "My router" }]),
    "Messages in this chat are sent to My router."
  );
  assert.equal(needsCloudConfirmation("qwen2.5:7b", []), false);
  assert.equal(needsCloudConfirmation("openai/gpt-a", []), true);
  assert.equal(needsCloudConfirmation("openai/gpt-b", ["openai"]), false);
  assert.equal(needsCloudConfirmation("anthropic/claude-a", ["openai"]), true);
  assert.equal(providerLabel("custom:lm-studio"), "lm-studio");
});

test("desktop stream errors become readable messages", () => {
  assert.equal(
    chatErrorMessage(
      'stream request failed (403 Forbidden): {"error":"cloud models are turned off; enable \\"Cloud AI providers\\" in Privacy settings"}'
    ),
    'cloud models are turned off; enable "Cloud AI providers" in Privacy settings'
  );
  assert.equal(chatErrorMessage("stream request failed (502 Bad Gateway): "), "Request failed (502)");
  assert.equal(chatErrorMessage(new Error("network down")), "network down");
  assert.equal(chatErrorMessage(undefined), "Connection failed");
  assert.equal(chatErrorMessage("Request failed (429)"), "Request failed (429)");
});

test("custom provider ids are made from names", () => {
  assert.equal(customProviderId("My Router"), "custom:my-router");
  assert.equal(customProviderId("  LM Studio!! "), "custom:lm-studio");
  assert.equal(customProviderId("Groq"), "custom:groq");
  assert.equal(customProviderId("!!!"), null);
  assert.equal(customProviderId("x".repeat(50))?.length, "custom:".length + 32);
});
