"""Rehearse signed headless installation in a disposable systemd user manager."""

import argparse
import filecmp
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import socket
import struct
import subprocess
import tempfile
from threading import Thread
import time


class QuietReleaseHandler(SimpleHTTPRequestHandler):
    def log_message(self, format, *args):
        pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("previous", type=Path, help="Previous host pinned to the fixture key")
    parser.add_argument("candidate", type=Path, help="Host from a different revision with the same key")
    parser.add_argument("ghostty", type=Path, help="Ghostty shared library")
    parser.add_argument("key", type=Path, help="Disposable release signing key")
    args = parser.parse_args()
    previous, candidate, ghostty, key = (path.resolve() for path in (
        args.previous, args.candidate, args.ghostty, args.key))
    if filecmp.cmp(previous, candidate, shallow=False):
        parser.error("the previous and candidate hosts must come from different revisions")
    native = Path(__file__).resolve().parents[1]
    signer = native.parent / "scripts" / "release-key.mjs"
    name = "togle-native-dev-preview-beta"
    unit = name + "-host.service"
    endpoint = Path(os.environ["XDG_RUNTIME_DIR"]) / name / "host.sock"
    config = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config"))
    unit_file = config / "systemd" / "user" / unit
    loaded = subprocess.run(("systemctl", "--user", "show", "-p", "LoadState", "--value", unit),
                            text=True, capture_output=True)
    if (loaded.stdout.strip() != "not-found" or unit_file.exists() or unit_file.is_symlink()
            or endpoint.parent.exists() or endpoint.parent.is_symlink()):
        raise RuntimeError(f"Use a running disposable systemd user manager without {unit}. {loaded.stderr}")

    def call(action, **fields):
        with socket.socket(socket.AF_UNIX) as connection:
            connection.settimeout(5)
            connection.connect(str(endpoint))
            payload = json.dumps(dict(version=1, action=dict(action=action, **fields))).encode()
            connection.sendall(struct.pack("<I", len(payload)) + payload)
            with connection.makefile("rb") as stream:
                size = struct.unpack("<I", stream.read(4))[0]
                return json.loads(stream.read(size))

    with tempfile.TemporaryDirectory(prefix="togle-linux-headless-") as temporary:
        root = Path(temporary)
        releases = root / "releases"
        releases.mkdir()
        workspace = root / "state" / name
        env = {**os.environ, "XDG_DATA_HOME": str(root / "data"), "XDG_STATE_HOME": str(root / "state"),
               "TOGLE_INSTALL_DRY_RUN": "", "TOGLE_INSTALL_PLATFORM": "", "NO_PROXY": "127.0.0.1"}
        public = root / "fixture.pub"

        def command(*argv, check=True):
            result = subprocess.run(argv, env=env, text=True, capture_output=True, timeout=90)
            if check and result.returncode:
                raise RuntimeError(f"{argv[0]} {argv[1]} failed with exit code {result.returncode}\n"
                                   f"{result.stdout}{result.stderr}")
            return result

        command("openssl", "pkey", "-in", key, "-pubout", "-out", public)
        with ThreadingHTTPServer(("127.0.0.1", 0), partial(QuietReleaseHandler, directory=releases)) as server:
            origin = f"http://127.0.0.1:{server.server_port}"
            thread = Thread(target=server.serve_forever, daemon=True)
            thread.start()

            def release(tag, host):
                folder = releases / tag
                artifacts = folder / "artifacts"
                artifacts.mkdir(parents=True)
                shutil.copyfile(host, artifacts / "togle-native-host")
                shutil.copyfile(ghostty, artifacts / "libghostty-vt.so")
                bundle = Path(command("sh", native / "pack-linux-host.sh", tag, artifacts, folder).stdout.strip())
                command("node", signer, "sign", key, bundle)
                command("node", signer, "manifest", key, tag, folder, bundle)
                command("node", signer, "native-linux-host-installer", public, folder, tag)
                assets = [bundle.name, bundle.name + ".sig", "togle-update.json", "togle-update.json.sig"]
                metadata = {"tag_name": tag, "draft": False, "prerelease": True,
                            "assets": [{"browser_download_url": f"{origin}/{tag}/{asset}"} for asset in assets]}
                (folder / "release.json").write_text(json.dumps(metadata, indent=2), encoding="utf-8")
                return folder / "install-native-linux-host.sh", f"{origin}/{tag}/release.json"

            def install(revision, *options, check=True):
                script, url = revision
                return command("env", f"TOGLE_INSTALL_RELEASES={url}", "sh", script, *options, check=check)

            # The service runs with the real home folder. Keep the person's own
            # agents and projects out of it. The workspace has to stay empty.
            switches = unit_file.with_name(unit + ".d") / "fixture.conf"
            switches.parent.mkdir(parents=True)
            switches.write_text("[Service]\nEnvironment=TOGLE_NATIVE_FIND_AGENTS=0 TOGLE_NATIVE_SHARE_ALL=0\n")
            try:
                first = release("v0.3.0-beta.101", previous)
                next_release = release("v0.3.0-beta.102", candidate)
                install(first)
                initial = call("host_info")["data"]["revision"]
                offline_first = first[0], "http://127.0.0.1:1"
                assert initial in install(offline_first, "--status").stdout
                task = call("save_task", title="Headless release fixture", notes="Before update", done=False)
                assert task["result"] == "task", task
                task = task["data"]

                live = call("start", program="/bin/sh", args=[], folder=str(root))
                assert live["result"] == "started", live
                shell = live["data"]["id"]
                deferred = install(next_release, check=False)
                assert deferred.returncode and "Host has active sessions" in deferred.stderr, deferred
                assert call("host_info")["data"]["revision"] == initial
                assert any(row["id"] == shell and not row["ended"] for row in call("list")["data"])
                command(previous, endpoint, "stop", str(shell))
                deadline = time.monotonic() + 10
                while time.monotonic() < deadline:
                    if all(row["id"] != shell or row["ended"] for row in call("list")["data"]):
                        break
                    time.sleep(0.1)
                else:
                    raise RuntimeError("The fixture shell did not finish")

                install(next_release, "--wait")
                updated = call("host_info")["data"]
                assert updated["revision"] != initial and not updated["staged"], updated
                edited = call("save_task", id=task["id"], version=task["version"],
                              title=task["title"], notes="After signed upgrade", done=False)
                assert edited["result"] == "task", edited
                offline_next = next_release[0], "http://127.0.0.1:1"
                install(offline_next, "--rollback")
                restored = call("host_info")["data"]
                assert restored["revision"] == initial and not restored["staged"], restored
                assert call("tasks")["data"] == [edited["data"]]
                assert initial in install(offline_next, "--status").stdout
                print("Signed headless service installed, deferred for a live shell, upgraded while idle, "
                      "and rolled back with the edited task intact.")
            finally:
                server.shutdown()
                thread.join(timeout=5)
                switches.unlink()
                switches.parent.rmdir()
                if (not unit_file.is_symlink() and unit_file.is_file()
                        and f'Environment="TOGLE_NATIVE_DEV_DATA={workspace}"'
                        in unit_file.read_text(encoding="utf-8").splitlines()):
                    command("systemctl", "--user", "stop", unit)
                    unit_file.unlink()
                    command("systemctl", "--user", "daemon-reload")


if __name__ == "__main__":
    main()
