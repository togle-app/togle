#!/bin/sh
set -eu

instance=${TOGLE_NATIVE_DEPLOY_INSTANCE:-}
case "$instance" in *[!a-z0-9-]*) printf '%s\n' "Invalid Native Dev instance." >&2; exit 1 ;; esac
[ "${#instance}" -le 24 ] || exit 1
name="togle-native-dev${instance:+-$instance}"
unit="$name-host.service"
control="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
runtime=${XDG_RUNTIME_DIR:?Run this from an SSH session as the target user}
socket="$runtime/$name/host.sock"

umask 077
base="${XDG_DATA_HOME:-$HOME/.local/share}/$name"
data="${XDG_STATE_HOME:-$HOME/.local/state}/$name"
pending="$base/pending"
if [ "${1:-}" = --status ]; then
    active=
    if [ -f "$base/current" ]; then
        read -r active <"$base/current"
    fi
    if [ -n "$active" ] && systemctl --user is-active --quiet "$unit"; then
        printf 'Active Native Dev revision %s\n' "$active"
    else
        printf '%s\n' 'Native Dev is stopped.'
    fi
    if [ -f "$pending" ]; then
        {
            if read -r waiting && read -r reason && [ "$waiting" != "$active" ]; then
                printf 'Staged Native Dev revision %s\n%s\n' "$waiting" "$reason"
            fi
        } 2>/dev/null <"$pending" || :
    fi
    exit 0
fi
mkdir -p "$base" "$control"
exec 9>"$base/deploy.lock"
flock -n 9 || { printf '%s\n' "Another Native Dev deployment is running." >&2; exit 1; }

fail() { printf '%s\n' "$*" >&2; exit 1; }
hash_ok() {
    [ "${#1}" -eq 64 ] || return 1
    case "$1" in *[!0123456789abcdef]*) return 1 ;; esac
}
file_revision() {
    printf '%s\n%s\n' "$1" "$2" | sha256sum | cut -d ' ' -f 1
}
save_pending() {
    printf '%s\n%s\n' "$revision" "$1" >"$base/pending.tmp" &&
        mv -f -- "$base/pending.tmp" "$pending"
}

wait_for_idle=false
if [ "${1:-}" = --wait ]; then
    wait_for_idle=true
    shift
    case "${1:-}" in
        --activate|--rollback) ;;
        *) fail "Use --wait with --activate or --rollback." ;;
    esac
fi
mode=${1:?Pass an artifact directory, --activate or --rollback}
current_revision=
if [ -f "$base/current" ]; then
    read -r current_revision <"$base/current"
    hash_ok "$current_revision" || fail "Invalid active revision record."
fi
if [ "$mode" = --rollback ]; then
    [ -n "$current_revision" ] && [ -f "$base/previous" ] || fail "No compatible rollback is recorded."
    read -r revision <"$base/previous"
    hash_ok "$revision" || fail "Invalid rollback revision record."
    artifact="$base/versions/$revision"
    read -r host_hash ghostty_hash <"$artifact/checksums"
else
    if [ "$mode" = --activate ]; then shift; fi
    incoming=${1:?Pass the directory with the Native Dev host and Ghostty library}
    host_hash=${2:?Pass the expected host SHA-256}
    ghostty_hash=${3:?Pass the expected Ghostty SHA-256}
    hash_ok "$host_hash" && hash_ok "$ghostty_hash" || fail "Enter lowercase SHA-256 hashes."
    (
        cd "$incoming"
        printf '%s  %s\n' "$host_hash" togle-native-host "$ghostty_hash" libghostty-vt.so |
            sha256sum --check --strict
    )
    revision=$(file_revision "$host_hash" "$ghostty_hash")
    artifact="$base/versions/$revision"
    mkdir -p "$artifact"
    if ! cmp -s "$incoming/togle-native-host" "$artifact/togle-native-host"; then
        install -m 0700 "$incoming/togle-native-host" "$artifact/togle-native-host"
    fi
    if ! cmp -s "$incoming/libghostty-vt.so" "$artifact/libghostty-vt.so"; then
        install -m 0600 "$incoming/libghostty-vt.so" "$artifact/libghostty-vt.so"
    fi
    printf '%s %s\n' "$host_hash" "$ghostty_hash" >"$artifact/checksums"
fi

verify_artifact() (
    cd "$artifact"
    printf '%s  %s\n' "$host_hash" togle-native-host "$ghostty_hash" libghostty-vt.so |
        sha256sum --check --strict
)
hash_ok "$host_hash" && hash_ok "$ghostty_hash" || fail "Invalid stored checksums."
[ "$(file_revision "$host_hash" "$ghostty_hash")" = "$revision" ] || fail "The stored revision does not match its checksums."
verify_artifact
if systemctl --user is-active --quiet "$unit"; then
    if [ "$current_revision" = "$revision" ]; then
        rm -f -- "$pending"
        printf '%s\n' "Native Dev revision $revision is already active."
        exit 0
    fi
    if [ "$mode" != --activate ] && [ "$mode" != --rollback ]; then
        save_pending "Use --activate to switch when the host is idle."
        printf '%s\n' "Native Dev is running. Staged revision $revision at $artifact."
        exit 0
    fi
fi

current="$control/$unit"
staged=$(mktemp "$control/.togle-native-dev-unit.XXXXXX")
backup=$(mktemp "$control/.togle-native-dev-backup.XXXXXX")
gate="$base/validating"
trap 'rm -f -- "$staged" "$backup"' EXIT
format=$("$artifact/togle-native-host" "$socket" store-format)
case "$format" in ''|*[!0-9]*) fail "Invalid candidate data format." ;; esac
key_compatible() {
    [ ! -e "$data/reach-headless-key" ] ||
        [ "$("$artifact/togle-native-host" "$socket" headless-key-format 2>/dev/null)" = private-file-v1 ]
}
key_compatible || fail "The candidate cannot open the headless device credential store."
shutdown_client="$artifact/togle-native-host"
if [ -n "$current_revision" ]; then
    current_host="$base/versions/$current_revision/togle-native-host"
    [ "$("$current_host" "$socket" store-format)" = "$format" ] ||
        fail "This update needs an explicit data migration before switching."
    shutdown_client="$current_host"
fi
if [ -f "$current" ]; then
    cp -p "$current" "$backup"
fi
if systemctl --user is-active --quiet "$unit"; then
    announced=
    while ! reason=$("$shutdown_client" "$socket" shutdown 2>&1); do
        reason=${reason#Error: }
        case "$reason" in
            'Host has active sessions'|'Device pairing is still in progress'|\
            'Codex sign-in is still in progress'|'An agent installation is running'|\
            'Meeting audio is still in progress'|'Paired meeting audio is still in progress'|\
            'Geni is still answering') ;;
            *) fail "Could not stop Native Dev safely. $reason" ;;
        esac
        if [ "$announced" != "$reason" ]; then
            save_pending "$reason"
            printf 'Native Dev update staged. %s\n' "$reason" >&2
            announced="$reason"
        fi
        "$wait_for_idle" || fail "Wait for active Native Dev work to finish."
        sleep 3
        verify_artifact >/dev/null
    done
    tries=0
    while systemctl --user is-active --quiet "$unit"; do
        tries=$((tries + 1))
        [ "$tries" -lt 40 ] || fail "The update is staged. Native Dev is still stopping."
        sleep 0.2
    done
    if ! key_compatible; then
        systemctl --user start "$unit"
        fail "The active host created a credential store that this candidate cannot open."
    fi
fi

cat >"$staged" <<UNIT
[Unit]
Description=Togle Native Dev session host

[Service]
Type=simple
Environment="TOGLE_GHOSTTY_VT=$artifact/libghostty-vt.so"
Environment="TOGLE_NATIVE_DEV_DATA=$data"
Environment="TOGLE_NATIVE_UPDATE_GATE=$gate"
Environment="TOGLE_NATIVE_HOST_REVISION=$revision"
Environment="TOGLE_NATIVE_HEADLESS=1"
EnvironmentFile=-$data/reach.env
RuntimeDirectory=$name
RuntimeDirectoryMode=0700
ExecStart="$artifact/togle-native-host" "%t/$name/host.sock" serve
Restart=on-failure

[Install]
WantedBy=default.target
UNIT
: >"$gate"
mv -f -- "$staged" "$current"
healthy() {
    status=$("$artifact/togle-native-host" "$socket" status 2>/dev/null) || return 1
    printf '%s' "$status" | grep -Fq "\"revision\":\"$revision\"" &&
        printf '%s' "$status" | grep -Fq "\"staged\":true"
}
restore_previous() {
    systemctl --user stop "$unit" || return 1
    if [ -s "$backup" ]; then
        cp -p "$backup" "$current" || return 1
    else
        rm -f -- "$current" || return 1
    fi
    systemctl --user daemon-reload || return 1
    rm -f -- "$gate" || return 1
    if [ -s "$backup" ]; then
        # A crash loop in the candidate can exhaust this unit's start limit.
        systemctl --user reset-failed "$unit" 2>/dev/null || :
        systemctl --user start "$unit" || return 1
    fi
}
if ! systemctl --user daemon-reload || ! systemctl --user start "$unit"; then
    restore_previous || fail "Activation failed. Native Dev needs review before it can restart."
    save_pending "Activation failed. Review the Native Dev service logs." || :
    fail "Activation failed. Restored the previous Native Dev service configuration."
fi
tries=0
until healthy; do
    tries=$((tries + 1))
    if [ "$tries" -ge 30 ] || systemctl --user is-failed --quiet "$unit"; then
        restore_previous || fail "The update failed its health check. Native Dev needs review before it can restart."
        save_pending "The candidate failed its health check. Review the Native Dev service logs." || :
        fail "The update failed its health check. Restored the previous Native Dev service configuration."
    fi
    sleep 0.2
done
if [ -n "$current_revision" ] && [ "$current_revision" != "$revision" ]; then
    printf '%s\n' "$current_revision" >"$base/previous.tmp"
    mv -f -- "$base/previous.tmp" "$base/previous"
fi
printf '%s\n' "$revision" >"$base/current.tmp"
mv -f -- "$base/current.tmp" "$base/current"
rm -f -- "$gate"
rm -f -- "$pending" || :
printf '%s\n' "Running Native Dev revision $revision on $socket"
