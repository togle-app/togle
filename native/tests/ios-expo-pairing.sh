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
<key>keychain-access-groups</key><array><string>TGLEF1XTR1.$bundle</string></array>
</dict></plist>
PLIST
# Xcode links iOS Simulator entitlements into the executable and signs the host
# executable separately. Both fixture versions use the same simulated access group.
/usr/bin/derq query -f xml -i "$fixture/entitlements.plist" -o "$fixture/entitlements.der" --raw
sdk=$(xcrun --sdk iphonesimulator --show-sdk-path)
(
    cd "$root/native"
    export SDKROOT="$sdk"
    export CARGO_TARGET_AARCH64_APPLE_IOS_SIM_LINKER
    CARGO_TARGET_AARCH64_APPLE_IOS_SIM_LINKER=$(xcrun --sdk iphonesimulator --find clang)
    cargo rustc --locked -p togle-native-android-replay \
        --features ios-simulator,workspace-client --bin togle-ios-expo-pairing-fixture \
        --target "$target" -- \
        -C "link-arg=-Wl,-sectcreate,__TEXT,__entitlements,$fixture/entitlements.plist" \
        -C "link-arg=-Wl,-sectcreate,__TEXT,__ents_der,$fixture/entitlements.der"
)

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
        guard let source = Bundle.main.url(forResource: "pairing", withExtension: "json"),
              let fixture = try JSONSerialization.jsonObject(with: Data(contentsOf: source)) as? [String: Any],
              let account = fixture["account"] as? String else {
            throw NSError(domain: "Fixture input is invalid", code: 1)
        }
        for (record, key) in [("reach-identity", "identity"), ("reach-book", "membership")] {
            guard let value = fixture[key] else {
                throw NSError(domain: "Fixture record is missing", code: 2)
            }
            let data = try JSONSerialization.data(withJSONObject: value)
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
xcrun --sdk iphonesimulator swiftc -sdk "$sdk" -target arm64-apple-ios15.0-simulator \
    -parse-as-library \
    -Xlinker -sectcreate -Xlinker __TEXT -Xlinker __entitlements -Xlinker "$fixture/entitlements.plist" \
    -Xlinker -sectcreate -Xlinker __TEXT -Xlinker __ents_der -Xlinker "$fixture/entitlements.der" \
    "$fixture/Writer.swift" -o "$app/app"

diagnostics() {
    local log=$1
    for stream in "$log" "$log.stderr"; do
        if [[ -f $stream ]]; then
            printf '\n%s\n' "$stream" >&2
            cat "$stream" >&2
        fi
    done
    xcrun simctl spawn "$device" log show --last 2m --style compact --info \
        --predicate '(process == "runningboardd" OR process == "launchd_sim" OR process == "securityd" OR process == "ReportCrash" OR process == "app") AND (eventMessage CONTAINS "app.togle.mobile" OR eventMessage CONTAINS[c] "crash" OR eventMessage CONTAINS[c] "exception" OR eventMessage CONTAINS[c] "entitlement" OR eventMessage CONTAINS[c] "signing")' \
        >"$fixture/launch-details.log" 2>&1 || true
    tail -n 100 "$fixture/launch-details.log" >&2
    for directory in \
        "$HOME/Library/Logs/DiagnosticReports" \
        "$HOME/Library/Developer/CoreSimulator/Devices/$device/data/Library/Logs/CrashReporter"; do
        [[ -d $directory ]] || continue
        while IFS= read -r report; do
            if grep -Fq '"app.togle.mobile"' "$report"; then
                cp "$report" "$fixture/"
                head -n 90 "$report" >&2
            fi
        done < <(find "$directory" -type f -name '*.ips' -mmin -3)
    done
}

install_and_launch() {
    local log=$1
    shift
    printf 'Install and launch %s\n' "${log##*/}"
    /usr/bin/codesign --force --sign - "$app"
    /usr/bin/codesign --verify --deep --strict "$app"
    xcrun simctl install "$device" "$app"
    if ! xcrun simctl launch --stdout="$log" --stderr="$log.stderr" "$device" "$bundle" "$@"; then
        diagnostics "$log"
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
    diagnostics "$log"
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
