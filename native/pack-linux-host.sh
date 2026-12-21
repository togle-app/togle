#!/bin/sh
set -eu

kind=host
if [ "${1:-}" = --desktop ]; then
    kind=desktop
    shift
fi
tag=${1:?Pass the release tag}
artifacts=${2:?Pass the Linux directory with the native host and Ghostty library}
output=${3:?Pass the output directory}
[ "$#" -eq 3 ] || exit 2
case "$tag" in *[!a-z0-9.-]*) printf '%s\n' 'Invalid release tag.' >&2; exit 2 ;; esac
printf '%s\n' "$tag" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-beta\.[0-9]+)?$' ||
    { printf '%s\n' 'Invalid release tag.' >&2; exit 2; }
case "$(uname -m)" in
    x86_64) architecture=x64 ;;
    aarch64) architecture=arm64 ;;
    *) printf '%s\n' 'Unsupported Linux host architecture.' >&2; exit 2 ;;
esac
set -- togle-native-host libghostty-vt.so
[ "$kind" != desktop ] || set -- "$@" togle-native-terminal
for file do
    if [ ! -f "$artifacts/$file" ] || [ ! -s "$artifacts/$file" ] || [ -L "$artifacts/$file" ]; then
        printf 'Missing regular artifact %s\n' "$artifacts/$file" >&2
        exit 1
    fi
done
mkdir -p -- "$output"
bundle="$output/Togle-Native-${tag#v}-linux-$architecture-$kind.tar.gz"
stage=$(mktemp -- "$output/.togle-native-host.XXXXXXXX")
trap 'rm -f -- "$stage"' EXIT
tar -czf "$stage" -C "$artifacts" -- "$@"
ln -T -- "$stage" "$bundle"
printf '%s\n' "$bundle"
