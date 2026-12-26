"""Exercise the Dev VPS form with a real Rust window and the real Node
launcher. Stand-ins handle only SSH, manager approvals and model replies.
The first window gets its server from the launcher. The second one asks for
an SSH name and connects it with one button.
All values are synthetic and the X11 test runs without an external network.
"""
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import threading
import time

import pyatspi
from linux_ui import activate, ask_geni, focus_window, open_geni, rpc, runs_on, until, visible

helpers = runpy.run_path(str(Path(__file__).with_name("linux-paired-tasks.py")))
result = helpers["result"]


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


def turn(label):
    """Press a switch. The words of its row come first and have its name."""
    activate(until(lambda: visible(label), label, timeout=22)[-1])


def type_in(label, text):
    """Type into a field of the private form. Its title has the same name and
    stands above it."""
    field = until(lambda: visible(label), label)[-1]
    rect = field.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x+38), str(rect.y+rect.height//2), "click", "1",
                    "type", "--delay", "50", "--", text], check=True)


def open_setup():
    """The shortcut opens the private form without a question to the model."""
    open_geni()
    until(lambda: runs_on("Codex · ChatGPT account"), "Geni ready", timeout=24)
    ask_geni("/setup-vps", 32)


def exercise(relay, data):
    open_setup()
    until(lambda: visible("SSH destination · "+ALIAS), "review the approved SSH destination")
    assert not (data / "steps").exists()
    press("Check VPS sign-in")
    press("Email me a sign-in code")
    type_in("Code from your email", "123456")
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
    turn("Read Inbox updates")
    turn("Set up, run and pause Email, Slack and Jira checks")
    turn("Set up, run and pause GitHub checks")
    turn("Read calendar and meeting briefs")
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
    turn("Read project tasks")
    press("Discard changes and choose another device")
    press("Back to Ask Geni")
    until(lambda: not visible("Back to Ask Geni"), "the closed setup page")
    open_geni()
    assert not relay.errors
    assert (data / "steps").read_text().splitlines() == ["inspect", "send_code", "verify", "join", "share", "share"] + ["assistant"] * 6 + ["share", "share"]
    assert not (data / "workspace-requests.jsonl").exists()
    print("Desktop VPS setup asked the model nothing and sent the code through private stdin. Pairing, project permissions, assistant connection and phone history stayed separate. Cancel discarded the pending change.", flush=True)


def connect_by_name(relay, data):
    """Type the SSH name, press one button and reach the server's sign-in."""
    open_setup()
    until(lambda: visible("SSH name"), "the private form")
    assert not visible("Check VPS sign-in") and not (data / "watched").exists()
    type_in("SSH name", ALIAS)
    press("Connect " + ALIAS)
    until(lambda: visible("SSH destination · " + ALIAS), "the chosen SSH destination")
    until(lambda: visible("Installing Togle on " + ALIAS + "…"), "the first installation")
    (data / "ready").touch()
    # The server is asked for its sign-in without another press.
    until(lambda: visible("Email me a sign-in code"), "the sign-in of the connected server")
    assert (data / "watched").read_text().split() == ["--watch", ALIAS, "--progress"]
    assert (data / "steps").read_text().splitlines()[-1] == "inspect"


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
               TOGLE_NATIVE_FIND_AGENTS="0", TOGLE_NATIVE_SHARE_ALL="0",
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
                # Only the connection itself is a stand-in. The steps after it
                # still go through the real script.
                named = root / "named"
                named.mkdir()
                stand_in = named / script.name
                stand_in.write_text("""
import { spawnSync } from 'node:child_process'
import { existsSync, writeFileSync } from 'node:fs'
import path from 'node:path'
const data = process.env.TOGLE_NATIVE_DEV_DATA
const args = process.argv.slice(2)
if (args[0] === '--watch') {
  writeFileSync(path.join(data, 'watched'), args.join(' '))
  const say = state => process.stdout.write(JSON.stringify({ state }) + '\\n')
  say('connecting')
  say('installing')
  const wait = setInterval(() => {
    if (existsSync(path.join(data, 'ready'))) { clearInterval(wait); say('ready') }
  }, 100)
  process.stdin.once('end', () => { writeFileSync(path.join(data, 'closed'), ''); process.exit() }).resume()
} else process.exitCode = spawnSync(process.execPath, [process.env.REAL_VPS_SCRIPT, ...args], { stdio: 'inherit' }).status
""")
                (data / "steps").unlink()
                relay.approved = False
                named_env = dict(env, REAL_VPS_SCRIPT=str(script), TOGLE_NATIVE_PAIR_SCRIPT=str(stand_in))
                del named_env["TOGLE_NATIVE_PAIR_ALIAS"]
                app = subprocess.Popen([window, library, "workspace", str(proxy)], cwd=data,
                                       env=named_env, stdout=log, stderr=log)
                try:
                    until(focus_window, "the desktop without a server")
                    connect_by_name(relay, data)
                finally:
                    app.terminate()
                    app.wait(timeout=10)
                    until((data / "closed").exists, "the connection closes with its window")
                    relay.shutdown()
        finally:
            server.terminate()
            server.wait(timeout=10)


if __name__ == "__main__":
    main()
