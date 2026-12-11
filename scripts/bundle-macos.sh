#!/usr/bin/env bash
# Builds a universal (Apple Silicon + Intel) Vertical Tab Terminal.app in dist/.
#
#   scripts/bundle-macos.sh
#
# Optional, through environment variables:
#   VTT_SIGN_IDENTITY   "Developer ID Application: …" — sign with Hardened Runtime
#                       (ad-hoc signing is used when unset)
#   VTT_NOTARY_PROFILE  keychain profile created with `xcrun notarytool store-credentials`
#                       — notarise and staple (needs VTT_SIGN_IDENTITY)
#
# Needs full Xcode (GPUI compiles Metal shaders with `xcrun metal`); with Xcode 26+,
# install the Metal Toolchain once: xcodebuild -downloadComponent MetalToolchain
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/dist"
APP="$OUT/Vertical Tab Terminal.app"
BIN="vertical-tab-terminal"
TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
export MACOSX_DEPLOYMENT_TARGET=13.0

if [[ -n "${VTT_NOTARY_PROFILE:-}" && -z "${VTT_SIGN_IDENTITY:-}" ]]; then
  echo "VTT_NOTARY_PROFILE needs VTT_SIGN_IDENTITY (notarisation requires a Developer ID signature)" >&2
  exit 1
fi

echo "==> Compiling $VERSION for ${TARGETS[*]}"
for target in "${TARGETS[@]}"; do
  rustup target add "$target" >/dev/null
  cargo build --release --locked -p app --target "$target" --manifest-path "$ROOT/Cargo.toml"
done

echo "==> Assembling the app bundle"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create -output "$APP/Contents/MacOS/$BIN" \
  "$ROOT/target/aarch64-apple-darwin/release/$BIN" \
  "$ROOT/target/x86_64-apple-darwin/release/$BIN"
sed "s/@VERSION@/$VERSION/g" "$ROOT/packaging/Info.plist.in" > "$APP/Contents/Info.plist"

ICONSET="$OUT/AppIcon.iconset"
rm -rf "$ICONSET" && mkdir -p "$ICONSET"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$ROOT/packaging/icon-1024.png" --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" "$ROOT/packaging/icon-1024.png" --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
rm -rf "$ICONSET"

if [[ -n "${VTT_SIGN_IDENTITY:-}" ]]; then
  echo "==> Signing with $VTT_SIGN_IDENTITY (Hardened Runtime)"
  codesign --force --options runtime --timestamp --sign "$VTT_SIGN_IDENTITY" "$APP"
else
  echo "==> Signing ad-hoc (set VTT_SIGN_IDENTITY to sign for distribution)"
  codesign --force --sign - "$APP"
fi

if [[ -n "${VTT_NOTARY_PROFILE:-}" ]]; then
  echo "==> Notarising"
  ZIP="$OUT/Vertical-Tab-Terminal-$VERSION.zip"
  ditto -c -k --keepParent "$APP" "$ZIP"
  xcrun notarytool submit "$ZIP" --keychain-profile "$VTT_NOTARY_PROFILE" --wait
  xcrun stapler staple "$APP"
  rm -f "$ZIP"
fi

echo "==> Checks"
lipo -info "$APP/Contents/MacOS/$BIN"
plutil -lint "$APP/Contents/Info.plist"
codesign --verify --deep --strict "$APP" && echo "signature: valid"
echo "Minimum macOS: $(/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' "$APP/Contents/Info.plist")"
echo "done: $APP"
