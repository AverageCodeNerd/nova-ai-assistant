# Colour themes

Status: **implemented** in the desktop app and the browser dashboard.

## What the user sees

**Settings → Appearance** shows every theme as a small preview card drawn in that theme's own colours. Clicking a card switches the whole app at once.

- **Dark themes:** NOVA Sage (the original look, and the default), Midnight, Graphite, Ember, Lagoon, Plum, Pitch Black, High Contrast Dark, Deep Forest, CRT Amber, Oxblood.
- **Light themes:** Sage Light, Daylight, Paper, Sky, Rose, High Contrast Light, Terracotta, Swiss, Lavender.
- **Match system:** a switch that follows the computer's light/dark setting. When it is on, the page shows two rows: pick one light theme and one dark theme, and NOVA swaps between them by itself, live, when the computer changes mode.

The choice is saved on this computer and is back after a restart. Nothing is sent anywhere.

## How it works

| Piece | Role |
|---|---|
| `src/styles/tokens.css` | Every colour in the UI is a CSS variable. The values here are the default theme (NOVA Sage), so with nothing saved the app looks as it always has. |
| `src/services/themes.ts` | The theme list (each theme is a palette of 16 colours; soft tints, borders and shadows are derived), plus the rules: which theme to show, saving and loading the choice, turning Match system on and off. No React, so it is tested directly. |
| `src/state/ThemeContext.tsx` | Applies the theme to `<html>` and follows the computer's mode. It listens to both `prefers-color-scheme` and, in the desktop app, the Tauri window theme (some Linux webviews do not update the media query); the latest report wins. |
| `src/pages/Settings/AppearanceSection.tsx` | The picker. |
| `public/theme-boot.js` | Runs before the app loads and paints the saved theme from a small cache in localStorage, so the wrong theme never flashes on start-up. It is a separate file rather than inline so it passes the `script-src 'self'` security policy. |

Saved keys (localStorage): `nova.theme` (the choice) and `nova.theme.paint` (ready-made colours for the start-up script, including the last known system mode).

In Match system mode, the desktop app learns the window theme a moment after start-up, so the start-up script uses the mode from the previous run. If the computer switched mode while NOVA was closed, the old mode can show for a split second before it corrects itself.

## Readability

`tests/themes.test.ts` checks every theme against WCAG contrast ratios: main text at least 7:1 on the background, secondary text and accent colours at least 4.5:1, muted hint text at least 3:1, and button text on the accent colour at least 4.5:1, including its hover and pressed shades. A new theme that fails these does not pass the tests. Code blocks in chat use a light code style on light themes.

## Adding a theme

Add an entry to `THEMES` in `src/services/themes.ts` with a unique `id`, a `name`, `mode` (`"light"` or `"dark"`) and a palette, then run `npm run test:frontend`. Use the `--color-*` variables for any new colours in CSS rather than fixed hex values, so they follow the theme.
