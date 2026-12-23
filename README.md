# Togle

Togle runs your coding agents, keeps your tasks and types what you say. It lists the Claude Code, Codex and Hermes sessions on your computers and shows which ones wait for you. You can answer them there, from another computer or from your phone.

Togle is open source under the [MIT license](LICENSE). Work on one computer needs no Togle account. Connecting devices does.

## Two versions

The `build` branch holds Togle written in Rust. It has apps for Windows, macOS, Linux, Android and iOS and a host for servers. No release of it is published yet, so you [run it from this checkout](#run-the-rust-version).

The [published releases](https://github.com/togle-app/togle/releases) contain the earlier Togle, an Electron desktop app and a React Native phone app. Its source left `build` on 23 December 2026. Commit `67b3c08` is the last one that has it. [What the Rust version still needs](docs/native-migration-status.md)

## Install the released version

These commands download the earlier Togle from GitHub Releases and check the installer against Togle’s release key. The [README of version 0.1.0-beta.62](https://github.com/togle-app/togle/blob/v0.1.0-beta.62/README.md) describes it.

Run this in Command Prompt or PowerShell for the Windows beta.

```cmd
powershell -NoProfile -Command "iex (irm https://togle.app/beta/install.ps1 -ErrorAction Stop)"
```

Use this one for the latest stable Windows release.

```cmd
powershell -NoProfile -Command "iex (irm https://togle.app/stable/install.ps1 -ErrorAction Stop)"
```

Run this in a terminal on Ubuntu 22.04 or later on an x64 computer. It installs the AppImage for your user.

```sh
curl -fsSL https://togle.app/beta/install.sh | sh
```

## Run the Rust version

Install Node 24 and Rust 1.92 or later, and get the Ghostty library that [Native Dev setup](native/README.md#open-native-dev) names. Start the desktop app from the root of the checkout.

```sh
npm run dev
```

`npm run pack` makes a copy that you can start without the checkout and prints the path of its launcher. `npm run build:android` builds the Android packages, and `npm run build:ios` builds the app for the iPhone simulator on an Apple Silicon Mac. These commands leave installed apps and running sessions alone. [Dev setup and daily controls](docs/development.md) · [macOS](docs/macos.md) · [Linux](docs/linux.md)

## What the Rust version does

### Agents

An item in **Agents** is one session of an installed CLI. Togle starts Claude Code, Codex or Hermes in a terminal that keeps running after you close the window. **Terminal** shows the CLI itself. **Chat** shows the same conversation as messages. Up to five more shells can sit beside the agent.

Sessions that wait for you come first. In Chat you can allow or deny a command, answer a question, attach a picture and write while the agent works. A message that the agent can’t take yet waits in a queue. **YOLO** approves eligible actions in one running session, while sign-ins and questions still need you.

Togle also lists sessions that you started in another terminal. You can read them, continue them in Togle, or take one over. Other terminal agents such as Gemini CLI, OpenCode and Aider run in a terminal of Togle’s own. [Coding agents on this computer](docs/agents-on-this-computer.md)

### Tasks

**Tasks** holds your list and the agents that work on it. Hand an item to a new or running agent, or open the task box with the Task key and describe the work. **Scheduled** shows jobs with their next run and their history. A paired computer can share the tasks of a project.

### Ask Geni

Geni is Togle’s assistant. Ask it what your agents are doing, have it start one, or plan a job for every weekday at 9 AM. It reads at once and asks you to confirm each change. [Ask Geni](docs/geni.md)

### Inbox and Meetings

An agent with access to your email, Slack, Jira or GitHub can check it on a schedule. **Inbox** shows what it found and lets you ask about it or draft a reply. **Mark handled** changes only the list in Togle.

**Meetings** shows the events that an agent reads from your calendar, next to meetings that you add in Togle. Geni can prepare a meeting from the sources that you choose.

### Voice

Voice is an optional part of a desktop build. Hold the Talk key and speak, and Togle types the words into the field that you were in. Speech is recognized on your computer, or by OpenAI if you choose that. The Rust app reads the speech files of an installed released Togle and cannot download them itself. [Voice and dictation](docs/dictation-insertion.md)

A voice build can also record your microphone during a meeting and show live captions through OpenAI. It does not record the other side of a call. Tell people before you record. In some places everyone has to agree.

### Devices

Connect computers, servers and phones under **Settings → Devices**. You decide what each device may see and do. Devices encrypt what they send to each other, and the relay cannot read it. [Connect your devices](docs/reach.md)

## Keys

| Key | What it does |
| --- | --- |
| F9 | Talk. Hold it while you speak on Windows. Press it to start and again to stop on macOS and Linux. |
| F8 | Show. A voice build on Windows freezes the screen so you can draw on it while you speak. Other builds take a screenshot for the open Chat. |
| F10 | Task. It opens the box that starts a task. |

Togle Native Dev uses **Ctrl+Shift** with these keys, so an installed Togle can keep the plain ones. A voice build also takes the plain keys inside its own window, except in a terminal. On Windows the keys work from any app. On macOS and Linux they need the Togle window in front, and Linux can add a system shortcut for the task box. F9 needs a voice build.

## AI services

Geni needs an AI service. Under **Settings → Accounts** you can use your ChatGPT plan through a Codex profile, or save a key for Claude, OpenAI, Gemini, Grok, Kimi or another OpenAI-compatible service. A model on your own computer works too. Keys are encrypted on this computer with a key from the system’s credential store.

Your agents keep their own sign-ins and their own billing.

## Project layout

```
native/session/         messages and session identities that all Rust programs share
native/ghostty/         binding to the Ghostty terminal library
native/host/            session host with CLI terminals, saved work, Geni and device access
native/reach/           pairing, encryption and the relay connection
native/terminal/        desktop window and the controls that desktop and phone share
native/android-replay/  Android and iOS app
native/assets/          icons and fonts with their licenses
native/tools/           scripts that copy data out of the earlier desktop app
native/tests/           tests that run several programs together
install/                templates of the install scripts
scripts/                development, icon and release commands
test/                   Node tests for the scripts
build/                  app icon
docs/                   guides and design notes
```

[Architecture](docs/product-architecture.md) explains how these parts work together. The [Rust migration plan](docs/native-rust-plan.md) records the design decisions and what was tested.

## Tests

```sh
npm test                               # the scripts, from the root of the checkout
cargo test --locked --workspace        # the Rust workspace, from native/
```

[Test the host](native/README.md#test-the-host) lists the libraries and settings for the full run.

## License

[MIT](LICENSE). Third-party components keep their own licenses. The repository has the texts for the [agent icons](native/assets/licenses) and the [fonts](native/assets/fonts).
