#!/bin/sh
set -eu

native=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
cargo_target=${CARGO_TARGET_DIR:-"$native/target"}
case "$cargo_target" in
    /*) ;;
    *) cargo_target="$(pwd)/$cargo_target" ;;
esac
library=${TOGLE_GHOSTTY_VT:?Set TOGLE_GHOSTTY_VT to the verified Ghostty 1.1.0 library}
export TOGLE_GHOSTTY_VT="$library"
runtime=${XDG_RUNTIME_DIR:-${TMPDIR:-/tmp}}
endpoint=${TOGLE_NATIVE_DEV_SOCKET:-"$runtime/togle-native-dev-$(id -u)/host.sock"}
if [ -z "${TOGLE_NATIVE_DEV_SOCKET:-}" ] && [ -z "${TOGLE_NATIVE_DEV_DATA:-}" ] &&
    [ -S "$runtime/togle-native-dev/host.sock" ]; then
    endpoint="$runtime/togle-native-dev/host.sock"
fi

(
    cd "$native"
    features=togle-native-terminal/window
    if [ "${TOGLE_NATIVE_VOICE:-0}" = 1 ]; then
        features=togle-native-terminal/voice
    fi
    cargo build --locked -p togle-native-host -p togle-native-terminal --features "$features" --target-dir "$cargo_target"
)
host="$cargo_target/debug/togle-native-host"
client="$cargo_target/debug/togle-native-terminal"

if ! "$host" "$endpoint" list >/dev/null 2>&1; then
    log="$cargo_target/native-dev-host.log"
    nohup "$host" "$endpoint" serve >"$log" 2>&1 </dev/null &
    child=$!
    ticks=0
    until "$host" "$endpoint" list >/dev/null 2>&1; do
        ticks=$((ticks + 1))
        if [ "$ticks" -ge 40 ] || ! kill -0 "$child" 2>/dev/null; then
            printf '%s\n' "Native Dev host did not start. See $log." >&2
            exit 1
        fi
        sleep 0.2
    done
fi

exec "$client" "$library" workspace "$endpoint"
