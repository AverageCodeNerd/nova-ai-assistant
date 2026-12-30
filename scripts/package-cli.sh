#!/usr/bin/env bash
# Build nova-cli and pack it for download. Used by the release workflow on
# Linux and Windows (Git Bash); also works by hand on Linux.
#
# Usage: scripts/package-cli.sh [output folder]     (default: dist-cli)
#
# Makes nova-cli_<version>_linux_x86_64.tar.gz or
# nova-cli_<version>_windows_x86_64.zip with the program, LICENSE and
# README.txt. The version comes from nova-cli/Cargo.toml. Prints the file made.
set -euo pipefail

ROOT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
OUT_DIR=${1:-"$ROOT_DIR/dist-cli"}
mkdir -p "$OUT_DIR"
OUT_DIR=$(cd "$OUT_DIR" && pwd)
cd "$ROOT_DIR"

if [[ "$(uname -m)" != "x86_64" ]]; then
  echo "Only x86_64 is packaged." >&2
  exit 1
fi
case "$(uname -s)" in
  Linux) program=nova-cli system=linux ;;
  MINGW* | MSYS*) program=nova-cli.exe system=windows ;;
  *) echo "Only Linux and Windows are packaged." >&2; exit 1 ;;
esac

cargo build --release --locked --manifest-path nova-cli/Cargo.toml >&2
version=$("nova-cli/target/release/$program" --version | tr -d '\r' | cut -d' ' -f2)

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
install -m755 "nova-cli/target/release/$program" "$work/$program"
install -m644 LICENSE packaging/cli/README.txt "$work/"

name="nova-cli_${version}_${system}_x86_64"
if [[ $system == linux ]]; then
  file="$OUT_DIR/$name.tar.gz"
  tar -C "$work" --owner=0 --group=0 --numeric-owner -czf "$file" "$program" LICENSE README.txt
else
  file="$OUT_DIR/$name.zip"
  rm -f "$file"
  source=$(cygpath -w "$work") target=$(cygpath -w "$file") \
    powershell -NoProfile -Command \
    'Compress-Archive -Path (Join-Path $env:source "*") -DestinationPath $env:target -ErrorAction Stop'
fi
echo "$file"
