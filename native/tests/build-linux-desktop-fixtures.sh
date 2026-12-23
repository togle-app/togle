#!/usr/bin/env bash
set -euo pipefail
umask 077

baseline=$(cd "${1:?Pass the baseline checkout}" && pwd -P)
output=${2:?Pass a directory for the desktop fixture binaries}
root=$(cd "$(dirname "$0")/../.." && pwd -P)
mkdir -p "$output"
output=$(cd "$output" && pwd -P)
mkdir "$output/signing" "$output/previous" "$output/candidate"
node "$root/scripts/release-key.mjs" keygen "$output/signing"

build_fixture() {
    local source=$1 destination=$2
    # Embed the disposable key in private source copies. Keep separate Cargo
    # targets so the second revision cannot reuse the first revision's binaries.
    git -C "$source" archive HEAD native build/icon.ico mobile/assets \
        mobile/android/app/src/main/assets/fonts src/main/geni/skills \
        src/main/release-key.ts src/main/runners/agent-packages.json | tar -x -C "$destination"
    cp "$output/signing/togle-release.pub" "$destination/src/main/release-key.ts"
    (
        cd "$destination/native"
        cargo build --locked --target-dir "$destination/target" \
            -p togle-native-host -p togle-native-terminal --features togle-native-terminal/window
    )
}

build_fixture "$baseline" "$output/previous"
build_fixture "$root" "$output/candidate"
