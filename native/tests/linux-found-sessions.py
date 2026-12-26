"""Open the conversations that a person had before Togle in the real window.

The home folder belongs to a made-up person who used Claude Code, Codex and
Hermes, with three accounts of Claude Code. The host finds them by itself. The
window lists them. It reads the ones that can't open here, and starts the agent
of one as soon as someone chooses it. It takes one over from a terminal, and
opens one that runs in the background (X11 and AT-SPI).
"""

import json
import os
from pathlib import Path
import pty
import signal
import subprocess
import sys

from linux_ui import (activate, editor, focus_window, press, rpc, starting, test_agent, typing_in,
                      until, visible)

WORDS = "Go on with it"
NOT_HERE = ("Togle is not running this task. Continue it here: it opens as Claude Code's own screen, "
            "to answer there.")
ELSEWHERE = "It runs in its own window, where it is answered."
GONE = "The folder of this conversation is gone, so it can’t continue here."
IN_TERMINAL = "It runs in a terminal. Take over ends it there and opens the same conversation here."
TAKES_OVER = "This ends the Claude Code running in its terminal and opens the same conversation here."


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

    def listed(self, key):
        """Its row in the sidebar. The agent, its account and its state follow the title."""
        return starting(self.made[key]["title"] + ", ")

    def open(self, key):
        """Choose it. An agent that can go on here starts at once."""
        activate(until(lambda: self.listed(key), key)[0])

    def said(self, key):
        """What the host reads from the conversation that its agent saved."""
        return [row["text"] for row in rpc(self.endpoint, "codex_chat", session=self.row(key)["id"])["data"]["messages"]]

    def reads(self, key):
        """Show what was said, without the agent."""
        press("Read the conversation")
        until(lambda: all(visible(text) for text in self.made[key]["texts"]), "the words of " + key)
        assert not editor("Reply to the agent"), key

    def outside(self, key, place):
        """The host sees that the person runs it there."""
        until(lambda: self.row(key).get("outside") == place, f"{key} in its {place}", 25)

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
        """One agent of its account runs in its project, and its terminal takes the keys."""
        made = self.made[key]
        until(lambda: not self.row(key)["ended"] and typing_in("Agent terminal"), "the terminal of " + key, 25)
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
        until(lambda: rpc(self.endpoint, "codex_chat", session=master["id"])["data"]["ready"], "the prompt of " + key, 25)
        subprocess.run(["xdotool", "type", "--delay", "32", "--", WORDS], check=True)
        subprocess.run(["xdotool", "key", "Return"], check=True)
        until(lambda: self.told(master["pid"])[3:] == [WORDS], "the words in its own agent", 25)
        assert set(made["texts"]) <= set(self.said(key)), "it is the same conversation"


def review(found):
    home, made = found.home, found.made
    until(focus_window, "the window of the made-up person")
    for project in ("Garden on ", "Bakery on ", "Shed on ", "Earlier · 1 on "):
        until(lambda: starting(project), project, 20)
    for key, row in made.items():
        assert bool(found.listed(key)) == row["this_week"], key
    activate(starting("Earlier · 1 on ")[0])
    until(lambda: found.listed("old"), "a conversation of last week")
    for key in ("codex", "studio", "hermes", "old"):
        assert set(made[key]["texts"]) <= set(found.said(key)), key
    print("The window listed eight conversations of three programs by project. The host read four of them.", flush=True)

    found.open("gone")
    until(lambda: visible(GONE) and visible("Read the conversation"), "the note about a missing folder")
    assert not visible("Continue")
    found.reads("gone")
    assert not visible("Continue here")
    press("Back to terminal")
    until(lambda: visible("Read the conversation"), "the page without a terminal")
    found.open("editor")
    until(lambda: visible(ELSEWHERE) and visible("Read the conversation"), "the note about an open editor")
    assert not visible("Continue")
    found.reads("editor")
    assert not visible("Continue here")
    Path(home["editor"]).unlink()
    until(lambda: visible(NOT_HERE) and visible("Continue here") and not visible(ELSEWHERE),
          "the way on after the editor closed it", 25)
    assert not list(Path(home["notes"]).glob("fixture-*.txt")), "reading a conversation starts no agent"
    print("A conversation without its folder and one in an editor stayed closed here. Both could be read.", flush=True)

    found.open("garden")
    found.goes_on("garden", "--resume " + made["garden"]["thread"])
    assert len(list(Path(home["notes"]).glob("fixture-*.txt"))) == 1
    print("Choosing a conversation went on with it in its own agent, in the folder of its project.", flush=True)


def moves(found):
    """What the person runs without Togle goes on in the window."""
    screen, keys = pty.openpty()
    terminal = found.start("terminal", keys, keys)
    os.close(keys)
    found.outside("studio", "terminal")
    found.open("studio")
    until(lambda: visible(IN_TERMINAL) and visible("Take over"), "the button of a conversation in a terminal", 25)
    press("Take over")
    until(lambda: visible(TAKES_OVER) and visible("End it and take over"), "what a takeover does")
    press("Cancel")
    until(lambda: visible(IN_TERMINAL) and not visible(TAKES_OVER), "the conversation as it was")
    assert terminal.poll() is None and not visible("Agent terminal"), "Cancel changes nothing"
    press("Take over")
    press("End it and take over")
    assert terminal.wait(timeout=20) == -signal.SIGTERM
    os.close(screen)
    # The words that started the program in the terminal say which model it uses.
    found.goes_on("studio", f"--resume {found.made['studio']['thread']} --model opus")
    print("Cancel left the program in the terminal alone. Take over ended it and went on with the same conversation.",
          flush=True)

    worker = found.start("background", subprocess.PIPE)
    found.outside("old", "background")
    found.open("old")
    found.goes_on("old", "attach " + found.home["job"])
    assert worker.poll() is None, "the work in the background goes on"
    print("Choosing a conversation in the background opened its screen, and its work kept running.", flush=True)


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
