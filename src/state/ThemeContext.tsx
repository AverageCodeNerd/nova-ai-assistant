import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from "react";
import { isDesktopRuntime } from "@/services/novaTransport";
import {
  applyTheme,
  lastKnownSystemDark,
  loadThemePreference,
  resolveTheme,
  saveThemePreference,
  type Theme,
  type ThemePreference,
} from "@/services/themes";

interface ThemeContextValue {
  preference: ThemePreference;
  setPreference: (preference: ThemePreference) => void;
  /** The theme on screen right now. */
  theme: Theme;
  /** Whether the computer is currently set to dark mode. */
  systemDark: boolean;
}

const ThemeContext = createContext<ThemeContextValue | null>(null);

const DARK_QUERY = "(prefers-color-scheme: dark)";

function initialSystemDark(): boolean {
  // The desktop app learns the window theme a moment after start-up; until
  // then use the last known mode, as public/theme-boot.js does.
  if (isDesktopRuntime()) {
    const last = lastKnownSystemDark();
    if (last !== null) return last;
  }
  if (typeof window === "undefined" || !window.matchMedia) return true;
  return window.matchMedia(DARK_QUERY).matches;
}

/**
 * Follows the computer's light/dark setting live. The browser reports it
 * through `prefers-color-scheme`; in the desktop app the Tauri window theme is
 * the more reliable source (some Linux webviews do not update the media
 * query), so both are listened to and the latest report wins.
 */
function useSystemDark(): boolean {
  const [dark, setDark] = useState(initialSystemDark);

  useEffect(() => {
    if (typeof window === "undefined" || !window.matchMedia) return;
    const query = window.matchMedia(DARK_QUERY);
    const onChange = (event: MediaQueryListEvent) => setDark(event.matches);
    query.addEventListener("change", onChange);
    return () => query.removeEventListener("change", onChange);
  }, []);

  useEffect(() => {
    if (!isDesktopRuntime()) return;
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        const appWindow = getCurrentWindow();
        const current = await appWindow.theme();
        if (!cancelled && current) setDark(current === "dark");
        const stop = await appWindow.onThemeChanged(({ payload }) => setDark(payload === "dark"));
        if (cancelled) stop();
        else unlisten = stop;
      } catch {
        // Window theme unavailable: the media query above still works.
      }
    })();
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  return dark;
}

export function ThemeProvider({ children }: { children: React.ReactNode }) {
  const [preference, setPreferenceState] = useState<ThemePreference>(() => loadThemePreference());
  const systemDark = useSystemDark();
  const theme = resolveTheme(preference, systemDark);

  useEffect(() => {
    applyTheme(theme, document.documentElement);
  }, [theme]);

  // Keep the start-up cache in step (it also records the last known system mode).
  useEffect(() => {
    saveThemePreference(preference, systemDark);
  }, [preference, systemDark]);

  const setPreference = useCallback((next: ThemePreference) => setPreferenceState(next), []);

  const value = useMemo(
    () => ({ preference, setPreference, theme, systemDark }),
    [preference, setPreference, theme, systemDark],
  );

  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): ThemeContextValue {
  const context = useContext(ThemeContext);
  if (!context) throw new Error("useTheme must be used inside ThemeProvider");
  return context;
}
