// Writes the app's model list into the website's page (site/models.html).
//
//   node scripts/build-site-models.mjs           update the page
//   node scripts/build-site-models.mjs --check   fail if the page is out of date
import { readFileSync, writeFileSync } from "node:fs";

const root = new URL("../", import.meta.url);
const read = (path) => readFileSync(new URL(path, root), "utf8");
const picks = JSON.parse(read("nova-agent/src/model_guide/catalog.json"));
const library = JSON.parse(read("nova-agent/src/model_guide/library.json"));

const USES = { chat: "Chat", coding: "Coding", reasoning: "Reasoning", images: "Reads images", files: "Works with files" };
const escape = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const size = (bytes) => {
  const gb = bytes / 1e9;
  if (gb < 1) return `${Math.round(bytes / 1e6)} MB`;
  return `${gb < 10 ? gb.toFixed(1) : Math.round(gb)} GB`;
};
/** Same estimate as memoryNeeded() in src/services/modelGuide.ts, in GiB. */
const needed = (bytes) => ((bytes * 1.05 + 0.5e9) / 1024 ** 3).toFixed(1);
const month = (value) =>
  new Date(`${value}-01T00:00:00Z`).toLocaleDateString("en", { month: "short", year: "numeric", timeZone: "UTC" });

let models = 0;
const cards = library.map((family) => {
  const picked = picks
    .filter((model) => model.id.startsWith(`${family.id}:`))
    .map((model) => ({ ...model, tag: model.id.slice(family.id.length + 1) }));
  const sizes = [...picked, ...family.models].sort((a, b) => a.size_bytes - b.size_bytes);
  models += sizes.length;
  const uses = Object.keys(USES).filter((use) => sizes.some((model) => model.uses.includes(use)));
  const items = sizes.map((model) => {
    const tag = model.tag.split("-")[0];
    const label = tag === "latest" ? "" : `<b>${escape(tag.toUpperCase())}</b> `;
    return `<li data-need="${needed(model.size_bytes)}" data-uses="${model.uses.join(" ")}"${model.id ? " data-pick" : ""}>${label}${size(model.size_bytes)}</li>`;
  });
  return [
    `          <article class="model" id="${escape(family.id)}">`,
    `            <h2>${escape(family.name)}</h2>`,
    `            <p class="model-maker">${escape(family.maker)}${family.updated ? ` · updated ${month(family.updated)}` : ""}${picked.length ? ' · <span class="model-pick">NOVA\'s pick</span>' : ""}</p>`,
    `            <p>${escape(family.about)}</p>`,
    `            <p class="model-uses">${uses.map((use) => USES[use]).join(" · ")}</p>`,
    `            <ul class="model-sizes" aria-label="Sizes and downloads">${items.join("")}</ul>`,
    `          </article>`,
  ].join("\n");
});

const START = "<!-- models:start (written by scripts/build-site-models.mjs) -->";
const END = "<!-- models:end -->";
const page = read("site/models.html");
const [before, rest] = page.split(START);
const after = rest?.split(END)[1];
if (after === undefined) throw new Error("site/models.html has lost its models:start and models:end markers");
const next = `${before}${START}\n${cards.join("\n")}\n          ${END}${after}`.replace(
  /<span data-model-count>[^<]*<\/span>/g,
  `<span data-model-count>${models}</span>`,
);

if (process.argv.includes("--check")) {
  if (next !== page) {
    console.error("site/models.html is out of date: run node scripts/build-site-models.mjs");
    process.exit(1);
  }
} else {
  writeFileSync(new URL("site/models.html", root), next);
  console.log(`site/models.html: ${models} models in ${library.length} families`);
}
