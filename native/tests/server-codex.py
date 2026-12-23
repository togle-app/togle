#!/usr/bin/env python3
"""PTY-only Codex stand-in for a disposable server. No account or provider calls."""
import datetime
import json
import os
from pathlib import Path
import sys
import uuid

root = Path(__file__).resolve().parent
home = Path(os.environ["CODEX_HOME"]).resolve()
folder = Path.cwd().resolve()
assert root.parent == Path("/tmp") and root.name.startswith("togle-native-reach-")
assert home.parent.parent == root and (home / "togle-profile.json").is_file()
assert folder == root / "shared"
assert sys.stdin.isatty() and sys.stdout.isatty()
assert not os.environ.get("OPENAI_API_KEY")
marker = home / "fixture-thread"
if sys.argv[1:] == ["--no-daemon"]:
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
    assert sys.argv[1:] == ["--no-daemon", "resume", thread]
    print("Original thread resumed on this server")
while True:
    try:
        line = input("› ")
    except EOFError:
        break
    if line in {"exit", "/exit"}:
        print(f"\nTo continue this session, run:\n  codex resume {thread}", flush=True)
        break
    if line == "question":
        print("Fixture VPS decision", flush=True)
        answer = input("Enter to submit answer ")
        assert answer == "later"
        print("\x1b[2J\x1b[HServer question deferred", flush=True)
        continue
    print("Input delivered on server", flush=True)
