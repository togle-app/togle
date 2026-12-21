"""Rehearse signed desktop installation and rollback in a private Linux workspace."""

import argparse
from contextlib import suppress
import json
import os
from pathlib import Path
import shutil
import socket
import struct
import subprocess
import tarfile
import tempfile
import time


def wait_for(probe, label):
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        try:
            result = probe()
            if result:
                return result
        except OSError:
            pass
        time.sleep(0.1)
    raise RuntimeError(f"Timed out waiting for {label}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", type=Path, help="Native host built with the fixture public key")
    parser.add_argument("client", type=Path, help="Linux Native desktop executable")
    parser.add_argument("ghostty", type=Path, help="Ghostty shared library")
    parser.add_argument("key", type=Path, help="Disposable release key paired with the fixture host")
    args = parser.parse_args()
    native = Path(__file__).resolve().parents[1]
    signer = native.parent / "scripts/release-key.mjs"
    assert os.environ.get("DISPLAY"), "Run the rehearsal on a disposable X11 display."
    host = args.host.resolve()

    with tempfile.TemporaryDirectory(prefix="togle-linux-desktop-") as directory:
        root = Path(directory)
        runtime = root / "runtime"
        runtime.mkdir(mode=0o700)
        endpoint = root / "ipc/host.sock"
        base = root / "install"
        env = {
            **os.environ,
            "XDG_RUNTIME_DIR": str(runtime),
            "TOGLE_NATIVE_DESKTOP_INSTALL": str(base),
            "TOGLE_NATIVE_DEV_SOCKET": str(endpoint),
            "TOGLE_NATIVE_DEV_DATA": str(root / "workspace"),
        }
        env.pop("WAYLAND_DISPLAY", None)

        def run(*command, check=True):
            result = subprocess.run(command, env=env, text=True, capture_output=True)
            if check and result.returncode:
                raise RuntimeError(f"{command[0]} failed: {result.stderr.strip() or result.stdout.strip()}")
            return result

        def call(action, **fields):
            with socket.socket(socket.AF_UNIX) as connection:
                connection.settimeout(4)
                connection.connect(str(endpoint))
                request = json.dumps({"version": 1, "action": {"action": action, **fields}}).encode()
                connection.sendall(struct.pack("<I", len(request)) + request)
                with connection.makefile("rb") as stream:
                    length = struct.unpack("<I", stream.read(4))[0]
                    return json.loads(stream.read(length))

        def sign(bundle, tag):
            run("node", signer, "sign", args.key, bundle)
            run("node", signer, "manifest", args.key, tag, bundle.parent, bundle)

        def pack(label, tag, changed=False, wrong_architecture=False):
            artifacts = root / f"{label}-files"
            artifacts.mkdir()
            candidate = artifacts / "togle-native-host"
            shutil.copyfile(host, candidate)
            if changed:
                # The fixture needs a different host revision with the same workspace format.
                with candidate.open("ab") as stream:
                    stream.write(b"Togle signed desktop revision B\n")
            client = artifacts / "togle-native-terminal"
            shutil.copyfile(args.client, client)
            if wrong_architecture:
                with client.open("r+b") as stream:
                    stream.seek(18)
                    machine = struct.unpack("<H", stream.read(2))[0]
                    stream.seek(18)
                    stream.write(struct.pack("<H", 183 if machine == 62 else 62))
            shutil.copyfile(args.ghostty, artifacts / "libghostty-vt.so")
            bundle = Path(run("sh", native / "pack-linux-host.sh", "--desktop", tag,
                              artifacts, root / label).stdout.strip())
            sign(bundle, tag)
            return bundle

        def install(bundle, tag, *extra, check=True):
            manifest = bundle.parent / "togle-update.json"
            return run("sh", native / "install-linux-desktop.sh", "--signed", tag,
                       manifest, manifest.with_suffix(".json.sig"), bundle, *extra, check=check)

        def status():
            result = call("host_info")["data"]
            return result if not result["staged"] else None

        def ready(revision):
            current = status()
            return current if current and current["revision"] == revision else None

        def window(launcher, label):
            log = root / f"{label}.log"
            with log.open("wb") as output:
                process = subprocess.Popen([launcher], env=env, cwd=root, stdout=output,
                                           stderr=subprocess.STDOUT)
            windows.append(process)

            def visible():
                assert process.poll() is None, log.read_text(errors="replace")
                return run("xdotool", "search", "--all", "--onlyvisible", "--pid", str(process.pid),
                           "--name", "^Togle Native Dev$", check=False).returncode == 0

            wait_for(visible, label)
            return process

        def close(process):
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=8)

        first_tag = "v0.1.0-beta.98"
        next_tag = "v0.1.0-beta.99"
        first = pack("first", first_tag)
        second = pack("second", next_tag, changed=True)
        headless = Path(run("sh", native / "pack-linux-host.sh", first_tag, root / "first-files",
                            root / "headless").stdout.strip())
        with tarfile.open(headless) as archive:
            assert set(archive.getnames()) == {"togle-native-host", "libghostty-vt.so"}

        refused = install(first, first_tag, check=False)
        assert refused.returncode and "trusted Native host" in refused.stderr, refused
        launcher = Path(install(first, first_tag, host).stdout.strip())
        assert launcher == base / "togle-native-dev" and os.access(launcher, os.X_OK)
        record = base / "selected"
        selected = record.read_bytes()

        altered = root / "altered" / second.name
        altered.parent.mkdir()
        for name in (second.name, "togle-update.json", "togle-update.json.sig"):
            shutil.copyfile(second.parent / name, altered.parent / name)
        with altered.open("ab") as stream:
            stream.write(b"Unsigned trailing bytes")
        rejected = install(altered, next_tag, check=False)
        assert rejected.returncode and "Signature verification failed" in rejected.stderr, rejected
        assert record.read_bytes() == selected

        extra = root / "extra" / second.name
        extra.parent.mkdir()
        with tarfile.open(second) as source, tarfile.open(extra, "w:gz") as target:
            for entry in source:
                target.addfile(entry, source.extractfile(entry))
            target.add(native / "pack-linux-host.sh", arcname="unexpected")
        sign(extra, next_tag)
        rejected = install(extra, next_tag, check=False)
        assert rejected.returncode and "must contain only" in rejected.stderr, rejected
        assert record.read_bytes() == selected
        wrong_arch = pack("wrong-architecture", next_tag, wrong_architecture=True)
        rejected = install(wrong_arch, next_tag, check=False)
        assert rejected.returncode and "Incompatible ELF architecture" in rejected.stderr, rejected
        assert record.read_bytes() == selected

        windows = []
        session = None
        try:
            first_window = window(launcher, "fresh install")
            original = wait_for(status, "installed host")["revision"]
            task = call("save_task", title="Keep the native task", notes="Original note", done=False)["data"]
            started = call("start", folder=str(root), program="/bin/sh", args=[])["data"]
            session = started["id"]
            close(first_window)

            assert Path(install(second, next_tag).stdout.strip()) == launcher
            upgraded = window(launcher, "busy signed upgrade")
            update_record = Path(str(endpoint) + ".update.json")
            waiting = wait_for(
                lambda: (state := json.loads(update_record.read_text()))["pending"]
                and "active sessions" in state["reason"] and state["pending"],
                "staged busy update",
            )
            assert waiting != original and status()["revision"] == original
            retained = next(row for row in call("list")["data"] if row["id"] == session)
            assert retained["pid"] == started["pid"] and not retained.get("ended")
            run(host, endpoint, "input", str(session), "touch shell-survived")
            wait_for((root / "shell-survived").is_file, "input in the retained shell")
            run(host, endpoint, "stop", str(session))
            session = None
            wait_for(lambda: ready(waiting), "idle activation of the signed candidate")
            changed = call("save_task", id=task["id"], version=task["version"],
                           title=task["title"], notes="Preserved from the new host", done=True)["data"]
            close(upgraded)

            assert Path(run(launcher, "--rollback").stdout.strip()) == launcher
            rolled_back = window(launcher, "signed rollback")
            wait_for(lambda: ready(original), "rollback to the original signed host")
            assert call("tasks")["data"] == [changed]
            close(rolled_back)
            assert call("shutdown")["result"] == "ok"
        finally:
            for process in windows:
                close(process)
            if session is not None:
                with suppress(OSError):
                    run(host, endpoint, "stop", str(session), check=False)
            with suppress(OSError):
                call("shutdown")

        print("Signed Linux desktop installed and opened without Cargo, deferred for a busy shell,"
              " activated while idle, and rolled back without losing the edited task.")


if __name__ == "__main__":
    main()
