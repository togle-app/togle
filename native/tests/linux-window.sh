#!/bin/sh
set -eu

host=${1:?Pass the Native Dev host executable}
client=${2:?Pass the Native Dev terminal executable}
ghostty=${3:?Pass the Ghostty 1.1.0 library}
recording=${4:?Pass a terminal recording}
work=$(mktemp -d)
host_pid=
window_pid=
xvfb_pid=
weston_pid=
managed_endpoint=
managed_session=

cleanup() {
    status=$?
    if [ -n "$window_pid" ]; then
        kill "$window_pid" 2>/dev/null || true
        wait "$window_pid" 2>/dev/null || true
    fi
    if [ -n "$host_pid" ]; then
        kill "$host_pid" 2>/dev/null || true
        wait "$host_pid" 2>/dev/null || true
    fi
    if [ -n "$managed_endpoint" ]; then
        if [ -n "$managed_session" ]; then
            "$host" "$managed_endpoint" stop "$managed_session" 2>/dev/null || true
        fi
        "$host" "$managed_endpoint" shutdown 2>/dev/null || true
    fi
    if [ -n "$weston_pid" ]; then
        kill "$weston_pid" 2>/dev/null || true
        wait "$weston_pid" 2>/dev/null || true
    fi
    if [ -n "$xvfb_pid" ]; then
        kill "$xvfb_pid" 2>/dev/null || true
        wait "$xvfb_pid" 2>/dev/null || true
    fi
    if [ "$status" -ne 0 ]; then
        for log in "$work"/*.log; do
            if [ -s "$log" ]; then tail -n 30 "$log"; fi
        done
    fi
    rm -rf -- "$work"
}
trap cleanup EXIT

wait_for() {
    retries=0
    until "$@"; do
        retries=$((retries + 1))
        if [ "$retries" -ge 100 ]; then
            printf 'Timed out waiting for %s\n' "$*" >&2
            exit 1
        fi
        sleep 0.1
    done
}

if [ -z "${XDG_RUNTIME_DIR:-}" ]; then
    export XDG_RUNTIME_DIR="$work/runtime"
    mkdir -m 700 "$XDG_RUNTIME_DIR"
fi
Xvfb -displayfd 1 -screen 0 1280x1024x24 -nolisten tcp -ac >"$work/display" 2>"$work/xvfb.log" &
xvfb_pid=$!
wait_for test -s "$work/display"
export DISPLAY=":$(cat "$work/display")"
unset WAYLAND_DISPLAY

find_window() {
    xdotool search --onlyvisible --name '^Togle Native Dev$' 2>/dev/null
}

backend=X11
if [ "${TOGLE_NATIVE_TEST_WAYLAND:-0}" = 1 ]; then
    backend=Wayland
    export WAYLAND_DISPLAY=togle-native-weston
    weston --backend=x11-backend.so --socket="$WAYLAND_DISPLAY" --idle-time=0 --no-config \
      --shell=kiosk-shell.so --width=1200 --height=900 >"$work/weston.log" 2>&1 &
    weston_pid=$!
    wait_for test -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"
    weston_window() {
        id=$(awk '/x11 output .* window id [0-9]+/ { print $NF; exit }' "$work/weston.log")
        [ -n "$id" ] && printf '%s\n' "$id"
    }
    wait_for weston_window >/dev/null
fi

run_window() {
    if [ "$backend" = Wayland ]; then
        unset DISPLAY
        export WAYLAND_DEBUG=1
    fi
    exec "$client" "$@"
}

rendered() {
    if [ "$backend" = Wayland ]; then
        grep -q 'wl_surface.*attach(wl_buffer' "$1"
    else
        find_window >/dev/null
    fi
}

run_window "$ghostty" replay "$recording" allow >"$work/replay.log" 2>&1 &
window_pid=$!
wait_for rendered "$work/replay.log"
if [ "$backend" = X11 ]; then
    xwininfo -id "$(find_window)" | grep -q 'Map State: IsViewable'
fi
kill "$window_pid"
wait "$window_pid" 2>/dev/null || true
window_pid=

export TOGLE_NATIVE_DEV_DATA="$work/data"
export TOGLE_GHOSTTY_VT="$ghostty"
endpoint="$work/ipc/host.sock"
"$host" "$endpoint" serve >"$work/host.log" 2>&1 &
host_pid=$!
ready() { "$host" "$endpoint" list >/dev/null 2>&1; }
wait_for ready
started=$("$host" "$endpoint" start "$work" /bin/sh)
session=${started%% *}

run_window "$ghostty" attach "$endpoint" "$session" >"$work/session.log" 2>&1 &
window_pid=$!
wait_for rendered "$work/session.log"
if [ "$backend" = Wayland ]; then
    window=$(weston_window | head -n 1)
else
    window=$(find_window)
fi
# Allow the initial PTY output and input lease control to paint.
sleep 0.6
xdotool windowfocus "$window"
xdotool mousemove --window "$window" 92 39 click 1
xdotool type --delay 10 -- 'touch window-input-confirmed'
xdotool key Return
wait_for test -f "$work/window-input-confirmed"

kill "$window_pid"
wait "$window_pid" 2>/dev/null || true
window_pid=
wait_for "$host" "$endpoint" input "$session" 'touch after-window-close'
wait_for test -f "$work/after-window-close"
if [ "$backend" = X11 ] && [ "${TOGLE_NATIVE_TEST_SIX_PANES:-0}" = 1 ]; then
    index=1
    while [ "$index" -lt 6 ]; do
        shell_row=$("$host" "$endpoint" shell "$session")
        printf '%s\n' "${shell_row%% *}" >>"$work/splits"
        index=$((index + 1))
    done
    run_window "$ghostty" attach "$endpoint" "$session" >"$work/splits.log" 2>&1 &
    window_pid=$!
    wait_for rendered "$work/splits.log"
    window=$(find_window)
    sleep 0.6
    xdotool windowfocus "$window"
    for index in 0 1 2 3 4 5; do
        x=$((108 + index % 2 * 412))
        y=$((39 + index / 2 * 183))
        if [ "$index" = 0 ]; then x=92; fi
        xdotool mousemove --window "$window" "$x" "$y" click 1
        xdotool type --delay 1 -- "touch pane-$index-confirmed"
        xdotool key Return
        wait_for test -f "$work/pane-$index-confirmed"
    done
    xdotool type --delay 1 -- 'seq 1 200; touch pane-scroll-ready'
    xdotool key Return
    wait_for test -f "$work/pane-scroll-ready"
    xdotool mousemove --window "$window" 550 470 click --repeat 6 4
    sleep 0.4
    xdotool key Return
    kill "$window_pid"
    wait "$window_pid" 2>/dev/null || true
    window_pid=
    while IFS= read -r split; do
        "$host" "$endpoint" stop "$split"
    done <"$work/splits"
    printf '%s\n' 'X11 displayed six panes and sent keyboard input to all six after attaching.'
fi

if [ "$backend" = X11 ] && [ "${TOGLE_NATIVE_TEST_MAXIMIZE_PANE:-0}" = 1 ]; then
    pane_button() {
        /usr/bin/python3 - "$@" <<'PY'
import sys
import time

import pyatspi

def find(node, label):
    if node.name == label and node.getRole() == pyatspi.ROLE_PUSH_BUTTON:
        return node
    for child in node:
        match = find(child, label)
        if match is not None:
            return match
    return None

mode, label = sys.argv[1:]
desktop = pyatspi.Registry.getDesktop(0)
deadline = time.monotonic() + 6
while time.monotonic() < deadline:
    try:
        button = find(desktop, label)
        if button is not None:
            if mode == "wait":
                sys.exit(0)
            action = button.queryAction()
            for index in range(action.nActions):
                if action.getName(index).lower() in ("click", "press", "activate"):
                    sys.exit(0 if action.doAction(index) else 1)
    except (LookupError, RuntimeError):
        pass
    time.sleep(0.1)
sys.exit(f"Could not {mode} for {label!r}")
PY
    }
    /usr/bin/python3 -c 'import pyatspi; pyatspi.Registry.getDesktop(0)'
    "$host" "$endpoint" shell "$session" >/dev/null
    run_window "$ghostty" attach "$endpoint" "$session" >"$work/maximize-pane.log" 2>&1 &
    window_pid=$!
    wait_for rendered "$work/maximize-pane.log"
    window=$(find_window)
    pane_button wait "Maximize Project shell 1"
    xdotool windowfocus "$window"
    xdotool mousemove --window "$window" 520 39 click 1
    xdotool type --delay 1 -- 'stty size > split-before'
    xdotool key Return
    wait_for test -s "$work/split-before"

    pane_button activate "Maximize Project shell 1"
    pane_button wait "Restore panes"
    xdotool type --delay 1 -- 'stty size > split-expanded'
    xdotool key Return
    wait_for test -s "$work/split-expanded"
    [ "$(awk '{print $2}' "$work/split-expanded")" -gt "$(awk '{print $2}' "$work/split-before")" ]

    pane_button activate "Restore panes"
    pane_button wait "Maximize Project shell 1"
    pane_button activate "Maximize Project shell 1"
    pane_button wait "Restore panes"
    xdotool type --delay 1 -- 'exit'
    xdotool key Return

    # The original primary pane becomes usable once the maximized split exits.
    pane_button activate "Take input"
    xdotool type --delay 1 -- 'touch primary-after-maximized-exit'
    xdotool key Return
    wait_for test -f "$work/primary-after-maximized-exit"
    kill "$window_pid"
    wait "$window_pid" 2>/dev/null || true
    window_pid=
    printf '%s\n' 'X11 maximized and restored a split, then returned to the original primary shell after exit.'
fi
"$host" "$endpoint" stop "$session"
wait_for "$host" "$endpoint" shutdown
wait "$host_pid"
host_pid=
printf '%s\n' "$backend rendered the Ghostty replay, accepted keyboard input and kept the shell running after the window closed."

if [ "$backend" = X11 ] && [ "${TOGLE_NATIVE_TEST_GENI_REVIEW:-0}" = 1 ]; then
    tests=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
    /usr/bin/python3 "$tests/linux-geni-review.py" "$host" "$client" "$ghostty" "$work"
fi

if [ "$backend" = X11 ] && [ "${TOGLE_NATIVE_TEST_DESKTOP_UPGRADE:-0}" = 1 ]; then
    native=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
    cache="$work/cache/unix-dev-hosts"
    update="$endpoint.update.json"
    managed_endpoint="$endpoint"
    mkdir -p "$work/cache/debug"
    ln -s "$client" "$work/cache/debug/togle-native-terminal"

    revision() { "$host" "$endpoint" status 2>/dev/null | sed -n 's/.*"revision":"\([^"]*\)".*/\1/p'; }
    switched() {
        active=$(revision)
        [ -n "$active" ] && [ "$active" != "$first" ] && grep -q '"pending":""' "$update"
    }
    first_running() { [ "$(revision)" = "$first" ] && grep -q '"pending":""' "$update"; }
    finish_window() {
        kill "$window_pid"
        wait "$window_pid" 2>/dev/null || true
        window_pid=
    }

    setsid "$client" dev-workspace "$host" "$ghostty" "$cache" "$endpoint" >"$work/managed-first.log" 2>&1 &
    window_pid=$!
    wait_for rendered "$work/managed-first.log"
    first=$(revision)
    [ "${#first}" -eq 64 ]

    started=$("$host" "$endpoint" start "$work" /bin/sh)
    session=${started%% *}
    managed_session="$session"
    /bin/kill -HUP -- "-$window_pid"
    wait "$window_pid" 2>/dev/null || true
    window_pid=
    wait_for first_running
    "$host" "$endpoint" input "$session" 'touch managed-shell-survived'
    wait_for test -f "$work/managed-shell-survived"

    cp "$host" "$work/next-host"
    # The ELF loader ignores trailing bytes. This is a compatible but distinct artifact.
    printf '%s\n' 'Desktop upgrade fixture' >>"$work/next-host"
    run_window dev-workspace "$work/next-host" "$ghostty" "$cache" "$endpoint" >"$work/managed-next.log" 2>&1 &
    window_pid=$!
    wait_for rendered "$work/managed-next.log"
    wait_for grep -q 'Host has active sessions' "$update"
    [ "$(revision)" = "$first" ]
    "$host" "$endpoint" stop "$session"
    managed_session=
    wait_for switched
    next=$(revision)
    finish_window

    printf '%s\n' 'Invalid Ghostty fixture' >"$work/invalid-ghostty.so"
    run_window dev-workspace "$host" "$work/invalid-ghostty.so" "$cache" "$endpoint" >"$work/managed-invalid.log" 2>&1 &
    window_pid=$!
    wait_for rendered "$work/managed-invalid.log"
    wait_for grep -q 'The previous host is running' "$update"
    [ "$(revision)" = "$next" ]
    finish_window

    TOGLE_NATIVE_DEV_SOCKET="$endpoint" CARGO_TARGET_DIR="$work/cache" TOGLE_GHOSTTY_VT= \
        sh "$native/dev.sh" --host-revision "$first" >"$work/managed-rollback.log" 2>&1 &
    window_pid=$!
    wait_for rendered "$work/managed-rollback.log"
    wait_for first_running
    finish_window
    wait_for "$host" "$endpoint" shutdown
    managed_endpoint=
    printf '%s\n' 'Linux Native Dev staged a busy desktop upgrade, survived SIGHUP, restored a failed candidate and rolled back to a cached host.'
fi
