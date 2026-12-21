"""Check the exact Chat approval opened from Ask Geni under X11 and AT-SPI."""

import json
from pathlib import Path
import shutil
import socket
import struct
import subprocess
import sys
import time

import pyatspi


host, window, library, directory = sys.argv[1:]
work = Path(directory).resolve()
endpoint = work / "geni-review.sock"
fixture = Path(__file__).resolve().with_name("acp-fixture.cjs")
desktop = pyatspi.Registry.getDesktop(0)


def rpc(action, **fields):
    request = json.dumps({"version": 1, "action": {"action": action, **fields}}).encode()
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(2)
        client.connect(str(endpoint))
        client.sendall(struct.pack("<I", len(request)) + request)
        with client.makefile("rb") as reply:
            return json.loads(reply.read(struct.unpack("<I", reply.read(4))[0]))


def until(check, label):
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        try:
            result = check()
            if result:
                return result
        except (LookupError, RuntimeError, OSError):
            pass
        time.sleep(0.1)
    raise AssertionError(f"Timed out waiting for {label}")


def matches(node, label):
    if node.name == label:
        yield node
    for child in node:
        yield from matches(child, label)


def visible(label):
    return [node for node in matches(desktop, label)
            if node.getState().contains(pyatspi.STATE_SHOWING)]


def focus_window():
    found = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^Togle Native Dev$"],
                           capture_output=True, text=True, check=False)
    if found.returncode or not found.stdout.strip():
        return False
    return subprocess.run(["xdotool", "windowfocus", found.stdout.splitlines()[0]],
                          check=False).returncode == 0


def activate(node):
    action = node.queryAction()
    for index in range(action.nActions):
        if action.getName(index).lower() in {"click", "press", "activate"}:
            assert action.doAction(index)
            return
    raise AssertionError(f"No activation action for {node.name!r}")


def y(node):
    return node.queryComponent().getExtents(pyatspi.DESKTOP_COORDS).y


def current_target(folder):
    focused = [node for node in visible("Command approval")
               if node.getState().contains(pyatspi.STATE_FOCUSED)]
    folders = visible(folder)
    if focused and folders:
        distance = y(folders[0]) - y(focused[0])
        if 0 < distance < 50:
            return folders[0]


def choose(folder, decision):
    target = until(lambda: current_target(folder), f"keyboard focus on the request for {folder}")
    buttons = [button for button in visible(decision) if 0 < y(button) - y(target) < 66]
    assert buttons, f"No {decision} button on the selected request"
    activate(min(buttons, key=y))


node = shutil.which("node")
assert node, "The review fixture needs Node.js"
with (work / "geni-host.log").open("w") as host_log, (work / "geni-window.log").open("w") as window_log:
    server = subprocess.Popen([host, str(endpoint), "serve"], stdout=host_log, stderr=host_log)
    app = None
    try:
        until(lambda: rpc("list")["result"] == "sessions", "the disposable host")
        folders = {}
        for name in ("first-project", "second-project"):
            folder = work / name
            folder.mkdir()
            session = rpc("start_acp", program=node, folder=str(folder), args=[str(fixture)])["data"]["id"]
            folders[session] = str(folder)
            until(lambda: rpc("codex_chat", session=session)["data"]["ready"], "the ACP fixture")
            assert rpc("codex_send", session=session, text="Request fixture approval")["result"] == "queued"

        def notices():
            return rpc("attention")["data"]

        alerts = until(lambda: len(notices()) == 2 and notices(), "the two requests")
        first, second = (alert["id"] for alert in alerts)
        app = subprocess.Popen([window, library, "workspace", str(endpoint)], stdout=window_log, stderr=window_log)
        until(focus_window, "the Native Dev window to take focus")
        activate(until(lambda: visible("Ask Geni · 2"), "the unread badge")[0])
        activate(until(lambda: len(visible("Review")) == 2 and visible("Review"), "both review links")[1])
        assert all(not alert["unread"] for alert in notices())
        choose(folders[second["session"]], "Approve once")
        until(lambda: len(notices()) == 1, "only the selected request to resolve")
        assert notices()[0]["id"] == first
        activate(until(lambda: len(visible("Review")) == 1 and visible("Review"), "the remaining review link")[0])
        choose(folders[first["session"]], "Deny")
        until(lambda: not notices(), "the Geni notices to clear")
        for session in folders:
            assert rpc("stop_acp", session=session)["result"] == "ok"
        print("Ask Geni focused each exact Chat request, applied one approval and one denial, and cleared both notices.")
    except Exception:
        for log in (host_log, window_log):
            print(Path(log.name).read_text(errors="replace")[-5_000:], file=sys.stderr)
        for label in ("Command approval", "Approve once", *folders.values()):
            for node in visible(label):
                states = node.getState()
                print(label, y(node), states.contains(pyatspi.STATE_FOCUSED), file=sys.stderr)
        raise
    finally:
        if app is not None:
            app.terminate()
            app.wait(timeout=5)
        server.terminate()
        server.wait(timeout=5)
