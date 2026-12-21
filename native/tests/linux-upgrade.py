"""Rehearse Native Dev upgrades in a disposable systemd user service."""

import argparse
import json
import os
from pathlib import Path
import shlex
import shutil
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

            shell = call("start", program="/bin/sh", args=[], folder=str(alternate))
            assert shell["result"] == "started", shell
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
            print("Idle activation, rollback and recovery from a failed candidate preserved the fixture workspace.")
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


if __name__ == "__main__":
    main()
