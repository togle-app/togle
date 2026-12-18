#!/bin/bash
# Refuse to install a release build on either Dev simulator.
set -euo pipefail
app=${1:?Pass the simulator .app directory}
test "$(plutil -extract CFBundleIdentifier raw -o - "$app/Info.plist")" = app.togle.mobile.dev
test "$(plutil -extract CFBundleDisplayName raw -o - "$app/Info.plist")" = "Togle Dev"
test "$(plutil -extract EXUpdatesEnabled raw -o - "$app/Expo.plist")" = false
if plutil -extract EXUpdatesURL raw -o - "$app/Expo.plist" >/dev/null 2>&1; then
  echo "Unexpected release update URL in the Dev app" >&2
  exit 1
fi
