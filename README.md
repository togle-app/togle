# Togle

Togle runs your coding agents, keeps your tasks and types what you say. It lists the Claude Code, Codex and Hermes sessions on your computers and shows which ones wait for you. You can answer them there, from another computer or from your phone.

Togle is open source under the [MIT license](LICENSE). Work on one computer needs no Togle account. Connecting devices does. [Free and Pro](#free-and-pro)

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

The navigation has **Today**, **Tasks**, **Inbox**, **Calendar** and **Devices**. The sidebar lists your **Sessions** below them. **Ctrl+K** searches them, on a Mac **Cmd+K**.

### Sessions

An item in **Sessions** is one session of an installed CLI. Togle starts Claude Code, Codex or Hermes in a terminal that keeps running after you close the window. Choose a session to open its terminal. A linked task in **Tasks** shows the same conversation as messages, and so does **Chat** on the phone. Up to five more shells can sit beside the agent.

In the conversation you can allow or deny a command, answer a question, attach a picture and write while the agent works. A message that the agent can’t take yet waits in a queue. **YOLO** approves eligible actions in one running session without showing them first, while sign-ins and questions still need you.

Togle also lists sessions that you started in another terminal. You can read them, continue them in Togle, or take one over. Other terminal agents such as Gemini CLI, OpenCode and Aider run in a terminal of Togle’s own. [Coding agents on this computer](docs/agents-on-this-computer.md)

Ask a Claude Code or Codex session to get a second opinion from another agent. They can exchange assignments and replies across projects, profiles and paired computers. Open **Agent messages** in a session’s menu to see the exchange. The agent reads requests in a separate mailbox, so your prompt stays clear of their conversation. [Let two sessions work together](docs/geni.md#let-two-sessions-work-together)

### Tasks

**Tasks** holds your list and the agents that work on it. Hand an item to a new or running agent, or press **F10** and describe the work. **Scheduled** shows jobs with their next run and their history. The computer that runs a job has to be awake with Togle’s host running. A paired computer can share the tasks of a project.

### Ask Geni

Geni is Togle’s assistant. Open it with **Alt+G** and ask what your agents are doing, have it start one, or plan a job for every weekday at 9 AM. It answers at once and saves a job with a time without asking. It asks you to confirm every other change. [Ask Geni](docs/geni.md)

### Inbox and Calendar

An agent with access to your email, Slack, Jira or GitHub can check it on a schedule. **Inbox** shows what it found and lets you ask about it or draft a reply. **Mark handled** changes only the list in Togle. Checks pause while their computer sleeps. When it wakes up, Togle tries each overdue check once.

**Calendar** shows the events that an agent reads from your calendar, next to meetings that you add in Togle. An agent can prepare a meeting from the sources that you choose.

### Voice

Voice is an optional part of a desktop build. Hold **F9** and speak, and Togle types the words into the field that you were in. Speech is recognized on your computer, or by OpenAI if you choose that. Togle downloads the speech files for your computer after you press **Download** in **Settings → Voice & meetings**. [Voice and dictation](docs/dictation-insertion.md)

A voice build can also record your microphone during a meeting. It does not record the other side of a call. After the meeting your computer can write the transcript, and the recording stays there. Live captions and **Transcribe with OpenAI** send the sound to OpenAI. Tell people before you record. In some places everyone has to agree.

### Devices

Connect computers, servers and phones under **Settings → Devices & access**. You decide what each device may see and do. Devices encrypt what they send to each other, and the relay cannot read it. [Connect your devices](docs/reach.md)

## Free and Pro

Togle Free covers the work on your own computers and servers: sessions with Chat and terminal, sessions that work together, Geni, schedules, Inbox, Calendar, meeting preparation, transcripts and recaps. Only connecting devices needs an account. Your agents and AI services keep their own prices.

Nobody can buy Togle Pro yet. **Settings → Account & plan** has its waitlist. The functions below are meant for Pro.

| Function | State |
| --- | --- |
| Reach your online devices through Togle’s relay | Works for accounts with Pro, a trial or an invitation. |
| Private live answers during a meeting | In the voice build for accounts that include it. They also need a connected OpenAI account. |
| Microphone cleanup with Togle Studio | A separate app that is still in testing. |
| Backup and sync of scheduled reports | Planned. The reports stay on the computer that wrote them. |

## Keys

| Key | What it does |
| --- | --- |
| F9 | **Dictate**. Hold it while you speak on Windows. Press it to start and again to stop on macOS and Linux. |
| F8 | **Show and talk**. A voice build on Windows freezes the screen so you can draw on it while you speak. Other builds take a screenshot for the open Chat. |
| F10 | **Quick task**. It opens the box that starts a task. |

Togle Native Dev uses **Ctrl+Shift** with these keys, so an installed Togle can keep the plain ones. A voice build also takes the plain keys inside its own window, except in a terminal. On Windows the keys work from any app. On macOS and Linux they need the Togle window in front, and Linux can add a system shortcut for the task box. F9 needs a voice build. A build with voice lets you change the keys under **Settings → Keyboard shortcuts**.

In a terminal, **Ctrl+Shift+F** finds words in its output, **Ctrl+Shift+D** adds a pane beside it and **Ctrl+Shift+E** adds one below. On macOS, press **Cmd+Shift** with the same letters.

## AI services

Geni needs an AI service. Under **Settings → Account & plan** you can use your ChatGPT plan through a Codex profile, or save a key for Claude, OpenAI, Gemini, Grok, Kimi or another OpenAI-compatible service. A model on your own computer works too. Keys are encrypted on this computer with a key from the system’s credential store.

Your agents keep their own sign-ins and their own billing.

## Your data

Tasks, conversations, recordings and settings are files on your computer. The Rust version keeps them apart from an installed Togle. [Where the data is](docs/product-architecture.md#where-the-data-is)

When a version that stores its data in another way starts for the first time, it first copies your data into a folder `data-before-update-` with the date. It never deletes this copy. If the disk has no room for it, Togle does not start, says how much space it needs and leaves your data unchanged. [What the copy contains](docs/product-architecture.md#a-copy-before-an-update)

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

[Architecture](docs/product-architecture.md) explains how these parts work together. The [design decisions](docs/native-rust-plan.md) of the Rust version have a page of their own.

## Tests

```sh
npm test                               # the scripts, from the root of the checkout
cargo test --locked --workspace        # the Rust workspace, from native/
```

[Test the host](native/README.md#test-the-host) lists the libraries and settings for the full run.

## License

[MIT](LICENSE). Third-party components keep their own licenses. The repository has the texts for the [agent icons](native/assets/licenses) and the [fonts](native/assets/fonts).
