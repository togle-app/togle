"""Rehearse Native Dev upgrades in a disposable systemd user service."""

import argparse
import json
import os
from pathlib import Path
import shlex
import shutil
import signal
import socket
import struct
import subprocess
import tempfile
import time
import uuid


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("artifacts", type=Path, help="Directory with the host and libghostty-vt.so")
    parser.add_argument("--deployer", type=Path, default=Path(__file__).resolve().parents[1] / "deploy-linux.sh")
    parser.add_argument("--fixture-signing-key", type=Path,
                        help="Temporary test key whose public half is pinned by the fixture host")
    args = parser.parse_args()
    instance = f"fixture-{uuid.uuid4().hex[:10]}"
    name = f"togle-native-dev-{instance}"
    env = {**os.environ, "TOGLE_NATIVE_DEPLOY_INSTANCE": instance}
    endpoint = Path(os.environ["XDG_RUNTIME_DIR"]) / name / "host.sock"
    unit = f"{name}-host.service"
    config = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config"))
    unit_path = config / "systemd" / "user" / unit
    data_path = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share")) / name
    state_path = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state")) / name
    for path in (unit_path, data_path, state_path):
        if path.exists() or path.is_symlink():
            raise RuntimeError(f"The fixture path {path} already exists")
    # The service runs with the real home folder. Keep the person's own agents
    # and projects out of it.
    state_path.mkdir(mode=0o700, parents=True)
    (state_path / "reach.env").write_text("TOGLE_NATIVE_FIND_AGENTS=0\nTOGLE_NATIVE_SHARE_ALL=0\n")

    def command(*argv, **kwargs):
        return subprocess.run(argv, env=env, text=True, **kwargs)

    def call(action, **fields):
        with socket.socket(socket.AF_UNIX) as conn:
            conn.settimeout(4)
            conn.connect(str(endpoint))
            data = json.dumps(dict(version=1, action=dict(action=action, **fields))).encode()
            conn.sendall(struct.pack("<I", len(data)) + data)
            with conn.makefile("rb") as stream:
                size = struct.unpack("<I", stream.read(4))[0]
                return json.loads(stream.read(size))

    def sha(path):
        return command("sha256sum", path, check=True, capture_output=True).stdout.split()[0]

    def deploy_args(directory, *flags):
        return ("sh", args.deployer, *flags, "--activate", directory,
                sha(directory / "togle-native-host"), sha(directory / "libghostty-vt.so"))

    def status():
        return command("sh", args.deployer, "--status", check=True, capture_output=True).stdout

    with tempfile.TemporaryDirectory(prefix="togle-native-upgrade-") as work:
        root = Path(work)
        initial_files, alternate, unhealthy = (root / title for title in ("original", "alternate", "unhealthy"))
        for directory in (initial_files, alternate, unhealthy):
            directory.mkdir(mode=0o700)
            shutil.copyfile(args.artifacts / "libghostty-vt.so", directory / "libghostty-vt.so")
        host = shutil.copy(args.artifacts / "togle-native-host", initial_files)
        host = Path(host)
        host.chmod(0o700)
        other_host = alternate / host.name
        shutil.copy(host, other_host)
        # Linux ignores trailing ELF bytes. Give the compatible fixture a distinct revision.
        with other_host.open("ab") as binary:
            binary.write(b"Togle Native Dev upgrade fixture\n")
        broken_host = unhealthy / host.name
        broken_host.write_text('#!/bin/sh\n[ "$2" != serve ] || exit 1\nexec ' + shlex.quote(str(host)) + ' "$@"\n')
        broken_host.chmod(0o700)

        # Pause after real OS operations to simulate losing the deployment process.
        # The fixture's systemd services are outside the deployment process group.
        wrapper_dir = root / "checkpoints"
        wrapper_dir.mkdir()
        wrapper = wrapper_dir / "checkpoint"
        wrapper.write_text("""#!/usr/bin/env python3
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
tool = Path(sys.argv[0]).name
args = sys.argv[1:]
status = subprocess.call([json.loads(os.environ["FIXTURE_TOOLS"])[tool], *args])
if status == 0 and [tool, *args] == json.loads(os.environ["FIXTURE_CHECKPOINT"]):
    Path(os.environ["FIXTURE_READY"]).touch()
    signal.pause()
sys.exit(status)
""")
        wrapper.chmod(0o700)
        tools = {tool: shutil.which(tool) for tool in ("mv", "systemctl", "rm")}
        assert all(tools.values()), tools
        for tool in tools:
            (wrapper_dir / tool).symlink_to(wrapper)
        gate = data_path / "validating"
        activation = data_path / "activation"

        def wait_for(probe):
            for _ in range(100):
                try:
                    checked = probe()
                    if checked:
                        return checked
                except OSError:
                    pass
                time.sleep(0.1)
            raise AssertionError("The deployment checkpoint did not become ready")

        def interrupt_at(checkpoint, assert_checkpoint):
            ready = wrapper_dir / "ready"
            ready.unlink(missing_ok=True)
            checkpoint_env = dict(env,
                PATH=os.pathsep.join((str(wrapper_dir), env["PATH"])),
                FIXTURE_TOOLS=json.dumps(tools), FIXTURE_CHECKPOINT=json.dumps(checkpoint),
                FIXTURE_READY=str(ready))
            with subprocess.Popen(deploy_args(alternate), env=checkpoint_env,
                    stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                    start_new_session=True) as deployment:
                try:
                    def reached():
                        if deployment.poll() is not None:
                            raise AssertionError(deployment.communicate())
                        return ready.exists()
                    wait_for(reached)
                    assert_checkpoint()
                finally:
                    if deployment.poll() is None:
                        os.killpg(deployment.pid, signal.SIGKILL)
                    deployment.communicate(timeout=10)

        def recover():
            command("sh", args.deployer, "--recover", check=True, capture_output=True)
            assert not activation.exists() and not gate.exists()

        waiter = None
        try:
            command(*deploy_args(initial_files), check=True, capture_output=True)
            initial = call("host_info")["data"]["revision"]
            task = call("save_task", title="Keep across rollback", notes="Synthetic task", done=False)
            profile = call("save_profile", provider="codex", name="Synthetic profile")
            schedule = call("save_scheduled_job", schedule=dict(
                title="Synthetic weekday check", instructions="Read only the fixture.",
                profile=profile["data"]["id"], folder=str(alternate), first_day="2099-01-01",
                time="09:00", timezone="UTC", repeat="weekdays", service="email"))
            assert not schedule["data"]["enabled"]

            def assert_workspace():
                assert call("tasks")["data"] == [task["data"]]
                assert call("scheduled_jobs")["data"]["jobs"] == [schedule["data"]]
                assert call("local_setup")["data"]["profiles"] == [profile["data"]]

            if args.fixture_signing_key:
                verify_signed_switch(root, alternate, args.deployer, args.fixture_signing_key,
                                     command, call, data_path, initial)
                assert_workspace()

            shell = call("start", program="/bin/sh", args=[], folder=str(alternate))
            assert shell["result"] == "started", shell

            def before_switch():
                assert activation.is_dir() and not gate.exists()
                assert call("host_info")["data"]["revision"] == initial

            interrupt_at(["mv", "-T", "--", str(data_path / "activation.new"), str(activation)], before_switch)
            assert "awaiting --recover" in status() and initial in status()
            recover()
            assert any(row["id"] == shell["data"]["id"] and not row["ended"]
                for row in call("list")["data"])
            assert_workspace()

            deferred = command(*deploy_args(alternate), capture_output=True)
            assert deferred.returncode != 0 and "Host has active sessions" in deferred.stderr, deferred
            waiting = status()
            assert initial in waiting and "Host has active sessions" in waiting, waiting

            waiter = subprocess.Popen(
                deploy_args(alternate, "--wait"), env=env, stdout=subprocess.PIPE,
                stderr=subprocess.PIPE, text=True)
            time.sleep(4)
            assert waiter.poll() is None
            assert call("host_info")["data"]["revision"] == initial
            command(host, endpoint, "stop", str(shell["data"]["id"]), check=True)
            out, err = waiter.communicate(timeout=30)
            assert waiter.returncode == 0, (out, err)
            active = call("host_info")["data"]["revision"]
            assert active != initial
            assert active in status() and "Staged Native Dev" not in status()
            assert_workspace()

            command("sh", args.deployer, "--rollback", check=True, capture_output=True)
            assert call("host_info")["data"]["revision"] == initial
            assert_workspace()

            def gated_candidate():
                candidate = wait_for(lambda: call("host_info")["data"])
                assert candidate["revision"] == active and candidate["staged"]
                assert "changes paused" in status()
                refused = call("save_task", title="Must wait", notes="", done=False)
                assert refused["result"] == "error", refused

            interrupt_at(["systemctl", "--user", "start", unit], gated_candidate)
            recover()
            assert call("host_info")["data"]["revision"] == initial
            assert_workspace()

            def committed_candidate():
                nonlocal task
                candidate = call("host_info")["data"]
                assert candidate["revision"] == active and not candidate["staged"]
                task = call("save_task", id=task["data"]["id"], version=task["data"]["version"],
                    title=task["data"]["title"], notes="Edited after activation", done=False)
                assert task["result"] == "task", task

            interrupt_at(["rm", "-f", "--", str(gate)], committed_candidate)
            recover()
            assert call("host_info")["data"]["revision"] == active
            assert_workspace()
            command("sh", args.deployer, "--rollback", check=True, capture_output=True)
            assert call("host_info")["data"]["revision"] == initial
            assert_workspace()

            failed = command(*deploy_args(unhealthy), capture_output=True)
            assert failed.returncode != 0 and "Restored the previous" in failed.stderr, failed
            for _ in range(40):
                try:
                    restored = call("host_info")["data"]["revision"]
                    break
                except OSError:
                    time.sleep(0.1)
            else:
                raise AssertionError("The restored host did not answer")
            assert restored == initial
            assert "Review the Native Dev service logs." in status()
            assert_workspace()
            print("Idle activation, interrupted activation, rollback and failed-candidate recovery preserved the fixture workspace.")
        finally:
            if waiter is not None and waiter.poll() is None:
                waiter.terminate()
                waiter.communicate(timeout=10)
            if command("systemctl", "--user", "stop", unit, capture_output=True).returncode == 0:
                unit_path.unlink(missing_ok=True)
                command("systemctl", "--user", "daemon-reload", capture_output=True)
                for path in (data_path, state_path):
                    if path.exists() and not path.is_symlink():
                        shutil.rmtree(path)


def verify_signed_switch(root, alternate, deployer, key, command, call, data_path, initial):
    native = Path(__file__).resolve().parents[1]
    signer = native.parent / "scripts" / "release-key.mjs"
    tag = "v0.1.0-beta.99"
    output = root / "signed"
    bundle = Path(command("sh", native / "pack-linux-host.sh", tag, alternate, output,
                          check=True, capture_output=True).stdout.strip())
    manifest = output / "togle-update.json"
    signature = output / "togle-update.json.sig"

    def sign(asset):
        command("node", signer, "sign", key, asset, check=True, capture_output=True)
        command("node", signer, "manifest", key, tag, output, asset, check=True, capture_output=True)

    def deploy(asset, expected_tag=tag):
        return command("sh", deployer, "--signed", expected_tag, manifest, signature, asset,
                       capture_output=True)

    def reject(asset, reason, expected_tag=tag):
        rejected = deploy(asset, expected_tag)
        assert rejected.returncode != 0 and reason in rejected.stderr, rejected
        assert {entry.name for entry in (data_path / "versions").iterdir()} == {initial}
        assert call("host_info")["data"]["revision"] == initial
        assert not (data_path / "activation").exists() and not (data_path / "validating").exists()

    sign(bundle)
    tampered = root / "tampered" / bundle.name
    tampered.parent.mkdir()
    shutil.copyfile(bundle, tampered)
    with tampered.open("ab") as binary:
        binary.write(b"Fixture altered after signing\n")
    reject(tampered, "Signature verification failed")

    wrong_tag = "v0.1.0-beta.98"
    renamed = output / bundle.name.replace(tag[1:], wrong_tag[1:])
    shutil.copyfile(bundle, renamed)
    reject(renamed, "Signature verification failed", wrong_tag)

    extra = root / "extra"
    extra.mkdir()
    malformed = extra / bundle.name
    for name in ("togle-native-host", "libghostty-vt.so"):
        shutil.copyfile(alternate / name, extra / name)
    (extra / "unexpected").write_text("A signed bundle may contain only the two host components")
    command("tar", "-czf", malformed, "-C", extra, "togle-native-host", "libghostty-vt.so",
            "unexpected", check=True, capture_output=True)
    sign(malformed)
    reject(malformed, "must contain only the Native host and Ghostty library")

    sign(bundle)
    shell = call("start", program="/bin/sh", args=[], folder=str(alternate))
    assert shell["result"] == "started", shell
    deferred = deploy(bundle)
    assert deferred.returncode != 0 and "Host has active sessions" in deferred.stderr, deferred
    assert call("host_info")["data"]["revision"] == initial
    assert not (data_path / "activation").exists() and not (data_path / "validating").exists()
    installed = data_path / "versions" / initial / "togle-native-host"
    endpoint = Path(os.environ["XDG_RUNTIME_DIR"]) / data_path.name / "host.sock"
    command(installed, endpoint, "stop", str(shell["data"]["id"]), check=True)
    activated = deploy(bundle)
    assert activated.returncode == 0, activated
    host_data = call("host_info")["data"]
    assert host_data["revision"] != initial and not host_data["staged"]
    command("sh", deployer, "--rollback", check=True, capture_output=True)
    assert call("host_info")["data"]["revision"] == initial
    print("The signed Native bundle activated and rolled back. Altered, mistagged and extra-file bundles were rejected.")


if __name__ == "__main__":
    main()
