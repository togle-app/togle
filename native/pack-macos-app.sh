#!/bin/sh
set -eu

[ "$#" -eq 3 ] || { printf '%s\n' 'Usage: pack-macos-app.sh <tag> <notarized-app> <output>' >&2; exit 2; }
native=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
. "$native/macos-release.sh"
tag=$1
mac_release_tag "$tag" || mac_release_fail "Invalid release tag."
[ "$(uname -s)" = Darwin ] || mac_release_fail "Package the Native Mac app on macOS."
app=$(CDPATH='' cd -- "$2" && pwd -P)
[ "${app##*/}" = "Togle Native Dev.app" ] || mac_release_fail "Choose the notarized Togle Native Dev app."
output=$3

contents="$app/Contents"
[ -f "$contents/CodeResources" ] && [ ! -L "$contents/CodeResources" ] ||
    mac_release_fail "Staple the notarization ticket to the Native Mac app before packaging."
/usr/bin/codesign --verify --deep --strict "$app"
/usr/bin/xcrun stapler validate "$app" >&2
[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$contents/Info.plist")" = app.togle.native.dev ] ||
    mac_release_fail "The app has a different native Dev identifier."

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
mac_release_index "$temporary/bundle.zip" "$temporary/files"
ln -- "$temporary/bundle.zip" "$bundle"
printf '%s\n' "$bundle"
