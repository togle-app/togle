"""Rehearse signed desktop installation and rollback in a private Linux workspace."""

import argparse
from contextlib import suppress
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
import tarfile
import tempfile
from threading import Thread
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
    parser.add_argument("--candidate", nargs=2, type=Path, metavar=("HOST", "CLIENT"),
                        help="Linux binaries from the next revision, built with the same fixture key")
    args = parser.parse_args()
    native = Path(__file__).resolve().parents[1]
    signer = native.parent / "scripts/release-key.mjs"
    assert os.environ.get("DISPLAY"), "Run the rehearsal on a disposable X11 display."
    host = args.host.resolve()
    if args.candidate and filecmp.cmp(host, args.candidate[0], shallow=False):
        parser.error("the candidate host must be built from a different revision")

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
            # A release looks for the person's own agents unless this says no.
            "TOGLE_NATIVE_FIND_AGENTS": "0",
            "TOGLE_NATIVE_SHARE_ALL": "0",
        }
        env.pop("WAYLAND_DISPLAY", None)
        terminal = os.environ.get("TOGLE_TEST_TERMINAL_FIXTURE")
        if not terminal:
            terminal = str(root / "terminal-fixture")
            subprocess.run([os.environ.get("RUSTC", "rustc"), "--edition=2024",
                            native / "tests/terminal-agent.rs", "-o", terminal], check=True)
        env["TOGLE_NATIVE_CODEX"] = terminal

        def run(*command, check=True, extra_env=None):
            result = subprocess.run(command, env=env | (extra_env or {}), text=True, capture_output=True)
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

        def expect(action, result, **fields):
            reply = call(action, **fields)
            assert reply["result"] == result, reply
            return reply.get("data")

        def sign(bundle, tag):
            run("node", signer, "sign", args.key, bundle)
            run("node", signer, "manifest", args.key, tag, bundle.parent, bundle)

        def pack(label, tag, update=False, wrong_architecture=False, unrunnable_host=False):
            artifacts = root / f"{label}-files"
            artifacts.mkdir()
            source_host, source_client = args.candidate if update and args.candidate else (host, args.client)
            candidate = artifacts / "togle-native-host"
            shutil.copyfile(source_host, candidate)
            if update and args.candidate is None:
                # A same-build run still needs a distinct revision to exercise activation.
                with candidate.open("ab") as stream:
                    stream.write(b"Togle signed desktop revision B\n")
            if unrunnable_host:
                # Keep the ELF header while removing the loader and program segments.
                with candidate.open("r+b") as stream:
                    stream.truncate(64)
            client = artifacts / "togle-native-terminal"
            shutil.copyfile(source_client, client)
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

        def bootstrap(bundle, tag):
            public_key = root / "release.pub"
            run("openssl", "pkey", "-in", args.key, "-pubout", "-out", public_key)
            scripts = root / "installers"
            run("node", signer, "native-linux-installer", public_key, scripts, tag)

            class ReleaseFiles(SimpleHTTPRequestHandler):
                def log_message(self, *_):
                    pass

            with ThreadingHTTPServer(("127.0.0.1", 0), partial(ReleaseFiles, directory=bundle.parent)) as server:
                origin = f"http://127.0.0.1:{server.server_port}"
                (bundle.parent / "release.json").write_text(json.dumps({
                    "tag_name": tag, "draft": False, "prerelease": True,
                    "assets": [{"browser_download_url": f"{origin}/{name}"} for name in (
                        bundle.name, bundle.name + ".sig", "togle-update.json", "togle-update.json.sig",
                    )],
                }), encoding="utf-8")
                worker = Thread(target=server.serve_forever)
                worker.start()
                try:
                    data_home = root / "desktop-data"
                    run("sh", scripts / "install-native-linux.sh",
                        extra_env={"TOGLE_INSTALL_RELEASES": f"{origin}/release.json", "TOGLE_INSTALL_DRY_RUN": "0",
                                   "XDG_DATA_HOME": str(data_home)})
                    shortcut = data_home / "applications/app.togle.native.dev.desktop"
                    entry = shortcut.read_text(encoding="utf-8").splitlines()
                    assert f'Exec="{base / "togle-native-dev"}"' in entry
                    icon = base / "togle.svg"
                    assert f"Icon={icon}" in entry and icon.read_text(encoding="utf-8").startswith("<svg ")
                finally:
                    server.shutdown()
                    worker.join()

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
        second = pack("second", next_tag, update=True)
        broken = pack("unrunnable-host", next_tag, unrunnable_host=True)
        headless = Path(run("sh", native / "pack-linux-host.sh", first_tag, root / "first-files",
                            root / "headless").stdout.strip())
        with tarfile.open(headless) as archive:
            assert set(archive.getnames()) == {"togle-native-host", "libghostty-vt.so"}

        refused = install(first, first_tag, check=False)
        assert refused.returncode and "trusted Native host" in refused.stderr, refused
        refused = install(broken, next_tag, host, check=False)
        assert refused.returncode and "could not start" in refused.stderr, refused
        assert not (base / "selected").exists() and not (base / "togle-native-dev").exists()
        bootstrap(first, first_tag)
        launcher = base / "togle-native-dev"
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
        active_agent = None
        try:
            first_window = window(launcher, "fresh install")
            original = wait_for(status, "installed host")["revision"]
            profile = expect("save_profile", "profile", provider="codex", name="Fixture account")
            first_day = time.strftime("%Y-%m-%d", time.gmtime(time.time() + 7 * 86400))
            job = expect("save_scheduled_job", "scheduled_job", schedule=dict(
                title="Check the fixture workspace", instructions="Inspect only the disposable workspace.",
                profile=profile["id"], folder=str(root), first_day=first_day, time="09:00",
                timezone="UTC", repeat="daily",
            ))
            assert job["enabled"] and job["next_at"] > time.time() and job["latest"] is None

            agent = expect("launch_profile", "started", provider="codex",
                           id=profile["id"], folder=str(root))["id"]
            active_agent = agent

            def read_chat():
                return expect("codex_chat", "chat", session=agent)

            wait_for(lambda: read_chat()["ready"], "the CLI fixture")
            prompt = "Review the fixture workspace"
            expect("codex_send", "queued", session=agent, text=prompt)
            wait_for(lambda: read_chat()["ready"] and read_chat()["messages"], "the terminal to accept the message")
            chat = read_chat()
            messages = chat["messages"]
            assert [message["text"] for message in messages] == [prompt]
            draft = expect("codex_draft", "draft", session=agent,
                           text="Leave this follow-up unsent", version=chat["draft"]["version"])
            task = expect("save_task", "task", title="Keep the native task", notes="Original note", done=False)
            task = expect("link_task_session", "task", task=task["id"], version=task["version"],
                          session=agent, linked=True)
            assert task["sessions"] == [agent]
            meeting = expect("save_meeting", "meeting", title="Fixture review", starts_at=job["next_at"])
            meeting_source = {"kind": "agent", "id": agent}
            meeting = expect("set_meeting_sources", "meeting", id=meeting["id"], version=meeting["version"],
                             sources=[meeting_source])
            assert [source["id"] for source in meeting["sources"]] == [meeting_source]
            run(host, endpoint, "stop", str(agent))
            wait_for(lambda: read_chat()["disconnected"], "the CLI fixture to archive its conversation")
            active_agent = None

            def assert_workspace():
                assert expect("tasks", "tasks") == [task]
                assert expect("local_setup", "local_setup")["profiles"] == [profile]
                assert expect("scheduled_jobs", "scheduled_jobs")["jobs"] == [job]
                assert expect("meeting", "meeting", id=meeting["id"]) == meeting
                chat = read_chat()
                assert chat["disconnected"] and not chat["pending"] and not chat["queued"]
                assert chat["messages"] == messages and chat["draft"] == draft

            assert_workspace()
            started = call("start", folder=str(root), program="/bin/sh", args=[])["data"]
            session = started["id"]
            close(first_window)

            refused = install(broken, next_tag, check=False)
            assert refused.returncode and "could not start" in refused.stderr, refused
            assert record.read_bytes() == selected and status()["revision"] == original
            assert_workspace()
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
            assert_workspace()
            task = expect("save_task", "task", id=task["id"], version=task["version"],
                          title=task["title"], notes="Preserved from the new host", done=True)
            profile = expect("save_profile", "profile", provider="codex", id=profile["id"],
                             name="Renamed fixture account")
            previous_run_time = job["next_at"]
            job = expect("save_scheduled_job", "scheduled_job", id=job["id"], version=job["version"],
                         schedule=dict(job["schedule"], time="10:00"))
            assert job["enabled"] and job["next_at"] == previous_run_time + 3600 and job["latest"] is None
            meeting = expect("save_meeting", "meeting", id=meeting["id"], version=meeting["version"],
                             title="Updated fixture review", starts_at=job["next_at"])
            assert task["sessions"] == [agent] and job["schedule"]["profile"] == profile["id"]
            assert [source["id"] for source in meeting["sources"]] == [meeting_source]
            close(upgraded)

            assert Path(run(launcher, "--rollback").stdout.strip()) == launcher
            rolled_back = window(launcher, "signed rollback")
            wait_for(lambda: ready(original), "rollback to the original signed host")
            assert_workspace()
            close(rolled_back)
            assert call("shutdown")["result"] == "ok"
        finally:
            for process in windows:
                close(process)
            if session is not None:
                with suppress(OSError):
                    run(host, endpoint, "stop", str(session), check=False)
            if active_agent is not None:
                with suppress(OSError):
                    run(host, endpoint, "stop", str(active_agent), check=False)
            with suppress(OSError):
                call("shutdown")

        print("Signed Linux desktop installed and opened without Cargo, deferred for a busy shell,"
              " activated while idle, and rolled back with task and meeting links, a saved conversation"
              " draft, and the edited schedule and profile intact.")


if __name__ == "__main__":
    main()
