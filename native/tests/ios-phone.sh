#!/bin/bash
# Run the phone tests on a booted simulator without installing over the Dev app.
set -euo pipefail
device=${1:-booted}
if (( $# )); then shift; fi
if (( ! $# )); then set -- phone::; fi
cd "$(dirname "$0")/.."
# Standalone simulator binaries need their own application identifier to
# exercise Keychain. Never use a real phone's access group for fixture data.
# The linker arguments are part of Cargo's cache key. A fresh path on
# every run would keep another copy of the entire test binary.
cache=${CARGO_TARGET_DIR:-"$PWD/target"}
mkdir -p "$cache"
fixture="$(cd "$cache" && pwd)/ios-phone-test-signing"
mkdir -m 700 "$fixture"
trap 'rm -f "$fixture/tests.plist" "$fixture/tests.der"; rmdir "$fixture"' EXIT
cat > "$fixture/tests.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>application-identifier</key><string>TOGLETEST1.app.togle.native.ios.connectiontests</string>
<key>keychain-access-groups</key><array><string>TOGLETEST1.app.togle.native.ios.connectiontests</string></array>
</dict></plist>
PLIST
/usr/bin/derq query -f xml -i "$fixture/tests.plist" -o "$fixture/tests.der" --raw
binary=$(cargo rustc --locked -p togle-native-android-replay --bin togle-native-ios-replay \
    --profile test --features ios-simulator,workspace-client --target aarch64-apple-ios-sim \
    --message-format=json-render-diagnostics -- \
    -C link-arg=-Wl,-sectcreate,__TEXT,__entitlements -C link-arg=-Xlinker -C "link-arg=$fixture/tests.plist" \
    -C link-arg=-Wl,-sectcreate,__TEXT,__ents_der -C link-arg=-Xlinker -C "link-arg=$fixture/tests.der" |
    ruby -rjson -e '
        tests = STDIN.each_line.map do |line|
            item = JSON.parse(line)
            item["executable"] if item.dig("profile", "test") && item.dig("target", "name") == "togle-native-ios-replay"
        end.compact
        abort "Expected one simulator test executable" unless tests.size == 1
        puts tests.first
    ')
xcrun simctl spawn "$device" "$binary" --test-threads=1 "$@"
