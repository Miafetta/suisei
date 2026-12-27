#!/bin/bash
# Signing only. The unsigned build has already finished in a separate step.
set -euo pipefail
umask 077
[[ $(uname -s) == Darwin && $SUISEI_CHANNEL == stable && $SUISEI_MACOS_SIGNING == developer-id && $GITHUB_REF_PROTECTED == true ]] || exit 1
[[ "$APPLE_API_KEY" =~ ^[A-Z0-9]+$ && -n "$APPLE_API_ISSUER" && -n "$P12_PASSWORD" ]] || exit 1
cert="$P12_BASE64"
password="$P12_PASSWORD"
api_key="$APPLE_PRIVATE_KEY"
unset P12_BASE64 P12_PASSWORD APPLE_PRIVATE_KEY
tmp=$(mktemp -d "$RUNNER_TEMP/suisei-sign.XXXXXXXX")
keychain="$tmp/suisei.keychain-db"
export APPLE_API_KEY_PATH="$tmp/AuthKey_$APPLE_API_KEY.p8"
cleanup() {
  security delete-keychain "$keychain" >/dev/null 2>&1 || true
  rm -f "$tmp/import.p12" "$APPLE_API_KEY_PATH"
  rmdir "$tmp"
}
trap cleanup EXIT
pass=$(openssl rand -hex 32)
security create-keychain -p "$pass" "$keychain"
security set-keychain-settings -lut 3600 "$keychain"
security unlock-keychain -p "$pass" "$keychain"
# Only a per-job random password reaches security's command line. The incoming
# certificate password is read by OpenSSL from the environment, never from argv.
printf '%s' "$cert" | base64 -D |
  P12_PASSWORD="$password" openssl pkcs12 -nodes -passin env:P12_PASSWORD |
  SUISEI_IMPORT="$pass" openssl pkcs12 -export -passout env:SUISEI_IMPORT -out "$tmp/import.p12"
unset cert password
security import "$tmp/import.p12" -f pkcs12 -k "$keychain" -P "$pass" -T /usr/bin/codesign
rm "$tmp/import.p12"
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$pass" "$keychain"
unset pass
security list-keychains -d user -s "$keychain"
printf '%s' "$api_key" | base64 -D > "$APPLE_API_KEY_PATH"
unset api_key
node scripts/build-desktop.mjs dmg bundle
