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

ruby "$root/native/ghostty/fetch-apple.rb" "$output/ghostty-apple-1.1.0"
engine="$output/ghostty-apple-1.1.0/ghostty-vt.xcframework"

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
        TOGLE_NATIVE_MAC_SIGN_IDENTITY=- bash "$root/native/build-macos.sh" "$library" |
            tee "$output/macos-package.log"
        app=$(tail -n 1 "$output/macos-package.log")
        icon=$(/usr/libexec/PlistBuddy -c 'Print CFBundleIconFile' "$app/Contents/Info.plist")
        cmp "$root/build/icon.icns" "$app/Contents/Resources/$icon"
        host="$app/Contents/Helpers/togle-native-host"
        runtime=$(mktemp -d /tmp/togle-apple-XXXXXXXX)
        export HOME="$runtime/home"
        export TOGLE_NATIVE_DEV_DATA="$runtime/workspace"
        export TOGLE_NATIVE_DEV_SOCKET="$runtime/host.sock"
        export TOGLE_NATIVE_FIND_AGENTS=0 TOGLE_NATIVE_SHARE_ALL=0
        mkdir "$HOME"
        session=
        client_pid=
        close_desktop() {
            if [[ -n $client_pid ]]; then
                kill "$client_pid" 2>/dev/null || true
                wait "$client_pid" 2>/dev/null || true
                client_pid=
            fi
        }
        stop_desktop() {
            close_desktop
            if [[ -n $session ]]; then
                "$host" "$TOGLE_NATIVE_DEV_SOCKET" stop "$session" >/dev/null 2>&1 || true
            fi
            "$host" "$TOGLE_NATIVE_DEV_SOCKET" shutdown >/dev/null 2>&1 || true
            if [[ -f "$HOME/Library/Logs/Togle Native Dev/host.log" ]]; then
                cp "$HOME/Library/Logs/Togle Native Dev/host.log" "$output/macos-host.log" || true
            fi
            if [[ -f "$TOGLE_NATIVE_DEV_SOCKET.update.json" ]]; then
                cp "$TOGLE_NATIVE_DEV_SOCKET.update.json" "$output/macos-update-record.log" || true
            fi
            rm -rf -- "$runtime"
        }
        trap stop_desktop EXIT
        trap 'exit 1' HUP INT TERM
        open_desktop() {
            "$1/Contents/MacOS/togle-native-terminal" >>"$output/macos-window.log" 2>&1 &
            client_pid=$!
        }
        wait_desktop() {
            local label=$1
            shift
            for _ in {1..30}; do
                kill -0 "$client_pid" || break
                if "$@"; then
                    return
                fi
                sleep 1
            done
            printf 'Could not verify %s. See %s.\n' "$label" "$output/macos-window.log" >&2
            return 1
        }
        host_revision() {
            "$host" "$TOGLE_NATIVE_DEV_SOCKET" status 2>/dev/null |
                ruby -rjson -e '
                    data = JSON.parse(STDIN.read).fetch("data")
                    exit(data["revision"] == ARGV.fetch(0) && data["staged"] == false)
                ' "$1" 2>/dev/null
        }
        committed_host() {
            host_revision "$1" && ruby -rjson -e '
                record = JSON.parse(File.read(ARGV.fetch(0)))
                exit(record["pending"] == "" && record.dig("current", "revision") == ARGV.fetch(1))
            ' "$TOGLE_NATIVE_DEV_SOCKET.update.json" "$1" 2>/dev/null
        }
        pending_upgrade() {
            ruby -rjson -e '
                record = JSON.parse(File.read(ARGV.fetch(0)))
                exit(record["pending"] == ARGV.fetch(1) && record.dig("current", "revision") == ARGV.fetch(2) &&
                     record["reason"] == "Host has active sessions")
            ' "$TOGLE_NATIVE_DEV_SOCKET.update.json" "$candidate_revision" "$revision" 2>/dev/null
        }
        workspace_request() {
            ruby -rjson -rsocket -rtimeout -e '
                request = JSON.generate(version: 1, action: JSON.parse(ARGV.fetch(1)))
                Timeout.timeout(4) do
                  UNIXSocket.open(ARGV.fetch(0)) do |socket|
                    socket.write([request.bytesize].pack("V"))
                    socket.write(request)
                    size = socket.read(4).unpack1("V")
                    reply = JSON.parse(socket.read(size))
                    abort reply.fetch("data").to_s if reply["result"] == "error"
                    puts JSON.generate(reply.fetch("data"))
                  end
                end
            ' "$TOGLE_NATIVE_DEV_SOCKET" "$1"
        }
        shell_visible() {
            "$host" "$TOGLE_NATIVE_DEV_SOCKET" screen "$session" 2>/dev/null |
                grep -q 'TOGLE_APPLE_RUNTIME_SHELL'
        }

        revision=$(cat "$app/Contents/Resources/native-revision")
        candidate_revision=$(printf 'Apple runtime update %s\n' "$revision" | shasum -a 256 | cut -d ' ' -f 1)
        candidate="$runtime/update/Togle Native Dev.app"
        mkdir "$runtime/update"
        /usr/bin/ditto "$app" "$candidate"
        printf '%s\n' "$candidate_revision" >"$candidate/Contents/Resources/native-revision"
        /usr/bin/codesign --force --sign - "$candidate"
        /usr/bin/codesign --verify --deep --strict "$candidate"

        open_desktop "$app"
        wait_desktop 'the installed host' committed_host "$revision"
        sleep 2
        kill -0 "$client_pid"
        task=$(workspace_request '{"action":"save_task","title":"Native Mac fixture task","notes":"Before upgrade","done":false}')
        started=$("$host" "$TOGLE_NATIVE_DEV_SOCKET" start "$runtime" /bin/sh -c \
            'printf "%s\n" TOGLE_APPLE_RUNTIME_SHELL; exec sleep 180')
        read -r session _ <<<"$started"
        [[ "$session" =~ ^[0-9]+$ ]]
        close_desktop
        open_desktop "$app"
        wait_desktop 'the original Ghostty terminal' shell_visible
        printf '%s\n' 'The macOS desktop reopened the original Ghostty terminal.'

        close_desktop
        open_desktop "$candidate"
        wait_desktop 'a deferred host update' pending_upgrade
        host_revision "$revision"
        "$host" "$TOGLE_NATIVE_DEV_SOCKET" list | grep -Fxq -- "$started"
        shell_visible
        "$host" "$TOGLE_NATIVE_DEV_SOCKET" stop "$session"
        session=
        wait_desktop 'idle activation of the candidate host' committed_host "$candidate_revision"
        update_task=$(ruby -rjson -e '
            task = JSON.parse(ARGV.fetch(0))
            puts JSON.generate(action: "save_task", id: task.fetch("id"), version: task.fetch("version"),
                               title: task.fetch("title"), notes: "Edited after the upgrade", done: true)
        ' "$task")
        saved_task=$(workspace_request "$update_task")

        close_desktop
        open_desktop "$app"
        wait_desktop 'rollback to the installed host' committed_host "$revision"
        tasks=$(workspace_request '{"action":"tasks"}')
        ruby -rjson -e '
            abort "Rollback did not retain the task edit" unless JSON.parse(ARGV.fetch(0)) == [JSON.parse(ARGV.fetch(1))]
        ' "$tasks" "$saved_task"
        printf '%s\n' 'The macOS host deferred a busy update, switched when idle, and retained the task edit through rollback.'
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
            icon=$(/usr/libexec/PlistBuddy -c 'Print CFBundleIcons:CFBundlePrimaryIcon:CFBundleIconName' "$app/Info.plist")
            [[ $icon == AppIcon && -s "$app/Assets.car" ]]
            if [[ $mode == workspace ]]; then
                # An app can open the sign-in form even when it cannot save the session.
                executable="$app/TogleNativeReplay"
                xcrun otool -l "$executable" >"$output/ios-workspace-sections.log"
                for section in __entitlements __ents_der; do
                    grep -Eq "sectname $section$" "$output/ios-workspace-sections.log"
                done
                LC_ALL=C grep -aFq '<key>keychain-access-groups</key>' "$executable"
                LC_ALL=C grep -aFq "TOGLEDEV01.$bundle" "$executable"
            fi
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
