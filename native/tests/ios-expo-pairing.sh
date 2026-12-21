#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
output=${1:?Pass a directory for the iPhone simulator fixture}
[[ $(uname -s) == Darwin && $(uname -m) == arm64 ]]
mkdir -p "$output"
output=$(cd "$output" && pwd)
fixture=$(mktemp -d "$output/same-app.XXXXXXXX")
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$output/target}"
target=aarch64-apple-ios-sim

(
    cd "$root/native"
    cargo build --locked -p togle-native-android-replay \
        --features ios-simulator,workspace-client --bin togle-ios-expo-pairing-fixture \
        --target "$target"
)
runner="$CARGO_TARGET_DIR/$target/debug/togle-ios-expo-pairing-fixture"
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
<key>LSRequiresIPhoneOS</key><true/>
<key>MinimumOSVersion</key><string>15.0</string>
<key>UIDeviceFamily</key><array><integer>1</integer></array>
<key>UISupportedInterfaceOrientations</key><array><string>UIInterfaceOrientationPortrait</string></array>
<key>UILaunchScreen</key><dict/>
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
cat >"$fixture/Writer.swift" <<'SWIFT'
import Foundation
import Security
import UIKit

@main
final class Writer: UIResponder, UIApplicationDelegate {
    var window: UIWindow?

    func application(
        _ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        let window = UIWindow(frame: UIScreen.main.bounds)
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        self.window = window
        DispatchQueue.main.async {
            do {
                try self.savePairing()
                FileHandle.standardOutput.write(Data("Expo-format Keychain entries saved\n".utf8))
            } catch {
                FileHandle.standardError.write(Data("Could not write fixture Keychain items: \(error)\n".utf8))
            }
        }
        return true
    }

    private func savePairing() throws {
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
            guard status == errSecSuccess else { throw NSError(domain: NSOSStatusErrorDomain, code: Int(status)) }
        }
    }
}
SWIFT
sdk=$(xcrun --sdk iphonesimulator --show-sdk-path)
xcrun --sdk iphonesimulator swiftc -sdk "$sdk" -target arm64-apple-ios15.0-simulator \
    -parse-as-library "$fixture/Writer.swift" -o "$app/app"

install_and_launch() {
    local log=$1
    shift
    printf 'Install and launch %s\n' "${log##*/}"
    /usr/bin/codesign --force --sign - --entitlements "$fixture/entitlements.plist" "$app"
    xcrun simctl install "$device" "$app"
    if ! xcrun simctl launch --stdout="$log" --stderr="$log.stderr" "$device" "$bundle" "$@"; then
        cat "$log" "$log.stderr" >&2 || true
        xcrun simctl spawn "$device" log show --last 2m --style compact \
            --predicate 'eventMessage CONTAINS "app.togle.mobile"' | tail -n 50 >&2 || true
        return 1
    fi
}

expect() {
    local log=$1 marker=$2
    for _ in {1..30}; do
        if grep -Fq "$marker" "$log" "$log.stderr" 2>/dev/null; then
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
install_and_launch "$fixture/native.log"
expect "$fixture/native.log" 'Same-app Expo Keychain recovery passed'
printf '%s\n' 'The in-place iPhone simulator upgrade restored the signed Expo pairing without replacing either credential record.'
