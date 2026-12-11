#!/usr/bin/env bash
# Makes a development .app of Vertical Tab Terminal for hand and computer-use checks.
#
#   scripts/dev-bundle.sh            # create dist/dev/Vertical Tab Terminal.app and register it
#   scripts/dev-bundle.sh --open     # ...and launch it with a throwaway data folder
#   scripts/dev-bundle.sh --clean    # quit it, unregister it and delete it
#
# The bundle is ad-hoc signed and registered with LaunchServices so tools that look
# apps up by bundle id can find it. With --open it runs on a temporary
# VTT_DATA_DIR, so the real session in Application Support is never touched.
# Release bundles (universal, signed, notarised) come from scripts/bundle-macos.sh.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/dist/dev"
APP="$OUT/Vertical Tab Terminal.app"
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
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>vertical-tab-terminal</string>
  <key>CFBundleIdentifier</key><string>dev.verticaltabterminal.app</string>
  <key>CFBundleName</key><string>Vertical Tab Terminal</string>
  <key>CFBundleDisplayName</key><string>Vertical Tab Terminal</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0-dev</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
codesign --sign - --force "$APP" >/dev/null
"$LSREGISTER" -f "$APP"
echo "created $APP"

if [[ "${1:-}" == "--open" ]]; then
  DATA="$(mktemp -d -t vtt-dev-data)"
  open --env "VTT_DATA_DIR=$DATA" "$APP"
  echo "launched with VTT_DATA_DIR=$DATA"
fi
