#!/bin/bash
set -euo pipefail

# Run the real checks in a fresh shell with synthetic command results.
if [[ ${1:-} == fixture ]]; then
  export SUISEI_CHANNEL="$2" SUISEI_MACOS_SIGNING="$3"
  scenario=$4
  APPLE_SIGNING_IDENTITY='Developer ID Application: Fixture'
  APPLE_TEAM_ID=TEST
  APPLE_API_KEY_PATH=example.p8 APPLE_API_KEY=example APPLE_API_ISSUER=example
  hdiutil() { :; }
  mktemp() { echo fixture-volume; }
  rmdir() { :; }
  plutil() {
    if [[ $scenario == "$2" ]]; then echo unexpected; return 0; fi
    case "$2" in
      CFBundleIdentifier) echo app.suisei.desktop ;;
      CFBundleShortVersionString) echo 0.1.0 ;;
      CFBundleExecutable) echo Suisei ;;
      *) return 1 ;;
    esac
  }
  lipo() {
    case "$scenario" in
      intel) echo x86_64 ;;
      universal) echo "x86_64 arm64" ;;
      lipo-error) echo arm64; return 1 ;;
      *) echo arm64 ;;
    esac
  }
  cmp() { test "$scenario" != bad-license; }
  spctl() { test "$scenario" != rejected; }
  xcrun() { echo "checked $1 $2"; test "$scenario" != notary-error; }
  codesign() {
    case "$1" in
      --force) echo signed ;;
      --verify) test "$scenario" != invalid ;;
      -dv)
        if [[ $SUISEI_MACOS_SIGNING == developer-id && $scenario != wrong-team ]]; then
          echo "TeamIdentifier=$APPLE_TEAM_ID"
          echo "Authority=$APPLE_SIGNING_IDENTITY"
        elif [[ ${!#} == fixture.dmg ]]; then
          [[ $scenario != signed-image ]] || return 0
          [[ $scenario != unreadable ]] || return 2
          echo 'fixture.dmg: code object is not signed at all' >&2
          return 1
        elif [[ $scenario != wrong-app ]]; then
          echo Signature=adhoc
        fi ;;
      *) return 1 ;;
    esac
  }
  cp() { echo verified-copy; }
  source scripts/verify-macos.sh fixture.dmg 0.1.0 app-copy
  exit 0
fi

check() {
  local result
  if result=$(bash --noprofile --norc "$0" fixture "$@" 2>&1); then
    [[ $3 == ok && $result == *verified-copy* ]] || { echo "Unexpected acceptance: $*"; exit 1; }
    if [[ $2 == developer-id ]]; then
      [[ $result == *'checked notarytool submit'* && $result == *'checked stapler validate'* ]] || exit 1
    else
      [[ $result != *checked* && $result == *'DMG unsigned'* ]] || exit 1
    fi
  else
    [[ $3 != ok && $result != *verified-copy* ]] || { echo "Unexpected result: $* $result"; exit 1; }
  fi
  echo "PASS $*"
}

for channel in test preview stable; do check "$channel" ad-hoc ok; done
for error in intel universal lipo-error CFBundleIdentifier CFBundleShortVersionString CFBundleExecutable \
  bad-license invalid wrong-app signed-image unreadable; do check stable ad-hoc "$error"; done
for scenario in ok wrong-team notary-error rejected; do check stable developer-id "$scenario"; done
check preview developer-id disallowed
check stable unknown disallowed
