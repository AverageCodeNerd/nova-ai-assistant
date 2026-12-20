# NOVA branding assets

## App icons

NOVA ships five icons. **Spark** is the default and is the icon built into
the installers. The others can be chosen in **Settings → Appearance → App
icon**.

| Id | Name | Source |
| --- | --- | --- |
| `spark` | Spark (default) | `public/app-icons/spark.svg` |
| `glow` | Glow | `public/app-icons/glow.svg` |
| `split` | Split | `public/app-icons/split.svg` |
| `badge` | Badge | `public/app-icons/badge.svg` |
| `classic` | Classic (the icon before 0.2.1) | `logo.png` in the project root |

The four new icons were drawn as SVGs; the drafts and a comparison page are in
`design/logo-concepts/`. The list of icons lives in `src/services/appIcon.ts`
(frontend) and `src-tauri/src/app_icon.rs` (desktop); keep the two in step.

## Generated assets

PNGs are rendered from the SVGs with `rsvg-convert`; the ICO with ImageMagick.

| Asset | Derivation |
| --- | --- |
| `src-tauri/icons/{32x32,128x128,128x128@2x,icon}.png` | Spark at 32, 128, 256 and 512 px; the build icon. |
| `src-tauri/icons/icon.ico` | Spark at 16, 32, 48, 64, 128 and 256 px. |
| `src-tauri/icons/variants/<id>/{32,128,256,512}.png` | Every icon at four sizes, built into the desktop app for the icon picker. `classic` holds the earlier build icons unchanged. |
| `public/nova-favicon.png` | Spark, 64 × 64; the default browser tab icon. |
| `public/nova-favicon-classic.png` | The earlier 64 × 64 favicon, used when Classic is chosen. |
| `public/nova-logo.png` | Exact copy of `logo.png`; the Classic logo inside the app. |
| `site/img/nova-logo.png`, `site/img/favicon.png` | Spark at 128 and 64 px for the website. |

## Where the icon shows, and what the picker changes

- **Inside NOVA** (sidebar, start-up and privacy screens): the `AppLogo`
  component shows the chosen icon right away, in the browser and the desktop app.
- **Browser tab**: the favicon follows the chosen icon.
- **Window and taskbar icon** while NOVA runs: changes on Windows and on Linux
  with X11. Wayland desktops ignore window icons, and macOS uses the bundle icon.
- **Linux launcher and dock**: NOVA writes the chosen icon into
  `~/.local/share/icons/hicolor/<size>/apps/` as `nova-desktop.png` (the name the
  .deb, .rpm and Arch packages use), which desktops look in before the system
  folders. A source install's `com.nova.app.png` there is rewritten too.
  Choosing Spark again removes the `nova-desktop.png` copies. Some docks and
  launchers only pick up the change after they restart or you log in again.
- **Not changed**: the Windows Start menu and desktop shortcut, the `.exe`,
  the installers and the macOS Dock keep Spark, because those icons are fixed
  when NOVA is built.
