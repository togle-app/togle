"""Check that Ask Geni opens the exact waiting CLI using X11 and AT-SPI."""

import json
from pathlib import Path
import os
import socket
import struct
import subprocess
import sys
import time

import pyatspi
from linux_ui import activate, desktop, focus_window, until, visible


host, window, library, directory = sys.argv[1:]
work = Path(directory).resolve()
endpoint = work / "geni-review.sock"
fixture = os.environ.get("TOGLE_TEST_TERMINAL_FIXTURE")
if not fixture:
    fixture = str(work / "terminal-fixture")
    subprocess.run([os.environ.get("RUSTC", "rustc"), "--edition=2024",
                    Path(__file__).resolve().with_name("terminal-agent.rs"), "-o", fixture], check=True)
model_peer = os.environ.get("TOGLE_NATIVE_TEST_GOAL_MODEL")
data_folder = work / ("togle-reach-fixture-ui" if model_peer else "review-data")


def rpc(action, **fields):
    request = json.dumps({"version": 1, "action": {"action": action, **fields}}).encode()
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(2)
        client.connect(str(endpoint))
        client.sendall(struct.pack("<I", len(request)) + request)
        with client.makefile("rb") as reply:
            return json.loads(reply.read(struct.unpack("<I", reply.read(4))[0]))


def launch_from_groups():
    def press(label):
        activate(until(lambda: visible(label), label)[0])

    def start(label, line, expected_folder=None, *, chat=False):
        before = {item["id"]: (item["pid"], item["folder"]) for item in rpc("list")["data"] if item.get("cli")}
        prior = {key: value.read_bytes() for key, value in logs.items() if value}
        press("New task in " + label)
        until(lambda: visible("Choose folder…"), "the new profile and destination")
        if expected_folder:
            assert visible(str(expected_folder))
        subprocess.run(["xdotool", "type", "--delay", "28", "--", line], check=True)
        if model_peer:
            # The Codex profile only answers Geni. Explicitly choose the
            # separate terminal fixture when both types are installed.
            button = visible("Choose folder…")[0].queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
            subprocess.run(["xdotool", "mousemove", str(button.x + 10),
                            str(button.y + button.height // 2 - 54), "click", "1"], check=True)
            press("New session · first-project · Claude Code")
            until(lambda: not visible("New session · Test planning · Codex"), "the terminal profile selected")
        press("Send")
        def created():
            return [row for row in rpc("list")["data"] if row["id"] not in before and row.get("cli")]
        rows = until(created, "one CLI started by the group")
        assert len(rows) == 1 and not rows[0].get("parent")
        master = rows[0]
        key = master["id"]
        log = data_folder / "claude" / master["cli"]["id"] / f"fixture-{master['pid']}.txt"
        logs[key] = log
        until(lambda: log.is_file() and log.read_text().splitlines()[3:] == [line], "one delivery to the new master")
        if chat:
            until(lambda: not visible("Choose folder…") and visible("Open agent") and visible(line),
                  "Chat for the new task")
            assert not visible("Release input")
            assert visible("Claude Code · " + master["cli"]["name"]), "account belongs to the CLI, even after retitling"
            press("Open agent")
            until(lambda: visible("Open task") and visible("Agent terminal"), "the linked master")
        else:
            until(lambda: not visible("Choose folder…") and visible("Release input"), "the new agent terminal")
        matches = [task for task in rpc("tasks")["data"] if key in task.get("sessions", [])]
        assert len(matches) == 1 and matches[0]["sessions"] == [key] and matches[0]["title"] == line
        assert rpc("agent_groups")["data"]["titles"][str(key)] == line
        for pid in (master["pid"] + 1, master["pid"]):
            assert rpc("queue_agent_task", session=key, pid=pid, text="no duplicate", image=None)["result"] == "error"
        assert log.read_text().splitlines()[3:] == [line]
        if expected_folder:
            assert Path(master["folder"]).samefile(expected_folder)
            assert Path(log.read_text().splitlines()[0]).samefile(expected_folder)
        assert len(created()) == 1
        assert before == {item["id"]: (item["pid"], item["folder"]) for item in rpc("list")["data"] if item["id"] in before}
        assert prior == {key: logs[key].read_bytes() for key in prior}
        return key

    original = start("first-project", "Inspect this project", work / "first-project")
    assert str(original) not in rpc("agent_groups")["data"]["placed"]
    press("New group")
    until(lambda: visible("Create group"), "the next group name")
    subprocess.run(["xdotool", "type", "--delay", "27", "--", "New releases"], check=True)
    press("Create group")
    press("Settings")
    until(lambda: visible("Task shortcuts open in"), "the task shortcut preference")
    press("Chat")
    until(lambda: (data_folder / "desktop-task-shortcuts").read_text().strip() == "chat", "saved shortcut choice")
    press("Agents")
    custom = start("New releases", "Compare the notes", chat=True)
    group = rpc("agent_groups")["data"]
    target = next(row["key"] for row in group["made"] if row["name"] == "New releases")
    assert group["placed"].get(str(custom)) == target and str(original) not in group["placed"]
    assert logs[original].read_text().splitlines()[3:] == ["Inspect this project"]
    print("New task started one CLI per group. Each request created one linked task, Terminal and Chat opened the right master and duplicate requests were refused.")


def review_scheduled_run(folder, profile):
    # The same profile may own a live CLI and a batch job. The run's result
    # must never attach to that CLI or appear as another interactive agent.
    before = {(row["id"], row["pid"]) for row in rpc("list")["data"]
              if not row.get("background_job")}
    name = "Check the scheduled report"
    schedule = rpc("save_scheduled_job", schedule=dict(
        title=name, instructions="Summarize the fixture.", first_day="2099-01-01", time="09:00",
        repeat="once", timezone="UTC", folder=str(folder), profile="claude:" + profile))
    assert schedule["result"] == "scheduled_job", schedule
    saved = schedule["data"]
    def run_once():
        job = next(row for row in rpc("scheduled_jobs")["data"]["jobs"] if row["id"] == saved["id"])
        reply = rpc("run_scheduled_job", id=job["id"], version=job["version"])
        assert reply["result"] == "job_run", reply
        def finished():
            job = next(row for row in rpc("scheduled_jobs")["data"]["jobs"] if row["id"] == saved["id"])
            return job["latest"]["state"] == "finished" and job["latest"]["session"]
        return until(finished, "the scheduled fixture result")

    response = data_folder / "claude" / profile / "fixture-report.txt"
    response.write_text("First scheduled response")
    original = run_once()
    activate(until(lambda: visible("Tasks"), "the Tasks tab")[0])
    activate(until(lambda: visible("Scheduled"), "the scheduled tasks tab")[0])
    activate(until(lambda: visible("History for " + name), "the job's history")[0])
    activate(until(lambda: visible("View result"), "the first result")[0])
    until(lambda: visible("First scheduled response") and visible("Back to history"), "the read-only report")
    response.write_text("Second scheduled response")
    assert run_once() != original
    time.sleep(1.3)
    assert visible("First scheduled response") and not visible("Second scheduled response")
    activate(visible("Back to history")[0])
    activate(until(lambda: len(visible("View result")) == 2 and visible("View result"), "both reports")[0])
    until(lambda: visible("Second scheduled response") and visible("Open session"), "the latest report")
    activate(visible("Open session")[0])
    until(lambda: visible("Second scheduled response") and not visible("Back to history"), "the selected session")
    assert not visible("Take input") and not visible("Stop agent") and not visible("Agent terminal")
    after = {(row["id"], row["pid"]) for row in rpc("list")["data"]
             if not row.get("background_job")}
    assert after == before, (after, before)
    print("View result stayed on the original scheduled report. Open session did not create or replace an agent.")

    def press(label):
        activate(until(lambda: visible(label), label)[0])

    def confirm_dialog():
        press("Options for " + name)
        press("Remove schedule")
        until(lambda: visible("Remove this schedule?") and visible("Cancel"), "the removal review")

    def jobs():
        return rpc("scheduled_jobs")["data"]

    press("Tasks")
    if not visible("History for " + name):
        press("Scheduled")
    confirm_dialog()
    press("Cancel")
    until(lambda: not visible("Remove this schedule?"), "Cancel to close the review")
    job = next(row for row in jobs()["jobs"] if row["id"] == saved["id"])
    confirm_dialog()
    changed = rpc("set_schedule_enabled", id=job["id"], version=job["version"], enabled=False)
    assert changed["result"] == "scheduled_job", changed
    until(lambda: not visible("Remove this schedule?") and
          visible("The schedule changed. Check the latest version before removing it."), "the stale confirmation to close")
    assert any(row["id"] == job["id"] for row in jobs()["jobs"])
    confirm_dialog()
    press("Remove schedule")
    until(lambda: jobs().get("past_jobs", {}).get(str(job["id"])) == name and visible("Recent runs"),
          "the removed schedule in the past run list")
    assert all(row["id"] != job["id"] for row in jobs()["jobs"])
    assert not visible("Options for " + name)
    press("History for " + name)
    until(lambda: visible("Schedule removed") and len(visible("View result")) == 2, "both saved runs")
    activate(visible("View result")[1])
    until(lambda: visible("First scheduled response") and visible("Back to history"), "the original session")
    press("Close")
    until(lambda: not visible("Back to history"), "the saved result to close")
    assert {(row["id"], row["pid"]) for row in rpc("list")["data"] if not row.get("background_job")} == before
    print("Schedule removal kept both earlier reports, refused a stale confirmation and preserved the live agent slots.")


def review_skills():
    def press(label):
        activate(until(lambda: visible(label), label)[0])

    def field(name, text):
        def entry():
            return next((node for node in visible(name)
                         if node.getState().contains(pyatspi.STATE_EDITABLE)), None)
        control = until(entry, f"the {name} field")
        rect = control.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        subprocess.run(["xdotool", "mousemove", str(rect.x + 14), str(rect.y + rect.height // 2),
                        "click", "1", "key", "ctrl+a"], check=True)
        subprocess.run(["xdotool", "type", "--delay", "24", "--", text], check=True)

    def catalog():
        return rpc("geni_skills", command={"op": "list"})["data"]["skills"]

    press("Skills")
    press("New skill")
    field("Name", "Release notes")
    field("Instructions", "Summarize {input}")
    press("Save skill")
    first = until(lambda: catalog(), "the saved skill")[0]
    assert first["key"] == "release-notes" and first["needs_input"], first
    press("Back to Ask Geni")
    press("Choose skill")
    until(lambda: visible("/updates"), "the first built-in shortcut")
    rect = visible("Send")[0].queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x - 65), str(rect.y + rect.height // 2),
                    "click", "1", "type", "--delay", "40", "--", "/NOTES"], check=True)
    press("/release-notes")
    subprocess.run(["xdotool", "key", "Return"], check=True)
    until(lambda: visible("Add a detail after /release-notes."), "the required argument")
    subprocess.run(["xdotool", "key", "ctrl+a", "BackSpace"], check=True)
    press("Skills")
    press("Edit /release-notes")
    field("Shortcut", "deploy-report")
    press("Save skill")
    edited = until(lambda: catalog()[0]["key"] == "deploy-report" and catalog()[0], "the shortcut edit")
    assert edited["at"] == dict(first["at"], version=2)
    press("Edit /deploy-report")
    press("Delete skill")
    press("Keep")
    assert catalog() == [edited]
    press("Delete skill")
    press("Confirm delete")
    until(lambda: not catalog(), "the confirmed deletion")
    press("Back to Ask Geni")
    assert all(log.read_text().splitlines()[3:] == ["trust"] for log in logs.values())
    print("Skills saved, required an argument, retained the ID through an edit and deleted only after confirmation.")


def review_goal(second):
    def press(label):
        activate(until(lambda: visible(label), label)[0])

    def goal():
        result = rpc("geni_goal", context=selection["context"], command={"op": "view"})
        assert result["result"] == "geni_goal", result
        return result["data"]["view"]

    available = goal()
    assert available["title"] is None and len(available["sessions"]) == 2, available
    target = next(row for row in available["sessions"] if row["target"]["session"] == second["session"])
    word = target["project"].split("-")[0]
    title = "Check " + word
    send = until(lambda: visible("Send"), "the Ask Geni composer")[0]
    rect = send.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x - 65), str(rect.y + rect.height // 2),
                    "click", "1", "key", "ctrl+a"], check=True)
    subprocess.run(["xdotool", "type", "--delay", "35", "--", "/goal " + title], check=True)
    subprocess.run(["xdotool", "key", "Return"], check=True)
    until(lambda: visible("Sessions · 1 of 12"), "a single suggested master")
    press("Save goal")
    saved = until(lambda: goal()["title"] == title and goal(), "the named goal saved locally")
    assert saved["linked"] == [target["target"]] and not saved["missing"], saved
    assert all(log.read_text().splitlines()[3:] == ["trust"] for log in logs.values())
    press("1 session")
    until(lambda: visible("Linked sessions"), "linked sessions page")
    press("Back to Ask Geni")
    press("Edit goal")
    press("Clear goal")
    press("Keep goal")
    assert goal()["at"] == saved["at"]
    press("Back to Ask Geni")
    press("Review blocker")
    print("Goal suggested and followed only one waiting CLI. Checking progress and opening the blocker sent no input.")


def check_idle_agent(second):
    def press(label):
        activate(until(lambda: visible(label), label)[0])

    # The second agent is idle while the first still needs a decision.
    before = {key: log.read_text() for key, log in logs.items()}
    original = {row["id"]: row["pid"] for row in rpc("list")["data"]}
    send = until(lambda: visible("Send"), "the Geni composer")[0]
    rect = send.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x - 65), str(rect.y + rect.height // 2),
                    "click", "1", "key", "ctrl+a"], check=True)
    subprocess.run(["xdotool", "type", "--delay", "35", "--", "Get updates from Claude Code"], check=True)
    subprocess.run(["xdotool", "key", "Return"], check=True)
    until(lambda: visible("Latest updates") and visible("Needs a decision · 1") and visible("Recent · 1"),
          "the waiting and idle groups")
    updates = rpc("geni_goal", context=selection["context"], command={"op": "updates"})["data"]["rows"]
    idle = next(row["session"] for row in updates if row["session"]["target"]["session"] == second["session"])
    waiting = next(row["session"] for row in updates if row["session"]["state"] == "waiting")
    name = "Open session " + idle["title"]
    review = "Review blocker " + waiting["title"]
    assert len(visible(name)) == 1 and len(visible(review)) == 1
    control = next(node for node in visible("Find sessions") if node.getState().contains(pyatspi.STATE_EDITABLE))
    rect = control.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x + 12), str(rect.y + rect.height // 2), "click", "1"], check=True)
    subprocess.run(["xdotool", "key", "ctrl+a", "type", "--delay", "25", "--",
                    "Get updates from Claude on Missing laptop"], check=True)
    until(lambda: visible("No matching sessions are available.") and not visible(review) and not visible(name),
          "an unknown laptop to hide every session")
    subprocess.run(["xdotool", "key", "ctrl+a", "type", "--delay", "35", "--", "Claude idle"], check=True)
    until(lambda: not visible(review) and visible(name), "the matching idle Claude only")
    press(name)
    until(lambda: visible("Agent terminal") and not visible("Close Geni"), "the existing idle CLI")
    assert rpc("codex_chat", session=second["session"])["data"]["ready"]
    assert original == {row["id"]: row["pid"] for row in rpc("list")["data"]}
    assert before == {key: log.read_text() for key, log in logs.items()}
    press("Ask Geni")
    press("1 session")
    until(lambda: visible("Linked sessions") and visible(name), "the linked idle agent")
    press(name)
    until(lambda: visible("Agent terminal") and not visible("Close Geni"), "the linked master")
    assert before == {key: log.read_text() for key, log in logs.items()}
    print("Latest updates understood the provider and rejected an unknown computer. Filtered and goal links opened the same CLI without input.")
    press("Ask Geni")


def clear_goal():
    def press(label):
        activate(until(lambda: visible(label), label)[0])

    press("Edit goal")
    press("Clear goal")
    press("Confirm clear")
    until(lambda: not visible("Current goal") and visible("Goal"), "the cleared goal")
    result = rpc("geni_goal", context=selection["context"], command={"op": "view"})
    assert result["data"]["view"]["title"] is None
    assert all(not row["ended"] for row in rpc("list")["data"] if row["id"] in logs)


def edited_text(node=desktop):
    if node is None:
        return
    if node.getState().contains(pyatspi.STATE_EDITABLE):
        yield node.queryText().getText(0, -1)
    for child in node:
        yield from edited_text(child)


def cancel_proposal(prompt):
    until(lambda: visible("Save schedule") and prompt in edited_text(), "the schedule instructions")
    activate(until(lambda: visible("Cancel"), "cancel the draft")[0])
    until(lambda: not visible("Save schedule"), "the closed schedule form")
    assert not rpc("scheduled_jobs")["data"]["jobs"]


def review_hidden_edit(request):
    def composer():
        return next((node for node in visible("Add a task")
                     if node.getState().contains(pyatspi.STATE_EDITABLE)), None)

    entry = until(composer, "the desktop task editor")
    rect = entry.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x + 12), str(rect.y + rect.height // 2), "click", "1"], check=True)
    draft = "Unsubmitted task for the Dev update"
    subprocess.run(["xdotool", "type", "--delay", "22", "--", draft], check=True)
    until(lambda: visible("Add"), "the unsaved new task")
    activate(until(lambda: visible("Task options"), "the task options button")[0])
    until(lambda: visible("Start with an agent"), "the agent shortcut")
    activate(until(lambda: visible("Schedule a task"), "the schedule shortcut")[0])
    cancel_proposal(draft)
    until(lambda: not composer(), "the hidden editor")
    request.touch()
    label = "Dev update ready · Finish or clear the new task in Tasks to reload"
    until(lambda: visible(label), "a named Dev update blocker")
    time.sleep(1.1)
    assert not request.with_suffix(".view").exists()
    button = visible("Show edit")[0]
    rect = button.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x + rect.width // 2), str(rect.y + rect.height // 2),
                    "mousedown", "1"], check=True)
    try:
        time.sleep(.25)
        assert visible("Show edit") and visible(label)
    finally:
        subprocess.run(["xdotool", "mouseup", "1"], check=True)
    until(lambda: composer() and composer().getState().contains(pyatspi.STATE_FOCUSED), "the original focused draft")
    assert composer().queryText().getText(0, -1) == draft
    assert visible(label) and not request.with_suffix(".view").exists()
    request.unlink()
    subprocess.run(["xdotool", "key", "ctrl+a", "BackSpace"], check=True)
    until(lambda: not visible("Add") and not visible(label), "the cleared draft and withdrawn update")
    print("Show edit returned from Scheduled to the exact unsent task, kept its text and stayed visible through a held click.")


def review_assistant_name(request, selection):
    def press(label):
        activate(until(lambda: visible(label), label)[0])

    def field():
        return next((node for node in visible("Assistant name")
                     if node.getState().contains(pyatspi.STATE_EDITABLE)), None)

    def saved():
        return rpc("geni_connection")["data"]["assistant"]

    original = saved()
    assert original["name"] == "Geni"
    press("Tasks")
    until(lambda: not visible("Accounts"), "the Tasks page")
    if not visible("Send"):
        press("Ask Geni")
    press("Assistant settings")
    rect = until(field, "the assistant name editor").queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x + 12), str(rect.y + rect.height // 2),
                    "click", "1", "key", "ctrl+a", "type", "--delay", "35", "--", "Nora"], check=True)
    until(lambda: visible("Save name") and visible("Nora · on your behalf"), "the name and preview")
    press("Close Geni")
    until(lambda: not field(), "the hidden name edit")
    request.touch()
    label = "Dev update ready · Save or revert the assistant name in Assistant settings to reload"
    until(lambda: visible(label), "an unsaved assistant name")
    press("Show edit")
    assert until(field, "the protected assistant name").queryText().getText(0, -1) == "Nora"
    assert saved() == original and not request.with_suffix(".view").exists()
    request.unlink()
    changed = rpc("rename_assistant", context=selection["context"], change={"at": original["at"], "name": "Alex"})
    assert changed["result"] == "geni_connection"
    until(lambda: visible("Keep my edit") and visible("Use saved name"), "the newer name from the phone")
    assert field().queryText().getText(0, -1) == "Nora"
    press("Keep my edit")
    until(lambda: visible("Save name") and not visible("Keep my edit"), "renewed consent to save")
    assert saved()["name"] == "Alex"
    press("Save name")
    until(lambda: visible("Ask Nora") and saved()["name"] == "Nora", "the new assistant name")
    saved_name = saved()
    changed = rpc("rename_assistant", context=selection["context"], change={"at": saved_name["at"], "name": "Geni"})
    assert changed["result"] == "geni_connection"
    until(lambda: not visible("Ask Nora") and visible("Send"), "the name reset from the other client")
    print("Assistant settings restored an unsaved name on Dev reload, protected it against a concurrent rename and reflected a later reset.")


def review_memory(request, selection):
    def press(label):
        activate(until(lambda: visible(label), label)[-1])

    def command(**change):
        reply = rpc("geni_memory", context=selection["context"], command=change or {"op": "open"})
        assert reply["result"] == "geni_memory", reply["result"]
        return reply["data"]

    def field():
        return next((node for node in visible("What should Geni remember?")
                     if node.getState().contains(pyatspi.STATE_EDITABLE)), None)

    def typed():
        return until(field, "preference editor").queryText().getText(0, -1)

    def enter(text):
        rect = until(field, "preference editor").queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        subprocess.run(["xdotool", "mousemove", str(rect.x + 12), str(rect.y + 12), "click", "1",
                        "key", "ctrl+a", "type", "--delay", "28", "--", text], check=True)
        until(lambda: typed() == text, "the complete preference")

    before = [(row["id"], row["pid"]) for row in rpc("list")["data"]]
    assert selection["memory"] and not command()["notes"]
    rect = until(lambda: visible("Send"), "the Geni composer")[0].queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    note = "Show calendar conflicts first."
    subprocess.run(["xdotool", "mousemove", str(rect.x - 62), str(rect.y + rect.height // 2),
                    "click", "1", "type", "--delay", "30", "--", "/remember " + note], check=True)
    subprocess.run(["xdotool", "key", "Return"], check=True)
    assert typed() == note and not command()["notes"]
    press("Close Geni")
    until(lambda: not field(), "the hidden memory editor")
    request.touch()
    label = "Dev update ready · Save or discard the preference in Ask Geni to reload"
    until(lambda: visible(label), "an unsaved preference blocks live reload")
    press("Show edit")
    assert typed() == note and not request.with_suffix(".view").exists()
    request.unlink()
    press("Save preference")
    until(lambda: visible(note) and command()["notes"], "a saved preference")
    first = command()
    assert first["notes"][0]["area"] == "meeting"
    press("Edit")
    enter("Short summaries.")
    changed = command(op="preference", at=first["at"], id=first["notes"][0]["id"],
                      area="all", text="Use headings.")
    press("Save preference")
    until(lambda: visible("Refresh memory"), "the stale save refused")
    assert typed() == "Short summaries." and command() == changed
    press("Refresh memory")
    until(lambda: visible("Keep my edit") and visible("Use headings."), "both preference versions")
    assert typed() == "Short summaries."
    press("Keep my edit")
    until(lambda: not visible("Keep my edit") and visible("Save preference"), "renewed permission to edit")
    assert command() == changed
    press("Save preference")
    until(lambda: visible("Short summaries.") and command()["notes"][0]["text"] == "Short summaries.", "the approved edit")
    press("Learn my habits")
    until(lambda: not command()["enabled"], "paused learning")
    press("Reset memory")
    press("Keep")
    assert command()["notes"]
    press("Reset memory")
    press("Forget all")
    until(lambda: not command()["notes"] and visible("Teach Geni"), "confirmed reset")
    assert not command()["enabled"]
    press("Learn my habits")
    until(lambda: command()["enabled"], "learning re-enabled")
    press("Back")
    until(lambda: visible("Send") and not visible("Teach Geni"), "closed memory")
    press("Assistant settings")
    press("What Geni remembers")
    press("Teach Geni")
    enter("Leave this unsaved")
    press("Back to memory")
    press("Keep editing")
    assert typed() == "Leave this unsaved"
    press("Back to memory")
    press("Discard draft")
    press("Back")
    press("Back to Ask Geni")
    until(lambda: visible("Send"), "the empty composer")
    assert not command()["notes"] and not (data_folder / "goal-models.jsonl").exists()
    assert [(row["id"], row["pid"]) for row in rpc("list")["data"]] == before
    print("Desktop memory kept a hidden edit, required review after a concurrent save, paused learning and reset only on confirmation.")


def review_private_draft(request, selection):
    def press(label):
        activate(until(lambda: visible(label), label)[0])

    def focus():
        rect = until(lambda: visible("Send"), "the Geni composer")[0].queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        subprocess.run(["xdotool", "mousemove", str(rect.x - 62), str(rect.y + rect.height // 2),
                        "click", "1"], check=True)

    def draft_text():
        return list(edited_text())

    before = [(row["id"], row["pid"]) for row in rpc("list")["data"]]
    focus()
    note = "Unsent local question"
    subprocess.run(["xdotool", "type", "--delay", "36", "--", note], check=True)
    until(lambda: note in draft_text(), "the private question")
    other = rpc("save_profile", provider="codex", name="Another workspace")["data"]["id"]
    changed = rpc("use_geni_profile", profile=other)["data"]
    assert changed["context"] != selection["context"]
    until(lambda: visible("Review draft") and visible("Discard draft"), "the changed AI connection")
    assert not visible(note) and note not in draft_text() and not visible("Use draft here")
    press("Close Geni")
    until(lambda: not visible("Review draft"), "the hidden draft")
    request.touch()
    until(lambda: visible("Dev update ready · Review or discard the unsent draft in Ask Geni to reload"),
          "the held draft to block Dev reload")
    press("Show edit")
    press("Review draft")
    until(lambda: visible(note) and visible("Use draft here"), "reviewing the local draft")
    assert not visible("Send") and not request.with_suffix(".view").exists()
    request.unlink()
    press("Use draft here")
    until(lambda: note in draft_text(), "the explicitly restored draft")
    restored = rpc("use_geni_profile", profile=selection["profile"])["data"]
    until(lambda: visible("Review draft") and not visible(note), "the draft is private again")
    press("Discard draft")
    focus()
    subprocess.run(["xdotool", "key", "ctrl+z"], check=True)
    time.sleep(.25)
    assert note not in draft_text() and not visible(note) and not visible("Review draft")
    assert [(row["id"], row["pid"]) for row in rpc("list")["data"]] == before
    assert not (data_folder / "goal-models.jsonl").exists()
    print("The desktop kept an unsent draft private across profile changes. Show edit, review and discard worked without a model turn, stale Undo or a new agent.")
    return restored


def review_saved_chat(selection, request, folder):
    global app

    def press(label):
        activate(until(lambda: visible(label), label)[0])

    def saved():
        view = rpc("geni_history", context=selection["context"], command={"action": "open"})
        assert view["result"] == "geni_history", view
        return view["data"]["turns"]

    before = live_identity()
    assert not saved()
    if visible("To-do checks") and visible("Back to Ask Geni"):
        press("Back to Ask Geni")
    elif not visible("Send"):
        press("Ask Geni")
    send = until(lambda: visible("Send"), "the empty Geni composer")[0]
    rect = send.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x - 65), str(rect.y + rect.height // 2),
                    "click", "1", "type", "--delay", "45", "--", "Check pause"], check=True)
    press("Send")
    until(lambda: visible("Preference test passed.") and saved(), "a delivered answer in the selected account")
    single = saved()
    assert len(single) == 1 and single[0]["question"] == "Check pause"
    sealed = list(data_folder.glob("geni-history-*.sealed"))
    assert len(sealed) == 1
    assert b"Check pause" not in sealed[0].read_bytes() and b"Preference test passed." not in sealed[0].read_bytes()
    request.touch()
    assert app.wait(timeout=12) == 0
    view = request.with_suffix(".view").read_text()
    assert "Check pause" not in view and "Preference test passed." not in view
    replacement = work / "history" / "reload"
    replacement.parent.mkdir()
    replacement.with_suffix(".view").write_text(view)
    app = subprocess.Popen([window, library, "workspace", str(endpoint)], stdout=window_log,
                           stderr=window_log, cwd=folder, env=dict(env, TOGLE_NATIVE_DEV_RELOAD=str(replacement)))
    until(focus_window, "a fresh client on the same account")
    until(lambda: visible("Send") and not replacement.with_suffix(".view").exists(), "the restored Ask Geni panel")
    until(lambda: visible("Check pause") and visible("Preference test passed."), "the shared answer after Dev reload")
    assert saved() == single and live_identity() == before
    press("Assistant settings")
    press("Clear this chat")
    press("Cancel")
    assert saved() == single
    press("Clear this chat")
    press("Clear chat")
    until(lambda: not saved() and not visible("Clear this chat"), "only the confirmed conversation cleared")
    press("Back to Ask Geni")
    assert not visible("Check pause") and not visible("Preference test passed.") and live_identity() == before
    assert len((data_folder / "goal-models.jsonl").read_text().splitlines()) == 1
    print("Desktop history restored an encrypted answer across Dev reload. Cancel preserved it and Clear chat kept every master and shell.")


def review_shortcut_habits(selection):
    before = live_identity()
    context = selection["context"]
    shortcut = {"name": "Daily summary", "key": "daily", "instructions": "Brief report for {input}"}

    def catalog(command=None):
        reply = rpc("geni_skills", command=command or {"op": "list"})
        assert reply["result"] == "geni_skills", reply
        return reply["data"]["skills"]

    def habits():
        return rpc("geni_memory", context=context, command={"op": "open"})["data"]["habits"]

    def chat():
        return rpc("geni_history", context=context, command={"action": "open"})["data"]["turns"]

    def press(label):
        activate(until(lambda: visible(label), label)[0])

    def send(text):
        count = len(chat())
        control = until(lambda: visible("Send"), "the Geni composer")[0]
        rect = control.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        subprocess.run(["xdotool", "mousemove", str(rect.x - 65), str(rect.y + rect.height // 2),
                        "click", "1", "type", "--delay", "36", "--", text], check=True)
        press("Send")
        until(lambda: len(chat()) == count + 1 and visible(text), "the delivered shortcut or correction")
        assert chat()[-1]["question"] == text and chat()[-1]["answer"] == "Preference test passed."

    assert not catalog() and not chat() and not habits()
    saved = catalog({"op": "save", "at": None, "skill": shortcut})[0]
    send("/daily first")
    assert "favorite_rank" not in catalog()[0]
    send("Use bullet points")
    send("Use bullets")
    assert len(habits()) == 2 and all(row["count"] == 1 and row["title"].startswith("/daily") for row in habits())
    send("/daily second")
    assert catalog()[0]["favorite_rank"] == 1
    press("Choose skill")
    until(lambda: visible("/daily") and visible("/updates"), "the favorite shortcut before built-ins")
    def top(label):
        return visible(label)[0].queryComponent().getExtents(pyatspi.DESKTOP_COORDS).y
    assert top("/daily") < top("/updates")
    press("Close skills")
    send("Use bullets")
    send("Check pause")
    send("/daily third")
    assert len(habits()) == 2 and any(row["count"] == 3 for row in habits())
    edited = catalog({"op": "save", "at": saved["at"], "skill": shortcut})[0]
    assert edited["at"]["version"] == 2 and "favorite_rank" not in edited
    assert not habits() and live_identity() == before
    assert len((data_folder / "goal-models.jsonl").read_text().splitlines()) == 8
    print("Desktop promoted a used shortcut. Two corrections of one answer counted once. Only the original version adapted.")


def review_subjects(selection):
    def press(label):
        activate(until(lambda: visible(label), label)[0])

    def groups():
        return rpc("agent_groups")["data"]

    def assignments():
        return groups().get("subjects", {})

    def point(label):
        rect = until(lambda: visible(label), label)[0].queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        return rect.x + 35, rect.y + rect.height // 2

    def identity():
        return {row["id"]: (row["pid"], row.get("parent")) for row in rpc("list")["data"] if not row.get("ended")}

    def history():
        return rpc("geni_history", context=selection["context"], command={"action": "open"})["data"]["turns"]

    folder = work / "A-shop"
    folder.mkdir()
    profile = rpc("save_profile", provider="claude", name="Unshared account")["data"]["id"]
    members = {}
    for title in ("Refund totals", "Discount rounding", "Navigation"):
        launch = rpc("launch_profile", provider="claude", id=profile, folder=str(folder))
        assert launch["result"] == "started", launch
        master = launch["data"]
        session = master["id"]
        logs[session] = data_folder / "claude" / profile / f"fixture-{master['pid']}.txt"
        until(lambda: rpc("codex_chat", session=session)["data"]["ready"], "the idle subject fixture")
        rename = rpc("change_agent_groups", version=groups()["version"],
                     change={"kind":"title", "session":session, "name":title})
        assert rename["result"] == "agent_groups", rename
        members[title] = session
    requests = data_folder / "subject-requests.jsonl"
    assert not assignments().get("enabled") and not requests.exists()
    initial = identity()
    prior = history()
    before = {key: logs[key].read_bytes() for key in members.values()}
    press("Settings")
    press("Sort tasks by subject")
    until(lambda: assignments().get("enabled"), "sorting enabled from Settings")
    assert assignments()["connection"] == selection["context"]
    press("Agents")
    until(lambda: visible("New task in A-shop"), "three tasks in the same project")
    assert not requests.exists()
    heading = "Billing · 2 tasks"
    until(lambda: visible(heading), "the related tasks to settle under Billing", timeout=45)
    sent = [json.loads(line) for line in requests.read_text().splitlines()]
    shop = [entry for entry in sent if entry["place"] == "project A-shop"]
    assert shop == [{"place":"project A-shop","tasks":[
        {"id":f"t{n}", "name":title} for n, title in enumerate(members, 1)
    ]}], shop
    assert len(assignments()["sorted"]) >= 3
    press(heading)
    until(lambda: assignments()["folded"] and not visible("Refund totals"), "a folded subject")
    assert visible("Navigation")
    x,y = point("Navigation")
    tx,ty = point(heading)
    subprocess.run(["xdotool", "mousemove", str(x), str(y), "mousedown", "1"], check=True)
    try:
        time.sleep(.1)
        subprocess.run(["xdotool", "mousemove", str(x+16), str(y+8)], check=True)
        time.sleep(.12)
        subprocess.run(["xdotool", "mousemove", str(tx), str(ty)], check=True)
        until(lambda: visible("Refund totals"), "the folded subject preview")
        assert str(members["Navigation"]) not in assignments()["placed"]
    finally:
        subprocess.run(["xdotool", "mouseup", "1"], check=True)
    until(lambda: visible("Billing · 3 tasks"), "one master placed into Billing")
    assert assignments()["placed"].get(str(members["Navigation"])) == "Billing"
    assert not any(row["subject"] == "Billing" for row in assignments()["folded"])
    press("Settings")
    press("Sort tasks by subject")
    until(lambda: not assignments()["enabled"], "sorting off")
    press("Agents")
    until(lambda: visible("New task in A-shop") and not visible("Billing · 3 tasks"), "automatic headings hidden")
    assert history() == prior and identity() == initial
    assert before == {key: logs[key].read_bytes() for key in members.values()}
    print("Subject sorting used the selected account without history, preserved one master per row and placed one session under a folded heading without typing.")


def review_schedule_chat(folder, selection):
    """Confirm desktop AI reviews and verify that no terminal started."""
    from datetime import datetime, timezone
    from uuid import uuid4

    assert model_peer and data_folder.name == "togle-reach-fixture-ui"
    label = "Project planner"
    profile = rpc("save_profile", provider="codex", name=label)["data"]["id"]
    home = data_folder / "codex" / profile
    assert home.resolve(strict=True) == home and home.parent.parent == data_folder
    with (home / "auth.json").open("x") as account:
        account.write("{}")
    timestamp = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
    key = str(uuid4())
    directory = home / "sessions" / Path(*timestamp[:10].split("-"))
    directory.mkdir(parents=True, exist_ok=True)
    filename = "rollout-" + timestamp[:19].replace(":", "-") + "-" + key + ".jsonl"
    with (directory / filename).open("x") as log:
        for kind, body in [
            ("session_meta", dict(id=key, timestamp=timestamp, source="cli", cwd=str(folder))),
            ("event_msg", dict(type="token_count", rate_limits=dict(limit_id="codex", plan_type="plus",
                primary=dict(used_percent=44, window_minutes=300, resets_at=int(time.time())+3600)))),
        ]:
            log.write(json.dumps(dict(type=kind, timestamp=timestamp, payload=body)) + "\n")

    def ready():
        report = rpc("agent_usage")["data"]
        return not report["pending"] and any(row["name"] == label and row["limits"] for row in report["profiles"])

    def press(button):
        activate(until(lambda: visible(button), button)[-1])

    def ask(text):
        send = until(lambda: visible("Send"), "the Geni composer")[-1]
        rect = send.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        subprocess.run(["xdotool", "mousemove", str(rect.x-65), str(rect.y+rect.height//2),
                        "click", "1", "type", "--delay", "26", "--", text], check=True)
        subprocess.run(["xdotool", "key", "Return"], check=True)

    def jobs():
        return rpc("scheduled_jobs")["data"]["jobs"]

    def identity():
        return [(r["id"], r["pid"]) for r in rpc("list")["data"]]

    def history():
        return rpc("geni_history", context=selection["context"], command={"action":"open"})["data"]["turns"]

    def current():
        return next((row for row in jobs() if row["schedule"]["title"] == title), None)

    title = "Review storefront changes"
    before, sessions, prior = jobs(), identity(), history()
    requests = data_folder / "goal-models.jsonl"
    previous = requests.read_bytes()
    before_count = len(workspace_requests())
    until(ready, "an available test profile", timeout=90)
    press("Tasks")
    if not visible("Send"):
        press("Ask Geni")
    ask(title + " every weekday at 9 AM")
    until(lambda: visible("Schedule") and visible("Cancel"), "the local review in Geni")
    assert jobs() == before
    press("Schedule")
    first = until(current, "the scheduled weekday task")
    assert first["schedule"]["profile"] == profile and first["schedule"]["time"] == "09:00"
    assert first["schedule"]["repeat"] == "weekdays" and first["schedule"]["instructions"] == title
    ask("Move " + title + " to 10:30 AM")
    until(lambda: visible("Save changes") and visible("Cancel"), "a separate change review")
    assert current() == first
    ask("yes")
    until(lambda: current()["schedule"]["time"] == "10:30", "approval from the composer")
    assert current()["id"] == first["id"] and current()["version"] == first["version"] + 1
    ask("Remove " + title)
    press("Cancel")
    until(lambda: visible("Cancelled. Your schedules are unchanged."), "removal cancelled")
    assert current()
    ask("Remove " + title)
    press("Remove")
    until(lambda: jobs() == before, "the original set of scheduled tasks")
    assert history() == prior and requests.read_bytes() == previous and sessions == identity()
    assert len(workspace_requests()) == before_count + 8
    print("Schedule chat made eight model requests. Each change required separate confirmation and no agent launched.")
    review_service_setup(ask, press, profile, jobs, identity)


def review_service_setup(ask, press, profile, jobs, identity):
    before, sessions = jobs(), identity()
    original = len(workspace_requests())
    press("Close Geni")
    press("Meetings")
    press("Set up calendar with Geni")
    until(lambda: "Help me set up my calendar" in edited_text(), "an editable question for the local model")
    assert len(workspace_requests()) == original and jobs() == before
    press("Send")
    until(lambda: visible("Check now and schedule") and visible("Check once"), "the calendar agent review")
    assert visible("Run on this computer") and visible("Project planner · Codex")
    assert jobs() == before
    press("Check now and schedule")
    until(lambda: visible("Pause checks"), "the first completed service check", timeout=30)
    def calendar():
        matches = [row for row in jobs() if row["schedule"]["profile"] == profile
                   and row["schedule"].get("service") == "calendar"]
        assert len(matches) == 1
        return matches[0]
    job = calendar()
    assert job["enabled"] and job["schedule"]["repeat"] == "every30_minutes"
    assert job["latest"]["state"] == "finished" and not job["latest"].get("session")
    press("Pause checks")
    until(lambda: visible("Resume checks") and not calendar()["enabled"], "the paused calendar check")
    press("Back to Geni")
    ask("Set up my Inbox and Meetings")
    until(lambda: visible("Review each service separately.") and visible("Check once"), "email review in one group setup")
    assert visible("Email") and visible("Calendar")
    press("Calendar")
    until(lambda: visible("Resume checks"), "calendar lookup without inheriting email consent")
    assert not calendar()["enabled"] and len(jobs()) == len(before) + 1
    press("Email")
    until(lambda: visible("Check once"), "fresh separate email offer")
    assert not visible("Resume checks")
    press("Back to Geni")
    ask("/setup-vps")
    until(lambda: visible("1. Install the worker"), "Geni opens the VPS guide")
    assert visible("npm run dev:live -- my-vps")
    assert not visible("Check VPS sign-in")
    press("Back to Geni")
    until(lambda: visible("Send"), "return from the VPS guide")
    assert sessions == identity() and len(workspace_requests()) == original + 3
    assert len((data_folder / "service-checks.jsonl").read_text().splitlines()) == 1
    press("Close Geni")
    press("Inbox")
    press("Set up email with Geni")
    until(lambda: "Help me set up an email agent" in edited_text(), "the independent Inbox shortcut")
    assert len(workspace_requests()) == original + 3 and sessions == identity()
    print("Calendar setup made one read-only check, confirmed its account, paused and returned from VPS setup. Inbox prepared its own editable request.")


def review_task_checks(folder, selection):
    profile = rpc("save_profile", provider="claude", name="Checks fixture")["data"]["id"]
    request = "Review the task picker"
    task = rpc("save_task", title=request, notes="", done=False, id=None, version=None)["data"]
    other = rpc("save_task", title="Keep this task local", notes="", done=False, id=None, version=None)["data"]

    def press(label):
        activate(until(lambda: visible(label), label)[0])

    def linked(row):
        return next(item for item in rpc("tasks")["data"] if item["id"] == row["id"]).get("sessions", [])

    def opened():
        return [item for item in rpc("list")["data"] if (item.get("cli") or {}).get("id") == profile]

    def open_checks():
        send = until(lambda: visible("Send"), "the empty Geni composer")[0]
        rect = send.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        subprocess.run(["xdotool", "mousemove", str(rect.x - 65), str(rect.y + rect.height // 2),
                        "click", "1", "type", "--delay", "45", "--", "/checks"], check=True)
        until(lambda: visible("/checks"), "the To-do checks shortcut")
        subprocess.run(["xdotool", "key", "Return"], check=True)
        until(lambda: visible("To-do checks") and visible("Give work to an agent") and visible("Refresh"),
              "the local checks picker with the usage scan finished")

    press("Tasks")
    until(lambda: not visible("Accounts"), "the Tasks page")
    if not visible("Send"):
        press("Ask Geni")
    open_checks()
    press("Daily")
    press("Save checks")
    until(lambda: visible("Send") and not visible("To-do checks"), "the confirmed interval")
    state = rpc("geni_checks", context=selection["context"], folder=str(folder), command={"op": "open"})
    assert state["data"]["frequency"] == "daily" and not opened()
    open_checks()
    press(request)
    press("Checks fixture · Claude Code")
    until(lambda: visible("Start task"), "the reviewed worker")
    press("Keep this task local")
    until(lambda: visible("Start first and queue 1") and visible("Queued work needs a confirmed sign-in and a recent subscription allowance above reserve."),
          "the allowance check")
    assert not opened() and not linked(task) and not linked(other)
    press("2. Keep this task local")
    until(lambda: visible("Start task") and visible("1. Review the task picker"), "one chosen task")
    press("Start task")
    agents = until(opened, "the approved task's new master")
    assert len(agents) == 1 and not agents[0].get("parent")
    master = agents[0]
    log = data_folder / "claude" / profile / f"fixture-{master['pid']}.txt"
    logs[master["id"]] = log
    until(lambda: log.is_file() and log.read_text().splitlines()[3:] == ["Geni · on your behalf",request], "one attributed request delivered to the CLI")
    assert linked(task) == [master["id"]] and not linked(other) and len(opened()) == 1
    assert Path(log.read_text().splitlines()[0]).samefile(folder)
    assert not (data_folder / "goal-models.jsonl").exists()
    print("To-do checks saved a local interval and sent only the selected task to one linked master. A batch without allowance was disabled.")


def review_connection_edit(request, selection):
    def press(label):
        activate(until(lambda: visible(label), label)[0])

    def editor(label):
        return next((node for node in visible(label)
                     if node.getState().contains(pyatspi.STATE_EDITABLE)), None)

    def fill(label, value):
        entry = until(lambda: editor(label), label)
        rect = entry.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        subprocess.run(["xdotool", "mousemove", str(rect.x + 10), str(rect.y + rect.height // 2),
                        "click", "1", "key", "ctrl+a", "type", "--delay", "25", "--", value], check=True)

    press("Settings")
    press("OpenAI API")
    fill("OpenAI model", "unsaved-fixture-model")
    fill("OpenAI API key", "local-test-marker")
    press("Codex subscription")
    until(lambda: not editor("OpenAI model"), "the hidden API edit")
    press("Tasks")
    until(lambda: not visible("Revert unsaved changes"), "the hidden account settings")
    request.touch()
    label = "Dev update ready · Save or clear the API key under Accounts in Settings to reload"
    until(lambda: visible(label), "an unsaved key warning without the key")
    press("Show edit")
    until(lambda: editor("OpenAI model") and editor("OpenAI API key"), "the API form")
    assert editor("OpenAI model").queryText().getText(0, -1) == "unsaved-fixture-model"
    assert visible(label) and not request.with_suffix(".view").exists()
    assert rpc("geni_connection")["data"] == selection
    request.unlink()
    press("Revert unsaved changes")
    until(lambda: visible("Use this profile") and not visible("Revert unsaved changes"), "the saved profile")
    assert rpc("geni_connection")["data"] == selection
    assert not (data_folder / "goal-models.jsonl").exists()
    print("Show edit restored the hidden API form without saving. Revert returned to the original profile.")


def review_models(selection):
    before_count = len(workspace_requests())
    def press(label):
        activate(until(lambda: visible(label), label)[0])

    def selected():
        return rpc("geni_connection")["data"]["chat_model"]["id"]

    def open_picker():
        send = until(lambda: visible("Send"), "the empty Geni composer")[0]
        rect = send.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        subprocess.run(["xdotool", "mousemove", str(rect.x - 65), str(rect.y + rect.height // 2),
                        "click", "1", "type", "--delay", "45", "--", "/models"], check=True)
        until(lambda: visible("/models"), "the model shortcut")
        subprocess.run(["xdotool", "key", "Return"], check=True)
        until(lambda: visible("Chat model") and visible("Planning"), "the public model picker")
        assert not visible("fixture-hidden") and not visible("Duplicate")

    before = {row["id"]: row["pid"] for row in rpc("list")["data"] if not row["ended"]}
    press("Ask Geni")
    open_picker()
    press("Planning")
    until(lambda: selected() == "fixture-plan" and visible("fixture-plan"), "the saved chat model")
    open_picker()
    identity = selection["context"]
    view = rpc("geni_models", context=identity, command={"op": "list"})["data"]
    changed = rpc("geni_models", context=identity, command={"op": "choose", "at": view["at"], "id": "fixture-fast"})
    assert changed["result"] == "geni_models"
    press("Automatic")
    until(lambda: visible("The chat model changed. Refresh the list before choosing again."), "a stale selection")
    assert selected() == "fixture-fast"
    press("Refresh")
    press("Automatic")
    until(lambda: selected() is None and visible("Codex · ChatGPT account"), "the connection default")
    assert rpc("geni_connection")["data"] == selection
    assert not (data_folder / "goal-models.jsonl").exists()
    assert {row["id"]: row["pid"] for row in rpc("list")["data"] if not row["ended"]} == before
    assert len(workspace_requests()) == before_count + 2
    assert workspace_requests()[-1]["model"] == "fixture-plan"
    print("The desktop chat model picker used the selected model, rejected a stale edit and reset without replacing an agent.")


def workspace_requests():
    report = data_folder / "workspace-requests.jsonl"
    rows = [json.loads(line) for line in report.read_text().splitlines()] if report.exists() else []
    assert all(row["view"] == "desktop" for row in rows)
    return rows


def ask_activity():
    send = until(lambda: visible("Send"), "the Ask Geni composer")[0]
    rect = send.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x - 65), str(rect.y + rect.height // 2),
                    "click", "1"], check=True)
    subprocess.run(["xdotool", "type", "--delay", "45", "--", "/activity"], check=True)
    subprocess.run(["xdotool", "key", "Return"], check=True)
    until(lambda: visible("Connect an AI model in Settings, then send your question.") and "/activity" in edited_text(),
          "a disconnected question staying in the composer")
    assert not workspace_requests()
    subprocess.run(["xdotool", "mousemove", str(rect.x - 65), str(rect.y + rect.height // 2),
                    "click", "1", "key", "ctrl+a", "BackSpace"], check=True)
    until(lambda: "/activity" not in edited_text(), "the cleared test question")
    if not model_peer:
        return None
    assistant = rpc("save_profile", provider="codex", name="Test planning")["data"]["id"]
    selection = rpc("use_geni_profile", profile=assistant)["data"]
    until(lambda: visible("Codex · ChatGPT account"), "the selected desktop model", timeout=22)
    send = visible("Send")[0]
    rect = send.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x - 65), str(rect.y + rect.height // 2),
                    "click", "1", "type", "--delay", "35", "--", "/activity"], check=True)
    subprocess.run(["xdotool", "key", "Return"], check=True)
    result = "AI report · 0 working · 2 waiting for you · 0 idle"
    until(lambda: visible(result), "the model reporting two waiting agents", timeout=25)
    assert len(workspace_requests()) == 1
    assert workspace_requests()[0]["activity"]["jobs"]["enabled"] == 0
    assert all(log.read_text().splitlines()[3:] == ["trust"] for log in logs.values())
    print("Ask Geni counted both waiting agents through the desktop model without sending terminal input.")
    prompt = "Review QA milestones"
    send = visible("Send")[0]
    rect = send.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x - 65), str(rect.y + rect.height // 2),
                    "click", "1"], check=True)
    subprocess.run(["xdotool", "type", "--delay", "33", "--", "/schedule-agent " + prompt], check=True)
    subprocess.run(["xdotool", "key", "Return"], check=True)
    cancel_proposal(prompt)
    if not visible("Send"):
        activate(until(lambda: visible("Ask Geni"), "the local assistant")[0])
    assert all(log.read_text().splitlines()[3:] == ["trust"] for log in logs.values())
    assert len(workspace_requests()) == 2
    print("Task options and /schedule-agent opened the exact draft. Only the Geni question used the model. Cancel created no job or terminal input.")
    return selection


def hand_back(master, shell):
    import fcntl
    import pty
    import select
    import shlex
    import termios

    session, pid = master["id"], master["pid"]
    request = {"session": session, "pid": pid}
    assert rpc("hand_back_agent", **request)["result"] == "error", "another writer owns the CLI"
    activate(until(lambda: visible("Hand back"), "the host-only hand back action")[0])
    until(lambda: visible("Copy command") and visible("Take input"), "the released master")
    assert visible("Release input"), "the shell keeps its input"
    activate(visible("View command")[0])
    command = f"'{host}' '{endpoint}' attach {session} {pid}"
    line = until(lambda: visible(command), "the exact local attach command")[0].name
    argv = shlex.split(line)
    assert argv == [host, str(endpoint), "attach", str(session), str(pid)]
    assert rpc("attach_agent", session=session, pid=pid+1)["result"] == "error"
    assert rpc("attach_agent", session=shell["id"], pid=shell["pid"])["result"] == "error"
    assert subprocess.run(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, timeout=5).returncode != 0
    master_fd, slave = pty.openpty()
    original = termios.tcgetattr(slave)

    def size(cols, rows):
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))

    size(90, 30)
    viewer = subprocess.Popen(argv, stdin=slave, stdout=slave, stderr=slave)
    received = bytearray()

    def saw(message):
        if select.select([master_fd], [], [], 0.05)[0]:
            received.extend(os.read(master_fd, 65536))
        if message in received:
            return True
        assert viewer.poll() is None, f"viewer stopped before {message!r}: {received[-300:]!r}"
        return False

    try:
        until(lambda: saw(b"Ctrl+] to detach"), "the external terminal to display its controls")
        assert f"CLAUDE_CONFIG_DIR PID {pid}".encode() in received
        assert rpc("acquire", session=session)["result"] == "error"
        assert rpc("hand_back_agent", **request)["result"] == "error"
        size(82, 25)
        until(lambda: saw(b"\x1b[25;1H"), "the same viewer to resize")
        os.write(master_fd, b"/resume\r")
        until(lambda: saw(b"/resume would change"), "protected input in the external terminal")
        os.write(master_fd, b"from-hand-back\r")
        until(lambda: saw(b"CLI received from-hand-back"), "an answer in the same CLI")
        os.write(master_fd, b"/quit\r\x1d")
        assert viewer.wait(timeout=6) == 0
        assert termios.tcgetattr(slave) == original
    finally:
        if viewer.poll() is None:
            viewer.terminate()
            viewer.wait(timeout=5)
        os.close(slave)
        os.close(master_fd)
    assert rpc("acquire", session=session)["result"] == "acquired"
    rows = {row["id"]: row for row in rpc("list")["data"]}
    for original in [master, shell]:
        assert rows[original["id"]]["pid"] == original["pid"] and not rows[original["id"]]["ended"]
    activate(visible("Dismiss")[0])
    until(lambda: not visible("Copy command"), "close the command without ending the session")
    print("Hand back reused the same CLI, preserved the shell and restored terminal settings on Ctrl+].")


def review_cli(session):
    # A saved answer belongs to precisely one terminal, even after a
    # replacement window. Do not promote a tool result to a Chat message.
    log = logs[session]
    cwd, _, args = log.read_text().splitlines()[:3]
    thread = args.split()[-1]
    bucket = "".join(c if c.isascii() and c.isalnum() else "-" for c in cwd)
    transcript = log.parent / "projects" / bucket / (thread + ".jsonl")
    transcript.parent.mkdir(parents=True, exist_ok=True)
    words = "Show me the latest changes"
    answer = "**Review** [changes](https://hidden.invalid) and \x60tests\x60"

    def entry(role, content):
        return {"type": role, "sessionId": thread, "cwd": cwd,
                "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
                "message": {"role": role, "content": content}}

    rows = [entry("user", words),
            entry("assistant", [{"type": "tool_use", "name": "Bash", "input": {"command": "private"}},
                                {"type": "tool_use", "name": "Read", "input": {"path": "private"}}]),
            entry("user", [{"type": "tool_result", "content": "private"}]),
            entry("assistant", [{"type": "text", "text": answer}])]
    transcript.write_text("".join(json.dumps(row) + "\n" for row in rows))

    def chat():
        return rpc("codex_chat", session=session)["data"]

    until(lambda: [row["text"] for row in chat()["messages"]] == [words, answer], "a saved CLI turn")
    before = log.read_bytes()
    steps = until(lambda: visible("2 earlier steps"), "the collapsed activity disclosure")[0]
    assert not visible("1 command · 1 file read")
    activate(steps)
    until(lambda: visible("1 command · 1 file read"), "the bounded step counts")
    assert len(visible("Message options")) == 1
    assert not visible("Copy") and not visible("Quote")
    assert not visible("private")
    activate(visible("2 earlier steps")[0])
    until(lambda: not visible("1 command · 1 file read"), "the collapsed activity")
    print("Earlier steps showed only action counts, with one menu for the answer.")
    address = "https://hidden.invalid/"
    assert not visible(address)
    activate(until(lambda: visible("changes"), "the inline Markdown link")[0])
    until(lambda: visible(address) and visible("Open link") and visible("Copy link"),
          "the destination and explicit actions")
    activate(visible("Cancel")[0])
    until(lambda: not visible(address) and not visible("Open link"), "the dismissed link")
    assert before == log.read_bytes()
    print("The desktop link exposed its address only on inspection and left the CLI untouched.")
    options = until(lambda: visible("Message options"), "the linked reply options")[0]

    def top(node):
        return node.queryComponent().getExtents(pyatspi.DESKTOP_COORDS).y

    brief = until(lambda: visible(words), "the opening request below the task title")
    assert len(brief) == 1, "A short opening request belongs in the heading once"
    assert top(brief[0]) < top(options)
    assert any(top(node) > top(options) for node in visible("Mark as done")), "Completion follows the reply"
    assert not visible("You"), "The brief must not be repeated in a second message card"
    activate(options)
    quote = until(lambda: visible("Quote"), "Quote in the linked reply options")[0]
    assert len(visible("Copy")) == 1 and len(visible("Quote")) == 1
    activate(quote)
    until(lambda: chat()["draft"].get("quote") == "Review changes and tests", "a persistent quote-only draft")
    until(lambda: not visible("Quote"), "the closed reply menu")
    assert visible("Message options") and not visible("private") and not visible("hidden.invalid")
    activate(until(lambda: visible("Remove quote"), "the quote removal action")[0])
    until(lambda: not chat()["draft"].get("quote"), "the removed quotation to be saved")
    assert before == log.read_bytes()
    print("The linked desktop task showed the CLI turn and saved and removed only its visible quote without terminal input.")

    def editor():
        return next((node for node in visible("Reply to task")
                     if node.getState().contains(pyatspi.STATE_EDITABLE)), None)

    def click_editor():
        field = until(editor, "the linked task editor")
        rect = field.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        assert rect.width > 40 and rect.height > 10
        subprocess.run(["xdotool", "mousemove", str(rect.x + 18), str(rect.y + rect.height // 2),
                        "click", "1"], check=True)
        until(lambda: editor() and editor().getState().contains(pyatspi.STATE_FOCUSED), "the focused reply")

    until(focus_window, "the linked task window")
    click_editor()
    # The dock stays at the foot for a short thread. Newlines change the
    # draft only. Submitting the reviewed text reaches the original CLI once.
    settings = until(lambda: visible("Settings"), "the bottom of the navigation bar")[0]
    assert top(editor()) >= top(settings) - 90
    other = {key: path.read_bytes() for key, path in logs.items() if key != session}
    subprocess.run(["xdotool", "type", "--delay", "28", "--", "One"], check=True)
    subprocess.run(["xdotool", "key", "shift+Return", "type", "--delay", "28", "--", "Two"], check=True)
    until(lambda: chat()["draft"]["text"] == "One\nTwo", "a multi-line agent draft")
    assert before == log.read_bytes()
    sent = "Test the linked reply"
    subprocess.run(["xdotool", "key", "ctrl+a", "type", "--delay", "28", "--", sent], check=True)
    until(lambda: chat()["draft"]["text"] == sent, "the complete linked reply")
    subprocess.run(["xdotool", "key", "Return"], check=True)
    until(lambda: log.read_text().splitlines()[-1] == sent, "the submitted reply in the original CLI")
    until(lambda: chat()["ready"] and not chat()["draft"].get("text"), "a fresh prompt with an empty draft")
    assert log.read_text().splitlines() == before.decode().splitlines() + [sent]
    assert other == {key: path.read_bytes() for key, path in logs.items() if key != session}
    print("The task reply stayed at the foot, saved Shift+Enter and submitted once to the selected master.")

    # The same saved thread grows while the user is reading it. These entries
    # come from the test provider's own transcript, never from terminal input.
    with transcript.open("a") as saved:
        for index, title in enumerate([sent, "Check labels", "Check spacing", "Check colors"]):
            paragraph = ("Response " + str(index) + " on the selected session. ") * 38
            for item in [entry("user", title), entry("assistant", [{"type": "text", "text": paragraph}])]:
                saved.write(json.dumps(item) + "\n")
    until(lambda: chat()["messages"][-1]["text"].startswith("Response 3"), "a longer saved thread")
    assert len([row for row in chat()["messages"] if row["user"] and row["text"] == sent]) == 1


def review_questions(session):
    before = logs[session].read_bytes()
    activate(until(lambda: visible("Chat"), "the agent Chat view")[0])

    def tick(label):
        for node in visible(label):
            box = node.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
            if 14 <= box.width <= 26 and 8 <= box.height <= 16:
                return box

    def near_top(label):
        for node in visible(label):
            box = node.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
            if box.width > 30 and 120 < box.y < 302:
                return True

    def jump(label):
        box = until(lambda: tick(label), "the question button for " + label)
        subprocess.run(["xdotool", "mousemove", str(box.x + box.width // 2), str(box.y + box.height // 2),
                        "click", "1"], check=True)
        subprocess.run(["xdotool", "mousemove", "16", "20"], check=True)
        until(lambda: near_top(label), "the selected question at the top")

    until(focus_window, "the active Chat window")
    jump("Check labels")
    jump("Show me the latest changes")
    assert before == logs[session].read_bytes()
    activate(visible("Terminal")[0])
    until(lambda: visible("Release input") and visible("Manage session"), "return from Chat to the master")
    print("Chat navigated to two earlier questions by their ticks without writing to the terminal.")


def review_archive(master, shell):
    def archived():
        return master["id"] in rpc("agent_groups")["data"]["archived"]

    def press(label):
        activate(until(lambda: visible(label), label)[0])

    assert not archived()
    assert not visible("Stop agent")
    for label, expected in (("Archive session", True), ("Restore to Agents", False)):
        press("Manage session")
        until(lambda: visible("Stop agent"), "the master controls")
        press(label)
        until(lambda: archived() == expected, label + " saved")
        until(lambda: visible("Terminal 2") and visible("Open task") and not visible("Stop agent"),
              "the held shell and linked task after " + label)
        for item in (master, shell):
            row = next(row for row in rpc("list")["data"] if row["id"] == item["id"])
            assert row["pid"] == item["pid"] and not row["ended"]
        assert shell["parent"] == master["id"]
    print("The desktop archived and restored an agent with the same master, shell and linked task.")


def review_group_shortcuts(group, first, request):
    def press(label):
        activate(until(lambda: visible(label), label)[0])

    def key(stroke):
        subprocess.run(["xdotool", "key", stroke], check=True)

    def new_agents():
        return [row for row in rpc("list")["data"] if row.get("cli") and row["id"] not in logs]

    # Starting from a project chooses a new profile. A hidden draft can't
    # be retargeted by the plus button in a second group.
    press("New task in first-project")
    where = str(work / "first-project")
    until(lambda: visible("Choose folder…") and visible(where), "the selected project in New task")
    subprocess.run(["xdotool", "type", "--delay", "26", "--", "Review in the original project"], check=True)
    request.touch()
    until(lambda: visible("Dev update ready · Finish the quick task to reload"), "the quick task draft guard")
    request.unlink()
    key("ctrl+shift+F10")
    until(lambda: not visible("Choose folder…"), "the hidden new task draft")
    press("New task in Review work")
    until(lambda: visible(where) and visible("You already have a draft. Its destination is unchanged. Send or clear it before starting in another group."), "the preserved destination")
    press("Clear")
    key("ctrl+shift+F10")
    until(lambda: not visible("Choose folder…"), "the closed task box")
    assert not new_agents()
    press("Review work · 0 sessions")
    hint = "Drag a session here or use its menu."
    until(lambda: not visible(hint), "the empty folded group")

    def point(label):
        rect = until(lambda: visible(label), label)[0].queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        return rect.x + 40, rect.y + rect.height // 2

    x, y = point("first-project · Claude Code")
    tx, ty = point("Review work · 0 sessions")
    subprocess.run(["xdotool", "mousemove", str(x), str(y), "mousedown", "1"], check=True)
    try:
        time.sleep(.1)
        subprocess.run(["xdotool", "mousemove", str(x + 18), str(y - 14)], check=True)
        time.sleep(.12)
        subprocess.run(["xdotool", "mousemove", str(tx), str(ty)], check=True)
        until(lambda: visible(hint), "the folded group to open during a drag")
        assert str(first["session"]) not in rpc("agent_groups")["data"]["placed"]
    finally:
        subprocess.run(["xdotool", "mouseup", "1"], check=True)
    until(lambda: rpc("agent_groups")["data"]["placed"].get(str(first["session"])) == group["key"],
          "the drop to move only the dragged master")
    until(lambda: visible("Review work · 1 session"), "the destination to stay open after the drop")
    # The row moved to a new card. Wait for its new accessible bounds and
    # keep the context click separate from the primary button release.
    until(lambda: point("first-project · Claude Code")[1] < y, "the moved row's new position")
    x, y = point("first-project · Claude Code")
    subprocess.run(["xdotool", "mousemove", str(x), str(y), "sleep", ".2", "click", "3"], check=True)
    activate(until(lambda: visible("Move to group") or visible("Move to group ⏵"), "the move command")[0])
    press("Original group")
    until(lambda: not rpc("agent_groups")["data"]["placed"], "the move back to the original project")
    until(lambda: visible("Review work · 0 sessions"), "the empty destination")
    print("The desktop protected a group draft, previewed a folded destination, moved one master on drop and restored its project.")


def continue_saved_agent(session):
    def press(label):
        activate(until(lambda: visible(label), label)[0])

    def chat():
        return rpc("codex_chat", session=session)["data"]

    def current():
        return next(row for row in rpc("list")["data"] if row["id"] == session)

    initial = current()
    _, _, args = logs[session].read_text().splitlines()[:3]
    draft = rpc("codex_draft", session=session, text="Keep the unsent review",
                version=chat()["draft"]["version"])
    assert draft["result"] == "draft", draft
    press("Split vertically")
    shell = until(lambda: next((row for row in rpc("list")["data"]
                  if row.get("parent") == session and not row.get("ended")), None), "the held shell")
    until(lambda: visible("Terminal 2") and visible("Release input"), "the held shell's input")
    for source in ("Chat", "Open task", "Agents"):
        old = current()
        assert not visible("Stop agent")
        press("Manage session")
        press("Stop agent")
        until(lambda: visible("Other terminals will stay open."), "the CLI-only stop")
        press("Finish session")
        until(lambda: current()["ended"] and current()["can_resume"] and visible("Session ended"),
              "the exact thread beside a retained shell")
        assert len(visible("Session ended")) == 1
        assert visible("Stopped") and not visible("Asked the agent to finish. Check Terminal for any final prompt.")
        if source != "Agents":
            press(source)
            until(lambda: visible("Saved conversation"), "the saved conversation in " + source)
        buttons = until(lambda: visible("Continue"), "Continue in " + source)
        assert current()["ended"]
        assert not visible("Asked the agent to finish. Check Terminal for any final prompt.")
        assert not visible("Disconnected") and not visible("This terminal session ended.")
        # Agents and Chat can have a Continue button at the same time.
        select = min if source == "Agents" else max
        activate(select(buttons, key=lambda node: node.queryComponent().getExtents(pyatspi.DESKTOP_COORDS).x))
        until(lambda: not current()["ended"] and chat()["ready"] and visible("Agent terminal")
              and visible("Manage session") and visible("Hand back") and visible("Release input"), "the original master reopened from " + source)
        rows = rpc("list")["data"]
        live = current()
        assert live["pid"] != old["pid"] and live["cli"] == initial["cli"] and live["folder"] == initial["folder"]
        assert rpc("attach_agent", session=session, pid=old["pid"])["result"] == "error"
        assert not visible("Session ended")
        assert len([row for row in rows if row["id"] == session]) == 1
        assert [(row["id"], row["pid"]) for row in rows if row.get("parent") == session and not row["ended"]] == [
            (shell["id"], shell["pid"])]
        assert chat()["draft"] == draft["data"]
        log = logs[session].parent / ("fixture-" + str(live["pid"]) + ".txt")
        assert log.read_text().splitlines()[2:] == [args.replace("--session-id", "--resume")]
        logs[session] = log
        assert visible("Open task") and visible("Terminal 2")
    denied = subprocess.run([host, str(endpoint), "stop", str(shell["id"])], capture_output=True, text=True)
    assert denied.returncode and "holds input" in denied.stderr
    pane = next(row for row in visible("Terminal 2") if row.getRoleName() == "terminal")
    rect = pane.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x + 12), str(rect.y + rect.height // 2), "click", "1"], check=True)
    until(lambda: visible("Close pane"), "the original shell owns the pane controls")
    subprocess.run(["xdotool", "type", "--delay", "12", "--", "echo survived > continued.txt"], check=True)
    subprocess.run(["xdotool", "key", "Return"], check=True)
    until(lambda: (Path(shell["folder"]) / "continued.txt").read_text().strip() == "survived",
          "typing still reaches the held shell")
    press("Close pane")
    until(lambda: not visible("Terminal 2") and visible("Release input"), "the unchanged master after the shell closed")
    print("Desktop Continue in Chat, Tasks and Agents reused the original thread, task, draft and independent shell.")


def choose(session, answer):
    until(lambda: visible("Manage session") and visible("Hand back") and visible("Release input"), "the focused agent terminal")
    until(lambda: not visible("Close Geni"), "the Geni overlay to uncover the CLI")
    subprocess.run(["xdotool", "type", "--delay", "35", "--", answer], check=True)
    subprocess.run(["xdotool", "key", "Return"], check=True)
    until(lambda: rpc("codex_chat", session=session)["data"]["ready"], "the intended CLI to resume")
    assert logs[session].read_text().splitlines()[3:] == ["trust", "confirmation " + answer]


logs = {}
with (work / "geni-host.log").open("w") as host_log, (work / "geni-window.log").open("w") as window_log:
    env = dict(os.environ, TOGLE_NATIVE_CLAUDE=fixture, TOGLE_GHOSTTY_VT=library,
               TOGLE_NATIVE_DEV_DATA=str(data_folder))
    if model_peer:
        assert Path(model_peer).name == "geni-goal-fixture"
        data_folder.mkdir(mode=0o700)
        (data_folder / "allow-goal-fixture").write_text("local-only")
        env["TOGLE_NATIVE_CODEX"] = str(Path(model_peer).resolve(strict=True))
        # The test container has no system keyring. Keep its normal headless
        # vault key in this run's private workspace.
        env.update(TOGLE_NATIVE_HEADLESS="1", XDG_CONFIG_HOME=str(work / "configuration"))
    server = subprocess.Popen([host, str(endpoint), "serve"], stdout=host_log, stderr=host_log, env=env)
    app = None
    try:
        until(lambda: rpc("list")["result"] == "sessions", "the disposable host")
        for name in ("first-project", "second-project"):
            # Only the isolated fixture project may be used by the service CLI.
            folder = (data_folder if model_peer and name == "second-project" else work) / name
            folder.mkdir()
            profile = rpc("save_profile", provider="claude", name=name)["data"]["id"]
            opened = rpc("launch_profile", provider="claude", id=profile, folder=str(folder))
            assert opened["result"] == "started", opened
            session, pid = opened["data"]["id"], opened["data"]["pid"]
            logs[session] = data_folder / "claude" / profile / f"fixture-{pid}.txt"
            until(lambda: rpc("codex_chat", session=session)["data"]["ready"], "the terminal fixture")
            subprocess.run([host, str(endpoint), "input", str(session), "trust"], check=True)

        def notices():
            return rpc("attention")["data"]

        alerts = until(lambda: len(notices()) == 2 and notices(), "the two requests")
        first, second = (alert["id"] for alert in alerts)
        task = rpc("save_task", title="Check CLI feedback", notes="Verify the user response.",
                   done=False, id=None, version=None)["data"]
        linked = rpc("link_task_session", task=task["id"], version=task["version"],
                     links_version=task.get("links_version"), session=first["session"], linked=True)
        assert linked["result"] == "task", linked
        log = logs[first["session"]]
        thread = log.read_text().splitlines()[2].split()[-1]
        transcripts = log.parent / "projects" / "fixture"
        transcripts.mkdir(parents=True)
        sample = {"type": "assistant", "sessionId": thread,
                  "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() - 2)),
                  "message": {"id": "msg_test", "model": "fixture",
                              "usage": {"input_tokens": 11700, "output_tokens": 300}}}
        (transcripts / (thread + ".jsonl")).write_text(json.dumps(sample) + "\n")
        request = work / "reload"
        app = subprocess.Popen([window, library, "workspace", str(endpoint)], stdout=window_log, stderr=window_log,
                               env=dict(env, TOGLE_NATIVE_DEV_RELOAD=str(request)))
        until(focus_window, "the Native Dev window to take focus")
        review_hidden_edit(request)
        activate(until(lambda: visible("Ask Geni, 2 to review"), "the unread badge")[0])
        selection = ask_activity()
        if model_peer:
            review_skills()
        until(lambda: len(visible("Review")) == 2, "both review links")
        if model_peer:
            review_goal(second)
        else:
            activate(visible("Review")[1])
        assert all(not alert["unread"] for alert in notices())
        choose(second["session"], "second")
        until(lambda: len(notices()) == 1, "only the selected request to resolve")
        assert notices()[0]["id"] == first
        activate(until(lambda: visible("Ask Geni"), "reopen Geni for the remaining CLI")[0])
        if model_peer:
            check_idle_agent(second)
            clear_goal()
            assert len(workspace_requests()) == 4
        activate(until(lambda: len(visible("Review")) == 1 and visible("Review"), "the remaining review link")[0])
        choose(first["session"], "first")
        until(lambda: not notices(), "the Geni notices to clear")
        print("Ask Geni opened each waiting terminal and cleared only the notice answered at the CLI.")
        until(lambda: visible("Agent terminal") and visible("Claude Code"), "the primary Claude pane")
        before = {row["id"]: row["pid"] for row in rpc("list")["data"] if row["id"] in logs}
        for key, notice in [
            ("Left", "This terminal stays on its agent session. Choose another session in Agents."),
            ("ctrl+c", "The agent is idle. Use Finish session on the host to close it."),
        ]:
            subprocess.run(["xdotool", "key", key], check=True)
            until(lambda: visible(notice) and visible("Release input"), f"protected {key} in the idle editor")
        assert {row["id"]: row["pid"] for row in rpc("list")["data"] if row["id"] in logs and not row["ended"]} == before
        assert logs[first["session"]].read_text().splitlines()[3:] == ["trust", "confirmation first"]
        print("Left and Ctrl+C kept the idle Claude session attached and did not send a line.")
        activate(until(lambda: visible("Agent usage"), "the Agents usage button")[0])
        until(lambda: visible("12,000 tokens"), "the local seven-day total")
        activate(until(lambda: visible("By agent"), "the usage breakdown")[0])
        until(lambda: len(visible("12,000 tokens")) == 2 and visible("1 device"), "the Claude breakdown")
        activate(until(lambda: visible("Back to agents"), "the usage return control")[0])
        until(lambda: visible("New session"), "the Agents list to return")
        assert visible("Release input")
        print("Agent usage expanded the recorded total by provider and left the focused terminal attached.")
        activate(until(lambda: visible("New group"), "the New group button")[0])
        until(lambda: visible("Create group"), "the group name dialog")
        subprocess.run(["xdotool", "type", "--delay", "30", "--", "Review work"], check=True)
        request.touch()
        until(lambda: visible("Dev update ready · Save or cancel the edit in Agents to reload"), "the Dev editor guard")
        request.unlink()
        assert app.poll() is None
        activate(until(lambda: visible("Create group"), "the enabled create action")[0])

        def groups():
            return rpc("agent_groups")["data"]

        group = until(lambda: groups()["made"] and groups()["made"][0], "the new group to be saved")
        assert group["name"] == "Review work", group
        until(lambda: visible("Review work · 0 sessions"), "the new empty group")
        prior = {session: path.read_bytes() for session, path in logs.items()}
        review_group_shortcuts(group, first, request)
        assert prior == {session: path.read_bytes() for session, path in logs.items()}
        row = until(lambda: visible("first-project · Claude Code"), "the session row")[0]
        assert not visible("Manage first-project · Claude Code")
        rect = row.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        subprocess.run(["xdotool", "mousemove", str(rect.x + 34), str(rect.y + rect.height // 2),
                        "click", "3"], check=True)
        activate(until(lambda: visible("Move to group") or visible("Move to group ⏵"), "the move command")[0])
        activate(until(lambda: visible("Review work"), "the saved group destination")[0])
        until(lambda: groups()["placed"].get(str(first["session"])) == group["key"], "the move to persist")
        until(lambda: visible("Review work · 1 session"), "the moved session in the group")
        assert not visible("Change Review work")
        heading = visible("Review work · 1 session")[0]
        heading.queryComponent().grabFocus()
        until(lambda: visible("Review work · 1 session")[0].getState().contains(pyatspi.STATE_FOCUSED), "keyboard focus on the group")
        subprocess.run(["xdotool", "key", "shift+F10"], check=True)
        activate(until(lambda: visible("Remove group"), "the removal action")[0])
        until(lambda: visible("Remove group?"), "the removal confirmation")
        activate(visible("Remove group")[-1])
        until(lambda: not groups()["made"] and not groups()["placed"], "sessions to return to their projects")
        for notice in (first, second):
            assert rpc("codex_chat", session=notice["session"])["data"]["ready"]
        assert visible("Release input")
        assert prior == {session: path.read_bytes() for session, path in logs.items()}
        assert {row["id"]: row["pid"] for row in rpc("list")["data"]
                                            if row["id"] in logs and not row["ended"]} == before
        print("The desktop created, moved and removed a group with right-click and Shift+F10. Neither CLI stopped or received a command.")
        # Hold a real CLI turn, then finish it while an extra shell is
        # maximized. Reading a shell is not reading the master's result.
        agent = first["session"]
        def agent_row():
            return next(row for row in rpc("list")["data"] if row["id"] == agent)
        def fixture_step(line):
            subprocess.run([host, str(endpoint), "input", str(agent), line], check=True)
        activate(until(lambda: visible("Release input"), "the active master lease")[0])
        until(lambda: visible("Take input"), "the test writer's turn")
        fixture_step("__fixture_progress__")
        until(lambda: agent_row()["working"], "the real working prompt")
        assert not agent_row().get("new_turn")
        activate(until(lambda: visible("Split vertically"), "the split action")[0])

        def split_row():
            return next((row for row in rpc("list")["data"]
                         if row.get("parent") == first["session"] and not row.get("ended")), None)

        split = until(split_row, "the split shell in the selected project")
        until(lambda: visible("Close pane"), "the new split to hold focus")
        activate(until(lambda: visible("Maximize pane"), "the active pane controls")[0])
        until(lambda: visible("Restore panes"), "the maximized split")
        until(lambda: visible("Release input") and not visible("Take input"), "the new local shell is immediately ready to type")
        fixture_step("__fixture_finished__")
        turn = until(lambda: agent_row().get("new_turn"), "the hidden agent to finish")
        title = "first-project · Claude Code · new"
        until(lambda: visible(title), "the new result in Agents")
        assert visible("Restore panes") and visible("Release input")
        stale = rpc("agent_turn_seen", session=agent, pid=agent_row()["pid"] + 1, version=turn)
        assert stale["result"] == "ok" and agent_row()["new_turn"] == turn
        marker = Path(split["folder"]) / "dev-test-writes.txt"

        def write_marker(label):
            subprocess.run(["xdotool", "type", "--delay", "12", "--",
                            f"echo {label} >> dev-test-writes.txt"], check=True)
            subprocess.run(["xdotool", "key", "Return"], check=True)

        def live_identity():
            return {row["id"]: (row["pid"], row.get("parent"), row.get("cli", {}).get("id")
                                 if row.get("cli") else None)
                    for row in rpc("list")["data"] if not row.get("ended")}

        cycles = int(os.environ.get("TOGLE_NATIVE_TEST_RELOAD_CYCLES", "1"))
        if cycles < 1:
            raise ValueError("The Dev reload check requires at least one cycle.")
        original_live = live_identity()
        original_logs = {key: path.read_bytes() for key, path in logs.items()}
        expected_writes = []
        replacement = request
        for cycle in range(1, cycles + 1):
            label = f"before-{cycle}"
            write_marker(label)
            # A pending rebuild must not swallow the Enter event.
            replacement.touch()
            expected_writes.append(label)
            until(lambda: marker.exists() and marker.read_text().splitlines() == expected_writes,
                  "the last command before reload")
            assert app.wait(timeout=12) == 0
            saved = json.loads(replacement.with_suffix(".view").read_text())
            assert saved["pane"]["split"] == [split["id"], split["pid"]], saved
            assert saved["pane"]["maximized"] and saved["pane"]["input"], saved
            assert "dev-test-writes" not in json.dumps(saved)
            assert live_identity() == original_live
            replacement = work / f"replacement-{cycle}" / "reload"
            replacement.parent.mkdir(exist_ok=True)
            replacement.with_suffix(".view").write_text(json.dumps(saved))
            app = subprocess.Popen([window, library, "workspace", str(endpoint)], stdout=window_log,
                                   stderr=window_log, env=dict(env, TOGLE_NATIVE_DEV_RELOAD=str(replacement)))
            until(focus_window, "the reloaded Dev workspace")
            until(lambda: visible("Restore panes") and visible("Release input"), "the original maximized split with input")
            assert not replacement.with_suffix(".view").exists()
            label = f"after-{cycle}"
            write_marker(label)
            expected_writes.append(label)
            until(lambda: marker.read_text().splitlines() == expected_writes, "new input on the same shell")
            assert live_identity() == original_live
            assert {key: path.read_bytes() for key, path in logs.items()} == original_logs
        print(f"{cycles} busy Dev reloads kept all processes and delivered each shell command exactly once.")
        assert agent_row()["new_turn"] == turn and visible(title)
        activate(visible("Restore panes")[0])
        until(lambda: not agent_row().get("new_turn") and not visible(title), "the visible result to be read")
        print("A completed turn stayed new behind a maximized shell and across reload. Only showing the original master cleared it.")
        activate(until(lambda: visible("Close pane"), "close only the fixture split")[0])
        until(lambda: not split_row(), "the test split to finish")
        for session in logs:
            assert rpc("codex_chat", session=session)["data"]["ready"]
        print("Desktop Dev waited for input and restored the original maximized shell with both agents attached.")
        mode = until(lambda: visible("YOLO off"), "the direct CLI's permission status")[0]
        task_button = until(lambda: visible("Open task"), "the active terminal's linked task")[0]
        mode_bounds = mode.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        task_bounds = task_button.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        assert mode_bounds.x + mode_bounds.width <= task_bounds.x
        assert "own terminal" in mode.description
        subprocess.run(["xdotool", "mousemove", str(mode_bounds.x + mode_bounds.width // 2),
                        str(mode_bounds.y + mode_bounds.height // 2), "click", "1"], check=True)
        time.sleep(.18)
        assert visible("YOLO off") and not visible("Enable YOLO")
        activate(task_button)
        review_cli(first["session"])
        activate(until(lambda: visible("Open agent"),
                       "the linked task's session")[0])
        until(lambda: visible("Open task") and visible("Release input"), "the same linked terminal")
        review_questions(first["session"])
        # A split made in another window appears under this master without
        # reopening its card, changing the current task or taking input.
        external = rpc("open_shell", parent=first["session"])
        assert external["result"] == "started", external
        child = external["data"]
        assert child["parent"] == first["session"] and not child.get("cli")
        assert rpc("open_shell", parent=child["id"])["result"] == "error"
        until(lambda: visible("Terminal 2") and visible("Agent terminal"), "the externally added shell")
        assert visible("Release input") and visible("Open task")
        subprocess.run([host, str(endpoint), "stop", str(child["id"])], check=True)
        until(lambda: not visible("Terminal 2") and visible("Agent terminal"), "only the extra pane to close")
        assert visible("Release input") and visible("Open task")
        print("An external shell appeared and closed under the same master without changing keyboard focus.")
        continue_saved_agent(first["session"])
        activate(until(lambda: visible("New session"), "the new session action")[0])
        activate(until(lambda: visible("Claude Code"), "the local Claude CLI choice")[0])
        until(lambda: visible("Project folder") and visible("This computer"), "the local project form")
        activate(until(lambda: visible("Open in Terminal"), "the launch action")[0])
        fresh = until(lambda: next((row for row in rpc("list")["data"] if row["id"] not in logs
                                   and row.get("cli")), None), "a new terminal in the session list")
        logs[fresh["id"]] = None
        assert fresh["cli"]["provider"] == "claude" and fresh["pid"]
        stop_task = rpc("save_task", title="Return to attached shells", notes="Keep the primary identity.",
                        done=False, id=None, version=None)["data"]
        assert rpc("link_task_session", task=stop_task["id"], version=stop_task["version"],
                   links_version=stop_task.get("links_version"), session=fresh["id"], linked=True)["result"] == "task"
        until(lambda: visible("Release input") and visible("Manage session") and visible("Hand back"), "the CLI to take input")
        assert all(rpc("codex_chat", session=session)["data"]["ready"] for session in (first["session"], second["session"]))
        print("The terminal opened its linked task, returned to the same CLI and launched another CLI in a new PTY.")

        # Ending the agent must leave its shell in this same item, including
        # through a Dev reload. A stopped primary cannot receive input again.
        until(lambda: rpc("codex_chat", session=fresh["id"])["data"]["ready"], "a ready CLI")
        activate(until(lambda: visible("Split vertically"), "add one ordinary shell")[0])
        kept = until(lambda: next((row for row in rpc("list")["data"] if
                     row.get("parent") == fresh["id"] and not row.get("ended")), None), "the shell to keep")
        until(lambda: visible("Close pane") and visible("Terminal 2"), "the selected ordinary shell")
        review_archive(fresh, kept)
        hand_back(fresh, kept)
        until(lambda: rpc("codex_chat", session=fresh["id"])["data"]["ready"], "the empty prompt after detach")
        activate(until(lambda: visible("Manage session"), "the master controls")[0])
        activate(until(lambda: visible("Stop agent"), "the master stop action")[0])
        until(lambda: visible("Other terminals will stay open."), "independent close confirmation")
        activate(visible("Finish session")[0])

        def find(session):
            return next((row for row in rpc("list")["data"] if row["id"] == session), None)

        until(lambda: find(fresh["id"])["ended"], "the requested clean agent exit")
        until(lambda: visible("Session ended") and visible("Close pane"), "the stopped master and live shell")
        assert not visible("Stop agent") and not visible("Hand back") and not visible("Split vertically")
        assert find(kept["id"])["pid"] == kept["pid"]
        replacement.touch()
        assert app.wait(timeout=12) == 0
        view = json.loads(replacement.with_suffix(".view").read_text())
        assert view["session"] == [fresh["id"], fresh["pid"]]
        assert view["pane"]["split"] == [kept["id"], kept["pid"]] and view["pane"]["input"]
        third = work / "stopped" / "reload"
        third.parent.mkdir(exist_ok=True)
        third.with_suffix(".view").write_text(json.dumps(view))
        app = subprocess.Popen([window, library, "workspace", str(endpoint)], stdout=window_log,
                               stderr=window_log, env=dict(env, TOGLE_NATIVE_DEV_RELOAD=str(third)))
        until(focus_window, "Dev with a stopped master")
        until(lambda: visible("Session ended") and visible("Close pane") and visible("Release input"),
              "the restored shell of the stopped master")
        assert find(kept["id"])["pid"] == kept["pid"]
        assert find(fresh["id"])["ended"] and not visible("Stop agent")
        activate(until(lambda: visible("Chat"), "the saved conversation")[0])
        until(lambda: not visible("Close pane"), "the stopped agent's Chat")
        activate(until(lambda: visible("Open task"), "the stopped agent's task")[0])
        activate(until(lambda: visible("Open agent"),
                       "return from the task to the stopped agent")[0])
        until(lambda: visible("Close pane") and visible("Release input") and visible("Session ended"),
              "the same active shell without trying to reopen the stopped CLI")
        assert not visible("This terminal has ended. Continue the original CLI or start a new session.")
        assert find(kept["id"])["pid"] == kept["pid"] and find(fresh["id"])["ended"]
        marker = Path(kept["folder"]) / "dev-test-writes.txt"
        write_marker("retained")
        until(lambda: marker.exists() and marker.read_text().splitlines()[-1] == "retained",
              "new input reached only the original shell")
        activate(visible("Close pane")[0])
        until(lambda: not find(kept["id"]) or find(kept["id"])["ended"], "the last split to close")
        assert find(fresh["id"])["ended"]
        until(lambda: visible("Chat") and visible("Open task") and not visible("Agent terminal"),
              "the saved conversation after the last sibling closed")
        activate(visible("Open task")[0])
        activate(until(lambda: visible("Open agent"),
                       "the history-only agent link")[0])
        until(lambda: visible("Chat") and visible("Open task") and not visible("Agent terminal"),
              "the original conversation with no active terminal")
        assert not visible("Stop agent") and not visible("This terminal has ended. Continue the original CLI or start a new session.")
        assert find(fresh["id"])["ended"] and find(fresh["id"])["pid"] == fresh["pid"]
        print("Finish session kept the selected shell writable under its stopped master across Dev reload.")
        print("The task reopened the surviving shell, then saved Chat when the final shell closed.")
        launch_from_groups()
        review_scheduled_run(folder, profile)
        if model_peer:
            third.touch()
            assert app.wait(timeout=12) == 0
            assert rpc("geni_connection")["data"] == selection
            account_update = work / "account" / "reload"
            account_update.parent.mkdir()
            app = subprocess.Popen([window, library, "workspace", str(endpoint)], stdout=window_log,
                                   stderr=window_log, cwd=folder, env=dict(env, TOGLE_NATIVE_DEV_RELOAD=str(account_update)))
            until(focus_window, "a new window using the disposable AI profile")
            review_models(selection)
            review_connection_edit(account_update, selection)
            activate(until(lambda: visible("OpenAI API"), "the API tab")[0])
            until(lambda: visible("OpenAI model") and not visible("Revert unsaved changes"),
                  "a provider tab without any settings edit")
            account_update.touch()
            assert app.wait(timeout=12) == 0
            handoff = account_update.with_suffix(".view")
            tab = json.loads(handoff.read_text())
            assert tab.get("subscription_tab") is False
            assert "unsaved-fixture-model" not in handoff.read_text() and "local-test-marker" not in handoff.read_text()
            account_update = work / "account-return" / "reload"
            account_update.parent.mkdir()
            account_update.with_suffix(".view").write_text(json.dumps(tab))
            app = subprocess.Popen([window, library, "workspace", str(endpoint)], stdout=window_log,
                                   stderr=window_log, cwd=folder, env=dict(env, TOGLE_NATIVE_DEV_RELOAD=str(account_update)))
            until(focus_window, "the replacement account settings")
            until(lambda: visible("OpenAI model") and visible("OpenAI API key"), "restored API navigation")
            assert not visible("Revert unsaved changes")
            assert rpc("geni_connection")["data"] == selection
            activate(visible("Codex subscription")[0])
            until(lambda: visible("Use this profile"), "the saved account")
            print("Account tab navigation survived a real Dev reload without a false draft warning or a connection change.")
            review_assistant_name(account_update, selection)
            review_memory(account_update, selection)
            selection = review_private_draft(account_update, selection)
            review_task_checks(folder, selection)
            review_saved_chat(selection, account_update, folder)
            review_shortcut_habits(selection)
            review_subjects(selection)
            review_schedule_chat(folder, selection)
    except Exception:
        for log in (host_log, window_log):
            print(Path(log.name).read_text(errors="replace")[-5_000:], file=sys.stderr)
        for label in ("Review", "Stop agent", "Release input", "Take input"):
            print(label, len(visible(label)), file=sys.stderr)
        raise
    finally:
        if app is not None:
            app.terminate()
            app.wait(timeout=5)
        for session in logs:
            subprocess.run([host, str(endpoint), "stop", str(session)], check=False, stderr=subprocess.DEVNULL)
        server.terminate()
        server.wait(timeout=5)
