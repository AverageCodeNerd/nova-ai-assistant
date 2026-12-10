#!/usr/bin/env bash
# Remove the per-user NOVA install made by scripts/install-linux-user.sh.
# User data (conversations, memory, config) in ~/.local/share/com.nova.app is
# kept; delete that folder yourself if you no longer want it.
set -euo pipefail

APP_ID="com.nova.app"
BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
APPS_DIR="$DATA_HOME/applications"
ICON_ROOT="$DATA_HOME/icons/hicolor"

for path in \
  "$BIN_DIR/nova" \
  "$APPS_DIR/$APP_ID.desktop" \
  "$ICON_ROOT/32x32/apps/$APP_ID.png" \
  "$ICON_ROOT/128x128/apps/$APP_ID.png" \
  "$ICON_ROOT/256x256/apps/$APP_ID.png" \
  "$ICON_ROOT/512x512/apps/$APP_ID.png"; do
  if [[ -e "$path" ]]; then
    rm -f "$path"
    echo "removed $path"
  fi
done

command -v update-desktop-database >/dev/null && update-desktop-database -q "$APPS_DIR" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$ICON_ROOT" 2>/dev/null || true

echo "NOVA uninstalled. Your data in $DATA_HOME/$APP_ID was kept."
