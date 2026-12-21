#!/bin/sh
set -eu

case "${1:-}" in
    '') [ "$#" -eq 0 ] || exit 2 ;;
    --host-revision) [ "$#" -eq 2 ] || exit 2; shift ;;
    *) printf '%s\n' 'Usage: dev.sh [--host-revision <cached revision>]' >&2; exit 2 ;;
esac

native=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
cargo_target=${CARGO_TARGET_DIR:-"$native/target"}
case "$cargo_target" in
    /*) ;;
    *) cargo_target="$(pwd)/$cargo_target" ;;
esac
library=${TOGLE_GHOSTTY_VT:-}
if [ "$#" -eq 0 ] && [ -z "$library" ]; then
    printf '%s\n' 'Set TOGLE_GHOSTTY_VT to the verified Ghostty 1.1.0 library.' >&2
    exit 2
fi
runtime=${XDG_RUNTIME_DIR:-${TMPDIR:-/tmp}}
endpoint=${TOGLE_NATIVE_DEV_SOCKET:-"$runtime/togle-native-dev-$(id -u)/host.sock"}
legacy_endpoint="$runtime/togle-native-dev/host.sock"
if [ -z "${TOGLE_NATIVE_DEV_SOCKET:-}" ] && [ -z "${TOGLE_NATIVE_DEV_DATA:-}" ] &&
    { [ -S "$legacy_endpoint" ] || [ -f "$legacy_endpoint.update.json" ]; }; then
    endpoint="$legacy_endpoint"
fi

host="$cargo_target/debug/togle-native-host"
client="$cargo_target/debug/togle-native-terminal"
if [ "$#" -eq 0 ] || [ ! -x "$client" ]; then
    (
        cd "$native"
        features=togle-native-terminal/window
        if [ "${TOGLE_NATIVE_VOICE:-0}" = 1 ]; then
            features=togle-native-terminal/voice
        fi
        cargo build --locked -p togle-native-host -p togle-native-terminal --features "$features" --target-dir "$cargo_target"
    )
fi

exec "$client" dev-workspace "$host" "$library" "$cargo_target/unix-dev-hosts" "$endpoint" "$@"
