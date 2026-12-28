/**
 * Pure helpers for local vs. cloud models in the UI. The id rules mirror
 * `nova-models/src/model_id.rs`: plain names are local (Ollama); cloud models
 * are `anthropic/…`, `openai/…`, `openrouter/…`, or `custom:<name>/…`, split on the first `/`.
 */
import type { ListedModelWire, ProviderWire } from "../types/providers.ts";

export type ModelLocation = "local" | "cloud";

export interface ParsedModelId {
  location: ModelLocation;
  /** Provider id for cloud models; null for local models. */
  provider: string | null;
  /** The provider's own model name (no prefix). */
  model: string;
}

const CUSTOM_SLUG = /^[a-z0-9][a-z0-9-]{0,31}$/;

export function isCloudProviderId(id: string): boolean {
  if (id === "anthropic" || id === "openai" || id === "openrouter") return true;
  return id.startsWith("custom:") && CUSTOM_SLUG.test(id.slice("custom:".length));
}

export function parseModelId(id: string): ParsedModelId {
  const slash = id.indexOf("/");
  if (slash > 0) {
    const provider = id.slice(0, slash);
    const model = id.slice(slash + 1);
    if (isCloudProviderId(provider) && model.trim() !== "") {
      return { location: "cloud", provider, model };
    }
  }
  return { location: "local", provider: null, model: id };
}

export function isCloudModelId(id: string): boolean {
  return parseModelId(id).location === "cloud";
}

/** Human name of a provider, falling back to its id. */
export function providerLabel(id: string, providers: readonly Pick<ProviderWire, "id" | "label">[] = []): string {
  const known = providers.find((p) => p.id === id);
  if (known) return known.label;
  if (id === "anthropic") return "Anthropic (Claude)";
  if (id === "openai") return "OpenAI (ChatGPT)";
  if (id === "openrouter") return "OpenRouter";
  if (id === "ollama") return "Ollama";
  return id.startsWith("custom:") ? id.slice("custom:".length) : id;
}

export interface ModelOption {
  id: string;
  /** Text shown in the picker (the provider's model name, without prefix). */
  name: string;
  location: ModelLocation;
  provider: string;
}

export interface ModelGroup {
  label: string;
  location: ModelLocation;
  options: ModelOption[];
}

/**
 * Picker groups: local models first ("On this computer"), then one group per
 * cloud provider, each sorted by name. Empty groups are left out.
 */
export function groupModels(
  models: readonly ListedModelWire[],
  providers: readonly Pick<ProviderWire, "id" | "label">[] = []
): ModelGroup[] {
  const local: ModelOption[] = [];
  const cloud = new Map<string, ModelOption[]>();
  for (const m of models) {
    const parsed = parseModelId(m.name);
    if (m.location === "cloud" && parsed.location === "cloud" && parsed.provider) {
      const list = cloud.get(parsed.provider) ?? [];
      list.push({ id: m.name, name: parsed.model, location: "cloud", provider: parsed.provider });
      cloud.set(parsed.provider, list);
    } else {
      local.push({ id: m.name, name: m.name, location: "local", provider: m.provider || "ollama" });
    }
  }
  const byName = (a: ModelOption, b: ModelOption) => a.name.localeCompare(b.name);
  const groups: ModelGroup[] = [];
  if (local.length > 0) {
    groups.push({ label: "On this computer", location: "local", options: local });
  }
  for (const provider of [...cloud.keys()].sort()) {
    groups.push({
      label: `Cloud · ${providerLabel(provider, providers)}`,
      location: "cloud",
      options: cloud.get(provider)!.sort(byName),
    });
  }
  return groups;
}

/** Above this many models the picker gets a search box (OpenRouter alone has hundreds). */
export const MODEL_SEARCH_MIN = 30;

/**
 * Groups narrowed to models matching every word of `query`. The selected model
 * always stays, so searching never changes which model a chat uses.
 */
export function filterModelGroups(groups: readonly ModelGroup[], query: string, selected: string): ModelGroup[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [...groups];
  return groups
    .map((g) => ({
      ...g,
      options: g.options.filter((o) => {
        const text = `${g.label} ${o.name}`.toLowerCase();
        return o.id === selected || words.every((w) => text.includes(w));
      }),
    }))
    .filter((g) => g.options.length > 0);
}

/**
 * Keep the current choice if it is still offered. Otherwise fall back to the
 * first LOCAL model: NOVA never switches someone to a cloud model on its own.
 */
export function selectModel(models: readonly ListedModelWire[], current: string | null | undefined): string | null {
  if (current && models.some((m) => m.name === current)) return current;
  return models.find((m) => m.location !== "cloud" && !isCloudModelId(m.name))?.name ?? null;
}

/** The line shown above the message box while a cloud model is selected. */
export function cloudNotice(
  modelId: string,
  providers: readonly Pick<ProviderWire, "id" | "label">[] = []
): string | null {
  const parsed = parseModelId(modelId);
  if (parsed.location !== "cloud" || !parsed.provider) return null;
  return `Messages in this chat are sent to ${providerLabel(parsed.provider, providers)}.`;
}

/** First send to a cloud provider in a conversation asks for confirmation. */
export function needsCloudConfirmation(modelId: string, confirmedProviders: readonly string[]): boolean {
  const parsed = parseModelId(modelId);
  return parsed.location === "cloud" && !!parsed.provider && !confirmedProviders.includes(parsed.provider);
}

/**
 * Turn a chat failure into a readable message. The desktop transport reports
 * engine errors as `stream request failed (403 Forbidden): {"error":"…"}`;
 * browser mode already passes the `error` text.
 */
export function chatErrorMessage(raw: unknown): string {
  const text =
    typeof raw === "string"
      ? raw
      : raw instanceof Error
        ? raw.message
        : raw && typeof raw === "object" && "message" in raw
          ? String((raw as { message: unknown }).message)
          : "";
  if (!text) return "Connection failed";
  const match = /^stream request failed \((\d{3})[^)]*\):\s*([\s\S]*)$/.exec(text.trim());
  if (match) {
    const [, status, body] = match;
    try {
      const parsed = JSON.parse(body) as { error?: unknown };
      if (typeof parsed.error === "string" && parsed.error.trim()) return parsed.error;
    } catch {
      // not JSON
    }
    return body.trim() ? `Request failed (${status}): ${body.trim()}` : `Request failed (${status})`;
  }
  return text;
}

/** Make a `custom:<slug>` provider id from a service name. */
export function customProviderId(name: string): string | null {
  const slug = name
    .toLowerCase()
    .normalize("NFKD")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 32)
    .replace(/-+$/g, "");
  return slug && CUSTOM_SLUG.test(slug) ? `custom:${slug}` : null;
}
