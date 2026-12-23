#!/bin/sh
set -eu

fail() { printf '%s\n' "$*" >&2; exit 1; }
hash_ok() { printf '%s\n' "$1" | grep -Eq '^[0-9a-f]{64}$'; }

program=$(readlink -f -- "$0")
base=${TOGLE_NATIVE_DESKTOP_INSTALL:-"${XDG_DATA_HOME:-$HOME/.local/share}/togle-native-dev-desktop"}
if [ "${program##*/}" = togle-native-dev ] && [ -z "${TOGLE_NATIVE_DESKTOP_INSTALL:-}" ]; then
    base=${program%/*}
fi
case "$base" in /*) ;; *) fail "Choose an absolute Native Desktop installation directory." ;; esac
umask 077
mkdir -p -- "$base"
base=$(CDPATH='' cd -- "$base" && pwd -P)
permissions=$(stat -c %a -- "$base")
[ "$(stat -c %u -- "$base")" = "$(id -u)" ] && [ "$((0$permissions & 022))" -eq 0 ] ||
    fail "Choose a Native Desktop installation directory that only you can write."
[ ! -L "$base/releases" ] || fail "The Native Desktop release directory is a link."
mkdir -p -- "$base/releases"
permissions=$(stat -c %a -- "$base/releases")
[ "$(stat -c %u -- "$base/releases")" = "$(id -u)" ] && [ "$((0$permissions & 022))" -eq 0 ] ||
    fail "The Native Desktop releases directory must be writable only by its owner."

bundle_revision() (
    [ ! -L "$1" ] && cd -- "$1" || exit 1
    for file in togle-native-terminal togle-native-host libghostty-vt.so; do
        [ -f "$file" ] && [ -s "$file" ] && [ ! -L "$file" ] || exit 1
    done
    digests=$(sha256sum -- togle-native-terminal togle-native-host libghostty-vt.so) || exit 1
    printf '%s\n' "$digests" | sha256sum | cut -d ' ' -f 1
)

check_release() {
    [ "$(bundle_revision "$base/releases/$1")" = "$1" ] ||
        fail "The installed Native Desktop release files have changed."
}

for record in "$base/install.lock" "$base/selected"; do
    [ ! -L "$record" ] && { [ ! -e "$record" ] || [ -f "$record" ]; } ||
        fail "The Native Desktop installation records must be regular files."
done
exec 9>"$base/install.lock"
flock -x 9
current=
previous=
if [ -f "$base/selected" ]; then
    read -r current previous extra <"$base/selected" || fail "Invalid Native Desktop installation record."
    hash_ok "$current" && { [ -z "$previous" ] || hash_ok "$previous"; } && [ -z "$extra" ] ||
        fail "Invalid Native Desktop installation record."
fi

mode=${1:---launch}
case "$mode" in
    --launch)
        [ "$#" -le 1 ] || fail "Use --launch to open the installed Native Desktop."
        [ -n "$current" ] || fail "Install a signed Native Desktop release first."
        check_release "$current"
        release="$base/releases/$current"
        runtime=${XDG_RUNTIME_DIR:-${TMPDIR:-/tmp}}
        endpoint=${TOGLE_NATIVE_DEV_SOCKET:-"$runtime/togle-native-dev-$(id -u)/host.sock"}
        legacy_endpoint="$runtime/togle-native-dev/host.sock"
        if [ -z "${TOGLE_NATIVE_DEV_SOCKET:-}" ] && [ -z "${TOGLE_NATIVE_DEV_DATA:-}" ] &&
            { [ -S "$legacy_endpoint" ] || [ -f "$legacy_endpoint.update.json" ]; }; then
            endpoint="$legacy_endpoint"
        fi
        exec 9>&-
        exec "$release/togle-native-terminal" dev-workspace "$release/togle-native-host" \
            "$release/libghostty-vt.so" "$base/hosts" "$endpoint"
        ;;
    --rollback)
        [ "$#" -eq 1 ] || fail "Use --rollback to select the previous installed Native Desktop release."
        [ -n "$previous" ] || fail "No previous Native Desktop release is installed."
        check_release "$previous"
        selection=$(mktemp -- "$base/.selection.XXXXXXXX")
        trap 'rm -f -- "$selection"' EXIT
        printf '%s %s\n' "$previous" "$current" >"$selection"
        mv -Tf -- "$selection" "$base/selected"
        printf '%s\n' "$base/togle-native-dev"
        exit 0
        ;;
    --signed|--signed-key) shift ;;
    *) fail "Use --signed <tag> <manifest> <signature> <bundle> [<trusted-host>], --launch or --rollback." ;;
esac

if [ "$mode" = --signed-key ]; then
    [ "$#" -eq 6 ] ||
        fail "Use --signed-key <tag> <manifest> <signature> <bundle> <pinned-key> <bundle-signature>."
else
    [ "$#" -ge 4 ] && [ "$#" -le 5 ] ||
        fail "Use --signed <tag> <manifest> <signature> <bundle> [<trusted-host>]."
fi
tag=$1
manifest=$2
signature=$3
case "$tag" in *[!a-z0-9.-]*) fail "Invalid release tag." ;; esac
printf '%s\n' "$tag" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-beta\.[0-9]+)?$' || fail "Invalid release tag."
case "$(uname -m)" in
    x86_64) arch=x64; elf_machine=62 ;;
    aarch64) arch=arm64; elf_machine=183 ;;
    *) fail "Unsupported Native Desktop architecture." ;;
esac
bundle=$4
name="Togle-Native-${tag#v}-linux-$arch-desktop.tar.gz"
[ "${bundle##*/}" = "$name" ] || fail "Choose the Native Desktop bundle for $tag and $arch."
trusted=
if [ -n "$current" ]; then
    [ "$mode" = --signed-key ] || [ "$#" -eq 4 ] ||
        fail "An installed Native Desktop release supplies the trusted verifier."
    check_release "$current"
    trusted="$base/releases/$current/togle-native-host"
elif [ "$mode" = --signed ]; then
    trusted=${5:-}
    case "$trusted" in /*) ;; *) fail "Pass the absolute path to an existing trusted Native host for the first install." ;; esac
    [ -f "$trusted" ] && [ -x "$trusted" ] || fail "The trusted Native host executable is unavailable."
fi

stage=$(mktemp -d -- "$base/.install.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
trap 'exit 1' HUP INT TERM
[ -f "$bundle" ] && [ "$(stat -Lc %s -- "$bundle")" -le 805306368 ] ||
    fail "The Native Desktop bundle is missing or too large."
cp -- "$bundle" "$stage/$name"
[ "$(stat -c %s -- "$stage/$name")" -le 805306368 ] || fail "The Native Desktop bundle is too large."

if [ "$mode" = --signed-key ]; then
    stage_input() (
        [ -s "$1" ] && [ -f "$1" ] && [ "$(stat -Lc %s -- "$1")" -le "$3" ] ||
            fail "The Native Desktop release verification file is missing or too large."
        cp -- "$1" "$2"
        [ -s "$2" ] && [ "$(stat -c %s -- "$2")" -le "$3" ] ||
            fail "The Native Desktop release verification file is missing or too large."
    )
    stage_input "$manifest" "$stage/update.json" 131072
    stage_input "$signature" "$stage/update.json.sig" 1024
    stage_input "$5" "$stage/release.pub" 16384
    stage_input "$6" "$stage/$name.sig" 1024
    manifest="$stage/update.json"
    signature="$stage/update.json.sig"
    # Authenticate the archive independently before extracting or executing its verifier.
    openssl dgst -sha256 -verify "$stage/release.pub" -signature "$signature" "$manifest" >/dev/null 2>&1 &&
        openssl dgst -sha256 -verify "$stage/release.pub" -signature "$stage/$name.sig" "$stage/$name" >/dev/null 2>&1 ||
        fail "Signature verification failed. The candidate was not installed."
fi

verify_bundle() {
    "$1" "$stage/verify.sock" verify-update "$manifest" "$signature" "$tag" "$stage/$name" >/dev/null
}
if [ -n "$trusted" ]; then
    verify_bundle "$trusted" || fail "Signature verification failed. The candidate was not installed."
fi

LC_ALL=C tar -tvzf "$stage/$name" --numeric-owner >"$stage/entries"
awk '
    NF != 6 || $1 !~ /^-/ || $3 !~ /^[0-9]+$/ || $3 <= 0 { bad = 1 }
    $6 == "togle-native-terminal" && $3 <= 536870912 { client++; next }
    $6 == "togle-native-host" && $3 <= 268435456 { host++; next }
    $6 == "libghostty-vt.so" && $3 <= 134217728 { library++; next }
    { bad = 1 }
    END { exit (bad || client != 1 || host != 1 || library != 1) }
' "$stage/entries" || fail "The signed bundle must contain only the Native Desktop client, host and Ghostty library."
mkdir -- "$stage/release"
check_elf() (
    header=$(od -An -v -N 20 -tu1 -- "$1") || exit 1
    # Linux x64 and ARM64 packages use 64-bit little-endian ELF files.
    set -- $header
    [ "$#" -eq 20 ] && [ "$1 $2 $3 $4 $5 $6 $7" = "127 69 76 70 2 1 1" ] &&
        [ "${19} ${20}" = "$elf_machine 0" ]
)
for file in togle-native-terminal togle-native-host libghostty-vt.so; do
    tar -xOzf "$stage/$name" -- "$file" >"$stage/release/$file"
    check_elf "$stage/release/$file" || fail "Incompatible ELF architecture in $file."
done
chmod 700 -- "$stage/release/togle-native-terminal" "$stage/release/togle-native-host"
if [ "$mode" = --signed-key ]; then
    verify_bundle "$stage/release/togle-native-host" ||
        fail "The Native Desktop host could not verify the signed release. The candidate was not installed."
fi
# Probe the verified host before it becomes the verifier for future updates.
format=$(TOGLE_NATIVE_DEV_DATA="$stage/workspace-check" timeout -k 2s 10s \
    "$stage/release/togle-native-host" "$stage/probe.sock" store-format 2>/dev/null) ||
    fail "The signed Native Desktop host could not start. The candidate was not installed."
case "$format" in
    ''|*[!0-9]*) fail "The signed Native Desktop host did not report a valid workspace format." ;;
esac
revision=$(bundle_revision "$stage/release")
hash_ok "$revision" || fail "Could not identify the verified Native Desktop release."
if [ -e "$base/releases/$revision" ] || [ -L "$base/releases/$revision" ]; then
    check_release "$revision"
else
    mv -T -- "$stage/release" "$base/releases/$revision"
fi
install -m 700 -- "$program" "$stage/launcher"
mv -Tf -- "$stage/launcher" "$base/togle-native-dev"
if [ "$current" != "$revision" ]; then
    printf '%s %s\n' "$revision" "$current" >"$stage/selected"
    mv -Tf -- "$stage/selected" "$base/selected"
fi
printf '%s\n' "$base/togle-native-dev"
