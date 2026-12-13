import React, { createContext, useCallback, useContext, useEffect, useRef, useState } from "react";
import { isDesktopRuntime } from "@/services/novaTransport";
import {
  checkForUpdate,
  currentAppVersion,
  dismissVersion,
  installUpdate,
  isDismissed,
  lastUpdateCheck,
  recordUpdateCheck,
  setUpdateChecksEnabled,
  shouldCheck,
  updateChecksEnabled,
  updateErrorMessage,
  type UpdateInfo,
  type UpdateProgress,
} from "@/services/updates";
import { usePrivacy } from "@/state/PrivacyContext";

type Status = "idle" | "checking" | "up_to_date" | "available" | "installing" | "error";

interface UpdateContextValue {
  /** False in the browser dashboard: updates belong to the desktop app. */
  supported: boolean;
  enabled: boolean;
  setEnabled: (enabled: boolean) => void;
  status: Status;
  update: UpdateInfo | null;
  progress: UpdateProgress | null;
  error: string | null;
  currentVersion: string | null;
  /** Show the banner (an update exists and was not dismissed). */
  bannerVisible: boolean;
  check: () => Promise<void>;
  install: () => Promise<void>;
  dismiss: () => void;
}

const UpdateContext = createContext<UpdateContextValue | null>(null);

// Re-evaluate every hour whether the daily automatic check is due.
const POLL_MS = 60 * 60 * 1000;

export function UpdateProvider({ children }: { children: React.ReactNode }) {
  const supported = isDesktopRuntime();
  const { status: privacy } = usePrivacy();
  const [enabled, setEnabledState] = useState(() => updateChecksEnabled());
  const [status, setStatus] = useState<Status>("idle");
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [progress, setProgress] = useState<UpdateProgress | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [currentVersion, setCurrentVersion] = useState<string | null>(null);
  const [dismissed, setDismissed] = useState(false);
  const busy = useRef(false);

  useEffect(() => {
    if (supported) void currentAppVersion().then(setCurrentVersion);
  }, [supported]);

  const check = useCallback(async () => {
    if (!supported || busy.current) return;
    busy.current = true;
    setStatus("checking");
    setError(null);
    try {
      const found = await checkForUpdate();
      recordUpdateCheck(Date.now());
      setUpdate(found);
      setDismissed(found ? isDismissed(found.version) : false);
      setStatus(found ? "available" : "up_to_date");
    } catch (caught) {
      setError(updateErrorMessage(caught));
      setStatus("error");
    } finally {
      busy.current = false;
    }
  }, [supported]);

  // Automatic checks: only after the first-run privacy screen is done, only
  // when allowed, at start-up and then at most once a day.
  const setupDone = Boolean(privacy?.setup_complete);
  useEffect(() => {
    if (!supported || !enabled || !setupDone) return;
    const maybeCheck = () => {
      if (shouldCheck(lastUpdateCheck(), Date.now(), true)) void check();
    };
    // Always look once per launch, then daily while NOVA stays open.
    void check();
    const timer = setInterval(maybeCheck, POLL_MS);
    return () => clearInterval(timer);
  }, [supported, enabled, setupDone, check]);

  const install = useCallback(async () => {
    if (!supported || busy.current) return;
    busy.current = true;
    setStatus("installing");
    setProgress(null);
    setError(null);
    try {
      await installUpdate(setProgress);
      // Reaching here means NOVA did not restart.
      setStatus("available");
    } catch (caught) {
      setError(updateErrorMessage(caught));
      setStatus("available");
    } finally {
      busy.current = false;
    }
  }, [supported]);

  const dismiss = useCallback(() => {
    if (update) dismissVersion(update.version);
    setDismissed(true);
  }, [update]);

  const setEnabled = useCallback((next: boolean) => {
    setUpdateChecksEnabled(next);
    setEnabledState(next);
  }, []);

  const bannerVisible =
    supported && !!update && (status === "available" || status === "installing") && (!dismissed || status === "installing");

  return (
    <UpdateContext.Provider
      value={{
        supported,
        enabled,
        setEnabled,
        status,
        update,
        progress,
        error,
        currentVersion,
        bannerVisible,
        check,
        install,
        dismiss,
      }}
    >
      {children}
    </UpdateContext.Provider>
  );
}

export function useUpdates(): UpdateContextValue {
  const value = useContext(UpdateContext);
  if (!value) throw new Error("useUpdates must be used inside UpdateProvider");
  return value;
}
