"""Deterministic peer reports for the real Linux Rust window. No network."""
import time
from datetime import datetime, timezone
from linux_ui import visible, until
from linux_group_schedules import Schedules


class Services:
    def __init__(self, device, name):
        self.device, self.name = device, name
        self.schedules = Schedules(device, name)
        self.inbox, self.meetings, self.handled = True, True, False
        self.epoch = device * 32
        self.calls = []
        self.checked = int(time.time())
        self.start = int(datetime.now(timezone.utc).replace(hour=13 if device == "a" else 11,
                         minute=0, second=0, microsecond=0).timestamp())

    def status(self):
        return dict(calendar=self.meetings, inbox=int(not self.handled) if self.inbox else None)

    def access(self, item=True):
        update = dict(job=1, checked_at=self.checked, published_run=2, index=0,
                      version=int(self.handled)) if item else None
        return dict(grant=self.epoch, target=dict(job=1, version=1, update=update))

    def report(self, page):
        def checks(service, source):
            failed = self.device == "b"
            return [dict(service=service, source=source, state="failed" if failed else "finished",
                         enabled=not failed, next_at=None if failed else self.checked+3600,
                         checked_at=self.checked, partial=False)]
        if page == "inbox" and self.inbox:
            source = "Email · Team"
            item = dict(title="Schedule update", source=source, access=self.access(),
                        next="Review dates", urgent=self.device == "a", handled=self.handled,
                        checked_at=self.checked)
            return dict(page=page, data=dict(checks=checks("email",source), items=[item], agents=[dict(source=source, access=self.access(False))]))
        if page == "meetings" and self.meetings:
            event = dict(title="Planning", source="Calendar · Team", calendar=1, key="planning",
                         start=self.start, when="Today", minutes=30,
                         preparation=self.name+" brief", prepare=dict(meeting=1, version=3,
                         grant=self.epoch, working=False, ready_for_review=False))
            return dict(page=page, data=dict(checks=checks("calendar",event["source"]), items=[event], timezone="UTC"))
        return None

    def handle(self, request):
        operation, data = request["operation"], request["data"]
        if operation == "schedule":
            answer = self.schedules.handle(data)
        elif operation == "list":
            answer = dict(report=self.report(data), preparation=data == "meetings" and self.meetings)
        elif operation == "inbox":
            if not self.inbox or data["access"] not in [self.access(), self.access(False)]:
                return dict(operation=operation, data=dict(result="denied"))
            command = data["command"]
            if command["operation"] != "read":
                assert command == dict(operation="set_handled", revision="current", handled=True)
                self.calls.append("handled")
                self.handled = True
            turn = dict(role="draft", text=self.name+" private draft", at=self.checked)
            answer = dict(result="discussion", data=dict(revision="current", channel="mail",
                          turns=[turn], waiting=False, can_ask=True))
        else:
            assert operation == "prepare" and self.meetings
            assert data == dict(meeting=1, version=3, grant=self.epoch)
            self.calls.append("prepare")
            answer = dict(result="preparing")
        return dict(operation=operation, data=answer)


def check_services(relay, press):
    lab, office = [p.services for p in relay.pairs.values()]
    until(lambda: visible("Inbox, 2 open updates"), "the group update count")
    press("Inbox, 2 open updates")
    lab_mail = "Email · Team · Lab: Schedule update, open"
    office_mail = "Email · Team · Office: Schedule update, open"
    until(lambda: visible(lab_mail) and visible(office_mail), "both accounts in the same Inbox")
    press("Check status · 1 issue")
    until(lambda: visible("Background checks") and visible("Last check failed") and visible("Scheduled")
          and visible("Recurring checks off") and visible("Manage Email with Geni"), "the last report and the check state")
    press("Close")
    assert not office.calls and not lab.calls
    press(office_mail)
    until(lambda: visible("Office private draft") and not visible("Lab private draft"), "Office, not Lab")
    assert not visible("Make task")
    press("Mark handled")
    until(lambda: office.calls == ["handled"] and visible(lab_mail) and not visible(office_mail),
          "the change on just the Office host", 18)
    assert not lab.calls and not lab.handled
    press(lab_mail)
    until(lambda: visible("Lab private draft"), "the other Inbox thread with the same numeric ID")
    with relay.lock:
        lab.inbox = False
    until(lambda: not visible(lab_mail) and not visible("Lab private draft")
          and visible("Email · Team · Office: Schedule update, handled"), "retire one private conversation", 18)
    until(lambda: visible("Inbox") and not visible("Inbox, 2 open updates"), "the badge lost both updates")
    print("Desktop group Inbox showed both sources, marked only Office and retired Lab on revocation.", flush=True)
    press("Meetings")
    meeting = lambda name, hour: f"Planning, Team · {name} · Brief ready {hour}:00 " + ("PM" if hour == 1 else "AM")
    earlier, later = meeting("Office",11), meeting("Lab",1)
    until(lambda: visible(earlier) and visible(later), "the common agenda")
    def top(label):
        return visible(label)[0].queryComponent().getExtents(0).y
    assert top(earlier) < top(later)
    press("Check status · 1 issue")
    until(lambda: visible("Last check failed") and visible("Manage Calendar with Geni"), "calendar check state")
    press("Close")
    press(later)
    until(lambda: visible("Lab brief") and visible("Preparation runs on Lab."), "Lab shared detail")
    assert not visible("Start recording") and not visible("Office brief")
    press("Update preparation")
    until(lambda: lab.calls == ["prepare"], "one scoped preparation request")
    with relay.lock:
        lab.meetings = False
    until(lambda: not visible(later) and not visible("Lab brief") and visible(earlier), "retire one calendar", 18)
    press(earlier)
    until(lambda: visible("Office brief"), "same meeting number on the second computer")
    assert office.calls == ["handled"] and lab.calls == ["prepare"]
    assert not relay.errors, relay.errors
    print("Desktop group Meetings sorted by time, requested preparation on Lab only and kept Office visible after revocation.", flush=True)
