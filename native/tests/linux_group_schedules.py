"""Paired schedule UI on a real Rust desktop with two isolated worker reports."""
import json
from pathlib import Path
import socket
import struct
import subprocess
import time

from linux_ui import visible, until


def rpc(endpoint, action, **fields):
    data = json.dumps(dict(version=1, action=dict(action=action, **fields))).encode()
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(5)
        client.connect(str(endpoint))
        client.sendall(struct.pack("<I", len(data)) + data)
        with client.makefile("rb") as reply:
            return json.loads(reply.read(struct.unpack("<I", reply.read(4))[0]))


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
    lab_row, office_row = "Options for Lab builds", "Options for Office builds"
    until(lambda: visible(lab_row) and visible(office_row), "two paired jobs with equal numeric IDs")
    press("Filter schedules")
    press("Office")
    until(lambda: visible(office_row) and not visible(lab_row), "only Office schedules")
    press("Filter schedules")
    press("This computer")
    until(lambda: not visible(office_row) and not visible(lab_row), "local schedules only")
    press("Filter schedules")
    press("All devices")
    until(lambda: visible(office_row) and visible(lab_row), "restore both paired sources")
    press(office_row)
    press("Pause")
    until(lambda: office.changes == ["pause"] and visible(office_row), "only Office was paused")
    press(office_row)
    press("Resume")
    until(lambda: office.changes == ["pause", "resume"] and visible(office_row), "resume the newer job")
    assert not lab.changes
    assert lab.reviews == office.reviews == 0
    press(office_row)
    press("View history")
    until(lambda: visible("No runs yet"), "the remote job's history")
    with relay.lock:
        office.allowed = False
    until(lambda: not visible(office_row) and not visible("Close history") and visible(lab_row),
          "retire the withdrawn schedule and its open history", 20)
    assert not relay.errors, relay.errors
    print("Desktop group schedules kept identical IDs separate and closed a revoked history.", flush=True)
    if not model:
        return
    with relay.lock:
        office.allowed = True
    until(lambda: visible(office_row), "the second computer returns", 20)
    old = rpc(relay.host, "scheduled_jobs")["data"]["jobs"]
    profile = rpc(relay.host, "save_profile", provider="codex", name="Review fixture")["data"]["id"]
    assert rpc(relay.host, "use_geni_profile", profile=profile)["result"] == "geni_connection"
    def ask(prompt):
        if not visible("Send"):
            press("Ask Geni")
        until(lambda: visible("Codex · ChatGPT account"), "the selected local Geni provider", 24)
        send = until(lambda: visible("Send"), "the Geni composer")[-1]
        rect = send.queryComponent().getExtents(0)
        subprocess.run(["xdotool", "mousemove", str(rect.x-65), str(rect.y+rect.height//2),
                        "click", "1", "type", "--delay", "15", "--", prompt], check=True)
        subprocess.run(["xdotool", "key", "Return"], check=True)

    ask("Review changes every weekday at 9 AM")
    first, second = "Lab · Builds", "Office · Builds"
    until(lambda: visible(first) and visible(second) and visible("This computer"), "device selection after AI", 20)
    until(lambda: visible("Recommended · VPS · UTC"), "the active form checks the idle VPS", 20)
    assert lab.reviews == 1 and not office.reviews
    assert visible(first)[0].queryComponent().getExtents(0).y < visible(second)[0].queryComponent().getExtents(0).y
    press(first)
    until(lambda: visible("Run on Lab · Builds") and visible("Geni runs on this computer"), "separate Geni and worker labels")
    press("Review what the agent receives")
    until(lambda: visible("Weekdays at 9:00 AM") and visible("Schedule on Lab · Builds"), "the proposed timing")
    assert not lab.changes and not visible("Save schedule")
    press("Schedule job")
    job = "Options for Review changes"
    until(lambda: lab.changes == ["create"] and visible(job), "exactly one request to Lab", 20)
    press(job)
    press("Edit schedule")
    until(lambda: visible("Run on Lab · Builds") and visible("Edit schedule"), "reopen a private schedule")
    press("Cancel")
    press(job)
    press("Remove schedule")
    press("Confirm removal")
    until(lambda: lab.changes == ["create", "remove"] and not visible(job), "remove the reviewed job")
    with relay.lock:
        office.idle = True
    ask("Review changes daily at 3 PM on Missing server")
    until(lambda: visible("Requested host · Missing server") and visible("Cancel"),
          "a missing destination stays unavailable", 20)
    assert not visible(first) and not visible(second) and not visible("Schedule job")
    press("Cancel")
    until(lambda: not visible("Requested host · Missing server"), "cancel without retargeting")
    ask("Review changes daily at 3 PM on Lab")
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
    assert lab.changes == ["create", "remove"]
    assert lab.reviews == 1 and not office.reviews
    assert len((model / "workspace-requests.jsonl").read_text().splitlines()) == 3
    assert office.changes == ["pause", "resume"]
    assert old == rpc(relay.host, "scheduled_jobs")["data"]["jobs"]
    assert not relay.errors, relay.errors
    print("Desktop group Geni preferred the available VPS, preserved the time and sent no duplicate local action.", flush=True)
