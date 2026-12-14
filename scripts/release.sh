#!/usr/bin/env bash
# Publishes a GitHub Release of AgCLI from the current commit of main.
#
#   scripts/release.sh            # build, zip and publish v<version from Cargo.toml>
#   scripts/release.sh --dry-run  # build and zip only, print what would be published
#
# The release channel is GitHub Releases on the repository behind `origin`. The app's
# update check reads the latest release from there. Bump `version` in Cargo.toml first.
# Uses the same signing as scripts/bundle-macos.sh (VTT_SIGN_IDENTITY / VTT_NOTARY_PROFILE).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
DRY_RUN=false
[[ "${1:-}" == "--dry-run" ]] && DRY_RUN=true

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
TAG="v$VERSION"

if [[ -n "$(git status --porcelain --untracked-files=no)" ]]; then
  echo "Commit or stash your changes first: a release must match a pushed commit." >&2
  exit 1
fi
if [[ "$(git branch --show-current)" != "main" ]]; then
  echo "Releases are made from main." >&2
  exit 1
fi
git fetch --quiet origin main
if [[ "$(git rev-parse HEAD)" != "$(git rev-parse origin/main)" ]]; then
  echo "Push main first: the release tag must point at a commit that is on GitHub." >&2
  exit 1
fi
if git ls-remote --exit-code --tags origin "refs/tags/$TAG" >/dev/null 2>&1; then
  echo "$TAG already exists on GitHub. Bump the version in Cargo.toml." >&2
  exit 1
fi

"$ROOT/scripts/bundle-macos.sh"

ZIP="$ROOT/dist/AgCLI-$VERSION-macos-universal.zip"
rm -f "$ZIP"
ditto -c -k --keepParent "$ROOT/dist/AgCLI.app" "$ZIP"
SHA="$(shasum -a 256 "$ZIP" | cut -d' ' -f1)"

if [[ -n "${VTT_NOTARY_PROFILE:-}" ]]; then
  SIGNING="Signed with a Developer ID and notarised by Apple."
elif [[ -n "${VTT_SIGN_IDENTITY:-}" ]]; then
  SIGNING="Signed with a Developer ID (not notarised): macOS may ask you to confirm the first launch."
else
  SIGNING="Signed with a development certificate, not notarised. On another Mac, macOS will block the first launch: right-click AgCLI.app, choose Open, then Open again."
fi

NOTES="$(mktemp)"
trap 'rm -f "$NOTES"' EXIT
cat > "$NOTES" <<EOF
AgCLI $VERSION for macOS 13 or later (Apple Silicon and Intel).

**Install:** unzip, then move AgCLI.app to Applications.

$SIGNING

SHA-256 of \`$(basename "$ZIP")\`: \`$SHA\`
EOF

if $DRY_RUN; then
  echo "==> Dry run: would publish $TAG with $(basename "$ZIP")"
  cat "$NOTES"
  exit 0
fi

echo "==> Publishing $TAG"
gh release create "$TAG" "$ZIP" --target main --title "AgCLI $VERSION" --notes-file "$NOTES"
