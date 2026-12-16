#!/bin/bash
# Uses the terminal in the Togle app that is installed on a simulator: ios/check/phone.sh <simulator> <folder for the pictures>
# The app must be built with TOGLE_TERMINAL_TRIAL=1 at `pod install`. Needs xcodegen (brew install xcodegen).
set -euo pipefail
device="$1"
out="$(mkdir -p "$2" && cd "$2" && pwd)"
# An app that crashes leaves a report on the Mac.
trap 'cp "$HOME/Library/Logs/DiagnosticReports/"Togle* "$out" 2>/dev/null || true' EXIT
cd "$(dirname "$0")/phone"
xcodegen generate --quiet
TEST_RUNNER_PICTURES="$out" xcodebuild test -project TerminalCheck.xcodeproj -scheme TerminalCheck \
  -destination "id=$device" -derivedDataPath "${TMPDIR:-/tmp}/terminal-check"
