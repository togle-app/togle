#!/bin/sh
set -eu
umask 077

revision=$1
ghostty=$2
account=$3
public_key=$4
relay=$5
transfer=$6
case "$revision" in ''|*[!0-9a-f]*) exit 1 ;; esac
[ "${#revision}" -eq 64 ] || exit 1
if [ "$(uname -s)" != Linux ]; then
    printf '%s\n' 'The Native Dev VPS must run Linux.' >&2
    exit 1
fi

export TOGLE_NATIVE_DEPLOY_INSTANCE=workflow
# The Dev worker shows the agent sessions of this VPS and shares all its projects
# with the devices that have permission.
export TOGLE_NATIVE_FIND_AGENTS="${TOGLE_NATIVE_FIND_AGENTS:-1}"
export TOGLE_NATIVE_SHARE_ALL="${TOGLE_NATIVE_SHARE_ALL:-1}"
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
export DBUS_SESSION_BUS_ADDRESS="${DBUS_SESSION_BUS_ADDRESS:-unix:path=$XDG_RUNTIME_DIR/bus}"
name=togle-native-dev-$TOGLE_NATIVE_DEPLOY_INSTANCE
cache="${XDG_CACHE_HOME:-$HOME/.cache}/$name"
data="${XDG_STATE_HOME:-$HOME/.local/state}/$name"
if ! systemctl --user list-units --no-pager >/dev/null; then
    printf '%s\n' 'Start the Linux systemd user manager for this SSH user.' >&2
    exit 1
fi
if [ -L "$cache" ] || [ -L "$data" ]; then
    printf '%s\n' 'Choose regular Native Dev cache and state directories.' >&2
    exit 1
fi
mkdir -p "$cache" "$data"
exec 8>"$cache/sync.lock"
if ! flock -n 8; then
    printf '%s\n' 'A Native Dev sync is already running.' >&2
    exit 75
fi

incoming=$(mktemp -d "$cache/incoming.XXXXXXXX")
trap 'rm -rf -- "$incoming"' EXIT
trap 'exit 1' HUP INT TERM
record=$(cat "$cache/source-revision" 2>/dev/null || :)
if [ "$transfer" = upload ]; then
    mkdir "$incoming/source"
    tar -xzf - -C "$incoming/source"
    if [ "$record" != "$revision" ] || [ ! -f "$cache/source/native/deploy-linux.sh" ]; then
        if [ -d "$cache/source" ]; then mv -T -- "$cache/source" "$incoming/previous-source"; fi
        mv -T -- "$incoming/source" "$cache/source"
        printf '%s\n' "$revision" >"$incoming/revision"
        mv -f -- "$incoming/revision" "$cache/source-revision"
    fi
elif [ "$record" != "$revision" ] || [ ! -f "$cache/source/native/deploy-linux.sh" ]; then
    exit 76
fi

if [ -z "$ghostty" ]; then
    ghostty="$cache/ghostty-1.1.0/install/lib/libghostty-vt.so"
    if [ ! -s "$ghostty" ]; then
        if [ "$(uname -m)" != x86_64 ]; then
            printf '%s\n' 'Set TOGLE_NATIVE_VPS_GHOSTTY_VT to the verified Ghostty Linux library on this VPS.' >&2
            exit 1
        fi
        printf '%s\n' 'Building the verified Ghostty library for Native Dev.'
        bash "$cache/source/native/tests/build-linux-ghostty.sh" "$cache/ghostty-1.1.0"
    fi
fi
if [ ! -s "$ghostty" ]; then
    printf '%s\n' 'The Ghostty Linux library is missing on the VPS.' >&2
    exit 1
fi
if ! command -v cargo >/dev/null 2>&1; then
    export PATH="$HOME/.cargo/bin:$PATH"
fi
if ! command -v cargo >/dev/null 2>&1; then
    printf '%s\n' 'Install Rust 1.92 or later on the VPS.' >&2
    exit 1
fi

host="$cache/target/debug/togle-native-host"
if [ "$(cat "$cache/build-revision" 2>/dev/null || :)" != "$revision" ] || [ ! -x "$host" ]; then
    printf 'Building Rust Dev host %s on the VPS.\n' "$revision"
    (
        cd "$cache/source/native"
        # A user can provision OpenSSL headers for this workspace on a VPS without system build packages.
        if [ -z "${OPENSSL_DIR:-}${OPENSSL_INCLUDE_DIR:-}${OPENSSL_LIB_DIR:-}" ] &&
            [ -f "$cache/openssl/include/openssl/ssl.h" ] && [ -e "$cache/openssl/lib/libssl.so" ]; then
            export OPENSSL_DIR="$cache/openssl"
        fi
        # Without optimization a key typed on another device takes a second longer to show.
        CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}" \
            CARGO_PROFILE_DEV_OPT_LEVEL="${CARGO_PROFILE_DEV_OPT_LEVEL:-2}" \
            cargo build --locked --target-dir "$cache/target" -p togle-native-host \
            --features reach-setup,agent-install,voice-transcription
    )
    printf '%s\n' "$revision" >"$incoming/revision"
    mv -f -- "$incoming/revision" "$cache/build-revision"
fi

printf 'TOGLE_NATIVE_ACCOUNT_URL=%s\nTOGLE_NATIVE_ACCOUNT_PUBLIC_KEY=%s\nTOGLE_NATIVE_RELAY_URL=%s\n' \
    "$account" "$public_key" "$relay" >"$incoming/reach.env"
# A versioned EnvironmentFile keeps rollback and failed activation bound to the old configuration.
config_hash=$(sha256sum "$incoming/reach.env" | cut -d ' ' -f 1)
export TOGLE_NATIVE_DEV_REACH_ENV="$data/reach-$config_hash.env"
if ! cmp -s "$incoming/reach.env" "$TOGLE_NATIVE_DEV_REACH_ENV"; then
    config_stage=$(mktemp "$data/.reach.XXXXXXXX")
    cat "$incoming/reach.env" >"$config_stage"
    mv -f -- "$config_stage" "$TOGLE_NATIVE_DEV_REACH_ENV"
fi
mkdir "$incoming/artifact"
ln "$host" "$incoming/artifact/togle-native-host"
cp -- "$ghostty" "$incoming/artifact/libghostty-vt.so"
host_hash=$(sha256sum "$incoming/artifact/togle-native-host" | cut -d ' ' -f 1)
ghostty_hash=$(sha256sum "$incoming/artifact/libghostty-vt.so" | cut -d ' ' -f 1)
if sh "$cache/source/native/deploy-linux.sh" --activate "$incoming/artifact" "$host_hash" "$ghostty_hash" \
    >"$incoming/deploy.log" 2>&1; then
    # Keep the conventional file available for a manual rollback through deploy-linux.sh.
    if ! cmp -s "$incoming/reach.env" "$data/reach.env"; then
        config_stage=$(mktemp "$data/.reach.XXXXXXXX")
        cat "$incoming/reach.env" >"$config_stage"
        mv -f -- "$config_stage" "$data/reach.env"
    fi
    cat "$incoming/deploy.log"
    exit 0
fi
cat "$incoming/deploy.log" >&2
if grep -Fxq 'Wait for active Native Dev work to finish.' "$incoming/deploy.log"; then exit 75; fi
exit 1
