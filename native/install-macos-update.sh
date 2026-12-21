#!/bin/sh
set -eu

if [ "$#" -lt 5 ] || [ "$#" -gt 6 ]; then
    printf '%s\n' 'Usage: install-macos-update.sh <tag> <manifest> <signature> <bundle> <trusted-app> [--launch]' >&2
    exit 2
fi
native=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
. "$native/macos-release.sh"
run=${6:-}
case "$run" in ''|--launch) ;; *) mac_release_fail "Use --launch to open the staged Native Mac app." ;; esac
[ "$(uname -s)" = Darwin ] || mac_release_fail "Install the Native Mac app on macOS."
case "$(uname -m)" in
    arm64) arch=arm64; platform=arm64 ;;
    x86_64) arch=x64; platform=x86_64 ;;
    *) mac_release_fail "Unsupported Native Mac release architecture." ;;
esac

verify_mac_app() (
    app=$1
    [ "${app##*/}" = "Togle Native Dev.app" ] ||
        mac_release_fail "Choose the signed Togle Native Dev app."
    [ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Contents/Info.plist")" = app.togle.native.dev ] ||
        mac_release_fail "The app has a different native Dev identifier."
    /usr/bin/codesign --verify --deep --strict "$app" ||
        mac_release_fail "The Native Mac app did not pass Apple code signature verification."
    if [ -x /usr/bin/syspolicy_check ]; then
        /usr/bin/syspolicy_check distribution "$app" >&2 ||
            mac_release_fail "The Native Mac app did not pass Apple distribution validation."
    else
        /usr/sbin/spctl --assess --type execute "$app" >&2 ||
            mac_release_fail "The Native Mac app did not pass Apple distribution validation."
    fi
    details=$(/usr/bin/codesign -dv --verbose=4 "$app" 2>&1)
    team=$(printf '%s\n' "$details" | sed -n 's/^TeamIdentifier=//p')
    printf '%s\n' "$team" | grep -Eq '^[A-Z0-9]{10}$' ||
        mac_release_fail "The Native Mac release needs a verified Developer ID."
    printf '%s\n' "$team"
)

trusted=$(CDPATH='' cd -- "$5" && pwd -P)
trusted_team=$(verify_mac_app "$trusted")
umask 077
cache="$HOME/Library/Application Support/Togle Native Dev/releases"
mkdir -p -- "$cache"
stage=$(mktemp -d "$cache/.install.XXXXXXXX")
held=
cleanup() {
    if [ -n "$held" ]; then rm -f -- "$held"; fi
    rm -rf -- "$stage"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
revision=$(mac_release_stage "$trusted/Contents/Helpers/togle-native-host" "$1" "$arch" "$2" "$3" "$4" "$stage")
candidate="$stage/published/Togle Native Dev.app"
[ "$(verify_mac_app "$candidate")" = "$trusted_team" ] ||
    mac_release_fail "The Native Mac bundle was signed by a different development team."
for file in MacOS/togle-native-terminal Helpers/togle-native-host Frameworks/libghostty-vt.dylib; do
    # file(1) can check the architecture on an installed Mac without Xcode.
    kind=$(LC_ALL=C /usr/bin/file -b "$candidate/Contents/$file")
    printf '%s\n' "$kind" | grep -Eq "^Mach-O 64-bit.*[[:space:]]$platform([[:space:],]|$)" ||
        mac_release_fail "The Mac app contains an incompatible executable or library."
done

lock="$cache/install.lock"
if [ -x /usr/bin/lockf ]; then
    installed=$(/usr/bin/lockf -k -t 10 "$lock" /bin/sh -c \
        '. "$1"; mac_release_publish "$2" "$3" "$4"' sh "$native/macos-release.sh" "$stage" "$cache" "$revision")
else
    /usr/bin/shlock -p "$$" -f "$lock" || mac_release_fail "Another Native Mac installation is running."
    held=$lock
    installed=$(mac_release_publish "$stage" "$cache" "$revision")
    rm -f -- "$held"
    held=
fi
[ "$(verify_mac_app "$installed")" = "$trusted_team" ] ||
    mac_release_fail "The staged Native Mac app no longer matches the verified signing team."
if [ "$run" = --launch ]; then
    /usr/bin/open -n "$installed"
fi
printf '%s\n' "$installed"
