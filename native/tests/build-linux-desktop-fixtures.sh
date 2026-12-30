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
    local source=$1 destination=$2 key=native/release-key.pub
    local -a files=(native build/icon.ico)
    # The baseline is older than the move of the key, icons, fonts and skills into native/.
    if ! git -C "$source" cat-file -e "HEAD:$key" 2>/dev/null; then
        key=src/main/release-key.ts
        files+=(mobile/assets mobile/android/app/src/main/assets/fonts src/main/geni/skills
            src/main/runners/agent-packages.json "$key")
    fi
    # Embed the disposable key in private source copies. Keep separate Cargo
    # targets so the second revision cannot reuse the first revision's binaries.
    git -C "$source" archive HEAD "${files[@]}" | tar -x -C "$destination"
    cp "$output/signing/togle-release.pub" "$destination/$key"
    (
        cd "$destination/native"
        # The installer takes a window of up to 512 MB. Without optimization
        # the names of all functions alone can take as much.
        export CARGO_PROFILE_DEV_STRIP=symbols
        cargo build --locked --target-dir "$destination/target" \
            -p togle-native-host -p togle-native-terminal --features togle-native-terminal/window
    )
}

build_fixture "$baseline" "$output/previous"
build_fixture "$root" "$output/candidate"
