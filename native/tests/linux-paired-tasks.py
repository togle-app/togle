"""Exercise the real desktop against two disposable paired workspace reports.

Forward local actions to a private Rust host. Supply only the remote reports and
record commands so equal numeric IDs and revoked grants are deterministic.
The host-to-host tests cover the same commands through the relay.
"""

import copy
import json
import os
from pathlib import Path
import socket
import socketserver
import struct
import subprocess
import sys
import threading
import time

import pyatspi
from linux_ui import activate, focus_window, until, visible
from linux_group_services import Services, check_services
from linux_group_schedules import setup_model, check_schedules


def read_packet(stream):
    header = stream.read(4)
    if not header:
        return None
    (size,) = struct.unpack("<I", header)
    assert size <= 16 * 1024 * 1024
    return stream.read(size)


def send_packet(channel, data):
    channel.sendall(struct.pack("<I", len(data)) + data)


def result(kind, data=None):
    return {"result": kind, "data": data} if data is not None else {"result": kind}


class Pair:
    def __init__(self, key, title):
        self.device = key
        self.name = title
        self.scope = "binding-" + key
        self.granted = True
        self.terminal = False
        self.chat = True
        self.task = dict(id=1, title=title + " checklist", done=False, agents=["7"], revision=dict(
            version=1, links=1, grant=key * 32, can_rename=True))
        self.session = dict(key="7", agent="claude", profile_label=title + " profile",
                            title=title + " session", folder="/private/" + title.lower() + "-project", state="idle")
        self.draft = dict(runner="claude", scope="draft-" + key, conversation=key * 64,
                          version=1, text="", pending=None)
        self.messages = [dict(user=False, text="Reply from " + title, cursor="m1")]
        self.receipts = []
        self.sent = []
        self.changes = []
        self.services = Services(key, title)

    def list_tasks(self):
        return result("paired_project_tasks", dict(device=self.device, scope=self.scope,
                      tasks=[self.task] if self.granted else None))

    def sessions(self):
        row = dict(self.session, can_read=self.chat, can_send=self.chat, terminal=self.terminal)
        return result("paired_sessions", dict(sessions=[row], can_setup=False, services=self.services.status()))

    def read_chat(self, request):
        assert request["task"] == self.session["key"] and request.get("rich_chat")
        if not self.chat:
            return result("error", "This session is no longer shared.")
        return result("paired_chat", dict(terminal=self.terminal, state="idle",
                      runner=self.draft["runner"], conversation=self.draft["conversation"],
                      draft=self.draft, messages=self.messages, can_send=True,
                      accepts_quotes=True, pending=[], receipts=self.receipts))

    def change(self, request):
        assert self.granted and request["scope"] == self.scope
        change = request["change"]
        assert change["id"] == 1 and change["revision"] == self.task["revision"]
        edit = change["edit"]
        if edit["operation"] == "rename":
            self.task["title"] = edit["title"]
        else:
            assert edit["operation"] == "set_done"
            self.task["done"] = edit["done"]
        self.task["revision"]["version"] += 1
        self.changes.append(edit)
        return result("ok")

    def edit(self, request, server):
        assert self.chat and request["task"] == self.session["key"]
        assert all(request[key] == self.draft[key] for key in ("scope", "runner", "conversation", "version"))
        edit = request["edit"]
        self.draft["version"] += 1
        if edit["kind"] == "save":
            self.draft.update(text=edit["text"], quote=edit.get("quote"))
            return result("paired_chat_draft", self.draft)
        assert edit["kind"] == "send" and self.draft["text"]
        text = self.draft["text"]
        self.sent.append(text)
        reply = dict(id="delivery-" + self.device, text=text)
        self.draft.update(text="", quote=None)
        sending = dict(self.draft, pending=reply)
        self.messages.append(dict(user=True, text=text, cursor="m2"))
        self.receipts.append(dict(id=reply["id"], state="delivered", cursor="m2", text=text))
        ticket = server.ticket(result("ok"))["data"]
        return result("paired_chat_draft_ticket", dict(draft=sending, ticket=ticket, notice=None))


class Relay(socketserver.ThreadingUnixStreamServer):
    daemon_threads = True

    def __init__(self, endpoint, host):
        self.host = str(host)
        self.tickets = {}
        self.serial = 100000
        self.pairs = {"a": Pair("a", "Lab"), "b": Pair("b", "Office")}
        self.errors = []
        self.lock = threading.Lock()
        super().__init__(str(endpoint), Forward)
        endpoint.chmod(0o600)

    def ticket(self, payload):
        self.serial += 1
        self.tickets[self.serial] = copy.deepcopy(payload)
        return result("device_read_ticket", self.serial)

    def dispatch(self, request):
        action = request["action"]
        if action == "device_setup":
            peers = [dict(device=p.device, name=p.name, server=True, project_task_scope=p.scope)
                     for p in self.pairs.values()]
            return result("device_setup", dict(available=True, paired=True, busy=False, hosts=peers))
        if action == "device_read" and request["ticket"] in self.tickets:
            return self.tickets.pop(request["ticket"])
        pair = self.pairs.get(request.get("device"))
        if action == "start_paired_service":
            assert request["scope"] == pair.scope
            response = pair.services.handle(request["request"])
            return self.ticket(result("paired_service", dict(device=pair.device, scope=pair.scope, response=response)))
        if action == "start_paired_project_tasks":
            return self.ticket(pair.list_tasks())
        if action == "start_paired_task_change":
            return self.ticket(pair.change(request))
        if action == "start_device_read":
            return self.ticket(pair.read_chat(request) if request.get("task") else pair.sessions())
        if action == "edit_paired_chat_draft":
            return pair.edit(request, self)
        if action in {"open_paired_terminal", "paired_terminal", "start_device_chat_action", "start_paired_message"}:
            raise AssertionError(f"Unexpected input or terminal action {action}")
        return None


class Forward(socketserver.BaseRequestHandler):
    def handle(self):
        with self.request.makefile("rb") as client, socket.socket(socket.AF_UNIX) as real:
            real.connect(self.server.host)
            with real.makefile("rb") as upstream:
                while packet := read_packet(client):
                    try:
                        with self.server.lock:
                            answer = self.server.dispatch(json.loads(packet)["action"])
                            data = json.dumps(answer).encode() if answer is not None else None
                        if data is None:
                            send_packet(real, packet)
                            data = read_packet(upstream)
                        send_packet(self.request, data)
                    except (BrokenPipeError, ConnectionResetError):
                        return
                    except Exception as error:
                        self.server.errors.append(error)
                        raise


def press(label):
    activate(until(lambda: visible(label), label)[0])


def editor(label):
    return next((node for node in visible(label)
                 if node.getState().contains(pyatspi.STATE_EDITABLE)), None)


def type_in(label, value):
    node = until(lambda: editor(label), label)
    box = node.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(box.x + 16), str(box.y + box.height // 2),
                    "click", "1"], check=True)
    until(lambda: editor(label) and editor(label).getState().contains(pyatspi.STATE_FOCUSED), "focus on " + label)
    subprocess.run(["xdotool", "key", "ctrl+a", "type", "--delay", "32", "--", value], check=True)


def review(relay):
    lab, office = relay.pairs.values()
    until(focus_window, "the private paired review window")
    press("Tasks")
    lab_row = "Lab checklist, Ready for review, Lab"
    office_row = "Office checklist, Ready for review, Office"
    until(lambda: visible(lab_row) and visible(office_row), "two fresh paired sessions")
    press("Filter tasks")
    press("lab-project")
    until(lambda: visible(lab_row) and not visible(office_row), "the paired folder filter")
    press("Important, 1 tasks")
    until(lambda: not visible(lab_row) and not visible(office_row), "folded filtered results")
    press("Clear project · lab-project")
    until(lambda: visible(lab_row) and visible(office_row), "clearing a filter restores the original folds")
    press("Important, 2 tasks")
    until(lambda: not visible(lab_row) and not visible(office_row), "the normal group folded")
    press("Filter tasks")
    press("lab-project")
    until(lambda: visible(lab_row) and not visible(office_row), "a new filter reveals a folded match")
    press("Clear project · lab-project")
    until(lambda: visible("Important, 2 tasks") and not visible(lab_row) and not visible(office_row),
          "a filter does not overwrite the user's fold")
    press("Important, 2 tasks")
    until(lambda: visible(lab_row) and visible(office_row), "the normal group reopened")
    print("Folding a filtered group and clearing the filter restored the saved arrangement in both directions.", flush=True)
    press("Filter tasks")
    press("Working")
    until(lambda: visible("No matching tasks."), "the paired status filter")
    press("Clear status · Working")
    until(lambda: visible(lab_row) and visible(office_row), "the original rows")
    press(lab_row)
    until(lambda: visible("Reply from Lab") and editor("Reply to the agent"), "the first paired conversation")
    assert visible("Claude Code · Lab profile") and visible("Open agent")
    assert not visible("Reply from Office")
    type_in("Reply to the agent", "Keep at Lab")
    until(lambda: lab.draft["text"] == "Keep at Lab", "the Lab draft")
    press("Next task")
    until(lambda: visible("Reply from Office") and editor("Reply to the agent"), "the other device")
    assert not visible("Reply from Lab")
    assert editor("Reply to the agent").queryText().getText(0, -1) == ""
    type_in("Reply to the agent", "Office only")
    until(lambda: office.draft["text"] == "Office only", "the independent draft")
    press("Open agent")
    until(lambda: visible("Open task") and editor("Reply to the agent"), "the same conversation in Agents")
    assert editor("Reply to the agent").queryText().getText(0, -1) == "Office only"
    press("Open task")
    until(lambda: visible("Reply from Office") and editor("Reply to the agent"), "the selected task in Tasks")
    press("Send")
    until(lambda: office.sent == ["Office only"] and visible("Office only"), "one confirmed reply")
    assert not lab.sent and lab.draft["text"] == "Keep at Lab"
    print("Two computers with the same task and agent numbers kept distinct drafts and the selected recipient received one reply.", flush=True)

    press("Edit task")
    type_in("Task name", "Office report")
    assert visible("Ready for review") and not visible("To do")
    assert visible("Reply from Office") and editor("Reply to the agent")
    press("Save")
    until(lambda: office.task["title"] == "Office report" and visible("Office report")
          and visible("Edit task"), "a confirmed task rename")
    press("Mark as done")
    until(lambda: office.task["done"] and visible("Reopen task") and visible("Edit task"), "one confirmed resolution")
    press("Reopen task")
    until(lambda: not office.task["done"] and visible("Edit task"), "a confirmed reopen")
    assert len(office.changes) == 3 and not lab.changes
    press("Clear device · Office")
    press("Lab checklist, Ready for review, Lab")
    until(lambda: visible("Reply from Lab") and editor("Reply to the agent") and
          editor("Reply to the agent").queryText().getText(0, -1) == "Keep at Lab", "the original draft")
    with relay.lock:
        lab.chat = False
    until(lambda: not visible("Reply from Lab") and not editor("Reply to the agent")
          and not visible("Open agent") and visible("The linked agent is unavailable."), "withdrawn Chat")
    assert visible("Lab checklist, To do, Lab")
    with relay.lock:
        lab.granted = False
    until(lambda: not visible("Lab checklist, To do, Lab") and not visible("Lab checklist"), "withdrawn task")
    assert office.sent == ["Office only"] and not lab.sent and lab.draft["text"] == "Keep at Lab"
    assert not relay.errors, relay.errors
    print("Paired review checked three versioned edits and removed the conversation, draft and task from view as access was withdrawn.", flush=True)


def main():
    host, window, library, folder = sys.argv[1:]
    work = Path(folder).resolve() / "paired-review"
    work.mkdir(mode=0o700)
    backend, proxy = work / "host.sock", work / "pairs.sock"
    env = dict(os.environ, TOGLE_NATIVE_DEV_DATA=str(work / "data"), TOGLE_GHOSTTY_VT=library,
               TOGLE_NATIVE_HEADLESS="1", XDG_CONFIG_HOME=str(work / "configuration"))
    model = setup_model(os.environ.get("TOGLE_NATIVE_TEST_GOAL_MODEL"), work, env)
    with (work / "desktop.log").open("w") as log:
        server = subprocess.Popen([host, str(backend), "serve"], env=env, stdout=log, stderr=log)
        try:
            until(backend.exists, "the isolated Rust host")
            with Relay(proxy, backend) as relay:
                threading.Thread(target=relay.serve_forever, daemon=True).start()
                app = subprocess.Popen([window, library, "workspace", str(proxy)], env=env, stdout=log, stderr=log)
                try:
                    review(relay)
                    check_services(relay, press)
                    check_schedules(relay, press, model)
                except Exception:
                    print(relay.errors, file=sys.stderr)
                    raise
                finally:
                    app.terminate()
                    app.wait(timeout=10)
                    relay.shutdown()
        finally:
            server.terminate()
            server.wait(timeout=10)


if __name__ == "__main__":
    main()
