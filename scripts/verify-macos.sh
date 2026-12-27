#!/bin/bash
set -euo pipefail
image="$1"
version="$2"
mode="${SUISEI_MACOS_SIGNING:-ad-hoc}"
case "${SUISEI_CHANNEL:-test}/$mode" in
  test/ad-hoc|preview/ad-hoc|stable/ad-hoc|stable/developer-id) ;;
  *) echo 'Invalid macOS signing mode' >&2; exit 1 ;;
esac
if [[ "$mode" == developer-id ]]; then
  codesign --force --sign "$APPLE_SIGNING_IDENTITY" --timestamp "$image"
  xcrun notarytool submit "$image" --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" --wait
  xcrun stapler staple "$image"
  codesign --verify --strict "$image"
  xcrun stapler validate "$image"
  spctl --assess --type open --context context:primary-signature "$image"
fi
hdiutil verify "$image"
mount=$(mktemp -d)
trap 'hdiutil detach "$mount" && rmdir "$mount"' EXIT
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mount" "$image"
app="$mount/Suisei.app"
plist="$app/Contents/Info.plist"
# Older macOS Bash can continue after a standalone [[ ... ]] fails under set -e.
require_output() {
  local expected="$1" actual
  shift
  actual=$("$@") || exit 1
  if [[ "$actual" != "$expected" ]]; then
    echo "Unexpected $1 output. Expected $expected, got $actual" >&2
    exit 1
  fi
}
require_output app.suisei.desktop plutil -extract CFBundleIdentifier raw "$plist"
require_output "$version" plutil -extract CFBundleShortVersionString raw "$plist"
require_output Suisei plutil -extract CFBundleExecutable raw "$plist"
require_output arm64 lipo -archs "$app/Contents/MacOS/Suisei"
cmp LICENSE "$app/Contents/Resources/LICENSE.txt"
cmp docs/THIRD_PARTY_LICENSES.txt "$app/Contents/Resources/THIRD_PARTY_LICENSES.txt"
codesign --verify --deep --strict "$app"
status=$(codesign -dv --verbose=4 "$app" 2>&1)
if [[ "$mode" == developer-id ]]; then
  grep -Fx "TeamIdentifier=$APPLE_TEAM_ID" <<< "$status"
  grep -Fx "Authority=$APPLE_SIGNING_IDENTITY" <<< "$status"
  codesign -dv --verbose=4 "$image" 2>&1 | grep -Fx "TeamIdentifier=$APPLE_TEAM_ID"
  spctl --assess --type execute "$app"
  xcrun stapler validate "$app"
else
  grep -Fx 'Signature=adhoc' <<< "$status"
  if image_status=$(LC_ALL=C codesign -dv "$image" 2>&1); then
    echo 'Expected an unsigned DMG' >&2
    exit 1
  fi
  grep -F 'code object is not signed at all' <<< "$image_status"
  echo 'App signed ad hoc. DMG unsigned. No Apple notarization.'
fi
cp "$app/Contents/MacOS/Suisei" "$3"
echo "Suisei $version arm64"
