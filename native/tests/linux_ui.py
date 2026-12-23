"""AT-SPI helpers for the isolated X11 desktop checks."""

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
