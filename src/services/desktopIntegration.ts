export type FolderPickerResult =
  | { status: "selected"; path: string }
  | { status: "cancelled" }
  | { status: "failed"; kind: string; message: string };

export type ClipboardCopyResult =
  | { ok: true; method: "browser" | "desktop" | "legacy" }
  | { ok: false; reason: string; message: string };

interface DesktopOutcome {
  status?: unknown;
  kind?: unknown;
  message?: unknown;
  path?: unknown;
}

export class DesktopIntegrationError extends Error {
  readonly kind: string;

  constructor(kind: string, message: string) {
    super(message);
    this.name = "DesktopIntegrationError";
    this.kind = kind;
  }
}

function asDesktopOutcome(value: unknown): DesktopOutcome | null {
  return typeof value === "object" && value !== null ? (value as DesktopOutcome) : null;
}

export function normalizeFolderPickerResult(value: unknown): FolderPickerResult {
  const outcome = asDesktopOutcome(value);
  if (!outcome) {
    return {
      status: "failed",
      kind: "invalid_result",
      message: "The native folder picker returned an unreadable result.",
    };
  }
  if (outcome.status === "selected") {
    if (typeof outcome.path === "string" && outcome.path.length > 0) {
      return { status: "selected", path: outcome.path };
    }
    return {
      status: "failed",
      kind: "invalid_result",
      message: "The native folder picker returned an empty path.",
    };
  }
  if (outcome.status === "cancelled") {
    return { status: "cancelled" };
  }
  if (outcome.status === "failed") {
    return {
      status: "failed",
      kind: typeof outcome.kind === "string" ? outcome.kind : "unknown_failure",
      message:
        typeof outcome.message === "string" && outcome.message.length > 0
          ? outcome.message
          : "The native folder picker failed.",
    };
  }
  return {
    status: "failed",
    kind: "invalid_result",
    message: "The native folder picker returned an unknown status.",
  };
}

async function invokeNativeFolderPicker(): Promise<FolderPickerResult> {
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return normalizeFolderPickerResult(await invoke<unknown>("pick_memory_directory"));
  } catch (error) {
    return {
      status: "failed",
      kind: "invoke_failed",
      message:
        error instanceof Error && error.message.length > 0
          ? error.message
          : "The native folder picker could not be started.",
    };
  }
}

/** Keep the existing string-or-null API while exposing real picker failures. */
export async function pickMemoryDirectoryPath(): Promise<string | null> {
  const result = await invokeNativeFolderPicker();
  if (result.status === "selected") return result.path;
  if (result.status === "cancelled") return null;
  throw new DesktopIntegrationError(result.kind, result.message);
}

interface ClipboardStrategies {
  browser?: (text: string) => Promise<void>;
  desktop?: (text: string) => Promise<DesktopOutcome>;
  legacy?: (text: string) => boolean;
}

/** Ordered fallback chain; injected strategies keep this deterministic in tests. */
export async function copyTextWithFallback(
  text: string,
  strategies: ClipboardStrategies,
): Promise<ClipboardCopyResult> {
  let lastReason = "unavailable";
  let primaryReason: string | null = null;
  const unavailable = (): ClipboardCopyResult => ({
    ok: false,
    reason: primaryReason ?? lastReason,
    message: "Clipboard unavailable. Select the displayed text and copy it manually.",
  });

  if (strategies.browser) {
    try {
      await strategies.browser(text);
      return { ok: true, method: "browser" };
    } catch {
      lastReason = "browser_unavailable";
      // WebKitGTK custom origins can reject navigator.clipboard; continue.
    }
  }

  if (strategies.desktop) {
    try {
      const outcome = await strategies.desktop(text);
      if (outcome.status === "copied") return { ok: true, method: "desktop" };
      lastReason = typeof outcome.kind === "string" ? outcome.kind : "desktop_failed";
      if (primaryReason === null) primaryReason = lastReason;
    } catch {
      lastReason = "desktop_invoke_failed";
      // Fall through to the DOM fallback.
    }
  }

  if (strategies.legacy) {
    try {
      if (strategies.legacy(text)) return { ok: true, method: "legacy" };
      lastReason = "legacy_failed";
    } catch {
      lastReason = "legacy_failed";
      // Fall through to the manual-copy instruction.
    }
  }

  return unavailable();
}

function legacyCopy(text: string): boolean {
  if (typeof document === "undefined" || typeof document.execCommand !== "function") {
    return false;
  }
  const area = document.createElement("textarea");
  area.value = text;
  area.setAttribute("readonly", "");
  area.style.position = "fixed";
  area.style.opacity = "0";
  document.body.append(area);
  try {
    area.select();
    return document.execCommand("copy");
  } finally {
    area.remove();
  }
}

/** Browser clipboard, native Tauri command, then DOM fallback, then manual copy. */
export async function copyTextToClipboard(text: string): Promise<ClipboardCopyResult> {
  const { isDesktopRuntime } = await import("./novaTransport");
  return copyTextWithFallback(text, {
    browser: async (value) => {
      const clipboard = globalThis.navigator?.clipboard;
      if (!clipboard) throw new Error("clipboard unavailable");
      await clipboard.writeText(value);
    },
    desktop: isDesktopRuntime()
      ? async (value) => {
          const { invoke } = await import("@tauri-apps/api/core");
          return (await invoke<unknown>("copy_text_to_clipboard", { text: value })) ?? {};
        }
      : undefined,
    legacy: legacyCopy,
  });
}
