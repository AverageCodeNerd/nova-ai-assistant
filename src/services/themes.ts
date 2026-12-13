/**
 * Colour themes for the desktop app.
 *
 * Every colour in the UI comes from the CSS variables in
 * `src/styles/tokens.css`. A theme is a set of values for those variables.
 * `tokens.css` holds the default theme ("NOVA Sage"), so the app looks the
 * same as before when nothing has been chosen.
 *
 * The user's choice is kept in localStorage. Alongside it we keep a small
 * "paint cache" with the ready-made variables, which `public/theme-boot.js`
 * applies before React loads so the wrong theme never flashes on start-up.
 */

export type ThemeMode = "light" | "dark";

/** The colours a theme sets. Soft tints, borders and shadows are derived. */
export interface ThemePalette {
  bg: string;
  sidebar: string;
  surface: string;
  surfaceHover: string;
  border: string;
  borderStrong: string;
  text: string;
  textSecondary: string;
  textMuted: string;
  accent: string;
  accentHover: string;
  accentActive: string;
  /** Text and icons drawn on top of the accent colour (primary buttons). */
  onAccent: string;
  warning: string;
  error: string;
  success: string;
}

export interface Theme {
  id: string;
  name: string;
  mode: ThemeMode;
  description: string;
  palette: ThemePalette;
}

export type ThemePreference =
  | { kind: "fixed"; themeId: string }
  | { kind: "system"; lightThemeId: string; darkThemeId: string };

export const DEFAULT_THEME_ID = "sage";
export const DEFAULT_LIGHT_THEME_ID = "sage-light";
export const DEFAULT_DARK_THEME_ID = "sage";

export const DEFAULT_PREFERENCE: ThemePreference = { kind: "fixed", themeId: DEFAULT_THEME_ID };

export const THEMES: readonly Theme[] = [
  // ── Dark ──────────────────────────────────────────────────────────────
  {
    id: "sage",
    name: "NOVA Sage",
    mode: "dark",
    description: "The original NOVA look: calm greens on charcoal.",
    palette: {
      bg: "#171A19", sidebar: "#1D2220", surface: "#242927", surfaceHover: "#2B312D",
      border: "#343A36", borderStrong: "#3E4540",
      text: "#E8EBE5", textSecondary: "#9AA39C", textMuted: "#6B736D",
      accent: "#A4B69D", accentHover: "#B3C4AB", accentActive: "#95A890", onAccent: "#171A19",
      warning: "#C5A66B", error: "#C47770", success: "#8FAF88",
    },
  },
  {
    id: "midnight",
    name: "Midnight",
    mode: "dark",
    description: "Deep navy with soft blue highlights.",
    palette: {
      bg: "#0F1420", sidebar: "#131A28", surface: "#18202F", surfaceHover: "#1F2939",
      border: "#273246", borderStrong: "#324059",
      text: "#E4E9F2", textSecondary: "#9BA7BC", textMuted: "#78849A",
      accent: "#7AA2F7", accentHover: "#93B4FA", accentActive: "#6690EA", onAccent: "#0F1420",
      warning: "#E0B26B", error: "#F07A7A", success: "#7FCB97",
    },
  },
  {
    id: "graphite",
    name: "Graphite",
    mode: "dark",
    description: "Neutral greys with a cool steel accent.",
    palette: {
      bg: "#161616", sidebar: "#1C1C1C", surface: "#232323", surfaceHover: "#2B2B2B",
      border: "#333333", borderStrong: "#3D3D3D",
      text: "#ECECEC", textSecondary: "#A3A3A3", textMuted: "#808080",
      accent: "#9DB8D6", accentHover: "#B2C8E0", accentActive: "#89A6C7", onAccent: "#161616",
      warning: "#D9B26E", error: "#E07B73", success: "#8EC48C",
    },
  },
  {
    id: "ember",
    name: "Ember",
    mode: "dark",
    description: "Warm browns with a glowing orange accent.",
    palette: {
      bg: "#1A1512", sidebar: "#201A16", surface: "#28201B", surfaceHover: "#302620",
      border: "#3A2E26", borderStrong: "#463830",
      text: "#F0E6DC", textSecondary: "#B3A291", textMuted: "#8C7B6C",
      accent: "#E69A5C", accentHover: "#EEAD76", accentActive: "#D4874A", onAccent: "#1A1512",
      warning: "#E3B85B", error: "#E6766A", success: "#9CBF7A",
    },
  },
  {
    id: "lagoon",
    name: "Lagoon",
    mode: "dark",
    description: "Dark teal with a bright aqua accent.",
    palette: {
      bg: "#0E1A1A", sidebar: "#112020", surface: "#162828", surfaceHover: "#1C3131",
      border: "#24393A", borderStrong: "#2E4748",
      text: "#E2F0EE", textSecondary: "#93B1AD", textMuted: "#6F8D8A",
      accent: "#5CD6C0", accentHover: "#7DE0CE", accentActive: "#45C2AC", onAccent: "#0E1A1A",
      warning: "#E2C06E", error: "#F08585", success: "#7FD69A",
    },
  },
  {
    id: "plum",
    name: "Plum",
    mode: "dark",
    description: "Dusky purple with a lavender accent.",
    palette: {
      bg: "#19141F", sidebar: "#1F1927", surface: "#261F30", surfaceHover: "#2E2639",
      border: "#372E44", borderStrong: "#433852",
      text: "#EDE6F5", textSecondary: "#ABA0BC", textMuted: "#877C99",
      accent: "#C29BF0", accentHover: "#D0B1F5", accentActive: "#B087E6", onAccent: "#19141F",
      warning: "#E5BC6E", error: "#F0838F", success: "#8FD0A0",
    },
  },
  {
    id: "pitch",
    name: "Pitch Black",
    mode: "dark",
    description: "True black, easy on OLED screens at night.",
    palette: {
      bg: "#000000", sidebar: "#0A0A0A", surface: "#121212", surfaceHover: "#1A1A1A",
      border: "#262626", borderStrong: "#333333",
      text: "#F2F2F2", textSecondary: "#A6A6A6", textMuted: "#7A7A7A",
      accent: "#A4B69D", accentHover: "#B3C4AB", accentActive: "#95A890", onAccent: "#000000",
      warning: "#C5A66B", error: "#D0837C", success: "#8FAF88",
    },
  },
  {
    id: "contrast-dark",
    name: "High Contrast Dark",
    mode: "dark",
    description: "White on black with strong outlines, for the clearest reading.",
    palette: {
      bg: "#000000", sidebar: "#000000", surface: "#0D0D0D", surfaceHover: "#1F1F1F",
      border: "#8A8A8A", borderStrong: "#BDBDBD",
      text: "#FFFFFF", textSecondary: "#E0E0E0", textMuted: "#BDBDBD",
      accent: "#FFD24D", accentHover: "#FFDE75", accentActive: "#F0C030", onAccent: "#000000",
      warning: "#FFB84D", error: "#FF8A8A", success: "#7CF08A",
    },
  },
  {
    id: "deep-forest",
    name: "Deep Forest",
    mode: "dark",
    description: "Near-black forest green with muted moss accents.",
    palette: {
      bg: "#0D1310", sidebar: "#101914", surface: "#15201A", surfaceHover: "#1C2A21",
      border: "#22362A", borderStrong: "#2E4838",
      text: "#E2EBE4", textSecondary: "#9CB0A2", textMuted: "#6E8676",
      accent: "#A3B56E", accentHover: "#B3C47F", accentActive: "#93A55F", onAccent: "#0D1310",
      warning: "#D0AC62", error: "#D88A7A", success: "#7DBA8A",
    },
  },
  {
    id: "crt-amber",
    name: "CRT Amber",
    mode: "dark",
    description: "Retro phosphor glow: warm amber on brown-black.",
    palette: {
      bg: "#120D07", sidebar: "#160F08", surface: "#1C140B", surfaceHover: "#271C10",
      border: "#3A2A15", borderStrong: "#53391A",
      text: "#F6CB82", textSecondary: "#C99D58", textMuted: "#957444",
      accent: "#FFB000", accentHover: "#FFC23D", accentActive: "#E09B00", onAccent: "#120D07",
      warning: "#FFD978", error: "#FF7A57", success: "#BCD873",
    },
  },
  {
    id: "oxblood",
    name: "Oxblood",
    mode: "dark",
    description: "Deep burgundy-black with muted wine-red accents.",
    palette: {
      bg: "#170D0F", sidebar: "#1C1113", surface: "#241619", surfaceHover: "#2D1C20",
      border: "#3B2529", borderStrong: "#4C3136",
      text: "#EDE5E3", textSecondary: "#B5A8A5", textMuted: "#877B7B",
      accent: "#CC7083", accentHover: "#D88496", accentActive: "#BE6276", onAccent: "#170D0F",
      warning: "#D5AB68", error: "#EC8A6E", success: "#93B78D",
    },
  },
  // ── Light ─────────────────────────────────────────────────────────────
  {
    id: "sage-light",
    name: "Sage Light",
    mode: "light",
    description: "The NOVA greens on a soft, bright background.",
    palette: {
      bg: "#F4F6F2", sidebar: "#EBEFE8", surface: "#FBFCFA", surfaceHover: "#E6EBE3",
      border: "#D5DCD1", borderStrong: "#C1CABD",
      text: "#1E2420", textSecondary: "#4F5A52", textMuted: "#68736B",
      accent: "#4A6A42", accentHover: "#3F5C38", accentActive: "#354E2F", onAccent: "#FFFFFF",
      warning: "#7E5A10", error: "#A4443B", success: "#3B6B35",
    },
  },
  {
    id: "daylight",
    name: "Daylight",
    mode: "light",
    description: "Clean white and grey with a teal accent.",
    palette: {
      bg: "#FAFAF9", sidebar: "#F2F2F0", surface: "#FFFFFF", surfaceHover: "#EDEDEA",
      border: "#E1E1DD", borderStrong: "#CDCDC8",
      text: "#1C1D1C", textSecondary: "#565A57", textMuted: "#6E726F",
      accent: "#2B6A5A", accentHover: "#235A4C", accentActive: "#1D4C40", onAccent: "#FFFFFF",
      warning: "#855D00", error: "#B3261E", success: "#2E7032",
    },
  },
  {
    id: "paper",
    name: "Paper",
    mode: "light",
    description: "Warm cream, like reading a printed page.",
    palette: {
      bg: "#F6F1E7", sidebar: "#EFE8DA", surface: "#FBF8F1", surfaceHover: "#EBE3D2",
      border: "#DDD3C0", borderStrong: "#CABFA8",
      text: "#2B2620", textSecondary: "#5E5547", textMuted: "#72675A",
      accent: "#934F22", accentHover: "#80441D", accentActive: "#6E3A18", onAccent: "#FFFFFF",
      warning: "#7D5200", error: "#A3302A", success: "#46722A",
    },
  },
  {
    id: "sky",
    name: "Sky",
    mode: "light",
    description: "Cool blue-grey with a bright blue accent.",
    palette: {
      bg: "#F3F6FB", sidebar: "#E9EEF6", surface: "#FFFFFF", surfaceHover: "#E2E9F3",
      border: "#D3DCEA", borderStrong: "#BCC8DB",
      text: "#172033", textSecondary: "#4A5670", textMuted: "#606C84",
      accent: "#2F5FD0", accentHover: "#2650B5", accentActive: "#1F4299", onAccent: "#FFFFFF",
      warning: "#825800", error: "#B42F3A", success: "#23744A",
    },
  },
  {
    id: "rose",
    name: "Rose",
    mode: "light",
    description: "Soft pink with a deep rose accent.",
    palette: {
      bg: "#FBF4F5", sidebar: "#F5EAEC", surface: "#FFFAFB", surfaceHover: "#F1E1E4",
      border: "#E7D3D7", borderStrong: "#D7BCC2",
      text: "#2D1F23", textSecondary: "#634E54", textMuted: "#78636A",
      accent: "#A8365D", accentHover: "#922E51", accentActive: "#7D2645", onAccent: "#FFFFFF",
      warning: "#835300", error: "#AD2A2A", success: "#2E7343",
    },
  },
  {
    id: "contrast-light",
    name: "High Contrast Light",
    mode: "light",
    description: "Black on white with strong outlines, for the clearest reading.",
    palette: {
      bg: "#FFFFFF", sidebar: "#FFFFFF", surface: "#FFFFFF", surfaceHover: "#EBEBEB",
      border: "#595959", borderStrong: "#1A1A1A",
      text: "#000000", textSecondary: "#1F1F1F", textMuted: "#404040",
      accent: "#0039A6", accentHover: "#002B80", accentActive: "#001F5C", onAccent: "#FFFFFF",
      warning: "#6B4500", error: "#A00000", success: "#0B5D1E",
    },
  },
  {
    id: "terracotta",
    name: "Terracotta",
    mode: "light",
    description: "Warm ivory with clay red and burnt orange.",
    palette: {
      bg: "#F7F1E8", sidebar: "#F0E6D8", surface: "#FCF8F2", surfaceHover: "#EEE2D1",
      border: "#E2D3BF", borderStrong: "#CFBCA4",
      text: "#2A1E17", textSecondary: "#5C4537", textMuted: "#7A6151",
      accent: "#AD3F1C", accentHover: "#963618", accentActive: "#7E2D14", onAccent: "#FFFFFF",
      warning: "#875200", error: "#A3262A", success: "#4A6A28",
    },
  },
  {
    id: "swiss",
    name: "Swiss",
    mode: "light",
    description: "Stark white and charcoal with a signal-red accent.",
    palette: {
      bg: "#FFFFFF", sidebar: "#F5F5F5", surface: "#FFFFFF", surfaceHover: "#EDEDED",
      border: "#D9D9D9", borderStrong: "#8C8C8C",
      text: "#141414", textSecondary: "#474747", textMuted: "#6B6B6B",
      accent: "#D0101F", accentHover: "#B00D1A", accentActive: "#900A15", onAccent: "#FFFFFF",
      warning: "#875A00", error: "#9E1B1B", success: "#1D6B35",
    },
  },
  {
    id: "lavender",
    name: "Lavender",
    mode: "light",
    description: "Soft lavender with cool grey text and muted violet.",
    palette: {
      bg: "#F5F3FA", sidebar: "#EDE9F5", surface: "#FBFAFD", surfaceHover: "#E7E2F1",
      border: "#DAD4E8", borderStrong: "#C4BCD8",
      text: "#22212B", textSecondary: "#4E4E5C", textMuted: "#696977",
      accent: "#6A4E9E", accentHover: "#5B428C", accentActive: "#4C3777", onAccent: "#FFFFFF",
      warning: "#7C5700", error: "#A3324A", success: "#2E6B49",
    },
  },
];

const THEMES_BY_ID = new Map(THEMES.map((theme) => [theme.id, theme]));

/** Look up a theme; unknown ids fall back to the default theme. */
export function getTheme(id: string | null | undefined): Theme {
  return (id && THEMES_BY_ID.get(id)) || THEMES_BY_ID.get(DEFAULT_THEME_ID)!;
}

export function isThemeId(id: unknown): id is string {
  return typeof id === "string" && THEMES_BY_ID.has(id);
}

export function themesByMode(mode: ThemeMode): Theme[] {
  return THEMES.filter((theme) => theme.mode === mode);
}

// ── Colour maths ─────────────────────────────────────────────────────────

function parseHex(hex: string): [number, number, number] {
  const value = hex.replace("#", "");
  const full = value.length === 3 ? value.split("").map((c) => c + c).join("") : value;
  return [0, 2, 4].map((i) => parseInt(full.slice(i, i + 2), 16)) as [number, number, number];
}

export function hexToRgba(hex: string, alpha: number): string {
  const [r, g, b] = parseHex(hex);
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

function relativeLuminance(hex: string): number {
  const [r, g, b] = parseHex(hex).map((channel) => {
    const c = channel / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG contrast ratio between two hex colours (1 to 21). */
export function contrastRatio(a: string, b: string): number {
  const la = relativeLuminance(a);
  const lb = relativeLuminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

// ── CSS variables ────────────────────────────────────────────────────────

export type ThemeVars = Record<string, string>;

/** Every CSS variable a theme sets, ready for `style.setProperty`. */
export function themeCssVars(theme: Theme): ThemeVars {
  const p = theme.palette;
  const light = theme.mode === "light";
  return {
    "--color-bg": p.bg,
    "--color-sidebar": p.sidebar,
    "--color-surface": p.surface,
    "--color-surface-hover": p.surfaceHover,
    "--color-border": p.border,
    "--color-border-strong": p.borderStrong,
    "--color-text": p.text,
    "--color-text-secondary": p.textSecondary,
    "--color-text-muted": p.textMuted,
    "--color-accent": p.accent,
    "--color-accent-hover": p.accentHover,
    "--color-accent-active": p.accentActive,
    "--color-on-accent": p.onAccent,
    "--color-accent-soft": hexToRgba(p.accent, 0.12),
    "--color-accent-border": hexToRgba(p.accent, light ? 0.35 : 0.25),
    "--color-warning": p.warning,
    "--color-warning-soft": hexToRgba(p.warning, light ? 0.12 : 0.14),
    "--color-warning-border": hexToRgba(p.warning, light ? 0.35 : 0.25),
    "--color-error": p.error,
    "--color-error-soft": hexToRgba(p.error, light ? 0.1 : 0.14),
    "--color-error-border": hexToRgba(p.error, light ? 0.35 : 0.25),
    "--color-success": p.success,
    "--color-success-soft": hexToRgba(p.success, light ? 0.12 : 0.14),
    "--color-success-border": hexToRgba(p.success, light ? 0.35 : 0.25),
    "--shadow-sm": light ? "0 1px 2px rgba(0, 0, 0, 0.08)" : "0 1px 2px rgba(0, 0, 0, 0.35)",
    "--shadow-md": light ? "0 4px 12px rgba(0, 0, 0, 0.12)" : "0 4px 12px rgba(0, 0, 0, 0.4)",
  };
}

/** The minimal surface of `document.documentElement` that themes touch. */
export interface ThemeTarget {
  style: { setProperty(name: string, value: string): void; colorScheme?: string };
  dataset: Record<string, string | undefined>;
}

export function applyTheme(theme: Theme, target: ThemeTarget): void {
  for (const [name, value] of Object.entries(themeCssVars(theme))) {
    target.style.setProperty(name, value);
  }
  // Native controls (scrollbars, date pickers, selects) follow this.
  target.style.colorScheme = theme.mode;
  target.dataset.theme = theme.id;
  target.dataset.themeMode = theme.mode;
}

// ── Preference ───────────────────────────────────────────────────────────

/** The theme to show for a preference, given whether the computer is in dark mode. */
export function resolveTheme(preference: ThemePreference, systemDark: boolean): Theme {
  if (preference.kind === "system") {
    return getTheme(systemDark ? preference.darkThemeId : preference.lightThemeId);
  }
  return getTheme(preference.themeId);
}

interface KeyValueStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export const PREFERENCE_KEY = "nova.theme";
export const PAINT_CACHE_KEY = "nova.theme.paint";

function defaultStore(): KeyValueStore | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

/** Reads the saved preference; anything missing or broken becomes the default. */
export function loadThemePreference(store: KeyValueStore | null = defaultStore()): ThemePreference {
  try {
    const raw = store?.getItem(PREFERENCE_KEY);
    if (!raw) return DEFAULT_PREFERENCE;
    const value = JSON.parse(raw) as Partial<Record<string, unknown>>;
    if (value.kind === "system") {
      return {
        kind: "system",
        lightThemeId: isThemeId(value.lightThemeId) && getTheme(value.lightThemeId).mode === "light"
          ? value.lightThemeId
          : DEFAULT_LIGHT_THEME_ID,
        darkThemeId: isThemeId(value.darkThemeId) && getTheme(value.darkThemeId).mode === "dark"
          ? value.darkThemeId
          : DEFAULT_DARK_THEME_ID,
      };
    }
    if (value.kind === "fixed" && isThemeId(value.themeId)) {
      return { kind: "fixed", themeId: value.themeId };
    }
  } catch {
    // Fall through to the default.
  }
  return DEFAULT_PREFERENCE;
}

/** What `public/theme-boot.js` reads before first paint. */
export interface PaintEntry {
  id: string;
  scheme: ThemeMode;
  vars: ThemeVars;
}

export type PaintCache =
  | { kind: "fixed"; systemDark: boolean; fixed: PaintEntry }
  | { kind: "system"; systemDark: boolean; light: PaintEntry; dark: PaintEntry };

function paintEntry(theme: Theme): PaintEntry {
  return { id: theme.id, scheme: theme.mode, vars: themeCssVars(theme) };
}

export function buildPaintCache(preference: ThemePreference, systemDark: boolean): PaintCache {
  if (preference.kind === "system") {
    return {
      kind: "system",
      systemDark,
      light: paintEntry(getTheme(preference.lightThemeId)),
      dark: paintEntry(getTheme(preference.darkThemeId)),
    };
  }
  return { kind: "fixed", systemDark, fixed: paintEntry(getTheme(preference.themeId)) };
}

/** The computer's dark/light mode as last seen by the app, if it was recorded. */
export function lastKnownSystemDark(store: KeyValueStore | null = defaultStore()): boolean | null {
  try {
    const cache = JSON.parse(store?.getItem(PAINT_CACHE_KEY) ?? "null") as { systemDark?: unknown } | null;
    return typeof cache?.systemDark === "boolean" ? cache.systemDark : null;
  } catch {
    return null;
  }
}

export function saveThemePreference(
  preference: ThemePreference,
  systemDark: boolean,
  store: KeyValueStore | null = defaultStore(),
): void {
  try {
    store?.setItem(PREFERENCE_KEY, JSON.stringify(preference));
    store?.setItem(PAINT_CACHE_KEY, JSON.stringify(buildPaintCache(preference, systemDark)));
  } catch {
    // Storage full or blocked: the theme still applies for this session.
  }
}

// ── Changing the preference (used by Settings → Appearance) ──────────────

/**
 * Turns "Match system" on or off. Turning it on keeps the theme on screen as
 * the light or dark choice it belongs to; turning it off keeps whatever theme
 * is showing now, so the screen does not change under the user.
 */
export function setMatchSystem(
  preference: ThemePreference,
  enabled: boolean,
  systemDark: boolean,
): ThemePreference {
  const showing = resolveTheme(preference, systemDark);
  if (!enabled) return { kind: "fixed", themeId: showing.id };
  if (preference.kind === "system") return preference;
  return {
    kind: "system",
    lightThemeId: showing.mode === "light" ? showing.id : DEFAULT_LIGHT_THEME_ID,
    darkThemeId: showing.mode === "dark" ? showing.id : DEFAULT_DARK_THEME_ID,
  };
}

/**
 * Picks a theme. With "Match system" on, a light theme becomes the light
 * choice and a dark theme the dark choice; otherwise it becomes the theme.
 */
export function chooseTheme(preference: ThemePreference, themeId: string): ThemePreference {
  if (!isThemeId(themeId)) return preference;
  if (preference.kind === "system") {
    return getTheme(themeId).mode === "light"
      ? { ...preference, lightThemeId: themeId }
      : { ...preference, darkThemeId: themeId };
  }
  return { kind: "fixed", themeId };
}
