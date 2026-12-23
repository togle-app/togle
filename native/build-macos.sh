#!/bin/sh
set -eu

native=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
. "$native/macos-release.sh"
library=${1:?Pass the verified Ghostty 1.1.0 macOS dylib}
run=${2:-}
case "$run" in
    ''|--launch|--distribution) ;;
    *) printf '%s\n' 'Use --launch to open the Dev bundle or --distribution to build for notarization.' >&2; exit 2 ;;
esac
channel=dev
version=0.1.0
build=1
tag_entry=
profile=debug
if [ "$#" -gt 2 ]; then
    [ "$#" -eq 7 ] && [ "$run" = --distribution ] ||
        mac_release_fail 'Use --distribution --channel beta|stable <release-tag> <build-version> <previous-build-version>.'
fi
if [ "$#" -eq 7 ]; then
    [ "$3" = --channel ] || mac_release_fail 'Choose a macOS distribution channel with --channel.'
    channel=$4
    case "$channel" in beta|stable) ;; *) mac_release_fail 'Choose beta or stable for the distribution channel.' ;; esac
    tag=$5
    mac_release_channel_tag "$channel" "$tag" || mac_release_fail 'The release tag does not match the Native Mac channel.'
    build=$6
    mac_release_newer_build "$build" "$7" || mac_release_fail 'Choose a build version newer than the previous published build.'
    version=$(mac_release_short_version "$tag")
    tag_entry="<key>TogleReleaseTag</key><string>$tag</string>"
    profile=release
fi
mac_release_channel "$channel"
library=$(CDPATH='' cd -- "$(dirname -- "$library")" && pwd)/$(basename -- "$library")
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
xcrun lipo "$library" -verify_arch "$arch"
identity=${TOGLE_NATIVE_MAC_SIGN_IDENTITY:--}
if [ "$run" = --distribution ] && [ "$identity" = - ]; then
    printf '%s\n' 'Set TOGLE_NATIVE_MAC_SIGN_IDENTITY to a Developer ID Application identity.' >&2
    exit 2
fi
distribution=false
if [ "$run" = --distribution ]; then distribution=true; fi
sign_bundle_file() {
    file=$1
    shift
    if "$distribution"; then
        /usr/bin/codesign --force --timestamp --options runtime --sign "$identity" "$@" "$file"
    else
        /usr/bin/codesign --force --sign "$identity" "$file"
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
    set --
    if [ "$profile" = release ]; then set -- --release; fi
    cargo build --locked -p togle-native-terminal -p togle-native-host \
        --features togle-native-terminal/voice --target "$target" --target-dir "$cache" "$@"
)
bin="$cache/$target/$profile"
icon="$native/../build/icon.icns"
revision=$(
    { shasum -a 256 "$bin/togle-native-host" "$bin/togle-native-terminal" "$library" "$icon" "$0" "$native/macos-release.sh"
      printf '%s\n' "$identity" "$distribution" "$channel" "$version" "$build" "$tag_entry"; } |
        shasum -a 256 | cut -d ' ' -f 1
)
parent="$cache/macos-$channel/$revision"
app="$parent/$mac_app_name.app"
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
    staged="$temporary/$mac_app_name.app"
    contents="$staged/Contents"
    mkdir -p "$contents/MacOS" "$contents/Helpers" "$contents/Frameworks" "$contents/Resources"
    cp "$bin/togle-native-terminal" "$contents/MacOS/togle-native-terminal"
    cp "$bin/togle-native-host" "$contents/Helpers/togle-native-host"
    cp "$library" "$contents/Frameworks/libghostty-vt.dylib"
    cp "$icon" "$contents/Resources/Togle.icns"
    printf '%s\n' "$revision" >"$contents/Resources/native-revision"
    if [ "$channel" != dev ]; then printf '%s\n' "$channel" >"$contents/Resources/native-channel"; fi
    cat >"$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key><string>$mac_bundle_id</string>
    <key>CFBundleExecutable</key><string>togle-native-terminal</string>
    <key>CFBundleIconFile</key><string>Togle.icns</string>
    <key>CFBundleName</key><string>$mac_app_name</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleVersion</key><string>$build</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    $tag_entry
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
verify_distribution_identity "$app"
mac_release_check_metadata "$app" "$channel" "${tag:-}" >/dev/null
if [ "$run" = --launch ]; then
    open -n "$app"
fi
printf '%s\n' "$app"
