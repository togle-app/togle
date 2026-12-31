# How Togle is built

Togle consists of Rust programs in [native](../native/README.md). On a computer, a host runs the agents and keeps the records, and a window shows them. The phone app connects to the hosts of paired computers. This page describes the parts, where they keep their data and what goes to an AI service.

## Crates

| Folder in `native/` | Contents |
| --- | --- |
| `session` | The types and messages that all other parts share |
| `ghostty` | The binding to libghostty-vt 1.1.0, the library that interprets terminal output |
| `host` | The host program: terminals, agents, tasks, meetings, schedules, Geni and the device connection |
| `reach` | Device keys, pairing, encryption and the relay connection |
| `terminal` | The desktop window, and the interface that desktop and phone share |
| `android-replay` | The Android and iOS app |

## Host and window

The host, `togle-native-host`, has no window of its own. It starts the terminals, saves the records and runs the schedules. One host at a time can use a data folder. It holds the file `host.lock` there while it runs.

The window, `togle-native-terminal`, connects to the host through a named pipe on Windows and a socket file on Linux and macOS. Only the same system user can open that connection. You can close the window while agents work, and a new window finds them again. A Linux server runs the host alone.

The host keeps a Ghostty terminal for each running program. It reads the output of the program and sends the finished screen to every window and device that shows this terminal. Each of them picks its own colors and text size.

## Agents

Each session runs the CLI of its agent in a terminal of the host. Chat uses the same program:

- Chat shows the record that the CLI writes on disk. [Session formats](session-formats.md) lists the files, and the [chat standard](chat-standard.md) says what appears.
- The host types a reply into the prompt of the CLI.
- Claude Code posts its permission requests to an address on this computer. Each session has its own address with a secret. The host reads the approvals of Codex and Hermes from their screens.
- The status comes from the records of Claude Code and Codex. The host reads the screen where an agent has no such record.

When Togle starts Claude Code or Codex, it also gives the CLI a small tool server, `togle mcp`. It lists ordinary agent sessions in the workspace and delivers messages using session IDs. Each host checks device membership. Supported agents receive an idle signal outside the keyboard path and pick up the text through `check_messages`. Reading recent chat requires separate progress access. [Let two sessions work together](geni.md#let-two-sessions-work-together)

With messaging enabled, ordinary Togle sessions default to automatic pickup. The host persists explicit pauses. It keeps resumed CLIs running even when no viewer is attached. The idle timeout and capacity limit for temporary account views apply only to those views.

- Codex 0.180.0 uses a private app-server for the native TUI. Togle checks the account, project, single loaded root and idle state. A fresh thread is bound to this launch and pinned before its first signal. A saved thread must match its original rollout. The TUI on this transport writes an editor header. Only a recorded private launch with matching Togle metadata may use that header. The host releases its private writer on exit before offering Continue.
- Claude Code 2.1.358 on Windows uses a session-bound `asyncRewake` hook on start and after each turn. A heartbeat renews liveness. A new listener replaces the previous ticket. The [Claude hook timeout](https://code.claude.com/docs/en/hooks#limitations) is set to 24 days per uninterrupted hook, below a signed 32-bit millisecond timer. A missing heartbeat or unsupported provider leaves automatic pickup unavailable.
- Both paths require a live session and an idle editor. For a quiet wake only, Claude's dim suggestion can count as empty when the current frame and transcript agree. Typed text, unprocessed keys, a decision prompt or a stop still hold the signal. Togle never types a fallback request. A separate draft in the viewer stays untouched.
- A signal can start a turn and consume allowance. The host records the signal budget before dispatch. For unconfirmed mail it can signal again after one minute and once more after another three minutes. These notices carry no task text. The recipient checks its mailbox and confirms the original ID. A paused session can still read mail during its own turn.

A [saved team](geni.md#talk-to-a-team) has a roster and a room even with no work in progress. The host binds each room message to the team revision and a stable request ID. It supplies recent exchanges from that revision to the lead, keeps completed history in encrypted pages and handles status and stop locally. A person's direct request to the lead can also start a delegation. The room shows the roles involved without including the private prompt or reply. A peer message by itself cannot start a new chain of delegation.

A scheduled run or a background check starts the CLI in its mode for a single answer, apart from your open sessions. The computer has to be awake with its host running. Agents without Chat run only in their terminal. [Coding agents on this computer](agents-on-this-computer.md)

## Phone and paired computers

Two hosts, or a phone and a host, connect through a relay with end-to-end encryption. The relay forwards sealed records. The computer that owns a session or a record checks every request against its own permissions. [Togle across your devices](reach.md) explains pairing and protection. [Device group](device-group.md) explains what the group shows together.

The phone runs no agents. It shows what the paired computers report and sends them your answers, replies and keys. It also keeps a personal task list of its own.

## Geni

The host sends a question to the AI connection that you chose. With a model that supports tools, Geni can read sessions, tasks, schedules, meetings and the inbox through [named operations](../native/host/src/server/geni_work/registry.rs). The host checks access for each one. It carries out reads at once. A change becomes a review, and nothing happens until you confirm it. [Ask Geni](geni.md)

## Where the data is

A build from this checkout uses the Native Dev folder: `%LOCALAPPDATA%\togle-native-dev` on Windows, `$XDG_STATE_HOME/togle-native-dev` or `~/.local/state/togle-native-dev` on Linux and macOS. Set `TOGLE_NATIVE_DEV_DATA` to use another one.

| Records | Files | Protection |
| --- | --- | --- |
| Tasks, schedules, run history, Inbox and meetings | `workspace.json`, `workspace.changes`, `task-links.json`, `to-do.md` | plain text |
| Earlier runs, turns and activity that no longer fit into their record | `history.db` | plain text |
| Sessions with their messages and drafts | `terminal-sessions/` | plain text |
| Agent profiles with the sign-ins and conversations of each CLI | `claude/`, `codex/`, `hermes/` | as each CLI saves them |
| Agent groups and added programs | `agent-groups.json`, `agent-programs.json` | plain text |
| Pictures and files that you attach or receive | `attachments/`, `received-attachments/` | plain files |
| Pictures that you paste into a terminal | `pasted/` | plain files, deleted after a week |
| Geni’s conversations, connections and keys, goals, skills and memory | `geni-*.sealed` | encrypted |
| Pairing, device permissions and drafts for paired devices | `reach-*.sealed` | encrypted |
| Goals with several sessions | `plans.json` | plain text |
| Meeting recordings and transcripts | `meeting-audio/` | encrypted |
| Saved calls | `calls/` | encrypted |
| Names, terms and recent dictations | `voice-*.sealed` | encrypted |
| Settings of the window | `desktop-*`, `voice-settings.json` | plain text |
| The `togle` command | `bin/` | program |
| The version of the data and the copies of it | `data-version.json`, `data-before-update-*` | as in the original |

Encrypted records use AES-256-GCM. Their keys are in the credential store of the system. If the Windows store is full, the key of the recordings goes into a file that Windows encrypts for your account. A Linux server without a store keeps its key in a private file in `~/.config/togle-native-dev-keys`.

The speech programs and models are in a [folder of their own](dictation-insertion.md#speech-recognition).

### A copy before an update

When a version that stores its data in another way starts for the first time, the host copies the data folder before it changes anything. The copy is a folder inside the data folder with the name `data-before-update-` and the date, such as `data-before-update-2026-12-25`. While it is incomplete, it is called `data-before-update.partial`.

- The folders `agent-programs`, `attachments`, `hooks`, `imported-chat-images`, `meeting-audio` and `tools` are not in the copy. They stay where they are. No version changes the files in them, or it can make them again.
- 64 MB of the disk have to stay free. If the copy doesn’t fit, the host does not start. It says how much space to free and leaves the data unchanged.
- Togle never deletes a finished copy. Delete it yourself when you no longer need it.
- The files have the names that the earlier version knows, so you can put them back and go on with that version. Delete `data-version.json` as well. Otherwise the next update makes no new copy.

[Code and tests](../native/host/src/earlier_data.rs)

## What goes to an AI service

- **Agents:** each CLI talks to its own provider with its own sign-in.
- **Ask Geni:** your question, the instructions and preferences that apply, and what Geni reads to answer it. This can include session titles, recent messages, tasks and meeting notes. All of it goes to the connection that you chose.
- **Sort tasks by subject:** the names of tasks, a short first line of each request and the last folder name of the project. The host leaves out lines with paths or likely secrets. It is off until you turn on **Sort tasks by subject** in **Settings → Tasks & terminal**.
- **Dictation:** the recognized words, when **Clean up what I say** is on. The sound goes to OpenAI only if you choose OpenAI for speech.
- **Meetings:** the sources that you pick go to the agent profile that prepares the brief. Live captions and **Transcribe with OpenAI** send the sound of the microphone to OpenAI. A transcript that your computer writes stays there.
- **Messages between sessions:** the text that one agent sends or reads goes to the provider of the other agent, like any other prompt.

## Tests

`cargo test --locked --workspace`, run in `native/`, covers the Rust code. [Test the host](../native/README.md#test-the-host) lists what it needs. `npm test` covers the scripts in `scripts/` and `install/`. `npm run dev:check` pairs real hosts through local services.
