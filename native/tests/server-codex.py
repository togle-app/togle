#!/usr/bin/env python3
"""PTY-only Codex stand-in for a disposable server. No account or provider calls."""
import datetime
import json
import os
from pathlib import Path
import sys
import uuid


def terminal_probe():
    """Verify raw bytes, not PTY echo. No input is executed or saved."""
    import termios
    import tty

    def expect(data):
        received = bytearray()
        while len(received) < len(data):
            part = os.read(0, len(data) - len(received))
            if not part:
                raise EOFError
            received.extend(part)
        if received != data:
            print("INPUT MISMATCH", flush=True)
            raise ValueError("Unexpected terminal input")

    saved = termios.tcgetattr(0)
    try:
        tty.setraw(0)
        print("\r\nREADY FOR KEYS", end="\r\n", flush=True)
        for key in "abcdefghijklmnop":
            expect(key.encode())
            print("RECEIVED-" + key, end="\r\n", flush=True)
        expect(("e\u0301雪📱\x1b[D\x7f\x1b[C!" * 4).encode())
        print("BURST RECEIVED", end="\r\n", flush=True)
        expect("雪📱".encode())
        for line in range(512):
            print(f"scroll row {line:04d}", end="\r\n")
        print("HISTORY READY", end="\r\n", flush=True)
        expect(b"?")
        print("\x1b[?1000h\x1b[?1006hREADY FOR MOUSE", end="\r\n", flush=True)
        expect(b"x" * 4086)
        expect(b"\x1b[<0;31;7M\x1b[<0;31;7m\x1b[<64;31;7M\x1b[3~\r")
    finally:
        print("\x1b[?1006l\x1b[?1000l", end="", flush=True)
        termios.tcsetattr(0, termios.TCSANOW, saved)
    print("TERMINAL PROBE COMPLETE", flush=True)


def status_probe():
    """Keep each phase on screen until its observer confirms receiving it."""
    import termios
    import tty

    saved = termios.tcgetattr(0)
    try:
        tty.setraw(0)
        for message in (
            "Working (esc to interrupt)",
            "Question 1/1 (1 unanswered)\r\nEnter to submit answer | esc to interrupt",
            "Working (esc to interrupt)",
        ):
            print("\x1b[2J\x1b[H" + message, end="", flush=True)
            if os.read(0, 1) != b".":
                raise ValueError("Unexpected status confirmation")
    finally:
        termios.tcsetattr(0, termios.TCSANOW, saved)
    print("\x1b[2J\x1b[HSTATUS PROBE COMPLETE", flush=True)


root = Path(__file__).resolve().parent
home = Path(os.environ["CODEX_HOME"]).resolve()
folder = Path.cwd().resolve()
assert root.parent == Path("/tmp") and root.name.startswith("togle-native-reach-")
assert home.parent.parent == root and (home / "togle-profile.json").is_file()
assert folder == root / "shared"
assert sys.stdin.isatty() and sys.stdout.isatty()
assert not os.environ.get("OPENAI_API_KEY")
marker = home / "fixture-thread"
if len(sys.argv) >= 2 and sys.argv[1] == "--no-daemon" and "resume" not in sys.argv:
    thread = str(uuid.uuid4())
    with marker.open("x") as record:
        record.write(thread)
    now = datetime.datetime.now(datetime.timezone.utc)
    directory = home / "sessions" / now.strftime("%Y/%m/%d")
    directory.mkdir(parents=True, exist_ok=True)
    filename = f"rollout-{now:%Y-%m-%dT%H-%M-%S}-{thread}.jsonl"
    with (directory / filename).open("x") as record:
        meta = {"id": thread, "source": "cli", "timestamp": now.isoformat(), "cwd": str(folder)}
        print(json.dumps({"type": "session_meta", "payload": meta}), file=record)
        for payload in (
            {"type": "user_message", "message": "Inspect the server layout."},
            {"type": "exec_command_begin", "command": "Private fixture tool"},
            {"type": "exec_command_end", "aggregated_output": "Private fixture output"},
            {"type": "agent_message", "message": "The server layout is ready for review."},
            {"type": "task_complete"},
        ):
            print(json.dumps({"type": "event_msg", "payload": payload}), file=record)
    print("Fresh CLI on the test server")
else:
    thread = marker.read_text()
    assert sys.argv[:2] == ["--no-daemon", "--sandbox"]
    assert "danger-full-access" in sys.argv
    assert "--ask-for-approval" in sys.argv
    assert "on-request" in sys.argv
    assert sys.argv[-2:] == ["resume", thread]
    print("Original thread resumed on this server")
while True:
    try:
        line = input("› ")
    except EOFError:
        break
    if line in {"exit", "/exit"}:
        print(f"\nTo continue this session, run:\n  codex resume {thread}", flush=True)
        break
    if line == "terminal-probe":
        terminal_probe()
        continue
    if line == "status-probe":
        status_probe()
        continue
    if line == "question":
        print("Fixture VPS decision", flush=True)
        answer = input("Enter to submit answer ")
        assert answer == "later"
        print("\x1b[2J\x1b[HServer question deferred", flush=True)
        continue
    print("Input delivered on server", flush=True)
