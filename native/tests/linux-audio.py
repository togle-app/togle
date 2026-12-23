"""Exercise Native Dev voice against private virtual audio devices on Linux."""

import argparse
import array
import contextlib
import json
import math
import os
from pathlib import Path
import socket
import struct
import subprocess
import tempfile
import time


RATE = 48_000


def until(check, label, seconds=10):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(0.05)
    raise AssertionError(f"Timed out waiting for {label}")


@contextlib.contextmanager
def running(args, **options):
    child = subprocess.Popen(args, **options)
    try:
        yield child
    finally:
        if child.poll() is None:
            child.terminate()
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()


class Client:
    def __init__(self, endpoint):
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.settimeout(5)
        self.socket.connect(str(endpoint))
        self.reader = self.socket.makefile("rb")

    def call(self, action, **fields):
        request = json.dumps({"version": 1, "action": {"action": action, **fields}}).encode()
        self.socket.sendall(struct.pack("<I", len(request)) + request)
        size = struct.unpack("<I", self.reader.read(4))[0]
        return json.loads(self.reader.read(size))

    def close(self):
        self.reader.close()
        self.socket.close()


def connected(endpoint):
    def connect():
        try:
            return Client(endpoint)
        except OSError:
            return None

    return until(connect, "the Native Dev fixture host")


def level(samples, frequency):
    angle = math.tau * frequency / RATE
    sine = sum(sample * math.sin(angle * index) for index, sample in enumerate(samples))
    cosine = sum(sample * math.cos(angle * index) for index, sample in enumerate(samples))
    return math.hypot(sine, cosine)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", type=lambda path: Path(path).resolve())
    args = parser.parse_args()

    with tempfile.TemporaryDirectory(prefix="togle-audio-") as work:
        root = Path(work)
        bus = root / "bus.sock"
        pulse_socket = root / "pulse.sock"
        endpoint = root / "ipc" / "host.sock"
        config = root / "asound.conf"
        config.write_text(
            '</usr/share/alsa/alsa.conf>\n'
            'pcm.!default {\n type pulse\n source fixture_input.monitor\n sink fixture_output\n}\n'
        )
        env = {**os.environ, "HOME": work, "XDG_RUNTIME_DIR": work,
               "XDG_DATA_HOME": str(root / "share"), "XDG_CONFIG_HOME": str(root / "config"),
               "ALSA_CONFIG_PATH": str(config), "PULSE_SERVER": f"unix:{pulse_socket}",
               "DBUS_SESSION_BUS_ADDRESS": f"unix:path={bus}",
               "TOGLE_NATIVE_DEV_DATA": str(root / "workspace"),
               "TOGLE_NATIVE_FIND_AGENTS": "0", "TOGLE_NATIVE_SHARE_ALL": "0"}
        for key in ("TOGLE_NATIVE_UPDATE_GATE", "TOGLE_NATIVE_SHARED_FOLDER", "TOGLE_NATIVE_HEADLESS"):
            env.pop(key, None)

        def pactl(*args):
            return subprocess.run(["pactl", *args], env=env, text=True, capture_output=True)

        def tone(frequency):
            samples = array.array("h", (round(12_000 * math.sin(math.tau * frequency * i / RATE))
                                        for i in range(RATE * 13 // 10)))
            subprocess.run(
                ["pacat", "--playback", "--device=fixture_input", "--raw", "--format=s16le",
                 f"--rate={RATE}", "--channels=1", "--latency-msec=30"],
                env=env, input=samples.tobytes(), check=True, timeout=6)

        def source_is_open():
            result = pactl("list", "short", "source-outputs")
            assert result.returncode == 0, result.stderr
            return bool(result.stdout.strip())

        def audio(client, action, meeting, **fields):
            reply = client.call(action, id=meeting, **fields)
            assert reply["result"] == "meeting_audio", reply
            assert not reply["data"]["notice"], reply
            return reply["data"]

        host_command = [str(args.host), str(endpoint), "serve"]
        with (root / "pulse.log").open("wb") as pulse_log, contextlib.ExitStack() as processes:
            processes.enter_context(running(
                ["dbus-daemon", "--session", "--nofork", f"--address=unix:path={bus}"], env=env))
            until(bus.exists, "the private session bus")
            processes.enter_context(running(
                ["pulseaudio", "-n", "--daemonize=no", "--exit-idle-time=-1",
                 "-L", f"module-native-protocol-unix socket={pulse_socket}",
                 "-L", f"module-null-sink sink_name=fixture_input rate={RATE} channels=1",
                 "-L", f"module-null-sink sink_name=fixture_output rate={RATE} channels=1"],
                env=env, stdout=pulse_log, stderr=pulse_log))
            until(lambda: pactl("info").returncode == 0, "the private audio server")
            for command, name in (("set-default-source", "fixture_input.monitor"),
                                  ("set-default-sink", "fixture_output")):
                result = pactl(command, name)
                assert result.returncode == 0, result.stderr
            keyring = processes.enter_context(running(
                ["gnome-keyring-daemon", "--foreground", "--components=secrets", "--unlock"],
                stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, env=env))
            keyring.stdin.write(b"Disposable Togle audio fixture\n")
            keyring.stdin.close()
            until(lambda: "boolean true" in subprocess.run(
                ["dbus-send", "--session", "--print-reply", "--dest=org.freedesktop.DBus",
                 "/org/freedesktop/DBus", "org.freedesktop.DBus.NameHasOwner", "string:org.freedesktop.secrets"],
                env=env, text=True, capture_output=True).stdout, "the disposable credential store")

            with running(host_command, env=env) as host:
                owner = connected(endpoint)
                observer = connected(endpoint)
                meeting = owner.call("save_meeting", title="Synthetic audio check")["data"]["id"]
                assert audio(owner, "start_meeting_capture", meeting)["capturing"]
                until(source_is_open, "the capture stream")
                tone(313)
                assert observer.call("pause_meeting_capture", id=meeting, paused=True)["result"] == "error"
                assert audio(owner, "pause_meeting_capture", meeting, paused=True)["paused"]
                until(lambda: not source_is_open(), "release of the microphone on pause", seconds=4)
                tone(719)
                assert not source_is_open()
                assert not audio(owner, "pause_meeting_capture", meeting, paused=False)["paused"]
                until(source_is_open, "the resumed capture stream")
                tone(467)
                owner.close()
                until(lambda: not source_is_open(), "release of the microphone on window close")
                saved = until(lambda: audio(observer, "meeting_audio", meeting)["clips"], "the saved recording")
                assert saved[0]["seconds"] >= 2, saved
                assert observer.call("shutdown")["result"] == "ok"
                observer.close()
                assert host.wait(timeout=8) == 0

            with running(host_command, env=env) as host:
                client = connected(endpoint)
                recovered = audio(client, "meeting_audio", meeting)
                assert not recovered["capturing"] and recovered["clips"] == saved, recovered
                other = client.call("save_meeting", title="Separate meeting")["data"]["id"]
                assert client.call("play_meeting_clip", id=other, clip=saved[0]["id"])["result"] == "error"
                sound = root / "playback.raw"
                with sound.open("wb") as output, running(
                    ["parec", "--raw", "--device=fixture_output.monitor", "--format=s16le",
                     f"--rate={RATE}", "--channels=1", "--latency-msec=30"],
                    env=env, stdout=output) as monitor:
                    until(lambda: sound.stat().st_size >= 2000, "the playback monitor")
                    audio(client, "play_meeting_clip", meeting, clip=saved[0]["id"])
                    until(lambda: audio(client, "meeting_audio", meeting)["playing"] is None,
                          "playback to finish")
                    time.sleep(0.15)
                    assert monitor.poll() is None
                recovered_samples = array.array("h", sound.read_bytes())
                before, paused, resumed = (level(recovered_samples, frequency) for frequency in (313, 719, 467))
                assert min(before, resumed) > 20_000_000, (before, resumed)
                assert paused < min(before, resumed) / 10, (paused, before, resumed)
                assert client.call("shutdown")["result"] == "ok"
                client.close()
                assert host.wait(timeout=8) == 0
            print("Virtual audio verified recording, microphone release on pause and disconnect, recovery, and playback.")


if __name__ == "__main__":
    main()
