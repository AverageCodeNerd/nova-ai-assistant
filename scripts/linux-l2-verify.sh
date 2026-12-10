#!/usr/bin/env bash
# End-to-end Linux L2 filesystem verification on a real POSIX filesystem.
# Usage: scripts/linux-l2-verify.sh [private-root]
set -euo pipefail

ROOT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$ROOT_DIR"

ROOT=${1:-"/tmp/nova-l2-verify-$$"}
case "$ROOT" in
  ""|"/") echo "refusing unsafe verification root: $ROOT" >&2; exit 1 ;;
esac
CONFIG="$ROOT/nova-server.toml"
SERVER_LOG=$(mktemp)
INSECURE_LOG=$(mktemp)
trap 'rm -f "$SERVER_LOG" "$INSECURE_LOG"' EXIT

cargo build --quiet --manifest-path nova-server/Cargo.toml
BIN="$ROOT_DIR/nova-server/target/debug/nova-server"

server() {
  "$BIN" --config "$CONFIG" "$@"
}

# The root must be created by NOVA's private helper, not by this script.
rm -rf "$ROOT"
umask 022

server init >/dev/null

# This exercises creation and reopen of the credential SQLite database.
# Token output is intentionally discarded; only a client id is emitted.
server clients add --name l2-probe --permissions status >/dev/null
server clients list >/dev/null

echo "== modes after database creation and reopen =="
find "$ROOT" -mindepth 0 -printf '%M %m %p\n' | sort

echo "== graceful startup and shutdown =="
# Start the binary directly so the PID we signal is nova-server itself.
"$BIN" --config "$CONFIG" >"$SERVER_LOG" 2>&1 &
pid=$!
for _ in $(seq 1 100); do
  if grep -q 'nova-server listening' "$SERVER_LOG"; then
    break
  fi
  kill -0 "$pid" 2>/dev/null || break
  sleep 0.2
done
grep -q 'nova-server listening' "$SERVER_LOG"
kill -TERM "$pid"
wait "$pid"
# L3 moved the final lifecycle log into the shared engine finalizer.
grep -q 'NOVA engine stopped' "$SERVER_LOG"
if grep -q 'server error' "$SERVER_LOG"; then
  echo "server reported an error during graceful shutdown" >&2
  exit 1
fi
echo "SIGTERM produced a clean shutdown"

echo "== insecure existing token is rejected =="
chmod 0644 "$ROOT/engine.token"
set +e
timeout 10 "$BIN" --config "$CONFIG" >"$INSECURE_LOG" 2>&1
status=$?
set -e
if [ "$status" -eq 0 ] || ! grep -q '0600' "$INSECURE_LOG" || ! grep -q '0644' "$INSECURE_LOG"; then
  cat "$INSECURE_LOG" >&2
  echo "expected actionable insecure-mode error" >&2
  exit 1
fi
chmod 0600 "$ROOT/engine.token"
grep -o 'insecure permissions on file[^"]*' "$INSECURE_LOG" | head -1

echo "== relative config path is rejected on Linux =="
set +e
"$BIN" --config relative.toml init >"$INSECURE_LOG" 2>&1
status=$?
set -e
if [ "$status" -eq 0 ] || ! grep -q 'absolute path' "$INSECURE_LOG"; then
  cat "$INSECURE_LOG" >&2
  echo "expected absolute-path rejection" >&2
  exit 1
fi
grep -o 'must be an absolute path on Linux[^"]*' "$INSECURE_LOG" | head -1

echo "== final assertion: every NOVA-owned path is private =="
fail=0
while IFS= read -r -d '' path; do
  mode=$(stat -c '%a' "$path")
  if [ -L "$path" ]; then
    echo "SYMLINK $path" >&2
    fail=1
  elif [ -d "$path" ] && [ "$mode" != "700" ]; then
    echo "INSECURE DIRECTORY $mode $path" >&2
    fail=1
  elif [ -f "$path" ] && [ "$mode" != "600" ]; then
    echo "INSECURE FILE $mode $path" >&2
    fail=1
  fi
done < <(find "$ROOT" -mindepth 0 -print0)
if [ "$fail" -ne 0 ]; then
  exit 1
fi

echo "L2 Linux filesystem verification PASSED: $ROOT"
