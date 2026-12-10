#!/usr/bin/env bash
# Build NOVA desktop and install it for the current user so it appears in the
# desktop app launcher. Touches only $HOME; never needs root.
#
# Usage: scripts/install-linux-user.sh [--skip-build]
#
# Installs:
#   ~/.local/bin/nova                                    (the desktop app)
#   ~/.local/share/applications/com.nova.app.desktop     (launcher entry)
#   ~/.local/share/icons/hicolor/<size>/apps/com.nova.app.png
#
# The window's Wayland app_id comes from the binary name, so it is installed as
# `nova` and the entry sets StartupWMClass=nova for icon and dock matching.
# Remove everything again with scripts/uninstall-linux-user.sh. User data in
# ~/.local/share/com.nova.app is never touched by either script.
set -euo pipefail

if [[ "$(uname -s)" != "Linux" ]]; then
  echo "This installer is for Linux only." >&2
  exit 1
fi
if [[ ${EUID:-$(id -u)} -eq 0 ]]; then
  echo "Run this as your normal user, not root. It installs into \$HOME." >&2
  exit 1
fi

ROOT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$ROOT_DIR"

APP_ID="com.nova.app"
BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
APPS_DIR="$DATA_HOME/applications"
ICON_ROOT="$DATA_HOME/icons/hicolor"
BIN_PATH="$BIN_DIR/nova"
DESKTOP_FILE="$APPS_DIR/$APP_ID.desktop"
BUILT_BIN="$ROOT_DIR/src-tauri/target/release/nova-desktop"

SKIP_BUILD=0
for arg in "$@"; do
  case "$arg" in
    --skip-build) SKIP_BUILD=1 ;;
    -h|--help) sed -n '2,16p' "$0"; exit 0 ;;
    *) echo "unknown argument: $arg" >&2; exit 1 ;;
  esac
done

if [[ $SKIP_BUILD -eq 0 ]]; then
  for tool in cargo npm; do
    command -v "$tool" >/dev/null || { echo "missing required tool: $tool" >&2; exit 1; }
  done
  if [[ ! -d node_modules ]]; then
    echo "== installing frontend dependencies (npm ci)"
    npm ci
  fi
  echo "== building release desktop app (this takes a few minutes the first time)"
  # --no-bundle: we only need the binary; packaging formats are roadmap L7.
  npx --no-install tauri build --no-bundle
fi

if [[ ! -x "$BUILT_BIN" ]]; then
  echo "built binary not found at $BUILT_BIN (run without --skip-build)" >&2
  exit 1
fi

echo "== installing to $BIN_PATH"
install -Dm755 "$BUILT_BIN" "$BIN_PATH"

echo "== installing icons"
install -Dm644 src-tauri/icons/32x32.png "$ICON_ROOT/32x32/apps/$APP_ID.png"
install -Dm644 src-tauri/icons/128x128.png "$ICON_ROOT/128x128/apps/$APP_ID.png"
install -Dm644 src-tauri/icons/128x128@2x.png "$ICON_ROOT/256x256/apps/$APP_ID.png"
install -Dm644 src-tauri/icons/icon.png "$ICON_ROOT/512x512/apps/$APP_ID.png"

echo "== installing launcher entry $DESKTOP_FILE"
mkdir -p "$APPS_DIR"
# Exec uses an absolute path: launchers do not always inherit ~/.local/bin on PATH.
cat >"$DESKTOP_FILE" <<EOF
[Desktop Entry]
Type=Application
Name=NOVA
GenericName=AI Assistant
Comment=Local AI assistant powered by Ollama
Exec=$BIN_PATH
Icon=$APP_ID
Terminal=false
Categories=Utility;
Keywords=ai;assistant;chat;ollama;llm;
StartupNotify=true
StartupWMClass=nova
EOF
chmod 644 "$DESKTOP_FILE"

# An older hand-made entry (nova.desktop) pointed into a build folder that was
# never produced. Remove it only when its Exec target is missing, so a working
# entry the user made themselves is left alone.
LEGACY="$APPS_DIR/nova.desktop"
if [[ -f "$LEGACY" ]]; then
  legacy_exec=$(sed -n 's/^Exec=\([^ ]*\).*/\1/p' "$LEGACY" | head -n1)
  if [[ -n "$legacy_exec" && ! -e "$legacy_exec" ]]; then
    echo "== removing broken legacy entry $LEGACY (Exec=$legacy_exec does not exist)"
    rm -f "$LEGACY"
  fi
fi

command -v update-desktop-database >/dev/null && update-desktop-database -q "$APPS_DIR" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$ICON_ROOT" 2>/dev/null || true

echo
echo "NOVA installed. Open your app launcher and search for \"NOVA\"."
echo "Command line: $BIN_PATH"
case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) echo "Note: $BIN_DIR is not on your PATH; the launcher entry still works." ;;
esac
