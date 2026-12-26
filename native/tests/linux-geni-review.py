"""Check that Ask Geni opens the exact waiting CLI using X11 and AT-SPI."""

import functools
import json
from pathlib import Path
import os
import struct
import subprocess
import sys
import time

import pyatspi
import linux_ui
from linux_ui import (activate, ask_geni, click_composer, click_field, desktop, editor, ending,
                      focus_window, named, open_geni, press, right_click, runs_on, starting, type_in,
                      type_question, typing_in, until, visible, written)


host, window, library, directory = sys.argv[1:]
work = Path(directory).resolve()
endpoint = work / "geni-review.sock"
fixture = linux_ui.test_agent(work)
model_peer = os.environ.get("TOGLE_NATIVE_TEST_GOAL_MODEL")
data_folder = work / ("togle-reach-fixture-ui" if model_peer else "review-data")


rpc = functools.partial(linux_ui.rpc, endpoint)


def waiting_agents():
    """The rows of the overview. Each one opens the agent that it names."""
    return starting("Review · Claude Code is waiting · ")


def decisions(count):
    """Open the overview from the panel, once this many agents wait."""
    open_geni()
    if not visible("Geni overview"):
        press("Decisions")
    return until(lambda: len(waiting_agents()) == count and waiting_agents(), f"{count} waiting agents")


def bounds(node):
    return node.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)


def computer_name():
    """The button beside the row of this computer carries its name."""
    end = " device settings"
    return until(lambda: ending(end), "the row of this computer")[0].name.removesuffix(end)


def name_group(name):
    """Open the dialog for a new group from the menu of this computer."""
    beside = bounds(until(lambda: ending(" device settings"), "the row of this computer")[0])
    middle = beside.y + beside.height // 2

    def row():
        return next((node for node in visible(computer_name())
                     if bounds(node).y <= middle <= bounds(node).y + bounds(node).height), None)

    right_click(until(row, "the row of this computer"))
    press("New group", -1)
    until(lambda: visible("Create group"), "the group name dialog")
    type_in("Group name", name)


def move_menu(row):
    """Open the list of groups for a session."""
    right_click(row)
    activate(until(lambda: visible("Move to group") or visible("Move to group ⏵"), "the move command")[-1])


def close_settings():
    press("Close dialog")
    until(lambda: not visible("Close dialog"), "the closed settings")


def launch_from_groups():
    def start(label, line, expected_folder=None, *, chat=False):
        before = {item["id"]: (item["pid"], item["folder"]) for item in rpc("list")["data"] if item.get("cli")}
        prior = {key: value.read_bytes() for key, value in logs.items() if value}
        right_click(until(lambda: starting(label + " on "), "the group " + label)[0])
        press("New task", -1)
        until(lambda: visible("Start") and starting("Folder: "), "the new profile and destination")
        if expected_folder:
            assert visible("Folder: " + Path(expected_folder).name)
        subprocess.run(["xdotool", "type", "--delay", "28", "--", line], check=True)
        # The Codex profile only answers Geni. Choose the terminal fixture when
        # both types are installed.
        agent = "Claude Code · first-project"
        if not visible("Agent: " + agent):
            activate(until(lambda: starting("Agent: "), "the list of agents")[0])
            press(agent, -1)
            until(lambda: visible("Agent: " + agent), "the terminal profile selected")
        press("Start")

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
            until(lambda: not starting("Folder: ") and visible("Open agent") and visible(line),
                  "the conversation of the new task")
            assert not visible("Agent terminal")
            assert visible(master["cli"]["name"]), "account belongs to the CLI, even after retitling"
            press("Open agent")
            until(lambda: visible("Open task") and visible("Agent terminal"), "the linked master")
        else:
            until(lambda: not starting("Folder: ") and typing_in("Agent terminal"), "the new agent terminal")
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
    name_group("New releases")
    press("Create group")
    until(lambda: starting("New releases on "), "the new group")
    press("Settings and connections")
    press("Tasks & terminal")
    activate(until(lambda: starting("Open task shortcuts in: "), "the task shortcut preference")[0])
    press("Chat", -1)
    until(lambda: (data_folder / "desktop-task-shortcuts").read_text().strip() == "chat", "saved shortcut choice")
    close_settings()
    custom = start("New releases", "Compare the notes", chat=True)
    group = rpc("agent_groups")["data"]
    target = next(row["key"] for row in group["made"] if row["name"] == "New releases")
    assert group["placed"].get(str(custom)) == target and str(original) not in group["placed"]
    assert logs[original].read_text().splitlines()[3:] == ["Inspect this project"]
    print("New task started one CLI per group. Each request created one linked task, Sessions and Tasks opened the right master and duplicate requests were refused.")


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

    def open_schedule():
        press("Tasks")
        press("Scheduled")
        press(name)
        until(lambda: visible("Run history") and visible("Remove"), "the page of the schedule")

    response = data_folder / "claude" / profile / "fixture-report.txt"
    response.write_text("First scheduled response")
    original = run_once()
    open_schedule()
    until(lambda: visible("First scheduled response") and visible("Ready · Manual"), "the read-only report")
    response.write_text("Second scheduled response")
    assert run_once() != original
    until(lambda: len(visible("Ready · Manual")) == 2 and visible("Second scheduled response"), "both runs")
    older = visible("First scheduled response")
    assert older and bounds(visible("Second scheduled response")[0]).y < bounds(older[0]).y, "the newest run stands first"
    press("Open session")
    until(lambda: visible("Second scheduled response") and not visible("Run history"), "the selected session")
    assert not visible("First scheduled response")
    assert not visible("Stop agent") and not visible("Agent terminal")
    after = {(row["id"], row["pid"]) for row in rpc("list")["data"]
             if not row.get("background_job")}
    assert after == before, (after, before)
    print("The page showed both scheduled reports, the newest first. Open session did not create or replace an agent.")

    question = "Remove this schedule and its history?"

    def confirm_dialog():
        press("Remove")
        until(lambda: visible(question) and visible("Cancel"), "the removal review")

    def cancel():
        press("Cancel")
        until(lambda: not visible(question), "Cancel to close the review")

    def jobs():
        return rpc("scheduled_jobs")["data"]

    open_schedule()
    confirm_dialog()
    cancel()
    job = next(row for row in jobs()["jobs"] if row["id"] == saved["id"])
    confirm_dialog()
    changed = rpc("set_schedule_enabled", id=job["id"], version=job["version"], enabled=False)
    assert changed["result"] == "scheduled_job", changed
    until(lambda: visible("The schedule changed. Review its latest status."), "the stale confirmation")
    assert any(row["id"] == job["id"] for row in jobs()["jobs"])
    cancel()
    confirm_dialog()
    press("Remove schedule")
    until(lambda: all(row["id"] != job["id"] for row in jobs()["jobs"]), "the removed schedule")
    until(lambda: not visible(question) and not visible(name), "the list without the schedule")
    assert str(job["id"]) not in jobs().get("past_jobs", {})
    assert {(row["id"], row["pid"]) for row in rpc("list")["data"] if not row.get("background_job")} == before
    print("Schedule removal asked first, refused a stale confirmation and preserved the live agent slots.")


def review_skills():
    def catalog():
        return rpc("geni_skills", command={"op": "list"})["data"]["skills"]

    ask_geni("/skills")
    press("New skill")
    type_in("Shortcut", "release-notes")
    type_in("Request", "Summarize {input}")
    press("Save skill")
    first = until(lambda: catalog(), "the saved skill")[0]
    assert first["key"] == "release-notes" and first["needs_input"], first
    close_settings()
    ask_geni("/help")
    until(lambda: starting("/updates "), "the built-in commands")
    type_in("Find a Geni command", "NOTES")
    until(lambda: not starting("/updates ") and starting("/release-notes "), "only the matching commands")
    activate(starting("/release-notes ")[0])
    until(lambda: any(text.startswith("/release-notes") for text in edited_text()), "the skill in the composer")
    press("Send to Geni")
    until(lambda: visible("Add a detail after /release-notes."), "the required argument")
    click_composer()
    subprocess.run(["xdotool", "key", "ctrl+a", "BackSpace"], check=True)
    ask_geni("/skills")
    press("Edit /release-notes")
    type_in("Shortcut", "deploy-report")
    press("Save skill")
    edited = until(lambda: catalog()[0]["key"] == "deploy-report" and catalog()[0], "the shortcut edit")
    assert edited["at"] == dict(first["at"], version=2)
    press("Remove /deploy-report")
    press("Cancel")
    until(lambda: not visible("Cancel"), "the kept skill")
    assert catalog() == [edited]
    press("Remove /deploy-report")
    until(lambda: visible("Cancel"), "the question before the removal")
    press("Remove /deploy-report")
    until(lambda: not catalog(), "the confirmed removal")
    close_settings()
    assert all(log.read_text().splitlines()[3:] == ["trust"] for log in logs.values())
    print("Skills saved, required an argument, retained the ID through an edit and went only after confirmation.")


def review_goal(second):
    def goal():
        result = rpc("geni_goal", context=selection["context"], command={"op": "view"})
        assert result["result"] == "geni_goal", result
        return result["data"]["view"]

    available = goal()
    assert available["title"] is None and len(available["sessions"]) == 2, available
    target = next(row for row in available["sessions"] if row["target"]["session"] == second["session"])
    word = target["project"].split("-")[0]
    title = "Check " + word
    # A new goal becomes a plan. Nothing starts before someone approves it.
    ask_geni("/goal " + title)
    press("Review plan")
    until(lambda: visible("Review goal") and visible("Start plan"), "the plan for the goal")
    press("Cancel")
    until(lambda: not visible("Start plan"), "the closed plan")
    assert goal()["title"] is None
    # A goal that an earlier version saved still stands above the conversation.
    kept = rpc("geni_goal", context=selection["context"], command={
        "op": "save", "at": available["at"], "title": title, "sources": [target["target"]]})
    assert kept["result"] == "geni_goal", kept
    saved = goal()
    assert saved["title"] == title and saved["linked"] == [target["target"]] and not saved["missing"], saved
    assert all(log.read_text().splitlines()[3:] == ["trust"] for log in logs.values())
    open_geni()
    press("1 session")
    until(lambda: visible("Linked sessions"), "linked sessions page")
    press("Back to Ask Geni")
    open_geni()
    press("Edit goal")
    until(lambda: visible("1 of 12 selected"), "the one linked master")
    press("Clear goal")
    press("Keep goal")
    assert goal()["at"] == saved["at"]
    press("Back to Ask Geni")
    open_geni()
    press("Review blocker")
    print("An earlier goal followed only one waiting CLI. Reviewing a plan, checking progress and opening the blocker sent no input.")


def check_idle_agent(second):
    # The second agent is idle while the first still needs a decision.
    before = {key: log.read_text() for key, log in logs.items()}
    original = {row["id"]: row["pid"] for row in rpc("list")["data"]}
    updates = rpc("geni_goal", context=selection["context"], command={"op": "updates"})["data"]["rows"]

    def title(fits):
        row = next(row["session"] for row in updates if fits(row["session"]))
        return row["title"].removesuffix(" · Claude Code")

    def found(title):
        """The rows with this session in the answers, the newest answer last."""
        return named(lambda name: name.startswith(title + " ") and name.endswith(" · Claude Code"))

    idle = title(lambda row: row["target"]["session"] == second["session"])
    waiting = title(lambda row: row["state"] == "waiting")
    ask_geni("Get updates from Claude Code")
    until(lambda: visible("2 matching sessions") and found(idle) and found(waiting), "the waiting and idle agents")
    assert bounds(found(waiting)[-1]).y < bounds(found(idle)[-1]).y, "the waiting agent stands first"
    seen = len(found(waiting))
    ask_geni("Get updates from Claude on Missing laptop")
    until(lambda: visible("No matching sessions. Try a project, agent or computer name."),
          "an unknown laptop to match no session")
    ask_geni("/updates Claude idle")
    until(lambda: visible("1 matching session"), "the matching idle Claude only")
    assert len(found(waiting)) <= seen
    activate(found(idle)[-1])
    until(lambda: typing_in("Agent terminal"), "the existing idle CLI")
    assert rpc("codex_chat", session=second["session"])["data"]["ready"]
    assert original == {row["id"]: row["pid"] for row in rpc("list")["data"]}
    assert before == {key: log.read_text() for key, log in logs.items()}
    open_geni()
    press("1 session")
    until(lambda: visible("Linked sessions"), "the linked idle agent")
    press("Open session " + idle)
    until(lambda: typing_in("Agent terminal"), "the linked master")
    assert before == {key: log.read_text() for key, log in logs.items()}
    print("The updates understood the provider and rejected an unknown computer. Their rows and the goal opened the same CLI without input.")


def clear_goal():
    open_geni()
    press("Edit goal")
    press("Clear goal")
    press("Confirm clear")
    until(lambda: not visible("Confirm clear") and not visible("Edit goal"), "the goal page to close")
    result = rpc("geni_goal", context=selection["context"], command={"op": "view"})
    assert result["data"]["view"]["title"] is None
    open_geni()
    until(lambda: not visible("1 session"), "the panel without a goal")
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
    activate(until(lambda: visible("Discard draft"), "the question before the draft goes")[0])
    until(lambda: not visible("Save schedule"), "the closed schedule form")
    assert not rpc("scheduled_jobs")["data"]["jobs"]


def review_hidden_edit(request):
    press("Tasks")
    press("New task")
    draft = "Unsubmitted task for the Dev update"
    type_in("Task name", draft)
    until(lambda: written("Task name") == draft, "the unsaved new task")
    press("Cancel")
    until(lambda: not editor("Task name"), "the hidden editor")
    request.touch()
    label = "Dev update ready · Finish or clear the new task in Tasks to reload"
    until(lambda: visible(label), "a named Dev update blocker")
    time.sleep(1.1)
    assert not request.with_suffix(".view").exists()
    rect = bounds(visible("Show edit")[0])
    subprocess.run(["xdotool", "mousemove", str(rect.x + rect.width // 2), str(rect.y + rect.height // 2),
                    "mousedown", "1"], check=True)
    try:
        time.sleep(.25)
        assert visible("Show edit") and visible(label)
    finally:
        subprocess.run(["xdotool", "mouseup", "1"], check=True)
    until(lambda: editor("Task name"), "the original draft")
    assert written("Task name") == draft
    assert not request.with_suffix(".view").exists()
    request.unlink()
    click_field("Task name")
    subprocess.run(["xdotool", "key", "ctrl+a", "BackSpace"], check=True)
    until(lambda: not written("Task name"), "the cleared draft")
    press("Cancel")
    until(lambda: not editor("Task name") and not visible(label), "the withdrawn update")
    print("Show edit returned to the exact unsent task, kept its text and stayed visible through a held click.")


def review_assistant_name(request, selection):
    def saved():
        return rpc("geni_connection")["data"]["assistant"]

    original = saved()
    assert original["name"] == "Geni"
    ask_geni("/settings")
    type_in("Assistant name", "Nora")
    until(lambda: written("Assistant name") == "Nora", "the changed name")
    # Leaving the field saves the name, so the field keeps the focus here.
    request.touch()
    label = "Dev update ready · Save or cancel the edit under Ask Geni in Settings to reload"
    until(lambda: visible(label), "an unsaved assistant name")
    assert written("Assistant name") == "Nora"
    assert saved() == original and not request.with_suffix(".view").exists()
    request.unlink()
    changed = rpc("rename_assistant", context=selection["context"], change={"at": original["at"], "name": "Alex"})
    assert changed["result"] == "geni_connection"
    until(lambda: visible("The saved name changed to Alex.") and visible("Use saved name"), "the newer name from the phone")
    assert written("Assistant name") == "Nora" and saved()["name"] == "Alex"
    press("Save my name")
    until(lambda: saved()["name"] == "Nora" and not visible("Save my name"), "the new assistant name")
    close_settings()
    open_geni()
    until(lambda: visible("Nora"), "the new name in the panel")
    saved_name = saved()
    changed = rpc("rename_assistant", context=selection["context"], change={"at": saved_name["at"], "name": "Geni"})
    assert changed["result"] == "geni_connection"
    until(lambda: not visible("Nora") and visible("Send to Geni"), "the name reset from the other client")
    print("Geni settings held a Dev reload for an unsaved name, protected it against a concurrent rename and reflected a later reset.")


def review_memory(request, selection):
    def command(**change):
        reply = rpc("geni_memory", context=selection["context"], command=change or {"op": "open"})
        assert reply["result"] == "geni_memory", reply["result"]
        return reply["data"]

    before = [(row["id"], row["pid"]) for row in rpc("list")["data"]]
    assert selection["memory"] and not command()["notes"]
    note = "Show calendar conflicts first."
    ask_geni("/remember " + note, 30)
    until(lambda: visible("Review preference"), "the preference before it is saved")
    assert written("Preference") == note and not command()["notes"]
    request.touch()
    until(lambda: visible("Dev update ready · Save or close the dialog of Ask Geni to reload"),
          "an unsaved preference blocks live reload")
    assert written("Preference") == note and not request.with_suffix(".view").exists()
    request.unlink()
    press("Save preference")
    until(lambda: command()["notes"] and not visible("Review preference"), "a saved preference")
    first = command()
    assert first["notes"][0]["area"] == "meeting"
    ask_geni("/memory")
    press("Edit " + note)
    type_in("Preference", "Short summaries.")
    changed = command(op="preference", at=first["at"], id=first["notes"][0]["id"],
                      area="all", text="Use headings.")
    until(lambda: visible("The saved preference changed.") and visible("Keep my edit") and ending(" · Use headings."),
          "both preference versions")
    assert written("Preference") == "Short summaries." and command() == changed
    press("Keep my edit")
    until(lambda: not visible("Keep my edit") and visible("Save preference"), "renewed permission to edit")
    assert command() == changed
    press("Save preference")
    until(lambda: visible("Short summaries.") and command()["notes"][0]["text"] == "Short summaries.", "the approved edit")
    press("Remember preferences")
    until(lambda: not command()["enabled"], "paused learning")
    press("Habits")
    press("Reset memory")
    press("Keep")
    assert command()["notes"]
    press("Reset memory")
    press("Forget all")
    until(lambda: not command()["notes"] and not visible("Forget all"), "confirmed reset")
    assert not command()["enabled"]
    press("Remember preferences")
    until(lambda: command()["enabled"], "learning re-enabled")
    press("New preference")
    type_in("Preference", "Leave this unsaved")
    press("Cancel")
    press("Keep editing")
    assert written("Preference") == "Leave this unsaved"
    press("Cancel")
    press("Discard draft")
    until(lambda: not visible("Discard draft"), "the discarded preference")
    close_settings()
    open_geni()
    assert not command()["notes"] and not (data_folder / "goal-models.jsonl").exists()
    assert [(row["id"], row["pid"]) for row in rpc("list")["data"]] == before
    print("Desktop memory held a Dev reload for an unsaved preference, required review after a concurrent save, paused learning and reset only on confirmation.")


def review_private_draft(request, selection):
    def draft_text():
        return list(edited_text())

    before = [(row["id"], row["pid"]) for row in rpc("list")["data"]]
    click_composer()
    note = "Unsent local question"
    subprocess.run(["xdotool", "type", "--delay", "36", "--", note], check=True)
    until(lambda: note in draft_text(), "the private question")
    other = rpc("save_profile", provider="codex", name="Another workspace")["data"]["id"]
    changed = rpc("use_geni_profile", profile=other)["data"]
    assert changed["context"] != selection["context"]
    until(lambda: visible("Review draft") and visible("Discard draft"), "the changed AI connection")
    assert not visible(note) and note not in draft_text() and not visible("Use draft here")
    press("Close Ask Geni")
    until(lambda: not visible("Review draft"), "the hidden draft")
    request.touch()
    until(lambda: visible("Dev update ready · Review or discard the unsent draft in Ask Geni to reload"),
          "the held draft to block Dev reload")
    press("Show edit")
    press("Review draft")
    until(lambda: visible(note) and visible("Use draft here"), "reviewing the local draft")
    assert not request.with_suffix(".view").exists()
    request.unlink()
    press("Use draft here")
    until(lambda: note in draft_text(), "the explicitly restored draft")
    restored = rpc("use_geni_profile", profile=selection["profile"])["data"]
    until(lambda: visible("Review draft") and not visible(note), "the draft is private again")
    press("Discard draft")
    click_composer()
    subprocess.run(["xdotool", "key", "ctrl+z"], check=True)
    time.sleep(.25)
    assert note not in draft_text() and not visible(note) and not visible("Review draft")
    assert [(row["id"], row["pid"]) for row in rpc("list")["data"]] == before
    assert not (data_folder / "goal-models.jsonl").exists()
    print("The desktop kept an unsent draft private across profile changes. Show edit, review and discard worked without a model turn, stale Undo or a new agent.")
    return restored


def review_saved_chat(selection, request, folder):
    global app

    def saved():
        view = rpc("geni_history", context=selection["context"], command={"action": "open"})
        assert view["result"] == "geni_history", view
        return view["data"]["turns"]

    before = live_identity()
    assert not saved()
    if visible("Back to Ask Geni"):
        press("Back to Ask Geni")
    type_question("Check pause", 45)
    press("Send to Geni")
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
    until(lambda: visible("Send to Geni") and not replacement.with_suffix(".view").exists(),
          "the restored Ask Geni panel")
    until(lambda: visible("Check pause") and visible("Preference test passed."), "the shared answer after Dev reload")
    assert saved() == single and live_identity() == before
    press("Clear conversation")
    until(lambda: visible("Clear saved conversation?"), "the question before the conversation goes")
    press("Cancel")
    assert saved() == single
    ask_geni("/clear")
    press("Clear saved chat")
    until(lambda: not saved() and not visible("Clear saved chat"), "only the confirmed conversation cleared")
    open_geni()
    assert not visible("Check pause") and not visible("Preference test passed.") and live_identity() == before
    assert len((data_folder / "goal-models.jsonl").read_text().splitlines()) == 1
    print("Desktop history restored an encrypted answer across Dev reload. Cancel preserved it and Clear saved chat kept every master and shell.")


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

    def send(text):
        count = len(chat())
        type_question(text, 36)
        press("Send to Geni")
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
    send("Use bullets")
    send("Check pause")
    send("/daily third")
    assert len(habits()) == 2 and any(row["count"] == 3 for row in habits())
    edited = catalog({"op": "save", "at": saved["at"], "skill": shortcut})[0]
    assert edited["at"]["version"] == 2 and "favorite_rank" not in edited
    assert not habits() and live_identity() == before
    assert len((data_folder / "goal-models.jsonl").read_text().splitlines()) == 8
    print("The host ranked a used shortcut. Two corrections of one answer counted once. Only the original version adapted.")


def review_subjects(selection):
    def groups():
        return rpc("agent_groups")["data"]

    def assignments():
        return groups().get("subjects", {})

    def row(title):
        """The row of a session in the list. Its name goes on after the title."""
        return starting(title + ", ")

    def point(find, label):
        rect = bounds(until(find, label)[0])
        return rect.x + 35, rect.y + rect.height // 2

    def sort_tasks():
        press("Settings and connections")
        press("Tasks & terminal")
        press("Sort tasks by subject")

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
    sort_tasks()
    until(lambda: assignments().get("enabled"), "sorting enabled from Settings")
    assert assignments()["connection"] == selection["context"]
    close_settings()
    press("Browse sessions")
    until(lambda: starting("A-shop on ") and all(row(title) for title in members), "three tasks in the same project")
    assert not requests.exists()
    heading = "Billing in A-shop"
    until(lambda: visible(heading), "the related tasks to settle under Billing", timeout=45)
    sent = [json.loads(line) for line in requests.read_text().splitlines()]
    shop = [entry for entry in sent if entry["place"] == "project A-shop"]
    assert shop == [{"place":"project A-shop","tasks":[
        {"id":f"t{n}", "name":title} for n, title in enumerate(members, 1)
    ]}], shop
    assert len(assignments()["sorted"]) >= 3
    press(heading)
    until(lambda: assignments()["folded"] and not row("Refund totals"), "a folded subject")
    x, y = point(lambda: row("Navigation"), "the row to move")
    tx, ty = point(lambda: visible(heading), heading)
    subprocess.run(["xdotool", "mousemove", str(x), str(y), "mousedown", "1"], check=True)
    try:
        time.sleep(.1)
        subprocess.run(["xdotool", "mousemove", str(x+16), str(y+8)], check=True)
        time.sleep(.12)
        subprocess.run(["xdotool", "mousemove", str(tx), str(ty)], check=True)
        until(lambda: row("Refund totals"), "the folded subject preview")
        assert str(members["Navigation"]) not in assignments()["placed"]
    finally:
        subprocess.run(["xdotool", "mouseup", "1"], check=True)
    until(lambda: assignments()["placed"].get(str(members["Navigation"])) == "Billing", "one master placed into Billing")
    assert not any(row["subject"] == "Billing" for row in assignments()["folded"])
    sort_tasks()
    until(lambda: not assignments()["enabled"], "sorting off")
    close_settings()
    until(lambda: row("Navigation") and not visible(heading), "automatic headings hidden")
    assert history() == prior and identity() == initial
    assert before == {key: logs[key].read_bytes() for key in members.values()}
    print("Subject sorting used the selected account without history, preserved one master per row and placed one session under a folded heading without typing.")


def review_schedule_chat(folder, selection):
    """Schedule work in the panel, confirm each later change and verify that no terminal started."""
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

    def ask(text):
        ask_geni(text, 26)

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
    ask(title + " every weekday at 9 AM")
    # Words with a time are scheduled at once. The answer opens the schedule.
    first = until(current, "the scheduled weekday task")
    until(lambda: visible("View schedule"), "the answer about the new schedule")
    assert first["schedule"]["time"] == "09:00" and not first["schedule"]["profile"].startswith("claude:")
    assert len(workspace_requests()) == before_count
    assert first["schedule"]["repeat"] == "weekdays" and first["schedule"]["instructions"] == title
    ask("Move " + title + " to 10:30 AM")
    until(lambda: visible("Save changes") and visible("Cancel"), "a separate change review")
    assert current() == first
    ask("yes")
    until(lambda: current()["schedule"]["time"] == "10:30", "approval from the composer")
    assert current()["id"] == first["id"] and current()["version"] == first["version"] + 1
    ask("Remove " + title)
    press("Cancel", -1)
    until(lambda: visible("Cancelled. Your schedules are unchanged."), "removal cancelled")
    assert current()
    ask("Remove " + title)
    press("Remove", -1)
    until(lambda: jobs() == before, "the original set of scheduled tasks")
    assert history() == prior and requests.read_bytes() == previous and sessions == identity()
    assert len(workspace_requests()) == before_count + 6
    print("Geni scheduled a timed request without the model. Each later change required separate confirmation and no agent launched.")
    review_service_setup(ask, profile, jobs, identity)


def review_service_setup(ask, profile, jobs, identity):
    before, sessions = jobs(), identity()
    original = len(workspace_requests())
    ask("Help me set up my calendar")
    until(lambda: visible("Check now and schedule") and visible("Check once"), "the calendar agent review", timeout=25)
    assert len(workspace_requests()) == original + 1 and jobs() == before
    assert visible("Run on this computer") and visible("Project planner · Codex")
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
    until(lambda: visible("Review each service separately.") and visible("Check once"), "email review in one group setup",
          timeout=25)
    assert visible("Email") and visible("Calendar")
    # The tab of the window has the same name and comes before the page.
    press("Calendar", -1)
    until(lambda: visible("Resume checks"), "calendar lookup without inheriting email consent")
    assert not calendar()["enabled"] and len(jobs()) == len(before) + 1
    press("Email", -1)
    until(lambda: visible("Check once"), "fresh separate email offer")
    assert not visible("Resume checks")
    press("Back to Geni")
    ask("/setup-vps")
    # Without the Dev launcher the page shows the release installer.
    until(lambda: visible("Install Togle on the server"), "Geni opens the VPS guide")
    assert visible("Copy command") and not visible("SSH name")
    assert not visible("Check VPS sign-in")
    press("Back to Geni")
    until(lambda: not visible("Install Togle on the server"), "return from the VPS guide")
    # The VPS guide opened from its shortcut, without a question to the model.
    assert sessions == identity() and len(workspace_requests()) == original + 2
    assert len((data_folder / "service-checks.jsonl").read_text().splitlines()) == 1
    print("Calendar setup made one read-only check, confirmed its account, paused and returned from VPS setup.")


def review_task_checks(folder, selection):
    profile = rpc("save_profile", provider="claude", name="Checks fixture")["data"]["id"]
    request = "Review the task picker"
    task = rpc("save_task", title=request, notes="", done=False, id=None, version=None)["data"]
    other = rpc("save_task", title="Keep this task local", notes="", done=False, id=None, version=None)["data"]

    def linked(row):
        return next(item for item in rpc("tasks")["data"] if item["id"] == row["id"]).get("sessions", [])

    def opened():
        return [item for item in rpc("list")["data"] if (item.get("cli") or {}).get("id") == profile]

    def open_checks():
        ask_geni("/checks", 45)
        until(lambda: visible("Give work to an agent") and visible("Open Tasks"), "the local checks page")
        until(lambda: not rpc("agent_usage")["data"]["pending"], "the usage scan to finish", timeout=90)

    press("Tasks")
    open_checks()
    press("Daily")
    press("Save checks")
    until(lambda: not visible("Give work to an agent"), "the confirmed interval")
    state = rpc("geni_checks", context=selection["context"], folder=str(folder), command={"op": "open"})
    assert state["data"]["frequency"] == "daily" and not opened()
    open_checks()
    press(request)
    activate(until(lambda: starting("Run on: "), "the list of agents")[0])
    press("Checks fixture · Claude Code", -1)
    until(lambda: visible("Start task"), "the reviewed worker")
    press("Keep this task local")
    until(lambda: visible("Start first and queue 1") and visible("Queued work needs a confirmed sign-in and a recent subscription allowance above reserve."),
          "the allowance check")
    assert not opened() and not linked(task) and not linked(other)
    press("Keep this task local")
    until(lambda: visible("Start task"), "one chosen task")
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
    press("Settings and connections")
    press("Account & plan")
    press("Add API key")
    type_in("Connection name", "Fixture")
    type_in("Key", "local-test-marker")
    request.touch()
    label = "Dev update ready · Save or clear the API key under Account & plan in Settings to reload"
    until(lambda: visible(label), "an unsaved key warning without the key")
    press("Show edit")
    until(lambda: editor("Connection name") and editor("Key"), "the key form")
    assert written("Connection name") == "Fixture"
    assert visible(label) and not request.with_suffix(".view").exists()
    assert rpc("geni_connection")["data"] == selection
    request.unlink()
    press("Cancel")
    until(lambda: visible("Add API key") and not editor("Key"), "the accounts without the form")
    close_settings()
    assert rpc("geni_connection")["data"] == selection
    assert not (data_folder / "goal-models.jsonl").exists()
    print("Show edit kept the typed key in its form without saving. Cancel dropped it and kept the original profile.")


def review_models(selection):
    before_count = len(workspace_requests())

    def selected():
        return rpc("geni_connection")["data"]["chat_model"]["id"]

    def open_picker():
        ask_geni("/models", 45)
        until(lambda: visible("Chat & planning") and visible("Planning"), "the public model picker")
        assert not visible("fixture-hidden") and not visible("Duplicate")

    before = {row["id"]: row["pid"] for row in rpc("list")["data"] if not row["ended"]}
    open_picker()
    assert len(workspace_requests()) == before_count, "the list opens without a question to the model"
    press("Planning")
    until(lambda: selected() == "fixture-plan" and not visible("Planning"), "the saved chat model")
    close_settings()
    ask_geni("Who is working?")
    until(lambda: len(workspace_requests()) == before_count + 1, "an answer of the chosen model", timeout=25)
    assert workspace_requests()[-1]["model"] == "fixture-plan"
    until(lambda: runs_on("fixture-plan"), "the chosen model in the panel")
    identity = selection["context"]

    def listed():
        view = rpc("geni_models", context=identity, command={"op": "list"})["data"]
        return None if view["loading"] else view

    view = until(listed, "the models for another client")
    changed = rpc("geni_models", context=identity, command={"op": "choose", "at": view["at"], "id": "fixture-fast"})
    assert changed["result"] == "geni_models"
    stale = rpc("geni_models", context=identity, command={"op": "choose", "at": view["at"], "id": None})
    assert stale["result"] == "error" and selected() == "fixture-fast", "a stale selection changes nothing"
    open_picker()
    press("Automatic")
    until(lambda: selected() is None and not visible("Planning"), "the connection default")
    close_settings()
    open_geni()
    until(lambda: runs_on("Codex · ChatGPT account"), "the default model in the panel")
    assert rpc("geni_connection")["data"] == selection
    assert not (data_folder / "goal-models.jsonl").exists()
    assert {row["id"]: row["pid"] for row in rpc("list")["data"] if not row["ended"]} == before
    assert len(workspace_requests()) == before_count + 1
    print("The desktop chat model picker used the selected model and reset it after another client changed it, without replacing an agent.")


def workspace_requests():
    report = data_folder / "workspace-requests.jsonl"
    rows = [json.loads(line) for line in report.read_text().splitlines()] if report.exists() else []
    assert all(row["view"] == "desktop" for row in rows)
    return rows


def ask_activity():
    question = "Who is working?"
    ask_geni(question, 45)
    until(lambda: visible("Connect an AI model in Settings, then send your question.") and question in edited_text(),
          "a disconnected question staying in the composer")
    assert not workspace_requests()
    click_composer()
    subprocess.run(["xdotool", "key", "ctrl+a", "BackSpace"], check=True)
    until(lambda: question not in edited_text(), "the cleared test question")
    if not model_peer:
        return None
    assistant = rpc("save_profile", provider="codex", name="Test planning")["data"]["id"]
    selection = rpc("use_geni_profile", profile=assistant)["data"]
    until(lambda: runs_on("Codex · ChatGPT account"), "the selected desktop model", timeout=22)
    ask_geni(question)
    result = "AI report · 0 working · 2 waiting for you · 0 idle"
    until(lambda: visible(result), "the model reporting two waiting agents", timeout=25)
    assert len(workspace_requests()) == 1
    assert workspace_requests()[0]["activity"]["jobs"]["enabled"] == 0
    assert all(log.read_text().splitlines()[3:] == ["trust"] for log in logs.values())
    print("Ask Geni counted both waiting agents through the desktop model without sending terminal input.")
    prompt = "Review QA milestones"
    ask_geni("/schedule-agent " + prompt, 33)
    cancel_proposal(prompt)
    open_geni()
    assert all(log.read_text().splitlines()[3:] == ["trust"] for log in logs.values())
    assert len(workspace_requests()) == 1
    print("/schedule-agent opened the exact draft without the model. Cancel created no job or terminal input.")
    return selection


def hand_back(master, shell):
    import fcntl
    import pty
    import select
    import shlex
    import termios

    session, pid = master["id"], master["pid"]
    request = {"session": session, "pid": pid}
    press("Manage session")
    press("Hand back")
    until(lambda: visible("Continue in another terminal") and visible("Copy command"), "the released master")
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
    press("Done")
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
    press("Earlier steps")
    until(lambda: visible("1 command · 1 file read"), "the bounded step counts")
    assert len(visible("Message options")) == 1
    assert not visible("Copy") and not visible("Quote")
    assert not visible("private")
    press("Earlier steps")
    until(lambda: not visible("1 command · 1 file read"), "the collapsed activity")
    print("Earlier steps showed only action counts, with one menu for the answer.")
    address = "https://hidden.invalid/"
    assert not visible(address)
    activate(until(lambda: visible("changes"), "the inline Markdown link")[0])
    until(lambda: visible(address) and visible("Open link") and visible("Copy link"),
          "the destination and explicit actions")
    press("Cancel")
    until(lambda: not visible(address) and not visible("Open link"), "the dismissed link")
    assert before == log.read_bytes()
    print("The desktop link exposed its address only on inspection and left the CLI untouched.")
    options = until(lambda: visible("Message options"), "the linked reply options")[0]
    request = until(lambda: visible(words), "the request above the answer")
    assert bounds(request[-1]).y < bounds(options).y
    assert visible("Mark as done")
    activate(options)
    until(lambda: visible("Quote"), "Quote in the linked reply options")
    assert len(visible("Copy")) == 1 and len(visible("Quote")) == 1
    press("Quote")
    until(lambda: chat()["draft"].get("quote") == "Review changes and tests", "a persistent quote-only draft")
    until(lambda: not visible("Quote"), "the closed reply menu")
    assert visible("Message options") and not visible("private") and not visible("hidden.invalid")
    press("Remove quote")
    until(lambda: not chat()["draft"].get("quote"), "the removed quotation to be saved")
    assert before == log.read_bytes()
    print("The linked desktop task showed the CLI turn and saved and removed only its visible quote without terminal input.")

    until(focus_window, "the linked task window")
    click_field("Reply to task")
    # The box stays below the conversation. Newlines change the draft only.
    # Submitting the reviewed text reaches the original CLI once.
    assert bounds(editor("Reply to task")).y > bounds(visible("Message options")[0]).y
    other = {key: path.read_bytes() for key, path in logs.items() if key != session}
    subprocess.run(["xdotool", "type", "--delay", "28", "--", "One"], check=True)
    subprocess.run(["xdotool", "key", "shift+Return", "type", "--delay", "28", "--", "Two"], check=True)
    until(lambda: chat()["draft"]["text"] == "One\nTwo", "a multi-line agent draft")
    assert before == log.read_bytes()
    sent = "Test the linked reply"
    subprocess.run(["xdotool", "key", "ctrl+a", "type", "--delay", "28", "--", sent], check=True)
    until(lambda: chat()["draft"]["text"] == sent, "the complete linked reply")
    press("Send task reply")
    until(lambda: log.read_text().splitlines()[-1] == sent, "the submitted reply in the original CLI")
    until(lambda: chat()["ready"] and not chat()["draft"].get("text"), "a fresh prompt with an empty draft")
    assert log.read_text().splitlines() == before.decode().splitlines() + [sent]
    assert other == {key: path.read_bytes() for key, path in logs.items() if key != session}
    print("The task reply stayed below the conversation, saved Shift+Enter and submitted once to the selected master.")


def review_archive(master, shell):
    def archived():
        return master["id"] in rpc("agent_groups")["data"]["archived"]

    assert not archived()
    assert not visible("Stop agent")
    for label, expected in (("Archive session", True), ("Restore session", False)):
        press("Manage session")
        until(lambda: visible("Stop agent"), "the master controls")
        press(label)
        until(lambda: archived() == expected, label + " saved")
        until(lambda: visible("Close Terminal 2") and visible("Open task") and not visible("Stop agent"),
              "the held shell and linked task after " + label)
        for item in (master, shell):
            row = next(row for row in rpc("list")["data"] if row["id"] == item["id"])
            assert row["pid"] == item["pid"] and not row["ended"]
        assert shell["parent"] == master["id"]
    print("The desktop archived and restored an agent with the same master, shell and linked task.")


def review_group_shortcuts(group, first, request):
    def key(stroke):
        subprocess.run(["xdotool", "key", stroke], check=True)

    def new_agents():
        return [row for row in rpc("list")["data"] if row.get("cli") and row["id"] not in logs]

    def session():
        return starting("first-project, ")

    def heading():
        return starting("Review work on ")

    def new_task(find):
        right_click(until(find, "the group")[0])
        press("New task", -1)

    # Starting from a project chooses a new profile. A hidden draft can't
    # be retargeted by the menu of a second group.
    where = "Folder: first-project"
    new_task(lambda: starting("first-project on "))
    until(lambda: visible("Start") and visible(where), "the selected project in New task")
    subprocess.run(["xdotool", "type", "--delay", "26", "--", "Review in the original project"], check=True)
    request.touch()
    until(lambda: visible("Dev update ready · Finish the quick task to reload"), "the quick task draft guard")
    request.unlink()
    key("ctrl+shift+F10")
    until(lambda: not visible(where), "the hidden new task draft")
    new_task(heading)
    until(lambda: visible(where) and visible("You already have a draft. Its destination is unchanged. Send or clear it before starting in another group."), "the preserved destination")
    press("Clear")
    key("ctrl+shift+F10")
    until(lambda: not starting("Folder: "), "the closed task box")
    assert not new_agents()

    def point(find):
        rect = bounds(until(find, "the row in the list")[0])
        return rect.x + 40, rect.y + rect.height // 2

    x, y = point(session)
    tx, ty = point(heading)
    subprocess.run(["xdotool", "mousemove", str(x), str(y), "mousedown", "1"], check=True)
    try:
        time.sleep(.1)
        subprocess.run(["xdotool", "mousemove", str(x + 18), str(y - 14)], check=True)
        time.sleep(.12)
        subprocess.run(["xdotool", "mousemove", str(tx), str(ty)], check=True)
        time.sleep(.2)
        assert str(first["session"]) not in rpc("agent_groups")["data"]["placed"]
    finally:
        subprocess.run(["xdotool", "mouseup", "1"], check=True)
    until(lambda: rpc("agent_groups")["data"]["placed"].get(str(first["session"])) == group["key"],
          "the drop to move only the dragged master")
    # The row moved to another group. Wait for its new place, and keep the
    # click for the menu apart from the release of the first button.
    until(lambda: point(session)[1] != y, "the moved row's new position")
    move_menu(session()[0])
    press("Original group", -1)
    until(lambda: not rpc("agent_groups")["data"]["placed"], "the move back to the original project")
    print("The desktop protected a group draft, moved one master on drop and restored its project.")


def continue_saved_agent(session):
    def chat():
        return rpc("codex_chat", session=session)["data"]

    def current():
        return next(row for row in rpc("list")["data"] if row["id"] == session)

    initial = current()
    _, _, args = logs[session].read_text().splitlines()[:3]
    draft = rpc("codex_draft", session=session, text="Keep the unsent review",
                version=chat()["draft"]["version"])
    assert draft["result"] == "draft", draft
    press("Split right")
    shell = until(lambda: next((row for row in rpc("list")["data"]
                  if row.get("parent") == session and not row.get("ended")), None), "the held shell")
    until(lambda: typing_in("Terminal 2"), "the held shell's input")
    asked = "Asked the agent to finish. Check Terminal for any final prompt."
    for source in ("Sessions", "Tasks"):
        old = current()
        assert not visible("Stop agent")
        press("Manage session")
        press("Stop agent")
        until(lambda: visible("Finish this session?"), "the CLI-only stop")
        press("Finish session")
        until(lambda: current()["ended"] and current()["can_resume"] and visible("Session ended"),
              "the exact thread beside a retained shell")
        assert len(visible("Session ended")) == 1
        assert visible("Stopped") and not visible(asked)
        if source == "Tasks":
            press("Open task")
            until(lambda: visible("Saved conversation"), "the saved conversation of the task")
        button = until(lambda: visible("Continue session") or visible("Continue"), "Continue in " + source)[0]
        assert current()["ended"]
        assert not visible(asked)
        activate(button)
        until(lambda: not current()["ended"] and chat()["ready"], "the original master reopened from " + source)
        if source == "Tasks":
            press("Open agent")
        until(lambda: visible("Agent terminal") and visible("Manage session") and visible("Terminal 2"),
              "the panes of the reopened master")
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
    pane = next(row for row in visible("Terminal 2") if row.getRoleName() == "terminal")
    rect = bounds(pane)
    subprocess.run(["xdotool", "mousemove", str(rect.x + 12), str(rect.y + rect.height // 2), "click", "1"], check=True)
    until(lambda: typing_in("Terminal 2") and visible("Close Terminal 2"), "the original shell owns the pane controls")
    subprocess.run(["xdotool", "type", "--delay", "12", "--", "echo survived > continued.txt"], check=True)
    subprocess.run(["xdotool", "key", "Return"], check=True)
    # The window keeps the input for some seconds after the last key.
    denied = subprocess.run([host, str(endpoint), "stop", str(shell["id"])], capture_output=True, text=True)
    assert denied.returncode and "holds input" in denied.stderr
    until(lambda: (Path(shell["folder"]) / "continued.txt").read_text().strip() == "survived",
          "typing still reaches the held shell")
    press("Close Terminal 2")
    until(lambda: not visible("Terminal 2") and visible("Agent terminal"), "the unchanged master after the shell closed")
    print("Desktop Continue in Sessions and Tasks reused the original thread, task, draft and independent shell.")


def choose(session, answer):
    until(lambda: visible("Manage session") and typing_in("Agent terminal"), "the focused agent terminal")
    subprocess.run(["xdotool", "type", "--delay", "35", "--", answer], check=True)
    subprocess.run(["xdotool", "key", "Return"], check=True)
    until(lambda: rpc("codex_chat", session=session)["data"]["ready"], "the intended CLI to resume")
    assert logs[session].read_text().splitlines()[3:] == ["trust", "confirmation " + answer]


logs = {}
with (work / "geni-host.log").open("w") as host_log, (work / "geni-window.log").open("w") as window_log:
    env = dict(os.environ, TOGLE_NATIVE_CLAUDE=fixture, TOGLE_GHOSTTY_VT=library,
               TOGLE_NATIVE_DEV_DATA=str(data_folder),
               TOGLE_NATIVE_FIND_AGENTS="0", TOGLE_NATIVE_SHARE_ALL="0")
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
        task = rpc("save_task", title="Check CLI feedback", notes="",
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
        press("Ask Geni, 2 to review")
        selection = ask_activity()
        if model_peer:
            review_skills()
        decisions(2)
        until(lambda: all(not alert["unread"] for alert in notices()), "both notices read in the overview")
        if model_peer:
            press("Close dialog")
            review_goal(second)
        else:
            activate(starting("Review · Claude Code is waiting · second-project")[0])
        choose(second["session"], "second")
        until(lambda: len(notices()) == 1, "only the selected request to resolve")
        assert notices()[0]["id"] == first
        if model_peer:
            check_idle_agent(second)
            clear_goal()
            assert len(workspace_requests()) == 1
        activate(decisions(1)[0])
        choose(first["session"], "first")
        until(lambda: not notices(), "the Geni notices to clear")
        print("Ask Geni opened each waiting terminal and cleared only the notice answered at the CLI.")
        until(lambda: visible("Agent terminal") and visible("Claude Code"), "the primary Claude pane")
        before = {row["id"]: row["pid"] for row in rpc("list")["data"] if row["id"] in logs}
        for key, notice in [
            ("Left", "This terminal stays on its agent session. Choose another one in Sessions."),
            ("ctrl+c", "The agent is idle. Use Finish session on the computer that runs it."),
        ]:
            subprocess.run(["xdotool", "key", key], check=True)
            until(lambda: visible(notice) and typing_in("Agent terminal"), f"protected {key} in the idle editor")
        assert {row["id"]: row["pid"] for row in rpc("list")["data"] if row["id"] in logs and not row["ended"]} == before
        assert logs[first["session"]].read_text().splitlines()[3:] == ["trust", "confirmation first"]
        print("Left and Ctrl+C kept the idle Claude session attached and did not send a line.")
        press("Agent usage")
        until(lambda: visible("Last 7 days") and visible("12,000 tokens"), "the local seven-day total")
        close_settings()
        assert visible("New session") and visible("Agent terminal")
        print("Agent usage showed the recorded total and left the terminal attached.")
        name_group("Review work")
        request.touch()
        until(lambda: visible("Dev update ready · Save or cancel the edit in Sessions to reload"), "the Dev editor guard")
        request.unlink()
        assert app.poll() is None
        press("Create group")

        def groups():
            return rpc("agent_groups")["data"]

        group = until(lambda: groups()["made"] and groups()["made"][0], "the new group to be saved")
        assert group["name"] == "Review work", group
        until(lambda: starting("Review work on "), "the new empty group")
        prior = {session: path.read_bytes() for session, path in logs.items()}
        review_group_shortcuts(group, first, request)
        assert prior == {session: path.read_bytes() for session, path in logs.items()}
        move_menu(until(lambda: starting("first-project, "), "the session row")[0])
        press("Review work", -1)
        until(lambda: groups()["placed"].get(str(first["session"])) == group["key"], "the move to persist")
        starting("Review work on ")[0].queryComponent().grabFocus()
        until(lambda: starting("Review work on ")[0].getState().contains(pyatspi.STATE_FOCUSED), "keyboard focus on the group")
        subprocess.run(["xdotool", "key", "shift+F10"], check=True)
        press("Remove group")
        until(lambda: visible("Remove group?"), "the removal confirmation")
        press("Remove group", -1)
        until(lambda: not groups()["made"] and not groups()["placed"], "sessions to return to their projects")
        for notice in (first, second):
            assert rpc("codex_chat", session=notice["session"])["data"]["ready"]
        assert visible("Agent terminal")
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
            # The window gives the input back some seconds after the last key.
            def written_by_test():
                return subprocess.run([host, str(endpoint), "input", str(agent), line], check=False,
                                      stderr=subprocess.DEVNULL).returncode == 0
            until(written_by_test, "the test writer's turn", timeout=30)
        fixture_step("__fixture_progress__")
        until(lambda: agent_row()["working"], "the real working prompt")
        assert not agent_row().get("new_turn")
        press("Split right")

        def split_row():
            return next((row for row in rpc("list")["data"]
                         if row.get("parent") == first["session"] and not row.get("ended")), None)

        split = until(split_row, "the split shell in the selected project")
        until(lambda: typing_in("Terminal 2") and visible("Close Terminal 2"), "the new split to hold focus")
        press("Maximize pane")
        until(lambda: visible("Restore panes") and typing_in("Terminal 2"), "the maximized split, ready to type")
        fixture_step("__fixture_finished__")
        turn = until(lambda: agent_row().get("new_turn"), "the hidden agent to finish")

        def unread():
            """The row of the agent while its answer is new."""
            return [row for row in starting("first-project, ") if ", New answer" in row.name]

        until(unread, "the new result in Sessions")
        assert visible("Restore panes") and typing_in("Terminal 2")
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
            until(lambda: visible("Restore panes") and typing_in("Terminal 2"), "the original maximized split with input")
            assert not replacement.with_suffix(".view").exists()
            label = f"after-{cycle}"
            write_marker(label)
            expected_writes.append(label)
            until(lambda: marker.read_text().splitlines() == expected_writes, "new input on the same shell")
            assert live_identity() == original_live
            assert {key: path.read_bytes() for key, path in logs.items()} == original_logs
        print(f"{cycles} busy Dev reloads kept all processes and delivered each shell command exactly once.")
        assert agent_row()["new_turn"] == turn and unread()
        press("Restore panes")
        until(lambda: not agent_row().get("new_turn") and not unread(), "the visible result to be read")
        print("A completed turn stayed new behind a maximized shell and across reload. Only showing the original master cleared it.")
        press("Close Terminal 2")
        until(lambda: not split_row(), "the test split to finish")
        for session in logs:
            assert rpc("codex_chat", session=session)["data"]["ready"]
        print("Desktop Dev waited for input and restored the original maximized shell with both agents attached.")
        mode = until(lambda: visible("YOLO off"), "the direct CLI's permission status")[0]
        task_button = until(lambda: visible("Open task"), "the active terminal's linked task")[0]
        mode_bounds = bounds(mode)
        assert mode_bounds.y > bounds(task_button).y, "the status stands below the terminal"
        subprocess.run(["xdotool", "mousemove", str(mode_bounds.x + mode_bounds.width // 2),
                        str(mode_bounds.y + mode_bounds.height // 2), "click", "1"], check=True)
        time.sleep(.18)
        assert visible("YOLO off") and not visible("Enable YOLO")
        activate(task_button)
        review_cli(first["session"])
        press("Open agent")
        until(lambda: visible("Open task") and typing_in("Agent terminal"), "the same linked terminal")
        # A split made in another window appears under this master without
        # reopening its card, changing the current task or taking input.
        external = rpc("open_shell", parent=first["session"])
        assert external["result"] == "started", external
        child = external["data"]
        assert child["parent"] == first["session"] and not child.get("cli")
        assert rpc("open_shell", parent=child["id"])["result"] == "error"
        until(lambda: visible("Terminal 2") and visible("Agent terminal"), "the externally added shell")
        assert typing_in("Agent terminal") and visible("Open task")
        subprocess.run([host, str(endpoint), "stop", str(child["id"])], check=True)
        until(lambda: not visible("Terminal 2") and visible("Agent terminal"), "only the extra pane to close")
        assert typing_in("Agent terminal") and visible("Open task")
        print("An external shell appeared and closed under the same master without changing keyboard focus.")
        continue_saved_agent(first["session"])
        press("New session")
        until(lambda: starting("Project folder: ") and visible("Start agent"), "the local project form")
        profile_name = "Agent profile: Claude Code · first-project"
        if not visible(profile_name):
            activate(until(lambda: starting("Agent profile: "), "the list of profiles")[0])
            press("Claude Code · first-project", -1)
            until(lambda: visible(profile_name), "the local Claude CLI choice")
        press("Start agent")
        fresh = until(lambda: next((row for row in rpc("list")["data"] if row["id"] not in logs
                                   and row.get("cli")), None), "a new terminal in the session list")
        logs[fresh["id"]] = None
        assert fresh["cli"]["provider"] == "claude" and fresh["pid"]
        stop_task = rpc("save_task", title="Return to attached shells", notes="Keep the primary identity.",
                        done=False, id=None, version=None)["data"]
        assert rpc("link_task_session", task=stop_task["id"], version=stop_task["version"],
                   links_version=stop_task.get("links_version"), session=fresh["id"], linked=True)["result"] == "task"
        until(lambda: typing_in("Agent terminal") and visible("Manage session"), "the CLI to take input")
        assert all(rpc("codex_chat", session=session)["data"]["ready"] for session in (first["session"], second["session"]))
        print("The terminal opened its linked task, returned to the same CLI and launched another CLI in a new PTY.")

        # Ending the agent must leave its shell in this same item, including
        # through a Dev reload. A stopped primary cannot receive input again.
        until(lambda: rpc("codex_chat", session=fresh["id"])["data"]["ready"], "a ready CLI")
        press("Split right")
        kept = until(lambda: next((row for row in rpc("list")["data"] if
                     row.get("parent") == fresh["id"] and not row.get("ended")), None), "the shell to keep")
        until(lambda: visible("Close Terminal 2") and typing_in("Terminal 2"), "the selected ordinary shell")
        review_archive(fresh, kept)
        hand_back(fresh, kept)
        until(lambda: rpc("codex_chat", session=fresh["id"])["data"]["ready"], "the empty prompt after detach")
        press("Manage session")
        press("Stop agent")
        until(lambda: visible("Finish this session?"), "independent close confirmation")
        press("Finish session")

        def find(session):
            return next((row for row in rpc("list")["data"] if row["id"] == session), None)

        until(lambda: find(fresh["id"])["ended"], "the requested clean agent exit")
        until(lambda: visible("Session ended") and visible("Close Terminal 2"), "the stopped master and live shell")
        assert not visible("Stop agent") and not visible("Hand back") and not visible("Split right")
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
        until(lambda: visible("Session ended") and visible("Close Terminal 2") and typing_in("Terminal 2"),
              "the restored shell of the stopped master")
        assert find(kept["id"])["pid"] == kept["pid"]
        assert find(fresh["id"])["ended"] and not visible("Stop agent")
        marker = Path(kept["folder"]) / "dev-test-writes.txt"
        write_marker("retained")
        until(lambda: marker.exists() and marker.read_text().splitlines()[-1] == "retained",
              "new input reached only the original shell")
        press("Close Terminal 2")
        until(lambda: not find(kept["id"]) or find(kept["id"])["ended"], "the last split to close")
        until(lambda: not visible("Terminal 2") and visible("Open task"), "the stopped agent without its shell")
        # Nobody chose this agent again, so it stays stopped.
        assert not visible("Stop agent")
        assert find(fresh["id"])["ended"] and find(fresh["id"])["pid"] == fresh["pid"]
        print("Finish session kept the selected shell writable under its stopped master across Dev reload.")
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
            account_update.touch()
            assert app.wait(timeout=12) == 0
            handoff = account_update.with_suffix(".view").read_text()
            assert "Fixture" not in handoff and "local-test-marker" not in handoff
            account_update = work / "account-return" / "reload"
            account_update.parent.mkdir()
            account_update.with_suffix(".view").write_text(handoff)
            app = subprocess.Popen([window, library, "workspace", str(endpoint)], stdout=window_log,
                                   stderr=window_log, cwd=folder, env=dict(env, TOGLE_NATIVE_DEV_RELOAD=str(account_update)))
            until(focus_window, "the window after the reload")
            assert rpc("geni_connection")["data"] == selection
            print("A cancelled key held back no Dev reload and never reached its handoff.")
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
        for label in ("Manage session", "Agent terminal", "Terminal 2", "Send to Geni"):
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
