"""Exercise the Dev VPS form with a real Rust window and the real Node
launcher. Stand-ins handle only SSH, manager approvals and model replies.
All values are synthetic and the X11 test runs without an external network.
"""
import json
import os
from pathlib import Path
import runpy
import shutil
import socket
import subprocess
import sys
import threading
import time

import pyatspi
from linux_ui import activate, focus_window, until, visible

helpers = runpy.run_path(str(Path(__file__).with_name("linux-paired-tasks.py")))
result = helpers["result"]


def rpc(endpoint, action, **kwargs):
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(5)
        client.connect(str(endpoint))
        helpers["send_packet"](client, json.dumps(dict(version=1, action=dict(action=action, **kwargs))).encode())
        return json.loads(helpers["read_packet"](client.makefile("rb")))


ALIAS = "fixture-server"
NAME = "Dev VPS · " + ALIAS


class Manager(helpers["Relay"]):
    invitation = None
    approved = False

    def status(self):
        hosts = [dict(device="reviewed", name=NAME, server=True, project_task_scope="reviewed-pairing")] if self.approved else []
        recipients = [dict(device="manager", name="My PC", phone=False, binding="this-computer"),
                      dict(device="my-phone", name="Test Android", phone=True, binding="current-phone")]
        if self.invitation and self.joined.exists():
            self.invitation = dict(stage="review", name=NAME, device="reviewed", role="Server", expires_at=2000000000)
        return result("device_setup", dict(email="manager@example.test", available=True, paired=True, busy=False,
                       manager=dict(online=True, invite=self.invitation), hosts=hosts, server_recipients=recipients))

    def dispatch(self, request):
        if request["action"] == "device_setup":
            return self.status()
        if request["action"] in {"start_paired_project_tasks", "start_paired_service", "start_device_read"}:
            # The new server has no shared project views before approval.
            assert request["device"] == "reviewed"
            return result("error", "No shared reports in the enrollment fixture")
        if request["action"] == "manage_devices":
            operation = request["request"]
            if operation["operation"] == "invite":
                assert not self.invitation and not self.approved
                self.invitation = dict(stage="share", code="fixture-invitation", expires_at=2000000000)
            else:
                assert self.joined.exists() and self.invitation["stage"] == "review"
                assert operation == dict(operation="approve", device="reviewed")
                self.approved, self.invitation = True, None
            return self.status()
        assert not request["action"].startswith("set_device_"), "unexpected permission change"
        return super().dispatch(request)


def press(label):
    activate(until(lambda: visible(label), label, timeout=22)[0])


def exercise(relay, data):
    press("Ask Geni")
    until(lambda: visible("Codex · ChatGPT account"), "Geni ready", timeout=24)
    button = until(lambda: visible("Send"), "the composer")[-1]
    rect = button.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x-65), str(rect.y+rect.height//2),
                    "click", "1", "type", "--delay", "32", "--", "/setup-vps"], check=True)
    subprocess.run(["xdotool", "key", "Return"], check=True)
    until(lambda: visible("SSH destination · "+ALIAS), "review the approved SSH destination")
    assert not (data / "steps").exists()
    press("Check VPS sign-in")
    press("Email me a sign-in code")
    code = until(lambda: visible("Code from your email"), "the private sign-in field")[0]
    rect = code.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x+38), str(rect.y+rect.height+12), "click", "1",
                    "type", "--delay", "50", "--", "123456"], check=True)
    time.sleep(.22)
    assert not visible("123456")
    press("Sign in on the VPS")
    press("Create a VPS invitation")
    press("Send invitation to "+ALIAS)
    until(lambda: visible("Server requesting to join · "+NAME), "the reviewed server name")
    assert not relay.approved and visible("Device ID · reviewed")
    press("Approve this VPS")
    until(lambda: visible("VPS added to this group"), "the exact paired server")
    assert relay.approved
    press("Phone · Test Android")
    until(lambda: visible("Shared project · Reports"), "the phone's private access review")
    assert visible("Device ID · my-phone")
    press("Read Inbox updates")
    press("Set up, run and pause Email, Slack and Jira checks")
    press("Set up, run and pause GitHub checks")
    press("Read calendar and meeting briefs")
    press("Review permission changes")
    until(lambda: visible("Allow · Read Inbox updates"), "the precise access summary")
    assert visible("Allow · Set up, run and pause Email, Slack and Jira checks")
    assert visible("Allow · Set up, run and pause GitHub checks")
    assert not visible("Allow · Read project tasks")
    assert (data / "steps").read_text().splitlines().count("share") == 1
    press("Back to permissions")
    press("Review permission changes")
    press("Apply on "+NAME)
    until(lambda: visible("VPS confirmed these permissions"), "the VPS receipt")
    press("Ask Geni on this VPS")
    until(lambda: visible("No AI connection on this VPS"), "the independent assistant setup")
    assert not visible("Share saved Geni history")
    press("Use Server assistant")
    until(lambda: visible("Connect profile on "+NAME), "the reviewed account on the VPS")
    assert not visible("Allow Ask Geni on this phone")
    press("Connect profile on "+NAME)
    until(lambda: visible("Phone access off"), "profile selection alone grants no access")
    press("Allow Ask Geni on this phone")
    press("Cancel")
    assert (data / "steps").read_text().splitlines().count("assistant") == 2
    press("Allow Ask Geni on this phone")
    press("Allow Ask Geni on "+NAME)
    until(lambda: visible("Ask Geni allowed · Saved history private"), "a phone connection without history")
    press("Share saved Geni history")
    press("Share history on "+NAME)
    until(lambda: visible("Ask Geni allowed · Saved history shared"), "the separate history receipt")
    press("Stop sharing saved Geni history")
    press("Stop sharing on "+NAME)
    until(lambda: visible("Ask Geni allowed · Saved history private"), "history withdrawn independently")
    press("Remove Ask Geni access")
    press("Remove access on "+NAME)
    until(lambda: visible("Phone access off"), "phone access withdrawn")
    press("Back to project permissions")
    until(lambda: visible("Shared project · Reports"), "the project still available")
    press("Choose another device")
    press("This computer · My PC")
    until(lambda: visible("Shared project · Reports"), "the independent computer review")
    assert visible("Device ID · manager")
    assert not visible("Ask Geni on this VPS")
    assert not visible("VPS confirmed these permissions")
    press("Read project tasks")
    press("Discard changes and choose another device")
    press("Back to Geni")
    until(lambda: visible("Send"), "Geni after setup")
    assert not relay.errors
    assert (data / "steps").read_text().splitlines() == ["inspect", "send_code", "verify", "join", "share", "share"] + ["assistant"] * 6 + ["share", "share"]
    assert len((data / "workspace-requests.jsonl").read_text().splitlines()) == 1
    print("Desktop VPS setup used one model request and private stdin. Pairing, project permissions, assistant connection and phone history stayed separate. Cancel discarded the pending change.", flush=True)


def main():
    host, window, library, directory = sys.argv[1:]
    root = Path(directory).resolve() / "vps-check"
    root.mkdir(mode=0o700)
    backend, proxy = root / "host.sock", root / "manager.sock"
    data = root / "togle-reach-fixture-vps"
    data.mkdir(mode=0o700)
    (data / "allow-goal-fixture").write_text("local-only")
    ssh = root / "ssh"
    ssh.write_text("""#!/usr/bin/python3
import json, os, sys
from pathlib import Path
assert sys.argv[-2] == "fixture-server"
assert "StrictHostKeyChecking=yes" in sys.argv and "ForwardAgent=no" in sys.argv
assert "dev-vps-setup" in sys.argv[-1]
assert all("123456" not in a and "fixture-invitation" not in a and "manager@" not in a for a in sys.argv)
data=Path(os.environ["TOGLE_NATIVE_DEV_DATA"])
message = json.load(sys.stdin)
assert message["email"]=="manager@example.test"
op=message["operation"]
step=op["step"]
with (data / "steps").open("a") as log:
    print(step,file=log)
if step=="verify":
    assert op["code"]=="123456"
if step=="join":
    assert op["name"]=="Dev VPS · fixture-server" and op["invitation"]=="fixture-invitation"
    (data / "requested").touch()
if step=="assistant":
    request=op["request"]
    assert request["scope"]=="reviewed-pairing" and request["recipient"]=="current-phone"
    count=(data / "steps").read_text().splitlines().count("assistant")
    if count==1:
        assert "change" not in request
    else:
        action={"kind":["connect","allow","share_history","hide_history","revoke"][count-2]}
        if count==2:
            action["index"]=0
        assert request["change"]==dict(review="abcde"[count-2]*32,action=action)
    access=["off","off","ask","history","ask","off"][count-1]
    print(json.dumps(dict(review="abcdef"[count-1]*32,access=access,connection="empty" if count==1 else "codex",
                          profiles=["Server assistant"] if count==1 else [])))
elif step=="share":
    request=op["request"]
    assert request["scope"]=="reviewed-pairing"
    assert "Test Android" not in json.dumps(request) and "my-phone" not in json.dumps(request)
    count=(data / "steps").read_text().splitlines().count("share")
    assert request["recipient"]==("this-computer" if count==4 else "current-phone")
    expected=["inbox","inbox_agents","github_agents","calendar"]
    if count==2:
        assert request["change"]==dict(review="a"*32,allow=expected)
    else:
        assert "change" not in request
    print(json.dumps(dict(project="Reports",review="abcd"[count-1]*32,automation=True,allow=expected if count in [2,3] else [])))
else:
    print(json.dumps(dict(inspect="signed_out",send_code="code_sent",verify="signed_in",join="waiting_for_approval")[step]))
""")
    ssh.chmod(0o700)
    custom = os.environ.get("TOGLE_TEST_VPS_SCRIPT")
    script = (Path(custom) if custom else Path(__file__).resolve().parents[2] / "scripts/dev-native-vps.mjs").resolve(strict=True)
    node = shutil.which("node")
    assert node and script.name == "dev-native-vps.mjs"
    env = dict(os.environ, TOGLE_NATIVE_DEV_DATA=str(data), TOGLE_GHOSTTY_VT=library, TOGLE_RELEASE_CHANNEL="dev",
               TOGLE_NATIVE_HEADLESS="1", XDG_CONFIG_HOME=str(root / "config"),
               TOGLE_NATIVE_CODEX=os.environ["TOGLE_NATIVE_TEST_GOAL_MODEL"])
    with (root / "host.log").open("w") as log:
        server = subprocess.Popen([host, str(backend), "serve"], env=env, stdout=log, stderr=log)
        try:
            until(backend.exists, "the isolated Rust host")
            profile = rpc(backend, "save_profile", provider="codex", name="Dev setup")["data"]["id"]
            assert rpc(backend, "use_geni_profile", profile=profile)["result"] == "geni_connection"
            (data / "goal-models.jsonl").touch()
            with Manager(proxy, backend) as relay:
                relay.pairs = {}
                relay.joined = data / "requested"
                threading.Thread(target=relay.serve_forever, daemon=True).start()
                env.update(TOGLE_NATIVE_PAIR_ALIAS=ALIAS, TOGLE_NATIVE_PAIR_NODE=node, TOGLE_NATIVE_PAIR_SCRIPT=str(script),
                           PATH=str(root)+os.pathsep+env["PATH"])
                app = subprocess.Popen([window, library, "workspace", str(proxy)], cwd=data,
                                       env=env, stdout=log, stderr=log)
                try:
                    until(focus_window, "the VPS setup desktop")
                    exercise(relay, data)
                finally:
                    app.terminate()
                    app.wait(timeout=10)
                    relay.shutdown()
        finally:
            server.terminate()
            server.wait(timeout=10)


if __name__ == "__main__":
    main()
