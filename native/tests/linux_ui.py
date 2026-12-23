"""AT-SPI helpers for the isolated X11 desktop checks."""

import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import time

import pyatspi


desktop = pyatspi.Registry.getDesktop(0)


def until(check, label, timeout=12):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            result = check()
            if result:
                return result
        except (LookupError, RuntimeError, OSError):
            pass
        time.sleep(0.1)
    raise AssertionError(f"Timed out waiting for {label}")


def test_agent(folder):
    """The program that stands for Claude Code, Codex and Hermes."""
    agent = os.environ.get("TOGLE_TEST_TERMINAL_FIXTURE")
    if not agent:
        agent = str(folder / "terminal-fixture")
        subprocess.run([os.environ.get("RUSTC", "rustc"), "--edition=2024",
                        Path(__file__).resolve().with_name("terminal-agent.rs"), "-o", agent], check=True)
    return agent


def rpc(endpoint, action, **fields):
    """Ask the host at this socket."""
    data = json.dumps(dict(version=1, action=dict(action=action, **fields))).encode()
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(5)
        client.connect(str(endpoint))
        client.sendall(struct.pack("<I", len(data)) + data)
        with client.makefile("rb") as reply:
            return json.loads(reply.read(struct.unpack("<I", reply.read(4))[0]))


def matches(node, label):
    # A view switch can remove an AT-SPI child during enumeration.
    if node is None:
        return
    if node.name == label:
        yield node
    for child in node:
        yield from matches(child, label)


def visible(label):
    return [node for node in matches(desktop, label)
            if node.getState().contains(pyatspi.STATE_SHOWING)]


def named(fits):
    """Showing nodes whose name passes this test."""
    def walk(node):
        if node is None:
            return
        if fits(node.name or ""):
            yield node
        for child in node:
            yield from walk(child)

    return [node for node in walk(desktop)
            if node.getState().contains(pyatspi.STATE_SHOWING)]


def starting(prefix):
    """Showing nodes whose name begins with these words."""
    return named(lambda name: name.startswith(prefix))


def ending(suffix):
    """Showing nodes whose name ends with these words."""
    return named(lambda name: name.endswith(suffix))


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


def press(label):
    activate(until(lambda: visible(label), label)[0])


def editor(label):
    return next((node for node in visible(label)
                 if node.getState().contains(pyatspi.STATE_EDITABLE)), None)


def type_in(label, value):
    node = until(lambda: editor(label), label)
    box = node.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(box.x + 16), str(box.y + box.height // 2),
                    "click", "1"], check=True)
    until(lambda: editor(label) and editor(label).getState().contains(pyatspi.STATE_FOCUSED), "focus on " + label)
    subprocess.run(["xdotool", "key", "ctrl+a", "type", "--delay", "32", "--", value], check=True)


def open_geni(name="Geni"):
    """Return the button that sends. A Geni page closes the panel in a small
    window. The title bar says Ask Geni even when the assistant has a name."""
    if not visible("Close " + name):
        activate(until(lambda: visible("Ask Geni") or starting("Ask Geni, "), "the Ask Geni button")[0])
    return until(lambda: visible("Send to " + name), "the Geni composer")[0]


def click_composer():
    rect = open_geni().queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x - 65), str(rect.y + rect.height // 2),
                    "click", "1"], check=True)


def type_question(text, delay=35):
    """Replace what stands in the composer."""
    click_composer()
    subprocess.run(["xdotool", "key", "ctrl+a"], check=True)
    subprocess.run(["xdotool", "type", "--delay", str(delay), "--", text], check=True)


def ask_geni(text, delay=35):
    type_question(text, delay)
    subprocess.run(["xdotool", "key", "Return"], check=True)


def runs_on(model):
    """The line under the panel's name, once it names this model."""
    return [node for node in starting("Runs on ") if node.name.endswith(" · " + model)]
