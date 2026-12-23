#!/usr/bin/env bash
set -euo pipefail
umask 077

host=$(realpath "${1:?Pass a compiled Native Linux host}")
ghostty=$(realpath "${2:?Pass the Linux Ghostty library}")
checkout=$(cd "$(dirname "$0")/../.." && pwd -P)
fixture=$(mktemp -d)
name=togle-native-dev-workflow
unit="$name-host.service"
unit_file="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/$unit"
runtime="${XDG_RUNTIME_DIR:?Run with a systemd user manager}/$name"
server_pid=

cleanup() {
    local outcome=$?
    if [[ $outcome -ne 0 && -f $fixture/server.log ]]; then
        sudo -n tail -n 30 "$fixture/server.log" >&2 || true
    fi
    if [[ -n $server_pid ]]; then
        sudo -n kill "$server_pid" 2>/dev/null || true
    fi
    if [[ ! -L $unit_file && -f $unit_file ]] &&
        grep -Fxq "Environment=\"TOGLE_NATIVE_DEV_DATA=$fixture/state/$name\"" "$unit_file"; then
        systemctl --user stop "$unit"
        rm -- "$unit_file"
        systemctl --user daemon-reload
    fi
    rm -rf -- "$fixture"
}
trap cleanup EXIT
if [[ $(systemctl --user show -p LoadState --value "$unit") != not-found ||
      -e $unit_file || -L $unit_file || -e $runtime || -L $runtime ]]; then
    printf '%s\n' 'Use a disposable Linux user with no Native Dev workflow service.' >&2
    exit 1
fi

mkdir -p "$fixture/bin" "$fixture/checkout/native" "$fixture/checkout/scripts"
cp "$checkout/native/deploy-linux.sh" "$fixture/checkout/native/"
cp "$checkout/scripts/dev-native-host.sh" "$fixture/checkout/scripts/"
printf '[workspace]\n' >"$fixture/checkout/native/Cargo.toml"
git -C "$fixture/checkout" init -q
ssh-keygen -q -N '' -t ed25519 -f "$fixture/client"
ssh-keygen -q -N '' -t ed25519 -f "$fixture/server"
port=$(python3 - <<'PY'
import socket
with socket.socket() as listener:
    listener.bind(("127.0.0.1", 0))
    print(listener.getsockname()[1])
PY
)
printf '[127.0.0.1]:%s %s\n' "$port" "$(cat "$fixture/server.pub")" >"$fixture/known_hosts"

# Use the existing compiled test binary so this test isolates SSH and systemd.
cat >"$fixture/bin/cargo" <<'SH'
#!/bin/sh
set -eu
while [ "$1" != --target-dir ]; do shift; done
mkdir -p "$2/debug"
install -m 700 "$TOGLE_TEST_HOST" "$2/debug/togle-native-host"
SH
cat >"$fixture/bin/ssh" <<SH
#!/bin/sh
exec /usr/bin/ssh -F "$fixture/client.conf" "\$@"
SH
chmod 700 "$fixture/bin/cargo" "$fixture/bin/ssh"
cat >"$fixture/server.conf" <<CONF
ListenAddress 127.0.0.1
Port $port
HostKey $fixture/server
PidFile $fixture/server.pid
AuthorizedKeysFile $fixture/client.pub
StrictModes no
PasswordAuthentication no
KbdInteractiveAuthentication no
UsePAM yes
PermitRootLogin no
AllowUsers $(id -un)
SetEnv PATH=$fixture/bin:/usr/bin:/bin XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR XDG_CONFIG_HOME=${XDG_CONFIG_HOME:-$HOME/.config} XDG_CACHE_HOME=$fixture/cache XDG_DATA_HOME=$fixture/data XDG_STATE_HOME=$fixture/state TOGLE_TEST_HOST=$host TOGLE_NATIVE_FIND_AGENTS=0 TOGLE_NATIVE_SHARE_ALL=0
CONF
cat >"$fixture/client.conf" <<CONF
Host fixture
    HostName 127.0.0.1
    Port $port
    IdentityFile $fixture/client
    IdentitiesOnly yes
    GlobalKnownHostsFile /dev/null
    UserKnownHostsFile $fixture/known_hosts
    StrictHostKeyChecking yes
CONF

sudo -n /usr/sbin/sshd -f "$fixture/server.conf" -E "$fixture/server.log"
server_pid=$(cat "$fixture/server.pid")
export PATH="$fixture/bin:$PATH"
if [[ ${3:-} == --check-ssh ]]; then
    ssh -o BatchMode=yes fixture true
    printf '%s\n' 'The isolated loopback SSH server accepted its fixture key.'
    exit 0
fi
export TOGLE_DEV_ACCOUNT_URL=http://127.0.0.1:55431
export TOGLE_DEV_ACCOUNT_KEY=sb_publishable_native_ssh_fixture
export TOGLE_DEV_RELAY=ws://127.0.0.1:18787/v1
export TOGLE_NATIVE_VPS_GHOSTTY_VT=$ghostty
export TOGLE_TEST_CHECKOUT="$fixture/checkout"
cd "$checkout"
node --disable-warning=MODULE_TYPELESS_PACKAGE_JSON --experimental-strip-types --input-type=module <<'JS'
import { syncNativeHost, nativeHostCli } from './scripts/dev-native-vps.mjs'
await syncNativeHost('fixture', { root: process.env.TOGLE_TEST_CHECKOUT })
await nativeHostCli('fixture', ['status'])
JS
systemctl --user is-active --quiet "$unit"
printf '%s\n' 'Rust Dev source sync and host commands passed over loopback SSH with real systemd.'
