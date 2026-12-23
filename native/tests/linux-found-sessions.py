"""Open the conversations that a person had before Togle in the real window.

The home folder belongs to a made-up person who used Claude Code, Codex and
Hermes, with three accounts of Claude Code. The host finds them by itself. The
window lists them, reads them and goes on with one in its own agent. It takes
one over from a terminal, and opens one that runs in the background (X11 and
AT-SPI).
"""

import json
import os
from pathlib import Path
import pty
import signal
import subprocess
import sys

from linux_ui import editor, focus_window, press, rpc, test_agent, type_in, until, visible

WORDS = "Go on with it"
NOT_HERE = ("Togle is not running this task. Continue it here: it opens as Claude Code's own screen, "
            "to answer there.")
ELSEWHERE = "It runs in its own window, where it is answered."
GONE = "The folder of this conversation is gone, so it can’t continue here."
IN_TERMINAL = "It runs in a terminal. Take over ends it there and opens the same conversation here."
TAKES_OVER = "This ends the Claude Code running in its terminal and opens the same conversation here."
IN_BACKGROUND = "It runs in the background. Open its screen here to see it and answer it."


class Conversations:
    def __init__(self, home, endpoint, env):
        self.home = home
        self.endpoint = endpoint
        self.env = env
        self.made = {row["key"]: row for row in home["sessions"]}
        self.programs = []

    def row(self, key):
        rows = [row for row in rpc(self.endpoint, "list")["data"] if row["label"] == self.made[key]["title"]]
        assert len(rows) == 1, f"{key} is listed once: {rows}"
        return rows[0]

    def open(self, key):
        """Show it, and wait for its last words."""
        press(self.made[key]["title"])
        until(lambda: visible(self.made[key]["texts"][-1]), "the end of " + key)

    def start(self, name, stdin, output=subprocess.DEVNULL):
        """Claude Code as the person starts it, without Togle."""
        made = self.home["programs"][name]
        program = subprocess.Popen([made["program"], *made["args"]], cwd=made["folder"],
                                   env={**self.env, **made["env"]}, stdin=stdin, stdout=output,
                                   stderr=output, start_new_session=True)
        self.programs.append(program)
        until(lambda: self.told(program.pid), "the program " + name)
        return program

    def told(self, pid):
        """The folder, the account and the arguments of an agent, and then its words."""
        trace = Path(self.home["notes"]) / f"fixture-{pid}.txt"
        lines = trace.read_text().splitlines() if trace.exists() else []
        return lines if len(lines) >= 3 else None

    def goes_on(self, key, expected):
        """One agent of its account runs in its project and answers here."""
        made = self.made[key]
        until(lambda: editor("Reply to the agent"), "the reply box of " + key, 25)
        master = self.row(key)
        assert not master["ended"] and not master.get("outside"), master
        folder, account, arguments = until(lambda: self.told(master["pid"]), "the agent of " + key)[:3]
        assert Path(folder).samefile(made["folder"])
        name, _, home = account.partition("=")
        if made["account"] == "Default":
            assert account == "CLAUDE_CONFIG_DIR is not set"
        else:
            assert name == "CLAUDE_CONFIG_DIR" and Path(home).samefile(made["home"])
        assert arguments == expected
        type_in("Reply to the agent", WORDS)
        press("Send")
        until(lambda: visible("CLI received " + WORDS), "the answer in the same conversation", 25)
        assert self.told(master["pid"])[3:] == [WORDS]
        assert all(visible(text) for text in made["texts"])


def review(found):
    home, made = found.home, found.made
    until(focus_window, "the window of the made-up person")
    press("Agents")
    for label in ("Garden · 4 sessions", "Bakery · 2 sessions", "Shed · 1 session", "Earlier · 1"):
        until(lambda: visible(label), label, 20)
    for key, row in made.items():
        assert bool(visible(row["title"])) == row["this_week"], key
    press("Earlier · 1")
    until(lambda: visible("Bakery · 1 session") and visible(made["old"]["title"]), "a conversation of last week")
    for key in ("codex", "studio", "hermes", "old"):
        found.open(key)
        assert all(visible(text) for text in made[key]["texts"]), key
        assert visible("Continue here") and not editor("Reply to the agent"), key
    print("The window listed eight conversations of three programs by project and read four of them.", flush=True)

    found.open("gone")
    until(lambda: visible(GONE), "the note about a missing folder")
    assert not visible("Continue here") and not editor("Reply to the agent")
    found.open("editor")
    until(lambda: visible(ELSEWHERE), "the note about an open editor")
    assert not visible("Continue here") and not editor("Reply to the agent")
    Path(home["editor"]).unlink()
    until(lambda: visible(NOT_HERE) and visible("Continue here") and not visible(ELSEWHERE),
          "the way on after the editor closed it", 25)

    found.open("long")
    shown = rpc(found.endpoint, "codex_chat", session=found.row("long")["id"])["data"]["messages"]
    texts = made["long"]["texts"]
    before = texts[texts.index(shown[0]["text"]) - 1]
    assert not visible(before)
    press("Show earlier")
    until(lambda: visible(before), "the part before it", 20)
    print("A conversation in an editor stayed there until the editor closed it, and a long one showed its earlier part.",
          flush=True)

    found.open("garden")
    until(lambda: visible(NOT_HERE), "a conversation that Togle does not run")
    press("Terminal")
    place = f"Continue {made['garden']['title']} in {found.row('garden')['folder']} to open Terminal."
    until(lambda: visible(place), "the page without a terminal")
    press("Chat")
    assert not list(Path(home["notes"]).glob("fixture-*.txt")), "looking at a conversation starts no agent"
    press("Continue here")
    until(lambda: not visible("Continue here"), "the agent of the conversation", 25)
    found.goes_on("garden", "--resume " + made["garden"]["thread"])
    assert len(list(Path(home["notes"]).glob("fixture-*.txt"))) == 1
    print("The window went on with one conversation in its own agent, in the folder of its project.", flush=True)


def moves(found):
    """What the person runs without Togle goes on in the window."""
    screen, keys = pty.openpty()
    terminal = found.start("terminal", keys, keys)
    os.close(keys)
    until(lambda: visible("Take over"), "the button of a conversation in a terminal", 25)
    press("Take over")
    until(lambda: visible(TAKES_OVER) and visible("End it and take over"), "what a takeover does")
    press("Cancel")
    until(lambda: visible(IN_TERMINAL) and not visible(TAKES_OVER), "the conversation as it was")
    assert terminal.poll() is None and not editor("Reply to the agent"), "Cancel changes nothing"
    press("Take over")
    press("End it and take over")
    assert terminal.wait(timeout=20) == -signal.SIGTERM
    os.close(screen)
    until(lambda: not visible("Take over"), "the end of the takeover", 25)
    # The words that started the program in the terminal say which model it uses.
    found.goes_on("studio", f"--resume {found.made['studio']['thread']} --model opus")
    print("Cancel left the program in the terminal alone. Take over ended it and went on with the same conversation.",
          flush=True)

    worker = found.start("background", subprocess.PIPE)
    found.open("old")
    until(lambda: visible(IN_BACKGROUND), "the note about work in the background", 25)
    assert not editor("Reply to the agent")
    press("Open here")
    until(lambda: not visible("Open here"), "the screen of the work in the background", 25)
    found.goes_on("old", "attach " + found.home["job"])
    assert worker.poll() is None, "the work in the background goes on"
    print("The window opened the screen of a conversation in the background, which kept running.", flush=True)


def main():
    builder, host, window, library, folder = sys.argv[1:]
    work = Path(folder).resolve() / "found-sessions"
    work.mkdir(mode=0o700)
    # This program stands for the editor that has one of the conversations open.
    made = subprocess.run([builder, work / "home", test_agent(work), str(os.getpid())],
                          check=True, capture_output=True)
    home = json.loads(made.stdout)
    env = dict(os.environ, TOGLE_NATIVE_DEV_DATA=str(work / "data"), TOGLE_GHOSTTY_VT=library,
               TOGLE_NATIVE_HEADLESS="1", **home["env"])
    for name in home["unset"]:
        env.pop(name, None)
    endpoint = work / "host.sock"
    with (work / "desktop.log").open("w") as log:
        server = subprocess.Popen([host, str(endpoint), "serve"], env=env, stdout=log, stderr=log)
        try:
            until(endpoint.exists, "the host of the made-up person")
            app = subprocess.Popen([window, library, "workspace", str(endpoint)], env=env, stdout=log, stderr=log)
            found = Conversations(home, endpoint, env)
            try:
                review(found)
                moves(found)
            finally:
                for program in found.programs:
                    program.kill()
                    program.wait(timeout=10)
                app.terminate()
                app.wait(timeout=10)
        finally:
            server.terminate()
            server.wait(timeout=10)


if __name__ == "__main__":
    main()
