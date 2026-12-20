/**
 * The app icon chosen in Settings → Appearance.
 *
 * The choice is kept in localStorage, like the colour theme. It changes the
 * logo inside NOVA and the browser tab icon here; in the desktop app the
 * `nova_set_app_icon` command also changes the window and launcher icon
 * (see src-tauri/src/app_icon.rs for what each system allows).
 */

export type AppIconId = "spark" | "glow" | "split" | "badge" | "classic";

export interface AppIcon {
  id: AppIconId;
  name: string;
  description: string;
  /** Image used inside the app, served from public/. */
  src: string;
}

export const DEFAULT_APP_ICON: AppIconId = "spark";

export const APP_ICONS: readonly AppIcon[] = [
  { id: "spark", name: "Spark", description: "The default: a star where the N's corner would be.", src: "/app-icons/spark.svg" },
  { id: "glow", name: "Glow", description: "A tall N with a soft green glow.", src: "/app-icons/glow.svg" },
  { id: "split", name: "Split", description: "Rounded N with a spark in the middle.", src: "/app-icons/split.svg" },
  { id: "badge", name: "Badge", description: "Green tile, clearest at small sizes.", src: "/app-icons/badge.svg" },
  { id: "classic", name: "Classic", description: "The icon NOVA used before 0.2.1.", src: "/nova-logo.png" },
];

export const APP_ICON_KEY = "nova.appIcon";

function storage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

export function isAppIconId(value: unknown): value is AppIconId {
  return typeof value === "string" && APP_ICONS.some((icon) => icon.id === value);
}

export function appIconById(id: AppIconId): AppIcon {
  return APP_ICONS.find((icon) => icon.id === id) ?? APP_ICONS[0];
}

export function loadAppIcon(): AppIconId {
  const saved = storage()?.getItem(APP_ICON_KEY);
  return isAppIconId(saved) ? saved : DEFAULT_APP_ICON;
}

const listeners = new Set<() => void>();
let current: AppIconId = loadAppIcon();

export function currentAppIcon(): AppIconId {
  return current;
}

export function subscribeAppIcon(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Save and apply a new icon. Unknown ids are ignored. */
export function chooseAppIcon(id: AppIconId): void {
  if (!isAppIconId(id)) return;
  current = id;
  try {
    if (id === DEFAULT_APP_ICON) storage()?.removeItem(APP_ICON_KEY);
    else storage()?.setItem(APP_ICON_KEY, id);
  } catch {
    // Not saved, but still shown for this run.
  }
  listeners.forEach((listener) => listener());
  void applyAppIcon(id);
}

/**
 * Show the icon outside the page: the browser tab icon, and in the desktop
 * app the window and launcher icon. Called once at start-up and on change.
 */
export async function applyAppIcon(id: AppIconId = current): Promise<void> {
  if (typeof document !== "undefined") {
    const link = document.querySelector<HTMLLinkElement>('link[rel="icon"]');
    if (link) {
      const icon = appIconById(id);
      link.type = icon.src.endsWith(".svg") ? "image/svg+xml" : "image/png";
      link.href = id === "classic" ? "/nova-favicon-classic.png" : icon.src;
    }
  }
  if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) return;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("nova_set_app_icon", { icon: id });
  } catch (error) {
    console.warn("Could not change the window icon", error);
  }
}
