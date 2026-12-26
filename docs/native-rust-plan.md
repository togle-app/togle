# Design decisions of the Rust version

This page records the decisions behind the Rust apps and the tests that hold them. [How Togle is built](product-architecture.md) describes the parts. [State of the Rust version](native-migration-status.md) says what works, what nobody has tried yet and what became of the earlier apps.

## What is written in Rust

The host, the window, the phone app, the data model and the drawing code are Rust. The apps run without a WebView and without a bundled Node runtime.

Two kinds of parts are not Rust. [Ghostty](https://lib.ghostty.org/vt/index.html) interprets the output of terminals. It is written in Zig, and Togle pins version 1.1.0 of its library `libghostty-vt`. Speech recognition uses builds of whisper.cpp, which Togle loads into a worker process of its own. The agent CLIs bring their own runtimes.

| Decision | Reason |
| --- | --- |
| One host for each system user and data folder | It owns the agent processes, so a window can close or crash without ending them. |
| The window and the phone share the drawing code | Both show the same states and buttons. They use [egui](https://github.com/emilk/egui) and [wgpu](https://wgpu.rs/). |
| Togle draws the terminal cells itself | Ghostty supplies rows, cells, styles and the cursor. Every window chooses its own colors and text size. |
| Screens travel in Togle’s own messages | The snapshot formats of Ghostty can change between versions. |
| Accounts and the relay stay outside this repository | A computer works without them. |

## One session, one agent

One item in **Sessions** stands for one CLI on one computer. The terminal of the agent, Chat, the links to tasks and the requests all belong to it.

- **Shells.** A split opens a plain shell beside the agent. A group holds up to six terminals with the agent. A shell can’t replace the agent or become an item of its own.
- **Names.** The host gives every terminal a key. Names, folders and positions can repeat and never decide where an action goes.
- **Continue.** The host checks the profile, the folder and the saved conversation, then opens exactly this conversation in the installed CLI. The item and its shells stay. A device needs new permission to type after that.
- **One writer.** Only one window or device types into a terminal at a time. A conversation runs in one program at a time.
- **Hermes.** Togle opens a new session with a unique name through `hermes chat --tui -c Togle-<id> --create-if-missing --no-restore-cwd`. It continues with `--resume` and the ID that the host has checked.
- **No Agent Client Protocol.** Togle starts the CLI that you installed and shows its own terminal.

## Chat follows the records of the agent

- The host reads the files that the CLI writes. It never makes an approval out of a transcript or terminal text.
- A sent message gets its ticks from the agent’s own record. One record confirms one message. Without a record, Togle says that the delivery is unconfirmed and sends nothing again.
- A message goes into the prompt only when the host sees an empty prompt, or when the CLI takes words during its work. Every other message waits in the queue.
- The content of commands and files stays on the host. Chat shows the kind of a step and how many there were.

The [chat standard](chat-standard.md) has the rules for each case.

## Permissions belong to the computer that does the work

- Every device has its own permissions on every computer. The computer checks them again when it carries an action out, not only when it shows it.
- A review is for one device, one pairing and one version of the thing it changes. It works once and expires after a short time.
- When a permission ends, the work that needs it stops, and waiting messages stay unsent. Old work doesn’t start again when the permission comes back.
- Removing a device ends the permissions of the devices that joined through it.
- A program that an agent started can read sessions and use its tools. It can’t change permissions, accounts, devices or other sessions. [What an agent cannot change](geni.md#what-an-agent-cannot-change)

## Geni

- One computer answers. A phone sends its question there and has no model of its own.
- Geni reads at once. A sentence with a time saves its schedule at once. Every other change becomes a review that names the computer and the result.
- The host keeps up to 30 questions with their answers for each account in an encrypted file.
- Habits hold a fingerprint, IDs and times. The words come from the saved conversation, so clearing it also removes the suggestions.
- Background checks get only the tools on a fixed list and can’t run commands. [Background checks](geni.md#background-checks)

## How a session survives an update

1. The window connects through a named pipe on Windows and a socket file elsewhere. Only the same system user can open it.
2. **Close** ends the window and not the host. A new window connects to the running terminals and starts no CLI again.
3. A new host waits until agents, shells, open questions and recordings allow the change. Then it takes over the data folder.
4. Before a version changes the data, the host makes a [copy](product-architecture.md#a-copy-before-an-update). The way back uses the files of the version before.
5. A crash or a restart of the computer ends the terminals. The conversation stays, and **Continue** opens it again. Togle never repeats input when it doesn’t know whether it arrived.

## Native acceptance checks

A release needs these checks on each system. [State of the Rust version](native-migration-status.md#what-nobody-has-tried-yet) says which are open.

| Target | What to check |
| --- | --- |
| Windows | Terminals and PowerShell quoting, agents after the window closes, focus, scaling and a screen reader |
| Linux desktop and server | Input under Wayland and X11. The host without a display, the limits of its folders, an update when idle and the way back over SSH |
| macOS | Window and host, shortcuts, VoiceOver, the Keychain and the permissions for microphone and screen |
| Android | Drawing, keyboard, selection, scrolling, TalkBack, reconnecting, and the signed ARM64 package |
| iPhone | Keyboard, sleep and wake, the Keychain and pairing, on a phone and not only in the simulator |

On every system, close and open a busy window many times. No session may end and no input may arrive twice. Interrupt the connection during a send, take a permission away during a review and stop the host during a scheduled run. Every device has to show the truth afterwards.

## Tests that need more than Cargo

These scripts start real hosts, windows or phone apps with made-up accounts and pretend agents. They use throwaway data folders.

| Subject | Scripts in [native/tests](../native/tests) |
| --- | --- |
| Two paired computers | `paired-terminal.mjs`, `paired-desktop-chat.mjs`, `paired-continuation.mjs`, `paired-quick-task.mjs`, `paired-groups.mjs`, `paired-goals.mjs`, `paired-inbox.mjs`, `paired-history.mjs`, `paired-memory.mjs` |
| A server | `paired-server.mjs`, `paired-group-server.mjs`, `server-goals.mjs`, `vps-assistant.mjs`, `linux-vps-setup.py`, `linux-headless-release.py` |
| Android in an emulator | `android-start-task.mjs`, `android-schedules.mjs`, `android-checks.mjs`, `android-memory.mjs`, `android-history.mjs`, `reach-live.mjs` |
| The Linux window under X11 | `linux-window.sh`, `linux-paired-tasks.py`, `linux-geni-review.py`, `linux-found-sessions.py`, `linux-audio.py` |
| Updates and the way back | `windows-upgrade.ps1`, `windows-desktop-release.ps1`, `linux-upgrade.py`, `linux-desktop-release.py`, `macos-release.py` |
| Mac and iPhone simulator | `apple-runtime.sh`, `ios-expo-pairing.sh`, `ios-release-preflight.py` |
| Waiting times under load | `host-load.mjs`, `idle-checks.mjs` |

[Test the host](../native/README.md#test-the-host) says what the Cargo tests need.
