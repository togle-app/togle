# Native terminal checks

## Rendering and input

Run from `native`. Set `TOGLE_GHOSTTY_VT` to the full path of the platform's
libghostty-vt 1.1.0 library for the replay tests.

```sh
cargo test --locked -p togle-native-terminal --features window --lib --bin togle-native-terminal
cargo test --locked -p togle-native-terminal --features window --test replay -- --ignored
cargo test --locked -p togle-native-host --features reach-setup,agent-install,geni-api --lib --test session
cargo test --locked -p togle-session -p togle-native-ghostty -p togle-native-reach --lib
```

With a wgpu adapter, run `cargo test --locked -p togle-native-terminal --features window --test cursor_gpu -- --ignored --nocapture`.
The test reads rendered pixels at 100%, 125%, 150% and 200% display scale
and checks that only the current cell changes over two full blink cycles for
each cursor shape.

To compare row reuse against rebuilding the same rows, run the benchmark on
an idle machine. It warms both font caches and alternates the execution order.

```sh
cargo test --locked --release -p togle-native-terminal --features terminal-accessibility,egui/default_fonts --lib -- --ignored --exact canvas::paint::tests::benchmark_terminal_frames --nocapture
```

Compare the median and 90th percentile for a blinking cursor, a one-line
edit and a scroll at each grid size. The two timings in microseconds cover
painting alone and painting with tessellation. GPU presentation, network
latency and the host's terminal emulator are outside this measurement.

## Live connections

Use the [Native Dev pairing setup](../README.md) with the loopback account
service and relay. Run `node native/tests/reach-live.mjs` from the repository
root in a fresh shell for each scenario. Set `TOGLE_NATIVE_TEST_HOST` to the
candidate host executable if it is outside the default debug directory.

For Android, install the disposable `app.togle.native.dev.fixture` APK and set
`TOGLE_NATIVE_TEST_ANDROID` to adb, `TOGLE_NATIVE_TEST_ANDROID_SERIAL` to the
emulator serial and `TOGLE_NATIVE_TEST_ANDROID_USER` to the current Android
user. The test resets the fixture's data and sends touch and keyboard events.
Keep the emulator available exclusively for the test.

| Scenario | Additional environment variables | What to verify |
| --- | --- | --- |
| Two hosts on one computer | `TOGLE_NATIVE_TEST_OWNER=1`, `TOGLE_NATIVE_TEST_LOCAL_TERMINAL=1` | Measure local IPC and confirmed PTY output through a loopback relay. This isolates application delays from the network. |
| Windows host and LDPlayer | `TOGLE_NATIVE_TEST_TERMINAL_RESUME=1`, `TOGLE_NATIVE_TEST_TERMINAL_BLINK=1`, `TOGLE_NATIVE_TEST_TERMINAL_TOUCH=1` | Two cursor cycles with stable surrounding pixels, swipe into history, long press, jump to latest, unchanged shell PIDs after backgrounding and no old screen after revocation. |
| Desktop and Linux server, optionally with LDPlayer | `TOGLE_NATIVE_TEST_OWNER=1`, `TOGLE_NATIVE_TEST_VPS_AGENT` set to a Dev server SSH alias, `TOGLE_NATIVE_TEST_VPS_TERMINAL=1` | Ordered keys, Unicode, paste, pointer reports, input during a history read and continuation of the same thread. |

### LDPlayer keyboard

The resume test types directly into the restored split and then the primary
terminal without tapping either pane. It also types with the shortcut row open.
Android's `input text` command bypasses LDPlayer's Windows keyboard handling.
To check that path, open a disposable terminal that only echoes input. Type
from Windows before touching the screen, then tap the terminal and repeat with
the shortcut row visible. Verify that letters, a space, Backspace and Enter
arrive once in order. LDPlayer can report a visible IME with no keys on screen
and divert the PC keystrokes before they reach Android.

### Remote host

For a candidate Linux build, set `TOGLE_NATIVE_TEST_VPS_BUILD` to a private
directory named `/tmp/togle-terminal-check-<suffix>` on that server. Use 8–40
alphanumeric characters for the suffix. Provide `togle-native-host` and
`libghostty-vt.so` inside it. This also enables the scripted status checks on
the phone. The phone and desktop must show Working, Waiting for you, Working
and Ready for review in that order. The CLI is a fixture. The PTY and remote
connection are real.

Both paired desktop tests send 32 inputs without waiting for remote output.
The server test includes a combining accent split from its letter, wide text,
arrows and Backspace. The loopback test uses printable characters because
the host operating system can interpret terminal control sequences.
Report local IPC acceptance and remote output confirmation separately.
Neither timing measures the delay between a key press and a pixel changing.
