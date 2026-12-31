// Rebuilds the long model list behind the Models page from Ollama's library.
//
//   node scripts/update-model-library.mjs
//
// Names and descriptions are written by hand in families.json. Everything else
// (sizes, versions, abilities) is read from ollama.com and its registry.
import { readFileSync, writeFileSync } from "node:fs";

const DIR = new URL("../nova-agent/src/model_guide/", import.meta.url);
const REGISTRY = "https://registry.ollama.ai/v2/library";
/** Abilities of models that can't hold a conversation. */
const NOT_CHAT = ["embedding", "decision"];
/** Other models that can't chat: safety filters, speech, and page-clicking agents. */
const SKIPPED = [
  "bespoke-minicheck", "functiongemma", "gpt-oss-safeguard", "granite3-guardian",
  "granite4.1-guardian", "llama-guard3", "molmoweb2", "phonon", "shieldgemma",
];

const read = (name) => JSON.parse(readFileSync(new URL(name, DIR), "utf8"));

async function get(url, attempt = 1) {
  try {
    const response = await fetch(url, { signal: AbortSignal.timeout(30_000) });
    if (response.status === 404) return null;
    if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
    return await response.text();
  } catch (error) {
    if (attempt === 4) throw error;
    await new Promise((done) => setTimeout(done, attempt * 2000));
    return get(url, attempt + 1);
  }
}

/** Families in popularity order. */
function parseLibrary(html) {
  return html
    .split('<li  class="flex items-baseline')
    .slice(1)
    .map((block) => {
      const chips = [...block.matchAll(/<span\s+class="inline-flex items-center rounded-md ([^"]*)"[^>]*>([^<]*)</g)];
      const isSize = (chip) => chip[1].includes("ddf4ff");
      const date = block.match(/title="([A-Z][a-z]{2} \d+, \d{4})/)?.[1];
      return {
        id: block.match(/href="\/library\/([^"]+)"/)?.[1],
        sizes: chips.filter(isSize).map((chip) => chip[2].trim()),
        abilities: chips.filter((chip) => !isSize(chip)).map((chip) => chip[2].trim()),
        updated: date ? new Date(`${date} UTC`).toISOString().slice(0, 7) : null,
      };
    });
}

/** Null when there is nothing to download, as with cloud-only models. */
async function readTag(family, entry, tag) {
  const text = await get(`${REGISTRY}/${entry.id}/manifests/${tag}`);
  if (!text) return null;
  const manifest = JSON.parse(text);
  const blob = (digest) => get(`${REGISTRY}/${entry.id}/blobs/${digest}`);
  const config = JSON.parse(await blob(manifest.config.digest));
  // Other formats only run on Macs.
  if (config.model_format !== "gguf") return null;

  const uses = new Set(["chat", ...(family.uses ?? [])]);
  if (entry.abilities.includes("thinking")) uses.add("reasoning");
  if (entry.abilities.includes("vision") && !family.text_only?.includes(tag)) uses.add("images");
  if (entry.abilities.includes("tools")) {
    // The library lists abilities per family, but not every size has them.
    // A missing template is part of the model itself: trust the library then.
    const template = manifest.layers.find((layer) => layer.mediaType.endsWith(".template"));
    if (config.renderer || !template || (await blob(template.digest)).includes(".Tools")) uses.add("files");
  }
  const order = ["chat", "coding", "reasoning", "images", "files"];
  return {
    tag,
    // The config names the files, whichever order or tag they are listed under.
    key: manifest.config.digest + manifest.layers.map((layer) => layer.digest).join(),
    size_bytes: manifest.layers.reduce((sum, layer) => sum + layer.size, 0),
    uses: order.filter((use) => uses.has(use)),
    moe:
      family.moe === true ||
      Boolean(family.moe?.includes?.(tag)) ||
      /\dx\d/.test(tag) ||
      config.model_family.includes("moe"),
    requires: config.requires ?? null,
  };
}

async function readFamily(family, entry, picked) {
  const wanted = [...(family.tags ?? entry.sizes), "latest"];
  const byKey = new Map();
  for (const tag of wanted) {
    const model = await readTag(family, entry, tag);
    if (!model) continue;
    const { key, ...rest } = model;
    const same = byKey.get(key);
    if (same) same.aliases.push(tag);
    else byKey.set(key, { ...rest, aliases: [] });
  }
  const models = [...byKey.values()]
    // Those are in catalog.json already, with their own descriptions.
    .filter((model) => ![model.tag, ...model.aliases].some((tag) => picked.has(`${entry.id}:${tag}`)))
    .sort((a, b) => a.size_bytes - b.size_bytes);
  return { id: family.id, name: family.name, maker: family.maker, about: family.about, updated: entry.updated, models };
}

const families = new Map(read("families.json").map((family) => [family.id, family]));
const picked = new Set(read("catalog.json").flatMap((model) => [model.id, ...model.aliases]));
const library = parseLibrary(await get("https://ollama.com/library?sort=popular"));
if (library.length < 100) throw new Error("ollama.com/library has changed; update parseLibrary");

const chat = library.filter((m) => !SKIPPED.includes(m.id) && !m.abilities.some((a) => NOT_CHAT.includes(a)));
const undescribed = chat.filter((m) => !families.has(m.id));
const queue = chat.filter((m) => families.has(m.id));
const result = new Array(queue.length);
let next = 0;
await Promise.all(
  Array.from({ length: 8 }, async () => {
    while (next < queue.length) {
      const index = next++;
      result[index] = await readFamily(families.get(queue[index].id), queue[index], picked);
    }
  }),
);

const lines = result.map(({ models, ...family }) => {
  const head = JSON.stringify(family).slice(0, -1);
  if (models.length === 0) return `  ${head},"models":[]}`;
  return `  ${head},"models":[\n${models.map((m) => `    ${JSON.stringify(m)}`).join(",\n")}\n  ]}`;
});
// Families with only a hand-picked model stay: the page needs their name.
const kept = lines.filter((_, i) => result[i].models.length > 0 || [...picked].some((id) => id.startsWith(`${result[i].id}:`)));
writeFileSync(new URL("library.json", DIR), `[\n${kept.join(",\n")}\n]\n`);
// The website shows the same list.
await import("./build-site-models.mjs");

console.log(`${kept.length} families, ${result.reduce((sum, f) => sum + f.models.length, 0)} models besides the hand-picked ones`);
const gone = queue.filter((_, i) => !lines[i] || !kept.includes(lines[i])).map((m) => m.id);
if (gone.length) console.log(`Nothing to download (cloud only): ${gone.join(", ")}`);
if (undescribed.length) console.log(`Not included until described in families.json: ${undescribed.map((m) => m.id).join(", ")}`);
