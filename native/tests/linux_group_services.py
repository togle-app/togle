"""Deterministic peer reports for the real Linux Rust window. No network."""
import time
from datetime import datetime, timezone
from linux_ui import activate, editor, named, starting, until, visible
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
            item = dict(title=self.name+" schedule update", source=source, access=self.access(),
                        next="Review dates", urgent=self.device == "a", handled=self.handled,
                        checked_at=self.checked)
            return dict(page=page, data=dict(checks=checks("email",source), items=[item], agents=[dict(source=source, access=self.access(False))]))
        if page == "meetings" and self.meetings:
            event = dict(title=self.name+" planning", source="Calendar · Team", calendar=1, key="planning",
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


def place(name):
    """The page of this name in the sidebar, which can also say what waits there."""
    return activate(until(lambda: visible(name) or starting(name + ", "), name + " in the sidebar")[0])


def row(*words):
    """The rows whose name has all these words."""
    return named(lambda name: all(part in name for part in words))


def check_services(relay, press):
    lab, office = [p.services for p in relay.pairs.values()]
    place("Inbox")
    lab_mail = lambda: row("Lab schedule update", "Review dates")
    office_mail = lambda: row("Office schedule update", "Review dates")
    until(lambda: lab_mail() and office_mail(), "both accounts in the same Inbox")
    until(lambda: visible("Inbox, 1 to answer"), "only the urgent update waits for an answer")
    press("Check status")
    failed = lambda service: [node for node in starting(f"Team · Office {service} check status. ")
                              if node.name.endswith(". Last check failed")]
    until(lambda: starting("Team · Lab Email check status. ") and failed("Email"), "the last check of both computers")
    activate(failed("Email")[0])
    until(lambda: visible("Manage this check on the device that set it up."), "no control over the check of Office")
    press("Close dialog")
    assert not office.calls and not lab.calls
    reply = "Reply to this email"
    draft = lambda: editor(reply) and editor(reply).queryText().getText(0, -1)
    activate(office_mail()[0])
    until(lambda: visible("Office schedule update") and visible("Draft with Geni"), "the message of Office")
    assert not visible("Make task")
    press("Draft with Geni")
    until(lambda: draft() == "Office private draft", "the draft from Office, not Lab")
    press("Mark handled")
    until(lambda: office.calls == ["handled"] and lab_mail() and not office_mail(),
          "the change on just the Office host", 18)
    assert not lab.calls and not lab.handled
    activate(lab_mail()[0])
    until(lambda: visible("Lab schedule update") and visible("Draft with Geni"), "the other message with the same numeric ID")
    press("Draft with Geni")
    until(lambda: draft() == "Lab private draft", "the draft from Lab")
    with relay.lock:
        lab.inbox = False
    until(lambda: not lab_mail() and not editor(reply) and visible("This message left the Inbox"),
          "retire one private conversation", 18)
    until(lambda: not starting("Inbox, "), "nothing waits for an answer")
    press("Handled")
    until(lambda: office_mail() and not lab_mail(), "the handled update of Office", 18)
    press("Priority")
    print("Desktop group Inbox showed both sources, marked only Office and retired Lab on revocation.", flush=True)
    place("Calendar")
    # An event names its time after its title, in the agenda and in the week.
    earlier, later = (lambda: starting("Office planning · ")), (lambda: starting("Lab planning · "))
    until(lambda: earlier() and later(), "the common agenda")
    def top(nodes):
        return nodes[0].queryComponent().getExtents(0).y
    assert top(earlier()) < top(later())
    press("Check status")
    until(lambda: starting("Team · Lab Calendar check status. ") and failed("Calendar"), "calendar check state")
    press("Close dialog")
    activate(later()[0])
    until(lambda: visible("Lab brief") and visible("Shared by Lab"), "Lab shared detail")
    assert not visible("Start live support") and not visible("Office brief")
    press("Request new brief")
    until(lambda: lab.calls == ["prepare"], "one scoped preparation request")
    with relay.lock:
        lab.meetings = False
    until(lambda: not later() and not visible("Lab brief") and earlier(), "retire one calendar", 18)
    activate(earlier()[0])
    until(lambda: visible("Office brief"), "same meeting number on the second computer")
    assert office.calls == ["handled"] and lab.calls == ["prepare"]
    assert not relay.errors, relay.errors
    print("Desktop group Calendar sorted by time, requested preparation on Lab only and kept Office visible after revocation.", flush=True)
