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

A scheduled run or a background check starts the CLI in its mode for a single answer, apart from your open sessions. Agents without Chat run only in their terminal. [Coding agents on this computer](agents-on-this-computer.md)

## Phone and paired computers

Two hosts, or a phone and a host, connect through a relay with end-to-end encryption. The relay forwards sealed records. The computer that owns a session or a record checks every request against its own permissions. [Togle across your devices](reach.md) explains pairing and protection. [Device group](device-group.md) explains what the group shows together.

The phone runs no agents. It shows what the paired computers report and sends them your answers, replies and keys. It also keeps a personal task list of its own.

## Geni

The host sends a question to the AI connection that you chose. With a model that supports tools, Geni can read sessions, tasks, schedules, meetings and the inbox through [named operations](../native/host/src/server/geni_work/registry.rs). The host checks access for each one. It carries out reads at once. A change becomes a review, and nothing happens until you confirm it. [Ask Geni](geni.md)

## Where the data is

A build from this checkout uses the Native Dev folder: `%LOCALAPPDATA%\togle-native-dev` on Windows, `$XDG_STATE_HOME/togle-native-dev` or `~/.local/state/togle-native-dev` on Linux and macOS. Set `TOGLE_NATIVE_DEV_DATA` to use another one.

| Records | Files | Protection |
| --- | --- | --- |
| Tasks, schedules, run history, Inbox and meetings | `workspace.json`, `task-links.json`, `to-do.md` | plain text |
| Sessions with their messages and drafts | `terminal-sessions/` | plain text |
| Agent profiles with the sign-ins and conversations of each CLI | `claude/`, `codex/`, `hermes/` | as each CLI saves them |
| Agent groups and added programs | `agent-groups.json`, `agent-programs.json` | plain text |
| Pictures and files that you attach or receive | `attachments/`, `received-attachments/` | plain files |
| Pictures that you paste into a terminal | `pasted/` | plain files, deleted after a week |
| Geni’s conversations, connections and keys, goals, skills and memory | `geni-*.sealed` | encrypted |
| Pairing, device permissions and drafts for paired devices | `reach-*.sealed` | encrypted |
| Meeting recordings and transcripts | `meeting-audio/` | encrypted |
| Names, terms and recent dictations | `voice-*.sealed` | encrypted |
| Settings of the window | `desktop-*` | plain text |

Encrypted records use AES-256-GCM. Their keys are in the credential store of the system. If the Windows store is full, the key of the recordings goes into a file that Windows encrypts for your account. A Linux server without a store keeps its key in a private file in `~/.config/togle-native-dev-keys`.

The speech programs and models are in a [folder of their own](dictation-insertion.md#speech-recognition).

## What goes to an AI service

- **Agents:** each CLI talks to its own provider with its own sign-in.
- **Ask Geni:** your question, the instructions and preferences that apply, and what Geni reads to answer it. This can include session titles, recent messages, tasks and meeting notes. All of it goes to the connection that you chose.
- **Sort tasks by subject:** the names of tasks, a short first line of each request and the last folder name of the project. The host leaves out lines with paths or likely secrets. It is off until you turn it on in **Settings → Accounts**.
- **Dictation:** the recognized words, when **Clean up what I say** is on. The sound goes to OpenAI only if you choose OpenAI for speech.
- **Meetings:** the sources that you pick go to the agent profile that prepares the brief. Live captions and **Transcribe with OpenAI** send the sound of the microphone to OpenAI.

## Tests

`cargo test --locked --workspace`, run in `native/`, covers the Rust code. [Test the host](../native/README.md#test-the-host) lists what it needs. `npm test` covers the scripts in `scripts/` and `install/`. `npm run dev:check` pairs real hosts through local services.
