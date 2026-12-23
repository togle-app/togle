#!/bin/sh
set -eu

native=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
. "$native/macos-release.sh"
channel=dev
if [ "${1:-}" = --channel ]; then
    channel=${2:?Choose beta or stable after --channel}
    shift 2
fi
[ "$#" -eq 3 ] || { printf '%s\n' 'Usage: pack-macos-app.sh [--channel beta|stable] <tag> <notarized-app> <output>' >&2; exit 2; }
mac_release_channel "$channel"
tag=$1
mac_release_channel_tag "$channel" "$tag" || mac_release_fail 'The release tag does not match the Native Mac channel.'
[ "$(uname -s)" = Darwin ] || mac_release_fail "Package the Native Mac app on macOS."
app=$(CDPATH='' cd -- "$2" && pwd -P)
output=$3

contents="$app/Contents"
[ -f "$contents/CodeResources" ] && [ ! -L "$contents/CodeResources" ] ||
    mac_release_fail "Staple the notarization ticket to the Native Mac app before packaging."
/usr/bin/codesign --verify --deep --strict "$app"
details=$(/usr/bin/codesign -dv --verbose=4 "$app" 2>&1)
printf '%s\n' "$details" | grep -q '^Authority=Developer ID Application:' ||
    mac_release_fail 'Use a Developer ID Application certificate for the Native Mac archive.'
/usr/bin/xcrun stapler validate "$app" >&2
mac_release_check_metadata "$app" "$channel" "$tag" >/dev/null

platform=$(/usr/bin/xcrun lipo -archs "$contents/MacOS/togle-native-terminal")
case "$platform" in
    arm64) arch=arm64 ;;
    x86_64) arch=x64 ;;
    *) mac_release_fail "Choose a single-architecture Native Mac app." ;;
esac
for path in "$contents/Helpers/togle-native-host" "$contents/Frameworks/libghostty-vt.dylib"; do
    [ "$(/usr/bin/xcrun lipo -archs "$path")" = "$platform" ] ||
        mac_release_fail "The Native Mac executable, helper and dylib must have the same architecture."
done

umask 077
mkdir -p -- "$output"
output=$(CDPATH='' cd -- "$output" && pwd -P)
temporary=$(mktemp -d "$output/.togle-native-pack.XXXXXXXX")
trap 'rm -f -- "$temporary/bundle.zip" "$temporary/files" "$temporary/files.index"; rmdir -- "$temporary"' EXIT
trap 'exit 1' HUP INT TERM
bundle="$output/Togle-Native-${tag#v}-$arch-mac.zip"
[ ! -e "$bundle" ] && [ ! -L "$bundle" ] || mac_release_fail "The Native Mac archive already exists."
# The stapled ticket and signature resources are ordinary files in this app bundle.
/usr/bin/ditto -c -k --norsrc --keepParent "$app" "$temporary/bundle.zip"
mac_release_index "$temporary/bundle.zip" "$temporary/files" "$channel"
ln -- "$temporary/bundle.zip" "$bundle"
printf '%s\n' "$bundle"
