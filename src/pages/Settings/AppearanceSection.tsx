import type React from "react";
import { useSyncExternalStore } from "react";
import { Check } from "lucide-react";
import { Toggle } from "@/components/ui/Toggle";
import {
  chooseTheme,
  setMatchSystem,
  themesByMode,
  type Theme,
  type ThemeMode,
} from "@/services/themes";
import { useTheme } from "@/state/ThemeContext";
import { APP_ICONS, chooseAppIcon, currentAppIcon, subscribeAppIcon } from "@/services/appIcon";
import "./AppearanceSection.css";

export function AppearanceSection() {
  const { preference, setPreference, theme, systemDark } = useTheme();
  const matchSystem = preference.kind === "system";

  const isSelected = (candidate: Theme) =>
    preference.kind === "system"
      ? candidate.id === (candidate.mode === "light" ? preference.lightThemeId : preference.darkThemeId)
      : candidate.id === preference.themeId;

  const group = (mode: ThemeMode, title: string, hint?: string) => (
    <div className="theme-group">
      <div className="theme-group-title">
        {title}
        {hint && <span className="settings-hint"> · {hint}</span>}
      </div>
      <div className="theme-grid" role="group" aria-label={title}>
        {themesByMode(mode).map((candidate) => (
          <ThemeCard
            key={candidate.id}
            theme={candidate}
            selected={isSelected(candidate)}
            onSelect={() => setPreference(chooseTheme(preference, candidate.id))}
          />
        ))}
      </div>
    </div>
  );

  return (
    <section className="settings-section" id="sec-appearance">
      <h2 className="settings-section-title">Appearance</h2>
      <p className="settings-section-desc">
        Choose how NOVA looks. Your choice is saved on this computer. Showing now: {theme.name}.
      </p>
      <div className="settings-row">
        <div>
          <div className="settings-row-label">Match system</div>
          <div className="settings-row-desc">
            Switch between a light and a dark theme when your computer does. Your computer is
            in {systemDark ? "dark" : "light"} mode right now.
          </div>
        </div>
        <Toggle
          checked={matchSystem}
          label="Match system"
          onChange={(on) => setPreference(setMatchSystem(preference, on, systemDark))}
        />
      </div>
      {matchSystem ? (
        <>
          {group("light", "Light theme", "used when your computer is in light mode")}
          {group("dark", "Dark theme", "used when your computer is in dark mode")}
        </>
      ) : (
        <>
          {group("dark", "Dark themes")}
          {group("light", "Light themes")}
        </>
      )}
      <AppIconPicker />
    </section>
  );
}

function ThemeCard({ theme, selected, onSelect }: { theme: Theme; selected: boolean; onSelect: () => void }) {
  const p = theme.palette;
  // The preview draws with the theme's own colours, whatever theme is active.
  const preview = {
    "--p-bg": p.bg,
    "--p-sidebar": p.sidebar,
    "--p-surface": p.surface,
    "--p-border": p.border,
    "--p-text": p.text,
    "--p-muted": p.textSecondary,
    "--p-accent": p.accent,
    "--p-on-accent": p.onAccent,
  } as React.CSSProperties;

  return (
    <button
      type="button"
      aria-pressed={selected}
      className={`theme-card ${selected ? "theme-card-selected" : ""}`}
      onClick={onSelect}
      title={theme.description}
    >
      <span className="theme-preview" style={preview} aria-hidden="true">
        <span className="theme-preview-sidebar">
          <span className="theme-preview-dot" />
          <span className="theme-preview-line theme-preview-line-short" />
          <span className="theme-preview-line theme-preview-line-short" />
        </span>
        <span className="theme-preview-main">
          <span className="theme-preview-line theme-preview-text" />
          <span className="theme-preview-card">
            <span className="theme-preview-line theme-preview-muted" />
            <span className="theme-preview-line theme-preview-muted theme-preview-line-short" />
          </span>
          <span className="theme-preview-button">Aa</span>
        </span>
      </span>
      <span className="theme-card-label">
        <span className="theme-card-name">{theme.name}</span>
        {selected && <Check size={13} className="theme-card-check" />}
      </span>
    </button>
  );
}

function AppIconPicker() {
  const selected = useSyncExternalStore(subscribeAppIcon, currentAppIcon, currentAppIcon);
  return (
    <div className="theme-group">
      <div className="theme-group-title">
        App icon
        <span className="settings-hint">
          {" "}
          · changes the logo in NOVA and, in the desktop app, the window and launcher icon
        </span>
      </div>
      <div className="theme-grid icon-grid" role="group" aria-label="App icon">
        {APP_ICONS.map((icon) => {
          const isSelected = icon.id === selected;
          return (
            <button
              key={icon.id}
              type="button"
              aria-pressed={isSelected}
              className={`theme-card icon-card ${isSelected ? "theme-card-selected" : ""}`}
              onClick={() => chooseAppIcon(icon.id)}
              title={icon.description}
            >
              <img className="icon-card-image" src={icon.src} alt="" />
              <span className="theme-card-label">
                <span className="theme-card-name">{icon.name}</span>
                {isSelected && <Check size={13} className="theme-card-check" />}
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}
