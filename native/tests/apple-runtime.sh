#!/usr/bin/env bash
set -euo pipefail

platform=${1:?Choose macos or ios}
output=${2:?Pass a directory for the test artifacts}
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$output"
output=$(cd "$output" && pwd)
export CARGO_TARGET_DIR="$output/target"

if [[ $(uname -s) != Darwin || $(uname -m) != arm64 ]]; then
    printf '%s\n' 'Run the Native Apple runtime check on Apple Silicon with Xcode.' >&2
    exit 2
fi

# Reuse the published Ghostty release and its checksum from the terminal dependency.
ruby "$root/mobile/modules/terminal/ios/fetch.rb"
engine="$root/mobile/modules/terminal/engine/1.1.0/ghostty-vt.xcframework"

case "$platform" in
    macos)
        archive="$engine/macos-arm64_x86_64/libghostty-vt.a"
        library="$output/libghostty-vt.dylib"
        xcrun --sdk macosx clang++ -arch arm64 -dynamiclib -Wl,-force_load,"$archive" \
            -install_name @rpath/libghostty-vt.dylib -o "$library"
        (
            cd "$root/native"
            TOGLE_GHOSTTY_VT="$library" cargo test --locked -p togle-native-terminal --test replay -- --ignored
        ) 2>&1 | tee "$output/macos-replay.log"
        bash "$root/native/build-macos.sh" "$library" | tee "$output/macos-package.log"
        app=$(tail -n 1 "$output/macos-package.log")
        client="$app/Contents/MacOS/togle-native-terminal"
        host="$app/Contents/Helpers/togle-native-host"
        runtime=$(mktemp -d /tmp/togle-apple-XXXXXXXX)
        export TOGLE_NATIVE_DEV_DATA="$output/workspace"
        export TOGLE_NATIVE_DEV_SOCKET="$runtime/host.sock"
        session=
        client_pid=
        stop_desktop() {
            if [[ -n $client_pid ]]; then
                kill "$client_pid" 2>/dev/null || true
                wait "$client_pid" 2>/dev/null || true
            fi
            if [[ -n $session ]]; then
                "$host" "$TOGLE_NATIVE_DEV_SOCKET" stop "$session" >/dev/null 2>&1 || true
            fi
            "$host" "$TOGLE_NATIVE_DEV_SOCKET" shutdown >/dev/null 2>&1 || true
        }
        trap stop_desktop EXIT
        open_desktop() {
            "$client" >>"$output/macos-window.log" 2>&1 &
            client_pid=$!
            for _ in {1..30}; do
                kill -0 "$client_pid"
                if "$host" "$TOGLE_NATIVE_DEV_SOCKET" status 2>/dev/null |
                    grep -q '"staged":false'; then
                    sleep 2
                    kill -0 "$client_pid"
                    return
                fi
                sleep 1
            done
            return 1
        }
        open_desktop
        started=$("$host" "$TOGLE_NATIVE_DEV_SOCKET" start "$runtime" /bin/sh -c \
            'printf "%s\n" TOGLE_APPLE_RUNTIME_SHELL; exec sleep 60')
        read -r session _ <<<"$started"
        [[ "$session" =~ ^[0-9]+$ ]]
        kill "$client_pid"
        wait "$client_pid" 2>/dev/null || true
        client_pid=
        open_desktop
        "$host" "$TOGLE_NATIVE_DEV_SOCKET" screen "$session" |
            grep -q 'TOGLE_APPLE_RUNTIME_SHELL'
        printf '%s\n' 'The macOS desktop reopened the original Ghostty terminal.'
        ;;
    ios)
        archive="$engine/ios-arm64-simulator/libghostty-vt-fat.a"
        library="$output/libghostty-vt-ios-simulator.dylib"
        xcrun --sdk iphonesimulator clang++ -target arm64-apple-ios15.0-simulator \
            -dynamiclib -Wl,-force_load,"$archive" \
            -install_name @rpath/GhosttyVT.framework/GhosttyVT -o "$library"
        device=$(xcrun simctl list devices available --json | ruby -rjson -e '
            runtimes = JSON.parse(STDIN.read).fetch("devices")
            phone = runtimes.select { |key, _| key.include?(".SimRuntime.iOS-") }
                            .values.flatten.find { |device| device["isAvailable"] && device["name"].start_with?("iPhone") }
            abort "No available iPhone simulator" unless phone
            puts phone.fetch("udid")
        ')
        xcrun simctl bootstatus "$device" -b
        for mode in replay workspace; do
            if [[ $mode == workspace ]]; then
                export TOGLE_NATIVE_ACCOUNT_URL=http://127.0.0.1:55431
                export TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY=sb_publishable_native_ci_fixture_only
                export TOGLE_NATIVE_RELAY_URL=ws://127.0.0.1:18787/v1
                marker='Native workspace loaded'
            else
                marker='Rendered Agent · 40 columns (allow)'
            fi
            bash "$root/native/android-replay/build-ios.sh" "$library" "" "$mode" simulator |
                tee "$output/ios-$mode-package.log"
            app=$(tail -n 1 "$output/ios-$mode-package.log")
            bundle=$(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' "$app/Info.plist")
            xcrun simctl install "$device" "$app"
            log="$output/ios-$mode.log"
            launch=$(xcrun simctl launch --stderr="$log" "$device" "$bundle")
            pid=${launch##*: }
            [[ "$pid" =~ ^[0-9]+$ ]]
            for _ in {1..25}; do
                kill -0 "$pid"
                if [[ -f "$log" ]] && grep -Fq "$marker" "$log"; then
                    break
                fi
                sleep 1
            done
            grep -Fq "$marker" "$log"
            xcrun simctl io "$device" screenshot "$output/ios-$mode.png"
            kill -0 "$pid"
            xcrun simctl terminate "$device" "$bundle"
        done
        ;;
    *)
        printf 'Unsupported Apple runtime target: %s\n' "$platform" >&2
        exit 2
        ;;
esac
