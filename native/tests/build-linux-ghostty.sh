#!/usr/bin/env bash
set -euo pipefail

output=${1:?Pass a directory for the Linux Ghostty build}
if [[ $(uname -s) != Linux || $(uname -m) != x86_64 ]]; then
    printf '%s\n' 'Build the Linux desktop fixture on x86-64 Linux.' >&2
    exit 2
fi
mkdir -p "$output"
cd "$output"
output=$(pwd -P)

download() {
    local url=$1 file=$2 checksum=$3
    curl --fail --silent --show-error --location --retry 3 --connect-timeout 15 --output "$file" "$url"
    printf '%s  %s\n' "$checksum" "$file" | sha256sum --check
}

# Mirror the checksums published with these Ghostty and Zig releases.
ghostty=https://release.files.ghostty.org/libghostty-vt/1.1.0
download "$ghostty/libghostty-vt-1.1.0.tar.gz" libghostty-vt-1.1.0.tar.gz \
    e6bc7f1299b57c74c61fbf8d8a05cc102974d0a848731dae568bb7a362eee570
download "$ghostty/libghostty-vt-1.1.0-deps.tar.gz" libghostty-vt-1.1.0-deps.tar.gz \
    a4165a3ad16193a0740eb77d1b1379d43cfd90f42d42a89bf74ce21794eb5ac8
zig=zig-x86_64-linux-0.17.1
download "https://ziglang.org/download/0.17.1/$zig.tar.xz" "$zig.tar.xz" \
    3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a

tar -xzf libghostty-vt-1.1.0.tar.gz
tar -xzf libghostty-vt-1.1.0-deps.tar.gz
tar -xJf "$zig.tar.xz"
cd libghostty-vt-1.1.0
ZIG_GLOBAL_CACHE_DIR="$output/zig-cache" "$output/$zig/zig" build \
    --system "$output/libghostty-vt-1.1.0-deps" --prefix "$output/install" \
    -Doptimize=ReleaseFast -Dcpu=baseline
test -s "$output/install/lib/libghostty-vt.so"
