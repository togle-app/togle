#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
output=${1:?Pass a directory for the iPhone simulator fixture}
[[ $(uname -s) == Darwin && $(uname -m) == arm64 ]]
mkdir -p "$output"
output=$(cd "$output" && pwd)
fixture=$(mktemp -d "$output/same-app.XXXXXXXX")
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$output/target}"
export TOGLE_NATIVE_IOS_RELEASE_CHANNEL=beta
target=aarch64-apple-ios-sim

runner=$(
    cd "$root/native"
    cargo test --locked --release -p togle-native-android-replay \
        --features ios-simulator,workspace-client --bin togle-native-ios-replay \
        --target "$target" --no-run --message-format=json |
        ruby -rjson -e '
            artifacts = STDIN.each_line.map do |line|
                result = JSON.parse(line)
                result["executable"] if result["reason"] == "compiler-artifact" &&
                    result.dig("target", "name") == "togle-native-ios-replay" &&
                    result.dig("profile", "test")
            end.compact
            abort "Could not locate the iOS pairing test" unless artifacts.length == 1
            puts artifacts.first
        '
)
device_spec=$(xcrun simctl list devices available --json | ruby -rjson -e '
    JSON.parse(STDIN.read).fetch("devices").each do |runtime, devices|
        next unless runtime.include?(".SimRuntime.iOS-")
        phone = devices.find { |device| device["isAvailable"] && device["name"].start_with?("iPhone") }
        if phone
            puts phone.fetch("deviceTypeIdentifier"), runtime
            exit
        end
    end
    abort "No available iPhone simulator runtime"
')
device=$(xcrun simctl create 'Togle Expo pairing fixture' "$(head -n 1 <<<"$device_spec")" "$(tail -n 1 <<<"$device_spec")")
trap 'xcrun simctl shutdown "$device" >/dev/null 2>&1 || true; xcrun simctl delete "$device"' EXIT
xcrun simctl bootstatus "$device" -b

bundle=app.togle.mobile
app="$fixture/Togle.app"
mkdir "$app"
cat >"$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>$bundle</string>
<key>CFBundleName</key><string>Togle fixture</string>
<key>CFBundleExecutable</key><string>app</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>CFBundleSupportedPlatforms</key><array><string>iPhoneSimulator</string></array>
<key>MinimumOSVersion</key><string>15.0</string>
<key>UIDeviceFamily</key><array><integer>1</integer></array>
</dict></plist>
PLIST
cat >"$fixture/entitlements.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>application-identifier</key><string>TGLEF1XTR1.$bundle</string>
<key>com.apple.developer.team-identifier</key><string>TGLEF1XTR1</string>
<key>keychain-access-groups</key><array><string>TGLEF1XTR1.$bundle</string></array>
</dict></plist>
PLIST

# This producer uses the same Security.framework attributes as Expo's
# react-native-keychain write. All data and signing entitlements are fixtures.
cp "$root/native/reach/tests/legacy-phone-fixture.json" "$app/pairing.json"
cat >"$fixture/main.swift" <<'SWIFT'
import Foundation
import Security

let source = Bundle.main.url(forResource: "pairing", withExtension: "json")!
let fixture = try JSONSerialization.jsonObject(with: Data(contentsOf: source)) as! [String: Any]
let account = fixture["account"] as! String
for (record, key) in [("reach-identity", "identity"), ("reach-book", "membership")] {
    let data = try JSONSerialization.data(withJSONObject: fixture[key]!)
    let attributes: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: "app.togle.mobile.v1:account:\(account):\(record)",
        kSecAttrAccount as String: "Togle",
        kSecAttrSynchronizable as String: false,
        kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
        kSecValueData as String: data,
    ]
    let status = SecItemAdd(attributes as CFDictionary, nil)
    guard status == errSecSuccess else { fatalError("Could not write fixture Keychain item: \(status)") }
}
print("Expo-format Keychain entries saved")
SWIFT
sdk=$(xcrun --sdk iphonesimulator --show-sdk-path)
xcrun --sdk iphonesimulator swiftc -sdk "$sdk" -target arm64-apple-ios15.0-simulator \
    "$fixture/main.swift" -o "$app/app"

install_and_launch() {
    local log=$1
    shift
    /usr/bin/codesign --force --sign - --entitlements "$fixture/entitlements.plist" "$app"
    xcrun simctl install "$device" "$app"
    xcrun simctl launch --stdout="$log" --stderr="$log.stderr" "$device" "$bundle" "$@"
}

expect() {
    local log=$1 marker=$2
    for _ in {1..30}; do
        if [[ -f $log ]] && grep -Fq "$marker" "$log"; then
            return
        fi
        sleep 1
    done
    cat "$log" "$log.stderr" >&2
    return 1
}

install_and_launch "$fixture/expo.log"
expect "$fixture/expo.log" 'Expo-format Keychain entries saved'
xcrun simctl terminate "$device" "$bundle" >/dev/null 2>&1 || true

# Replace the executable under the same app ID and access group without
# uninstalling the Expo-format writer or copying its records to the new app.
rm "$app/pairing.json"
cp "$runner" "$app/app"
/usr/bin/plutil -replace CFBundleVersion -string 2 "$app/Info.plist"
install_and_launch "$fixture/native.log" --ignored --exact phone::vault::tests::recovers_expo_beta_pairing
expect "$fixture/native.log" 'test result: ok. 1 passed; 0 failed'
printf '%s\n' 'The in-place iPhone simulator upgrade restored the signed Expo pairing without replacing either credential record.'
