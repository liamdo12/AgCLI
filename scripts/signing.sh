# Shared by dev-bundle.sh and bundle-macos.sh (sourced, not run).
#
# macOS remembers privacy permissions (Downloads, Desktop, Documents…) per code
# signature. An ad-hoc signature is just a hash of the binary, so every rebuild looks
# like a new app and macOS asks again. Signing with a certificate keeps the app's
# identity stable across rebuilds, so one approval is enough.

# Prints the identity to sign with: $VTT_SIGN_IDENTITY, else the first Apple
# Development / Developer ID certificate in the keychain (by its SHA-1, so no name or
# email is printed), else "-" for ad-hoc.
pick_signing_identity() {
  if [[ -n "${VTT_SIGN_IDENTITY:-}" ]]; then
    printf '%s' "$VTT_SIGN_IDENTITY"
    return
  fi
  local found
  found="$(security find-identity -v -p codesigning 2>/dev/null \
    | awk '/"Apple Development:|"Developer ID Application:/ { print $2; exit }')"
  printf '%s' "${found:--}"
}

# Signs the bundle at $1 with the picked identity and reports what it did.
# Hardened Runtime is used only for an explicit VTT_SIGN_IDENTITY (distribution).
sign_bundle() {
  local app="$1" identity
  identity="$(pick_signing_identity)"
  if [[ -n "${VTT_SIGN_IDENTITY:-}" ]]; then
    echo "==> Signing with VTT_SIGN_IDENTITY (Hardened Runtime)"
    codesign --force --options runtime --timestamp --sign "$identity" "$app"
  elif [[ "$identity" != "-" ]]; then
    echo "==> Signing with your development certificate (stable identity: privacy permissions persist across rebuilds)"
    codesign --force --sign "$identity" "$app"
  else
    echo "==> Signing ad-hoc: no certificate found, so macOS will ask for folder access again after each rebuild"
    codesign --force --sign - "$app"
  fi
  # Report which kind of identity macOS will see (without printing certificate names).
  if codesign -d -r- "$app" 2>&1 | grep -q 'certificate leaf'; then
    echo "identity: bundle id + certificate (stays the same across rebuilds)"
  else
    echo "identity: binary hash (changes with every rebuild)"
  fi
}
