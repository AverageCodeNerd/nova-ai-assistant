/**
 * In-app updates (desktop only). The Rust side (`src-tauri/src/updates.rs`)
 * checks GitHub Releases for a signed `latest.json`, downloads, verifies,
 * installs, and restarts. This module holds the UI rules and the calls.
 */

export type InstallKind = "windows" | "appimage" | "deb" | "rpm" | "arch" | "other";

/** The website's download picker, for copies that are updated by hand. */
export const DOWNLOAD_URL = "https://averagecodenerd.github.io/nova-ai-assistant/#download";

export interface UpdateInfo {
  version: string;
  current_version: string;
  notes: string | null;
  date: string | null;
  install_kind: InstallKind;
}

export type UpdateProgress =
  | { event: "downloading"; downloaded: number; total: number | null }
  | { event: "installing" }
  | { event: "restarting" };

interface KeyValueStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

const ENABLED_KEY = "nova.updates.autoCheck";
const LAST_CHECK_KEY = "nova.updates.lastCheck";
const DISMISSED_KEY = "nova.updates.dismissed";

/** Automatic checks happen at start-up and then at most once a day. */
export const CHECK_INTERVAL_MS = 24 * 60 * 60 * 1000;

function defaultStore(): KeyValueStore | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

/** On unless the user turned automatic checks off. */
export function updateChecksEnabled(store: KeyValueStore | null = defaultStore()): boolean {
  return store?.getItem(ENABLED_KEY) !== "false";
}

export function setUpdateChecksEnabled(enabled: boolean, store: KeyValueStore | null = defaultStore()): void {
  store?.setItem(ENABLED_KEY, enabled ? "true" : "false");
}

export function lastUpdateCheck(store: KeyValueStore | null = defaultStore()): number | null {
  const value = Number(store?.getItem(LAST_CHECK_KEY));
  return Number.isFinite(value) && value > 0 ? value : null;
}

export function recordUpdateCheck(now: number, store: KeyValueStore | null = defaultStore()): void {
  store?.setItem(LAST_CHECK_KEY, String(now));
}

/** Whether an automatic (not user-requested) check should run now. */
export function shouldCheck(lastCheck: number | null, now: number, enabled: boolean): boolean {
  if (!enabled) return false;
  if (lastCheck === null || lastCheck > now) return true;
  return now - lastCheck >= CHECK_INTERVAL_MS;
}

/** "Later" hides the banner for that version only; a newer one shows again. */
export function isDismissed(version: string, store: KeyValueStore | null = defaultStore()): boolean {
  return store?.getItem(DISMISSED_KEY) === version;
}

export function dismissVersion(version: string, store: KeyValueStore | null = defaultStore()): void {
  store?.setItem(DISMISSED_KEY, version);
}

/** What will happen when the user clicks "Install", per install type. */
export function installNote(kind: InstallKind): string {
  switch (kind) {
    case "windows":
      return "NOVA will close, install the update, and open again.";
    case "appimage":
      return "NOVA will replace its AppImage and restart.";
    case "deb":
    case "rpm":
      return "Your system will ask for your password to install the package, then NOVA restarts.";
    case "arch":
      return "This copy was installed with pacman: download the new Arch package and install it with pacman -U.";
    default:
      return "This copy was built from source: pull the latest code and run scripts/install-linux-user.sh again, or download an installer.";
  }
}

/** Arch packages and source builds are updated by hand, not by NOVA itself. */
export function canSelfInstall(kind: InstallKind): boolean {
  return kind !== "arch" && kind !== "other";
}

const mb = (bytes: number) => `${(bytes / 1_048_576).toFixed(1)} MB`;

export function progressText(progress: UpdateProgress | null): string {
  if (!progress) return "Preparing…";
  switch (progress.event) {
    case "downloading":
      return progress.total && progress.total > 0
        ? `Downloading… ${Math.min(100, Math.floor((progress.downloaded / progress.total) * 100))}%`
        : `Downloading… ${mb(progress.downloaded)}`;
    case "installing":
      return "Installing…";
    case "restarting":
      return "Restarting…";
  }
}

/** Readable text for an update failure from the Rust commands. */
export function updateErrorMessage(error: unknown): string {
  const text =
    typeof error === "string" ? error : error instanceof Error ? error.message : "";
  if (!text) return "The update failed.";
  if (/PackageInstallFailed|dismissed|cancel|Not authorized|authentication/i.test(text)) {
    return "The update was not installed (the password prompt was cancelled or refused). NOVA is unchanged.";
  }
  return text;
}

export async function checkForUpdate(): Promise<UpdateInfo | null> {
  const { invoke } = await import("@tauri-apps/api/core");
  return (await invoke<UpdateInfo | null>("nova_update_check")) ?? null;
}

/** Resolves only if the install fails; on success NOVA restarts. */
export async function installUpdate(onProgress: (progress: UpdateProgress) => void): Promise<void> {
  const { Channel, invoke } = await import("@tauri-apps/api/core");
  const channel = new Channel<UpdateProgress>();
  channel.onmessage = onProgress;
  await invoke("nova_update_install", { channel });
}

export async function currentAppVersion(): Promise<string | null> {
  try {
    const { getVersion } = await import("@tauri-apps/api/app");
    return await getVersion();
  } catch {
    return null;
  }
}
