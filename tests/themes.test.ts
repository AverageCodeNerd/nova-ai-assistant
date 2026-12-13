import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";
import {
  DEFAULT_PREFERENCE,
  PAINT_CACHE_KEY,
  PREFERENCE_KEY,
  THEMES,
  applyTheme,
  buildPaintCache,
  chooseTheme,
  contrastRatio,
  getTheme,
  lastKnownSystemDark,
  loadThemePreference,
  resolveTheme,
  saveThemePreference,
  setMatchSystem,
  themeCssVars,
  themesByMode,
  type ThemePreference,
} from "../src/services/themes.ts";

function memoryStore() {
  const map = new Map<string, string>();
  return {
    map,
    getItem: (k: string) => map.get(k) ?? null,
    setItem: (k: string, v: string) => void map.set(k, v),
  };
}

test("there is a broad set of themes, with both light and dark ones and unique ids", () => {
  assert.ok(THEMES.length >= 12);
  assert.ok(themesByMode("light").length >= 5);
  assert.ok(themesByMode("dark").length >= 5);
  assert.equal(new Set(THEMES.map((t) => t.id)).size, THEMES.length);
  assert.equal(new Set(THEMES.map((t) => t.name)).size, THEMES.length);
});

test("the default theme is the original NOVA look from tokens.css", () => {
  assert.deepEqual(DEFAULT_PREFERENCE, { kind: "fixed", themeId: "sage" });
  const tokens = readFileSync(new URL("../src/styles/tokens.css", import.meta.url), "utf8");
  const vars = themeCssVars(getTheme("sage"));
  for (const [name, value] of Object.entries(vars)) {
    const match = tokens.match(new RegExp(`${name}:\\s*([^;]+);`));
    assert.ok(match, `${name} is missing from tokens.css`);
    assert.equal(match[1].trim().toLowerCase(), value.toLowerCase(), name);
  }
});

test("every theme sets the same variables", () => {
  const names = Object.keys(themeCssVars(getTheme("sage"))).sort();
  for (const theme of THEMES) {
    assert.deepEqual(Object.keys(themeCssVars(theme)).sort(), names, theme.id);
  }
});

test("every theme is readable: text, accents and status colours have enough contrast", () => {
  for (const theme of THEMES) {
    const p = theme.palette;
    const check = (label: string, fg: string, bg: string, min: number) => {
      const ratio = contrastRatio(fg, bg);
      assert.ok(ratio >= min, `${theme.id}: ${label} is ${ratio.toFixed(2)}, needs ${min}`);
    };
    check("text on background", p.text, p.bg, 7);
    check("text on hovered surface", p.text, p.surfaceHover, 4.5);
    check("secondary text on background", p.textSecondary, p.bg, 4.5);
    check("secondary text on surface", p.textSecondary, p.surface, 4.5);
    check("muted text on background", p.textMuted, p.bg, 3);
    check("muted text on surface", p.textMuted, p.surface, 3);
    check("accent on background", p.accent, p.bg, 4.5);
    check("accent on sidebar", p.accent, p.sidebar, 4.5);
    check("button text on accent", p.onAccent, p.accent, 4.5);
    check("button text on hovered accent", p.onAccent, p.accentHover, 4.5);
    check("button text on pressed accent", p.onAccent, p.accentActive, 4.5);
    check("warning on background", p.warning, p.bg, 4.5);
    check("error on background", p.error, p.bg, 4.5);
    check("success on background", p.success, p.bg, 4.5);
  }
});

test("theme mode matches how bright the background really is", () => {
  for (const theme of THEMES) {
    const againstBlack = contrastRatio(theme.palette.bg, "#000000");
    const againstWhite = contrastRatio(theme.palette.bg, "#FFFFFF");
    assert.equal(againstWhite > againstBlack ? "dark" : "light", theme.mode, theme.id);
  }
});

test("contrast ratio follows the WCAG formula", () => {
  assert.equal(contrastRatio("#000000", "#FFFFFF"), 21);
  assert.equal(contrastRatio("#777", "#777777"), 1);
});

test("unknown themes fall back to the default", () => {
  assert.equal(getTheme("no-such-theme").id, "sage");
  assert.equal(getTheme(null).id, "sage");
});

test("match system picks the light or dark theme from the computer's setting", () => {
  const pref: ThemePreference = { kind: "system", lightThemeId: "paper", darkThemeId: "midnight" };
  assert.equal(resolveTheme(pref, true).id, "midnight");
  assert.equal(resolveTheme(pref, false).id, "paper");
  assert.equal(resolveTheme({ kind: "fixed", themeId: "rose" }, true).id, "rose");
});

test("the choice is saved and read back, and broken saves become the default", () => {
  const store = memoryStore();
  assert.deepEqual(loadThemePreference(store), DEFAULT_PREFERENCE);
  assert.deepEqual(loadThemePreference(null), DEFAULT_PREFERENCE);

  saveThemePreference({ kind: "fixed", themeId: "lagoon" }, true, store);
  assert.deepEqual(loadThemePreference(store), { kind: "fixed", themeId: "lagoon" });

  const system: ThemePreference = { kind: "system", lightThemeId: "sky", darkThemeId: "plum" };
  saveThemePreference(system, false, store);
  assert.deepEqual(loadThemePreference(store), system);

  store.setItem(PREFERENCE_KEY, "{not json");
  assert.deepEqual(loadThemePreference(store), DEFAULT_PREFERENCE);
  store.setItem(PREFERENCE_KEY, JSON.stringify({ kind: "fixed", themeId: "gone" }));
  assert.deepEqual(loadThemePreference(store), DEFAULT_PREFERENCE);
  // A dark theme saved as the light choice (or a missing one) is replaced by the default for that slot.
  store.setItem(PREFERENCE_KEY, JSON.stringify({ kind: "system", lightThemeId: "midnight" }));
  assert.deepEqual(loadThemePreference(store), {
    kind: "system",
    lightThemeId: "sage-light",
    darkThemeId: "sage",
  });
});

test("the last known system mode is remembered for the next start-up", () => {
  const store = memoryStore();
  assert.equal(lastKnownSystemDark(store), null);
  saveThemePreference(DEFAULT_PREFERENCE, false, store);
  assert.equal(lastKnownSystemDark(store), false);
  saveThemePreference({ kind: "system", lightThemeId: "sky", darkThemeId: "plum" }, true, store);
  assert.equal(lastKnownSystemDark(store), true);
  store.setItem(PAINT_CACHE_KEY, "{broken");
  assert.equal(lastKnownSystemDark(store), null);
});

test("saving when storage is blocked does not throw", () => {
  const broken = {
    getItem: () => {
      throw new Error("blocked");
    },
    setItem: () => {
      throw new Error("blocked");
    },
  };
  assert.doesNotThrow(() => saveThemePreference(DEFAULT_PREFERENCE, true, broken));
  assert.deepEqual(loadThemePreference(broken), DEFAULT_PREFERENCE);
});

test("turning match system on and off keeps the theme that is showing", () => {
  const dark: ThemePreference = { kind: "fixed", themeId: "ember" };
  const on = setMatchSystem(dark, true, true);
  assert.deepEqual(on, { kind: "system", lightThemeId: "sage-light", darkThemeId: "ember" });
  assert.equal(resolveTheme(on, true).id, "ember");

  const light: ThemePreference = { kind: "fixed", themeId: "paper" };
  assert.deepEqual(setMatchSystem(light, true, true), {
    kind: "system",
    lightThemeId: "paper",
    darkThemeId: "sage",
  });

  const system: ThemePreference = { kind: "system", lightThemeId: "sky", darkThemeId: "plum" };
  assert.equal(setMatchSystem(system, true, false), system);
  assert.deepEqual(setMatchSystem(system, false, false), { kind: "fixed", themeId: "sky" });
  assert.deepEqual(setMatchSystem(system, false, true), { kind: "fixed", themeId: "plum" });
});

test("choosing a theme fills the right slot", () => {
  assert.deepEqual(chooseTheme(DEFAULT_PREFERENCE, "rose"), { kind: "fixed", themeId: "rose" });
  const system: ThemePreference = { kind: "system", lightThemeId: "sky", darkThemeId: "plum" };
  assert.deepEqual(chooseTheme(system, "paper"), { ...system, lightThemeId: "paper" });
  assert.deepEqual(chooseTheme(system, "graphite"), { ...system, darkThemeId: "graphite" });
  assert.equal(chooseTheme(system, "nope"), system);
});

function fakeRoot() {
  const props = new Map<string, string>();
  const style = {
    colorScheme: "",
    setProperty: (name: string, value: string) => void props.set(name, value),
  };
  return { props, style, dataset: {} as Record<string, string | undefined> };
}

test("applying a theme sets its variables, colour scheme and data attributes", () => {
  const root = fakeRoot();
  applyTheme(getTheme("sky"), root);
  assert.equal(root.props.get("--color-bg"), "#F3F6FB");
  assert.equal(root.props.get("--color-accent-soft"), "rgba(47, 95, 208, 0.12)");
  assert.equal(root.style.colorScheme, "light");
  assert.equal(root.dataset.theme, "sky");
  assert.equal(root.dataset.themeMode, "light");
});

function runBootScript(cache: unknown, options: { tauri?: boolean; mediaDark?: boolean } = {}) {
  const root = fakeRoot();
  const store = memoryStore();
  if (cache !== undefined) store.setItem(PAINT_CACHE_KEY, typeof cache === "string" ? cache : JSON.stringify(cache));
  const window: Record<string, unknown> = {
    localStorage: store,
    matchMedia: () => ({ matches: options.mediaDark ?? false }),
  };
  if (options.tauri) window.__TAURI_INTERNALS__ = {};
  const source = readFileSync(new URL("../public/theme-boot.js", import.meta.url), "utf8");
  vm.runInNewContext(source, { window, document: { documentElement: root } });
  return root;
}

test("the start-up script paints the saved theme before the app loads", () => {
  const root = runBootScript(buildPaintCache({ kind: "fixed", themeId: "plum" }, true));
  assert.equal(root.props.get("--color-bg"), getTheme("plum").palette.bg);
  assert.equal(root.style.colorScheme, "dark");
  assert.equal(root.dataset.theme, "plum");
});

test("the start-up script follows the system setting in a browser and the last known one in the desktop app", () => {
  const cache = buildPaintCache({ kind: "system", lightThemeId: "paper", darkThemeId: "midnight" }, true);
  assert.equal(runBootScript(cache, { mediaDark: false }).dataset.theme, "paper");
  assert.equal(runBootScript(cache, { mediaDark: true }).dataset.theme, "midnight");
  assert.equal(runBootScript(cache, { tauri: true, mediaDark: false }).dataset.theme, "midnight");
});

test("the start-up script leaves the defaults alone when nothing usable is saved", () => {
  for (const cache of [undefined, "{broken", { kind: "fixed" }]) {
    const root = runBootScript(cache);
    assert.equal(root.props.size, 0);
    assert.equal(root.dataset.theme, undefined);
  }
});

test("the original themes are all still there, alongside the six added later", () => {
  const ids = THEMES.map((t) => t.id);
  const original = [
    "sage", "midnight", "graphite", "ember", "lagoon", "plum", "pitch", "contrast-dark",
    "sage-light", "daylight", "paper", "sky", "rose", "contrast-light",
  ];
  const added = { "deep-forest": "dark", "crt-amber": "dark", oxblood: "dark", terracotta: "light", swiss: "light", lavender: "light" };
  for (const id of original) assert.ok(ids.includes(id), `${id} is missing`);
  for (const [id, mode] of Object.entries(added)) assert.equal(getTheme(id).id === id && getTheme(id).mode, mode, id);
});
