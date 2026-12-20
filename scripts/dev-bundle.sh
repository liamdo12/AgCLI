#!/usr/bin/env bash
# Makes a development .app of AgCLI for hand and computer-use checks.
#
#   scripts/dev-bundle.sh            # create dist/dev/AgCLI.app and register it
#   scripts/dev-bundle.sh --open     # ...and launch it with a throwaway data folder
#   VTT_DEV_DATA=<dir> scripts/dev-bundle.sh --open   # ...using a prepared data folder
#   scripts/dev-bundle.sh --clean    # quit it, unregister it and delete it
#
# The bundle is signed with your development certificate when you have one (so
# macOS privacy permissions persist across rebuilds; see scripts/signing.sh) and
# registered with LaunchServices so tools that look apps up by bundle id can find it. With --open it runs on a temporary
# VTT_DATA_DIR, so the real session in Application Support is never touched.
# Release bundles (universal, signed, notarised) come from scripts/bundle-macos.sh;
# both use packaging/Info.plist.in.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
source "$ROOT/scripts/signing.sh"
OUT="$ROOT/dist/dev"
APP="$OUT/AgCLI.app"
BIN_NAME="vertical-tab-terminal"
LSREGISTER="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"

quit_running() {
  pkill -f "$APP/Contents/MacOS/$BIN_NAME" 2>/dev/null || true
}

if [[ "${1:-}" == "--clean" ]]; then
  quit_running
  [[ -d "$APP" ]] && "$LSREGISTER" -u "$APP" || true
  rm -rf "$OUT"
  echo "removed $OUT"
  exit 0
fi

quit_running
mkdir -p "$OUT"
# `cargo install` puts the release binary in a folder we choose.
cargo install --quiet --locked --force --path "$ROOT/crates/app" --root "$OUT/install"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp "$OUT/install/bin/$BIN_NAME" "$APP/Contents/MacOS/"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)-dev"
sed "s/@VERSION@/$VERSION/g" "$ROOT/packaging/Info.plist.in" > "$APP/Contents/Info.plist"
sign_bundle "$APP"
"$LSREGISTER" -f "$APP"
echo "created $APP"

if [[ "${1:-}" == "--open" ]]; then
  # VTT_DEV_DATA reuses a prepared data folder (e.g. with a test settings.json).
  DATA="${VTT_DEV_DATA:-$(mktemp -d -t vtt-dev-data)}"
  open --env "VTT_DATA_DIR=$DATA" "$APP"
  echo "launched with VTT_DATA_DIR=$DATA"
fi
