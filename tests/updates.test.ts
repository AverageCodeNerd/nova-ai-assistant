import assert from "node:assert/strict";
import test from "node:test";
import {
  CHECK_INTERVAL_MS,
  dismissVersion,
  canSelfInstall,
  installNote,
  isDismissed,
  lastUpdateCheck,
  progressText,
  recordUpdateCheck,
  setUpdateChecksEnabled,
  shouldCheck,
  updateChecksEnabled,
  updateErrorMessage,
} from "../src/services/updates.ts";

function memoryStore() {
  const map = new Map<string, string>();
  return { getItem: (k: string) => map.get(k) ?? null, setItem: (k: string, v: string) => void map.set(k, v) };
}

test("automatic update checks are on by default and can be turned off", () => {
  const store = memoryStore();
  assert.equal(updateChecksEnabled(store), true);
  setUpdateChecksEnabled(false, store);
  assert.equal(updateChecksEnabled(store), false);
  setUpdateChecksEnabled(true, store);
  assert.equal(updateChecksEnabled(store), true);
  assert.equal(updateChecksEnabled(null), true);
});

test("automatic checks run at most once a day", () => {
  const now = 10 * CHECK_INTERVAL_MS;
  assert.equal(shouldCheck(null, now, true), true);
  assert.equal(shouldCheck(now - 1000, now, true), false);
  assert.equal(shouldCheck(now - CHECK_INTERVAL_MS, now, true), true);
  assert.equal(shouldCheck(now + 5000, now, true), true, "a clock moved backwards still checks");
  assert.equal(shouldCheck(null, now, false), false);

  const store = memoryStore();
  assert.equal(lastUpdateCheck(store), null);
  recordUpdateCheck(now, store);
  assert.equal(lastUpdateCheck(store), now);
});

test("Later hides only the dismissed version", () => {
  const store = memoryStore();
  assert.equal(isDismissed("0.2.0", store), false);
  dismissVersion("0.2.0", store);
  assert.equal(isDismissed("0.2.0", store), true);
  assert.equal(isDismissed("0.2.1", store), false);
});

test("install notes explain what happens per install type", () => {
  assert.match(installNote("windows"), /close/);
  assert.match(installNote("appimage"), /AppImage/);
  assert.match(installNote("deb"), /password/);
  assert.match(installNote("rpm"), /password/);
  assert.match(installNote("arch"), /pacman/);
  assert.match(installNote("other"), /source/);
});

test("progress and errors are readable", () => {
  assert.equal(progressText(null), "Preparing…");
  assert.equal(progressText({ event: "downloading", downloaded: 50, total: 200 }), "Downloading… 25%");
  assert.equal(progressText({ event: "downloading", downloaded: 3_145_728, total: null }), "Downloading… 3.0 MB");
  assert.equal(progressText({ event: "downloading", downloaded: 300, total: 200 }), "Downloading… 100%");
  assert.equal(progressText({ event: "installing" }), "Installing…");
  assert.match(updateErrorMessage("install failed: PackageInstallFailed"), /NOVA is unchanged/);
  assert.equal(updateErrorMessage("download failed: timeout"), "download failed: timeout");
  assert.equal(updateErrorMessage(undefined), "The update failed.");
});

test("Arch packages and source builds are updated by hand", () => {
  for (const kind of ["windows", "appimage", "deb", "rpm"] as const) assert.equal(canSelfInstall(kind), true);
  assert.equal(canSelfInstall("arch"), false);
  assert.equal(canSelfInstall("other"), false);
});
