"""Paired schedule UI on a real Rust desktop with two isolated worker reports."""
from pathlib import Path
import time

from linux_ui import activate, ask_geni, editor, open_geni, pressable, rpc, runs_on, starting, until, visible


def setup_model(model, work, env):
    if not model:
        return None
    assert Path(model).name == "geni-goal-fixture"
    data = work / "togle-reach-fixture-paired"
    data.mkdir(mode=0o700)
    (data / "allow-goal-fixture").write_text("local-only")
    env.update(TOGLE_NATIVE_CODEX=str(Path(model).resolve(strict=True)), TOGLE_NATIVE_DEV_DATA=str(data))
    return data


class Schedules:
    def __init__(self, key, name):
        self.name = name
        self.key = key
        self.allowed = True
        self.idle = key == "a"
        self.reviews = 0
        self.changes = []
        self.draft = None
        self.grant, self.control = key * 32, ("1" if key == "a" else "2")*32
        self.worker = key * 64
        self.jobs = {1: dict(version=1, title=name+" builds", enabled=True)}

    def target(self, job):
        return dict(id=job, grant=self.control, version=self.jobs[job]["version"])

    def report(self):
        if not self.allowed:
            return None
        rows = []
        for job, data in self.jobs.items():
            rows.append(dict(title=data["title"], enabled=data["enabled"],
                             next=int(time.time())+86400, state=None,
                             details=dict(target=self.target(job), repeat="weekdays",
                                          time="09:00", timezone="UTC", history=[])))
        ready = self.key == "a" and not self.idle
        worker = dict(name=self.name+" tester", key=self.worker, automatic=ready,
                      remaining=None if self.idle else (53 if ready else 1))
        offer = dict(grant=self.grant, timezone="UTC", time="09:00", day="2030-01-02", folder="Builds",
                     can_refresh=self.idle,
                     workers=[worker], reading=False, managed=[self.target(2)] if self.draft else [])
        return dict(scheduled=rows, schedule_setup=offer)

    def handle(self, cmd):
        op, data = cmd["action"], cmd.get("data")
        if op == "list":
            return dict(result="report", data=self.report())
        assert self.allowed
        if op == "review":
            assert self.idle and data == dict(grant=self.grant)
            self.idle = False
            self.reviews += 1
            return dict(result="report", data=self.report())
        if op == "change":
            job = data["target"]["id"]
            assert data["target"] == self.target(job)
            assert data["action"] in ("pause", "resume")
            self.jobs[job]["enabled"] = data["action"] == "resume"
            self.jobs[job]["version"] += 1
            self.changes.append(data["action"])
        elif op == "create":
            assert self.key == "a" and not self.draft
            assert data["grant"] == self.grant and data["worker"] == self.worker
            assert data["instructions"] == data["title"] == "Review changes"
            assert data["repeat"] == "weekdays" and data["time"] == "09:00" and data["timezone"] == "UTC"
            self.draft = data
            self.jobs[2] = dict(version=1, title=data["title"], enabled=True)
            self.changes.append(op)
        else:
            assert op == "manage" and self.draft
            assert data["job"] == dict(grant=self.grant, target=self.target(2))
            if data["action"] == "inspect":
                return dict(result="managed", data=dict(draft=self.draft))
            assert data["action"] == "remove"
            self.draft = None
            del self.jobs[2]
            self.changes.append("remove")
            return dict(result="managed", data=dict(done="saved"))
        return dict(result="changed", data="saved")


def check_schedules(relay, press, model):
    lab, office = [p.services.schedules for p in relay.pairs.values()]
    press("Tasks")
    press("Scheduled")
    # The heading of the open page has the words of its row, and takes no press.
    lab_row, office_row = (lambda: pressable("Lab builds")), (lambda: pressable("Office builds"))

    def limit(device):
        activate(until(lambda: starting("Filter by device: "), "the choice of a device")[0])
        # A computer has the same name in the sidebar. The menu comes last.
        press(device, at=-1)
        until(lambda: visible("Filter by device: " + device), "schedules of " + device)

    until(lambda: lab_row() and office_row(), "two paired jobs with equal numeric IDs")
    limit("Office")
    until(lambda: office_row() and not lab_row(), "only Office schedules")
    limit("This computer")
    until(lambda: not office_row() and not lab_row() and visible("No matching schedules"), "local schedules only")
    limit("All devices")
    until(lambda: office_row() and lab_row(), "restore both paired sources")
    activate(office_row()[0])
    until(lambda: visible("No runs yet.") and visible("Next run") and visible("Pause"), "the page of the remote job")
    press("Pause")
    until(lambda: office.changes == ["pause"] and visible("Paused") and visible("Resume"), "only Office was paused")
    press("Resume")
    until(lambda: office.changes == ["pause", "resume"] and visible("Next run") and visible("Pause"),
          "resume the newer job")
    assert not lab.changes
    assert lab.reviews == office.reviews == 0
    # Only a job that this computer made can change here.
    assert not visible("Edit") and not visible("Remove")
    with relay.lock:
        office.allowed = False
    until(lambda: not visible("Office builds") and lab_row(),
          "retire the withdrawn schedule and its open page", 20)
    assert not relay.errors, relay.errors
    print("Desktop group schedules kept identical IDs separate and closed a revoked page.", flush=True)
    if not model:
        return
    with relay.lock:
        office.allowed = True
    until(office_row, "the second computer returns", 20)
    old = rpc(relay.host, "scheduled_jobs")["data"]["jobs"]
    profile = rpc(relay.host, "save_profile", provider="codex", name="Review fixture")["data"]["id"]
    assert rpc(relay.host, "use_geni_profile", profile=profile)["result"] == "geni_connection"

    def ask(prompt):
        open_geni()
        until(lambda: runs_on("Codex · ChatGPT account"), "the selected local Geni provider", 24)
        ask_geni(prompt, 15)

    # The command opens the steps to a schedule. It asks no model.
    ask("/schedule-agent Review changes every weekday at 9 AM")
    first, second = "Lab · Builds · ", "Office · Builds · "
    until(lambda: starting(first) and starting(second) and starting("This computer · Local · "),
          "the choice of a computer", 20)
    until(lambda: visible(first + "Recommended · VPS · UTC"), "the active form checks the idle VPS", 20)
    assert lab.reviews == 1 and not office.reviews
    assert starting(first)[0].queryComponent().getExtents(0).y < starting(second)[0].queryComponent().getExtents(0).y
    activate(starting(first)[0])
    until(lambda: visible("Run on Lab · Builds") and visible("Geni runs on this computer"), "separate Geni and worker labels")
    press("Review what the agent receives")
    until(lambda: visible("Weekdays at 9:00 AM") and visible("Schedule on Lab · Builds"), "the proposed timing")
    assert not lab.changes and not visible("Save schedule")
    press("Schedule job")
    job, words = (lambda: pressable("Review changes")), "Change what or when"
    until(lambda: lab.changes == ["create"] and job(), "exactly one request to Lab", 20)

    def remove():
        activate(job()[0])
        press("Remove")
        until(lambda: visible("Remove this schedule and its history?")
              and visible("Future runs stop. Lab keeps earlier results."), "the removal review")
        press("Remove schedule")

    activate(job()[0])
    press("Edit")
    until(lambda: editor(words) and editor(words).queryText().getText(0, -1) == "Review changes every weekday at 09:00",
          "what Lab keeps of the private schedule")
    press("Cancel")
    until(lambda: not editor(words) and visible("Edit"), "the unchanged schedule")
    remove()
    until(lambda: lab.changes == ["create", "remove"] and not job(), "remove the reviewed job")
    # Words with a time need no steps. The first server takes them.
    ask("Review changes every weekday at 9 AM")
    until(lambda: lab.changes == ["create", "remove", "create"] and visible("Sent to its computer") and job(),
          "exactly one more request to Lab", 20)
    assert not starting(first) and not starting(second)
    remove()
    until(lambda: lab.changes == ["create", "remove"] * 2 and not job(), "remove the second job")
    with relay.lock:
        office.idle = True
    ask("/schedule-agent Review changes daily at 3 PM on Missing server")
    until(lambda: visible("Requested computer · Missing server") and visible("Cancel"),
          "a missing destination stays unavailable", 20)
    assert not starting(first) and not starting(second) and not visible("Schedule job")
    press("Cancel")
    until(lambda: not visible("Requested computer · Missing server"), "cancel without retargeting")
    ask("/schedule-agent Review changes daily at 3 PM on Lab")
    until(lambda: visible("Run on Lab · Builds") and visible("Geni runs on this computer"),
          "the named worker and the Geni host", 24)
    assert not visible("Run on Office · Builds")
    press("Review what the agent receives")
    until(lambda: visible("Daily at 3:00 PM") and visible("Schedule on Lab · Builds"),
          "named server review with no time change")
    press("Back to edit")
    press("Cancel")
    press("Discard draft")
    until(lambda: not visible("Discard draft"), "the named review closes without a job")
    assert lab.changes == ["create", "remove"] * 2
    assert lab.reviews == 1 and not office.reviews
    assert not (model / "workspace-requests.jsonl").exists()
    assert office.changes == ["pause", "resume"]
    assert old == rpc(relay.host, "scheduled_jobs")["data"]["jobs"]
    assert not relay.errors, relay.errors
    print("Desktop group Geni asked no model, preferred the available VPS, preserved the time and sent no duplicate local action.", flush=True)
