#!/bin/sh
set -eu

library=${1:?Pass the verified Ghostty 1.1.0 macOS dylib}
library=$(CDPATH='' cd -- "$(dirname -- "$library")" && pwd)/$(basename -- "$library")
run=${2:-}
case "$run" in
    ''|--launch|--distribution) ;;
    *) printf '%s\n' 'Use --launch to open the Dev bundle or --distribution to build for notarization.' >&2; exit 2 ;;
esac
native=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
cache=${CARGO_TARGET_DIR:-"$native/target"}
case "$cache" in
    /*) ;;
    *) cache="$(pwd)/$cache" ;;
esac
target="${TOGLE_NATIVE_MAC_TARGET:-$(uname -m)-apple-darwin}"
case "$target" in
    arm64-apple-darwin|aarch64-apple-darwin) target=aarch64-apple-darwin; arch=arm64 ;;
    x86_64-apple-darwin) arch=x86_64 ;;
    *) printf '%s\n' 'Choose a supported macOS Rust target.' >&2; exit 2 ;;
esac
xcrun lipo -verify_arch "$arch" "$library"
identity=${TOGLE_NATIVE_MAC_SIGN_IDENTITY:--}
if [ "$run" = --distribution ] && [ "$identity" = - ]; then
    printf '%s\n' 'Set TOGLE_NATIVE_MAC_SIGN_IDENTITY to a Developer ID Application identity.' >&2
    exit 2
fi
distribution=false
if [ "$run" = --distribution ]; then distribution=true; fi
sign_bundle_file() {
    target=$1
    shift
    if "$distribution"; then
        /usr/bin/codesign --force --timestamp --options runtime --sign "$identity" "$@" "$target"
    else
        /usr/bin/codesign --force --sign "$identity" "$target"
    fi
}
verify_distribution_identity() {
    if "$distribution"; then
        if ! /usr/bin/codesign -dv --verbose=4 "$1" 2>&1 | grep -q '^Authority=Developer ID Application:'; then
            printf '%s\n' 'Use a Developer ID Application certificate for a distribution build.' >&2
            exit 1
        fi
    fi
}

(
    cd "$native"
    cargo build --locked -p togle-native-terminal -p togle-native-host \
        --features togle-native-terminal/voice --target "$target" --target-dir "$cache"
)
bin="$cache/$target/debug"
revision=$(
    { shasum -a 256 "$bin/togle-native-host" "$bin/togle-native-terminal" "$library" "$0"; printf '%s\n' "$identity" "$distribution"; } |
        shasum -a 256 | cut -d ' ' -f 1
)
parent="$cache/macos-dev/$revision"
app="$parent/Togle Native Dev.app"
if [ ! -d "$app" ]; then
    mkdir -p "$parent"
    lock="$parent/.packaging.lock"
    if ! mkdir "$lock"; then
        printf '%s\n' 'This Native Dev revision is already being packaged.' >&2
        exit 1
    fi
    trap 'rmdir "$lock"' EXIT
    temporary=$(mktemp -d "$parent/.build.XXXXXXXX")
    trap 'rm -rf -- "$temporary"; rmdir "$lock"' EXIT
    staged="$temporary/Togle Native Dev.app"
    contents="$staged/Contents"
    mkdir -p "$contents/MacOS" "$contents/Helpers" "$contents/Frameworks" "$contents/Resources"
    cp "$bin/togle-native-terminal" "$contents/MacOS/togle-native-terminal"
    cp "$bin/togle-native-host" "$contents/Helpers/togle-native-host"
    cp "$library" "$contents/Frameworks/libghostty-vt.dylib"
    printf '%s\n' "$revision" >"$contents/Resources/native-revision"
    cat >"$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key><string>app.togle.native.dev</string>
    <key>CFBundleExecutable</key><string>togle-native-terminal</string>
    <key>CFBundleName</key><string>Togle Native Dev</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleVersion</key><string>1</string>
    <key>CFBundleShortVersionString</key><string>0.1.0</string>
    <key>NSMicrophoneUsageDescription</key><string>Record audio only when you start dictation or meeting audio.</string>
</dict>
</plist>
PLIST
    /usr/bin/plutil -lint "$contents/Info.plist"
    sign_bundle_file "$contents/Frameworks/libghostty-vt.dylib"
    if "$distribution"; then
        audio_entitlements="$temporary/audio-input.plist"
        cat >"$audio_entitlements" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>com.apple.security.device.audio-input</key>
    <true/>
</dict>
</plist>
PLIST
        /usr/bin/plutil -lint "$audio_entitlements"
        sign_bundle_file "$contents/Helpers/togle-native-host" --entitlements "$audio_entitlements"
    else
        sign_bundle_file "$contents/Helpers/togle-native-host"
    fi
    sign_bundle_file "$staged"
    /usr/bin/codesign --verify --deep --strict "$staged"
    verify_distribution_identity "$staged"
    if [ ! -d "$app" ]; then
        mv "$staged" "$app"
    fi
fi
/usr/bin/codesign --verify --deep --strict "$app"
if [ "$run" = --launch ]; then
    open -n "$app"
fi
printf '%s\n' "$app"
