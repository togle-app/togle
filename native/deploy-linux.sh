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
current="$control/$unit"
gate="$base/validating"
activation="$base/activation"

fail() { printf '%s\n' "$*" >&2; exit 1; }
hash_ok() {
    [ "${#1}" -eq 64 ] || return 1
    case "$1" in *[!0123456789abcdef]*) return 1 ;; esac
}
reach_env="$data/reach.env"
if [ -n "${TOGLE_NATIVE_DEV_REACH_ENV:-}" ]; then
    reach_env=$TOGLE_NATIVE_DEV_REACH_ENV
    case "$reach_env" in "$data"/reach-*.env) ;; *) fail "Use a versioned Dev service configuration from the workspace." ;; esac
    config_hash=${reach_env#"$data/reach-"}
    config_hash=${config_hash%.env}
    hash_ok "$config_hash" && [ -f "$reach_env" ] && [ ! -L "$reach_env" ] ||
        fail "The Dev service configuration is unavailable."
    printf '%s  %s\n' "$config_hash" "$reach_env" | sha256sum --check --strict --status ||
        fail "The Dev service configuration has changed."
fi
file_revision() {
    printf '%s\n%s\n' "$1" "$2" | sha256sum | cut -d ' ' -f 1
}
save_pending() {
    printf '%s\n%s\n' "$revision" "$1" >"$base/pending.tmp" &&
        mv -f -- "$base/pending.tmp" "$pending"
}
read_revision() {
    if [ -f "$base/$1" ]; then
        read -r value <"$base/$1" && hash_ok "$value" || fail "Invalid Native Dev $1 revision record."
        printf '%s\n' "$value"
    fi
}
write_revision() {
    if [ -n "$2" ]; then
        printf '%s\n' "$2" >"$base/$1.tmp" &&
            mv -f -- "$base/$1.tmp" "$base/$1"
    else
        rm -f -- "$base/$1"
    fi
}
host_status() {
    [ -n "$1" ] && "$base/versions/$1/togle-native-host" "$socket" status 2>/dev/null
}
matches_host() {
    info=$(host_status "$1") &&
        printf '%s' "$info" | grep -Fq "\"revision\":\"$1\"" &&
        printf '%s' "$info" | grep -Fq "\"staged\":$2"
}
wait_for_host() {
    # The first start of a version copies the data before it answers. That takes
    # as long as the disk needs.
    attempts=0
    copying=0
    until matches_host "$1" "$2"; do
        if [ -d "$data/data-before-update.partial" ]; then
            attempts=0
            copying=$((copying + 1))
            [ "$copying" -ne 10 ] ||
                printf '%s\n' 'Togle copies your data before this update. This can take a minute.'
        fi
        attempts=$((attempts + 1))
        if [ "$attempts" -ge 600 ] || systemctl --user is-failed --quiet "$unit"; then
            return 1
        fi
        sleep 0.2
    done
}
read_activation() {
    {
        read -r target_revision && read -r from_revision && read -r earlier_revision && read -r was_running
    } <"$activation/intent" || fail "Could not read the Native Dev activation record."
    hash_ok "$target_revision" &&
        { [ -z "$from_revision" ] || hash_ok "$from_revision"; } &&
        { [ -z "$earlier_revision" ] || hash_ok "$earlier_revision"; } ||
        fail "Invalid Native Dev activation record."
    case "$was_running" in true|false) ;; *) fail "Invalid Native Dev activation state." ;; esac
}
discard_activation() {
    mv -T -- "$activation" "$base/activation.done" &&
        rm -f -- "$base/activation.done/intent" "$base/activation.done/prior-unit" \
            "$base/activation.done/candidate-unit" "$base/activation.done/committed" &&
        rmdir -- "$base/activation.done"
}
replace_unit() {
    # The final rename stays within the systemd configuration filesystem.
    replacement=$(mktemp "$control/.togle-native-dev-unit.XXXXXX") || return 1
    if ! cp -p -- "$1" "$replacement" || ! mv -f -- "$replacement" "$current"; then
        rm -f -- "$replacement"
        return 1
    fi
}
recover_activation() {
    read_activation
    if [ -f "$activation/committed" ]; then
        [ "$(read_revision current)" = "$target_revision" ] &&
            cmp -s "$activation/candidate-unit" "$current" || return 1
        staged=false
        if [ -e "$gate" ]; then staged=true; fi
        if ! matches_host "$target_revision" "$staged"; then
            systemctl --user reset-failed "$unit" 2>/dev/null || :
            systemctl --user start "$unit" && wait_for_host "$target_revision" "$staged" || return 1
        fi
        rm -f -- "$gate" "$pending" || return 1
        discard_activation || return 1
        printf 'Recovered Native Dev revision %s\n' "$target_revision"
        return 0
    fi

    if [ -e "$gate" ]; then
        # Stop only the managed service while the gate still blocks new work.
        if [ -f "$current" ] &&
            ! cmp -s "$activation/candidate-unit" "$current" &&
            ! cmp -s "$activation/prior-unit" "$current"; then
            return 1
        fi
        if matches_host "$target_revision" false || matches_host "$from_revision" false; then
            return 1
        fi
        if [ -f "$current" ] || systemctl --user is-active --quiet "$unit"; then
            systemctl --user stop "$unit" || return 1
        fi
        if [ -f "$activation/prior-unit" ]; then
            replace_unit "$activation/prior-unit" || return 1
        else
            rm -f -- "$current" || return 1
        fi
        systemctl --user daemon-reload &&
            write_revision current "$from_revision" &&
            write_revision previous "$earlier_revision" &&
            rm -f -- "$gate" || return 1
    fi
    if "$was_running" && ! matches_host "$from_revision" false; then
        systemctl --user reset-failed "$unit" 2>/dev/null || :
        systemctl --user start "$unit" && wait_for_host "$from_revision" false || return 1
    fi
    discard_activation
}

if [ "${1:-}" = --status ]; then
    recorded=$(read_revision current) || exit 1
    active=
    target=
    if [ -d "$activation" ]; then
        read_activation
        target="$target_revision"
    fi
    info=$(host_status "$recorded") || info=$(host_status "$target") || info=
    if [ -n "$info" ]; then
        revision=$(printf '%s' "$info" | sed -n 's/.*"revision":"\([^"]*\)".*/\1/p')
        if printf '%s' "$info" | grep -Fq '"staged":true'; then
            printf 'Native Dev revision %s is checking an update with changes paused.\n' "$revision"
        else
            active="$revision"
            printf 'Active Native Dev revision %s\n' "$active"
        fi
    elif systemctl --user is-active --quiet "$unit"; then
        printf '%s\n' 'Native Dev is running. Its revision is temporarily unavailable.'
    else
        printf '%s\n' 'Native Dev is stopped.'
    fi
    if [ -n "$target" ]; then
        printf 'Native Dev activation for %s is in progress or awaiting --recover.\n' "$target"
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
case "${1:-}:${2:-}" in
    --signed-key:*|--wait:--signed-key)
        for directory in "$base" "$data"; do
            case "$directory" in /*) ;; *) fail "Choose absolute Native Host data and state directories." ;; esac
            [ ! -L "$directory" ] && { [ ! -e "$directory" ] || [ -d "$directory" ]; } ||
                fail "Choose regular Native Host data and state directories."
        done
        for file in "$base/deploy.lock" "$base/current" "$current"; do
            [ ! -L "$file" ] && { [ ! -e "$file" ] || [ -f "$file" ]; } ||
                fail "Native Host installation records must be regular files."
        done ;;
esac
mkdir -p "$base" "$control"
exec 9>"$base/deploy.lock"
flock -n 9 || fail "Another Native Dev deployment is running."
rm -f -- "$base/activation.done/intent" "$base/activation.done/prior-unit" \
    "$base/activation.done/candidate-unit" "$base/activation.done/committed"
if [ -d "$base/activation.done" ]; then rmdir -- "$base/activation.done"; fi
if [ -d "$activation" ]; then
    recover_activation || fail "Native Dev could not recover its interrupted activation. Review the service before retrying."
else
    [ ! -e "$gate" ] || fail "Native Dev has a validation gate without an activation record. Review the service before retrying."
fi
if [ "${1:-}" = --recover ]; then exit 0; fi

wait_for_idle=false
if [ "${1:-}" = --wait ]; then
    wait_for_idle=true
    shift
    case "${1:-}" in
        --activate|--rollback|--signed|--signed-key) ;;
        *) fail "Use --wait with --activate, --rollback, --signed or --signed-key." ;;
    esac
fi
mode=${1:?Pass an artifact directory, --activate, --signed, --signed-key, --rollback or --recover}
current_revision=$(read_revision current) || exit 1

signed_stage=false
if [ "$mode" = --signed ] || [ "$mode" = --signed-key ]; then
    if [ "$mode" = --signed-key ]; then
        [ "$#" -eq 7 ] || fail "Use --signed-key <tag> <manifest> <signature> <bundle> <pinned-key> <bundle-signature>."
    else
        [ "$#" -eq 5 ] || fail "Use --signed <tag> <manifest> <signature> <bundle>."
    fi
    tag="$2"
    signature_manifest="$3"
    signature="$4"
    bundle="$5"
    case "$tag" in *[!a-z0-9.-]*) fail "Invalid release tag." ;; esac
    printf '%s\n' "$tag" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-beta\.[0-9]+)?$' ||
        fail "Invalid release tag."
    case "$(uname -m)" in
        x86_64) architecture=x64; elf_machine=62 ;;
        aarch64) architecture=arm64; elf_machine=183 ;;
        *) fail "Unsupported Linux host architecture." ;;
    esac
    bundle_name="Togle-Native-${tag#v}-linux-$architecture-host.tar.gz"
    [ "${bundle##*/}" = "$bundle_name" ] || fail "Choose the Native Linux host bundle for $tag and $architecture."
    verifier=
    if [ -n "$current_revision" ]; then
        installed="$base/versions/$current_revision"
        read -r installed_host_hash installed_library_hash <"$installed/checksums"
        hash_ok "$installed_host_hash" && hash_ok "$installed_library_hash" &&
            [ "$(file_revision "$installed_host_hash" "$installed_library_hash")" = "$current_revision" ] ||
            fail "The installed Native host revision record could not be verified."
        (
            cd "$installed"
            printf '%s  %s\n' "$installed_host_hash" togle-native-host | sha256sum --check --strict --status
        ) || fail "The installed Native host verifier has changed."
        verifier="$installed/togle-native-host"
    elif [ "$mode" = --signed-key ]; then
        [ ! -e "$current" ] && ! systemctl --user is-active --quiet "$unit" ||
            fail "A service already occupies this Native Host instance."
        if [ -d "$data" ]; then
            contents=$(find "$data" -mindepth 1 -print -quit)
            [ -z "$contents" ] || fail "Choose an empty workspace for the first signed Native Host install."
        fi
    else
        fail "The signed update requires an installed, trusted Native host."
    fi
    incoming=$(mktemp -d "$base/signed.XXXXXXXX")
    signed_stage=true
    cleanup_signed_bundle() {
        rm -f -- "$incoming/$bundle_name" "$incoming/entries" \
            "$incoming/togle-native-host" "$incoming/libghostty-vt.so" \
            "$incoming/update.json" "$incoming/update.json.sig" "$incoming/release.pub" "$incoming/$bundle_name.sig"
        rmdir -- "$incoming"
    }
    trap cleanup_signed_bundle EXIT
    trap 'exit 1' HUP INT TERM
    [ -f "$bundle" ] || fail "The Native Linux host bundle is missing."
    [ "$(stat -Lc %s -- "$bundle")" -le 402653184 ] || fail "The Native Linux host bundle is too large."
    # Verify the same private copy used to extract the two fixed files.
    cp -- "$bundle" "$incoming/$bundle_name"
    [ "$(stat -c %s -- "$incoming/$bundle_name")" -le 402653184 ] || fail "The Native Linux host bundle is too large."
    if [ "$mode" = --signed-key ]; then
        stage_input() (
            [ -f "$1" ] && [ -s "$1" ] && [ "$(stat -Lc %s -- "$1")" -le "$3" ] ||
                fail "A Native Host verification file is missing or too large."
            cp -- "$1" "$2"
            [ -s "$2" ] && [ "$(stat -c %s -- "$2")" -le "$3" ] ||
                fail "A Native Host verification file is empty or too large."
        )
        stage_input "$signature_manifest" "$incoming/update.json" 131072
        stage_input "$signature" "$incoming/update.json.sig" 1024
        stage_input "$6" "$incoming/release.pub" 16384
        stage_input "$7" "$incoming/$bundle_name.sig" 1024
        signature_manifest="$incoming/update.json"
        signature="$incoming/update.json.sig"
        # Authenticate the archive before extracting or running its verifier.
        openssl dgst -sha256 -verify "$incoming/release.pub" -signature "$signature" "$signature_manifest" >/dev/null 2>&1 &&
            openssl dgst -sha256 -verify "$incoming/release.pub" -signature "$incoming/$bundle_name.sig" "$incoming/$bundle_name" >/dev/null 2>&1 ||
            fail "Signature verification failed. The candidate was not staged."
    fi
    verify_bundle() {
        "$1" "$socket" verify-update "$signature_manifest" "$signature" "$tag" "$incoming/$bundle_name" >/dev/null
    }
    if [ -n "$verifier" ]; then
        verify_bundle "$verifier" || fail "Signature verification failed in the installed Native Host. The candidate was not staged."
    fi
    LC_ALL=C tar -tvzf "$incoming/$bundle_name" --numeric-owner >"$incoming/entries"
    awk '
        NF != 6 || $1 !~ /^-/ || $3 !~ /^[0-9]+$/ || $3 <= 0 { bad = 1 }
        $6 == "togle-native-host" && $3 <= 268435456 { host++; next }
        $6 == "libghostty-vt.so" && $3 <= 134217728 { library++; next }
        { bad = 1 }
        END { exit (bad || host != 1 || library != 1) }
    ' "$incoming/entries" || fail "The signed bundle must contain only the Native host and Ghostty library."
    check_elf() (
        header=$(od -An -v -N 20 -tu1 -- "$1") || exit 1
        set -- $header
        [ "$#" -eq 20 ] && [ "$1 $2 $3 $4 $5 $6 $7" = "127 69 76 70 2 1 1" ] &&
            [ "${19} ${20}" = "$elf_machine 0" ]
    )
    for file in togle-native-host libghostty-vt.so; do
        tar -xOzf "$incoming/$bundle_name" -- "$file" >"$incoming/$file"
        if [ "$mode" = --signed-key ]; then
            check_elf "$incoming/$file" || fail "Incompatible ELF architecture in $file."
        fi
    done
    if [ "$mode" = --signed-key ]; then
        chmod 700 -- "$incoming/togle-native-host"
        verify_bundle "$incoming/togle-native-host" ||
            fail "The signed candidate could not verify its own Native Host release."
    fi
    mode=--activate
    set -- "$mode" "$incoming" "$(sha256sum "$incoming/togle-native-host" | cut -d ' ' -f 1)" \
        "$(sha256sum "$incoming/libghostty-vt.so" | cut -d ' ' -f 1)"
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
if "$signed_stage"; then
    cleanup_signed_bundle
    trap - EXIT HUP INT TERM
fi
# Whether the host shows the real agent sessions and all projects. The caller
# decides, and an update or a rollback by hand keeps the choice.
scope=$(for setting in TOGLE_NATIVE_FIND_AGENTS TOGLE_NATIVE_SHARE_ALL; do
    value=$(printenv "$setting" || :)
    case "$value" in
        0|1) printf 'Environment="%s=%s"\n' "$setting" "$value" ;;
        *) grep -x "Environment=\"$setting=[01]\"" "$current" 2>/dev/null || : ;;
    esac
done)
same_scope() {
    [ "$(grep -xE 'Environment="TOGLE_NATIVE_(FIND_AGENTS|SHARE_ALL)=[01]"' "$current" || :)" = "$scope" ]
}
running=false
if systemctl --user is-active --quiet "$unit"; then
    running=true
    matches_host "$current_revision" false ||
        fail "The live Native Dev host does not match its active revision record."
    if [ "$current_revision" = "$revision" ] && same_scope &&
        { [ -z "${TOGLE_NATIVE_DEV_REACH_ENV:-}" ] || grep -Fxq "EnvironmentFile=-$reach_env" "$current"; }; then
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
earlier_revision=$(read_revision previous) || exit 1
staging="$base/activation.new"
if [ -d "$staging" ]; then
    rm -f -- "$staging/intent" "$staging/prior-unit" "$staging/candidate-unit"
    rmdir -- "$staging"
fi
mkdir "$staging"
if [ -f "$current" ]; then cp -p -- "$current" "$staging/prior-unit"; fi
printf '%s\n' "$revision" "$current_revision" "$earlier_revision" "$running" >"$staging/intent"
cat >"$staging/candidate-unit" <<UNIT
[Unit]
Description=Togle Native Dev session host

[Service]
Type=simple
Environment="TOGLE_GHOSTTY_VT=$artifact/libghostty-vt.so"
Environment="TOGLE_NATIVE_DEV_DATA=$data"
Environment="TOGLE_NATIVE_UPDATE_GATE=$gate"
Environment="TOGLE_NATIVE_HOST_REVISION=$revision"
Environment="TOGLE_NATIVE_HEADLESS=1"
$scope
EnvironmentFile=-$reach_env
RuntimeDirectory=$name
RuntimeDirectoryMode=0700
ExecStart="$artifact/togle-native-host" "%t/$name/host.sock" serve
Restart=on-failure

[Install]
WantedBy=default.target
UNIT
mv -T -- "$staging" "$activation"

if "$running"; then
    announced=
    while ! reason=$("$shutdown_client" "$socket" shutdown 2>&1); do
        reason=${reason#Error: }
        case "$reason" in
            'Host has active sessions'|'Device pairing is still in progress'|\
            'Codex sign-in is still in progress'|'An agent installation is running'|\
            'Meeting audio is still in progress'|'Paired meeting audio is still in progress'|\
            'A call is being written down'|'Meeting notes are being written'|'A calendar is being changed'|\
            'An Inbox agent is still answering'|'Geni is still answering') ;;
            *) fail "Could not stop Native Dev safely. $reason" ;;
        esac
        if [ "$announced" != "$reason" ]; then
            save_pending "$reason"
            printf 'Native Dev update staged. %s\n' "$reason" >&2
            announced="$reason"
        fi
        if ! "$wait_for_idle"; then
            discard_activation
            fail "Wait for active Native Dev work to finish."
        fi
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
        recover_activation || fail "Native Dev needs review before it can restart."
        fail "The active host created a credential store that this candidate cannot open."
    fi
fi

: >"$gate"
if ! replace_unit "$activation/candidate-unit" ||
    ! systemctl --user daemon-reload || ! systemctl --user start "$unit"; then
    recover_activation || fail "Activation failed. Native Dev needs review before it can restart."
    save_pending "Activation failed. Review the Native Dev service logs." || :
    fail "Activation failed. Restored the previous Native Dev service configuration."
fi
if ! wait_for_host "$revision" true; then
    recover_activation || fail "The update failed its health check. Native Dev needs review before it can restart."
    save_pending "The candidate failed its health check. Review the Native Dev service logs." || :
    fail "The update failed its health check. Restored the previous Native Dev service configuration."
fi
if [ -n "$current_revision" ] && [ "$current_revision" != "$revision" ]; then
    write_revision previous "$current_revision"
fi
write_revision current "$revision"
: >"$activation/committed"
rm -f -- "$gate"
rm -f -- "$pending" || :
discard_activation
printf '%s\n' "Running Native Dev revision $revision on $socket"
