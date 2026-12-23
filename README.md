# Togle

You talk and decide, and your agents do the work. Togle types what you say, writes down your meetings, shows every agent on your computer and keeps the list of what needs you.

Togle is open source under the [MIT license](LICENSE). Install it on each computer where you run agents. Each copy works independently and local tools need no Togle account. You can use your own AI plan or API key for features such as meeting notes. Togle runs on Windows and macOS. Linux packages build, with platform testing still pending. [macOS setup](docs/macos.md) · [Ubuntu setup](docs/linux.md)

**Togle Pro waitlist.** Planned features include managing agents across computers from your phone and using Togle Studio for microphone cleanup and meeting recording. In a build with account sign-in, open **Settings → Accounts → Togle account**, sign in with the email code, then select **Join waitlist**. Signing in and joining are separate actions. Choose **Leave waitlist** there at any time. Togle and Studio share one Togle account. [Using Studio with Togle](#togle-studio)

## Install on Windows

If you already downloaded the installer, open Command Prompt in its folder and run the following for version 0.1.0. Use the filename of your download.

```cmd
start "" /wait "Togle Setup 0.1.0.exe" /S
```

To install or update the Windows beta, run this in Command Prompt or PowerShell.

```cmd
powershell -NoProfile -Command "iex (irm https://togle.app/beta/install.ps1 -ErrorAction Stop)"
```

For the latest stable Windows release, use this command. It reports when the first stable release is still pending.

```cmd
powershell -NoProfile -Command "iex (irm https://togle.app/stable/install.ps1 -ErrorAction Stop)"
```

Both commands download from GitHub Releases and verify the installer with Togle's release key. Open **Togle** from the Start menu, then open a fresh Command Prompt and run `togle tasks` to list your tasks. [Togle releases](https://github.com/togle-app/togle/releases)

## Install on Linux

Run this in a terminal on Ubuntu 22.04 or later on an x64 computer.

```sh
curl -fsSL https://togle.app/beta/install.sh | sh
```

The command checks the signed AppImage and installs it for your user. Open **Togle** from your applications menu. [Togle releases](https://github.com/togle-app/togle/releases)

## The workspace on the build branch

Togle opens on **Tasks**. Use **Agents** for coding sessions, **Inbox** for background agents and **Meetings** for your calendar, preparation and calls. Released builds can have earlier labels and controls.

**Rust Dev** opens each coding agent’s installed CLI in a terminal. One item in **Agents** owns one agent session and up to five additional project shells. On desktop, split a pane. On the phone, tap **Add terminal**. A shell never takes over the agent’s identity. Answer prompts in the agent terminal. See [Agents in Rust Dev](docs/agents-on-this-computer.md#agents-in-rust-dev) and the [Dev guide](docs/development.md).

## Electron and React Native reference

The following product walkthrough describes the original apps. The [Rust migration notes](docs/native-rust-plan.md) track which flows are available in Rust Dev and what still needs verification.

Open [**Ask Geni**](docs/geni.md) in the title bar or the phone’s **Ask Geni** tab. If you need a connection, choose **Set up AI** in chat to use ChatGPT or an API key. Geni can open a session, show a setting or prepare a change for review. Ask “Review my project every weekday at 9 AM” to preview a scheduled job.

Say [**“Help me set up my team”**](docs/geni.md#set-up-my-team) or type `/team`. Geni guides you in chat through isolated CLI sign-in, email, Jira, Slack and GitHub. For automatic setup, try “Automatically set up Jira and Slack agents on my work Codex profile.”

Use [**Geni workspaces**](docs/geni.md#keep-work-and-personal-accounts-separate) to separate work and personal accounts. You can give Claude Code or Codex a second profile on one computer. Type `/memory` to see [**what Geni learns**](docs/geni.md#what-geni-learns), correct a preference or pause learning. Repeated checks can become a draft skill or schedule for you to review.

**First launch.** Pick a session Togle found or choose **New task**. Select a device, then choose a ready profile, sign in to another one or install an available agent there. Togle offers local speech setup the first time you dictate.

### Voice

Hold **F9** and talk. Togle types the words where your cursor is: a chat, an editor, a terminal. On a Mac the system asks once before Togle may type into other apps, and until then Togle copies the words. On the newer Linux desktops (Wayland) an app can't hold a key or type into another, so there F9 starts and stops and Togle copies the words for you to paste. **Esc** cancels.

- Your AI plan cleans the words up: punctuation, filler words, and a correction you make halfway ("send it to Dario, no wait, to Marta"). Without a plan, or with cleanup off, Togle types the words as heard. Cleanup has eight seconds; if it fails, you get the words as heard, and the voice bar says why (no internet, the plan at its limit, too slow).
- Speech is heard on this computer. Your plan gets words, never sound.
- In a terminal Togle enters the words on one line. You press Enter to send. If the original text field is missing or changes, Togle copies your dictation and keeps the words in the voice bar. Windows administrator windows also use the clipboard. When you paste the words, the bar returns to normal and the clipboard stays available. The tray keeps your last ten dictations in memory under **Copy a recent dictation**.
- **Names and terms** (Settings): tell Togle once how a name or a word is spelled, or a phrase that stands for a longer text ("my work email"), and it writes it that way from then on.
- The voice bar is a small strip that shows when the microphone listens. While idle, the microphone is off. You can hide the idle bar from the tray menu.

**F8 Show.** Press and release F8. Drag to crop, then drag again to draw a red arrow. You can speak while drawing or switch to Circle, Rectangle or Draw. Press F8 again. With a text box focused, the screenshot and your words go there. Togle Chat shows an image attachment. Text-only fields receive the saved PNG path. With no editable field, F8 copies the screenshot and your words to the clipboard. Open the voice bar to preview the result or copy it again. Pasting returns the bar to its resting state. Esc cancels while drawing.

[How dictation reaches the box](docs/dictation-insertion.md).

### Meetings

Togle writes down both sides of a call on this computer: your microphone is **You**, and what the computer plays is **Call**. The sound never leaves the computer.

- **Calendar and preparation.** Connect a Google or Outlook calendar, or create a local meeting. Open the event and select **Add sources** to review the agent summaries and Inbox reports you want to use. Select **Prepare brief** to prepare in that meeting’s chat.
- **Starting a transcript.** Choose **Start notes** on a meeting, **Quick notes** for an unscheduled call, or open a call reminder. Confirm everyone’s consent before starting. The prompt explains that the audio stays on this computer and the transcript may go to your connected AI service for notes. With meeting history enabled, Quick notes creates a local meeting without sending invitations.
- **During the call**, words appear as people speak. Click a tentative speaker name to confirm or change it, or return to it later. **Mark** flags a moment for the notes.
- **Live help.** Choose **Use Geni for live answers** and review the selected sources. Clear them to use only the transcript. With live help off, you can still take notes. Enabling Geni later requires fresh consent. You can request a private reply, preview a screenshot or ask a selected agent a separate question. **Record audio** saves a separate encrypted clip after confirmation.
- **With the window closed**, the small strip shows the call time, **Mark** and **Stop**. While recording audio, use **Stop recording** to keep taking notes.
- **After the call** its page opens. Your plan writes the notes as soon as it ends, and gives the call a title. While names wait, the call opens on **Who spoke?**, which asks about the voices it could not name: each plays one short clip of what that voice said and shows why Togle guessed a name. Choose **View notes now** to read the notes, see the transcript, or give the meeting to an agent. **Confirm speaker names** returns to the remaining voices. The notes are cards, one for each part (what was marked, decided, left to do, still open) in one to three columns by the room there is, with the times they cite as small chips and, under To do, the name of who took each item first. Click a call's name to rename it; right-click a call to rename or delete it. Speaker confirmation clips are encrypted on this computer and deleted when you answer or by the next day.
- **Follow up.** Open the event to ask about the call or select **Notes and transcript** for details. Live questions and private follow-ups stay on the capturing desktop. Choose **Review and share recap** to make a summary and follow-ups available on a paired phone. You can also find calls in the history and search the transcript.
- **Sharing with an agent.** Adding a source lets Geni read that source. To give a transcript to a coding agent, use **Give to an agent** in the finished call and review the recipients. This creates a text file in Togle’s `shared-calls` folder. The agent gets the path. Deleting the call removes this file.
- Calls, transcripts and notes are encrypted on this computer with the system's keystore. Other people's voices are remembered across calls only when you turn that on in Settings. Ask the people first.

Speech recognition (Parakeet, with Whisper for unclear speech) is downloaded for this computer from Settings the first time. Calls can't start before it is there, and Togle says so.

### Agents

One list of every agent task on your computer: Claude Code, Codex and Hermes. A task that waits for you comes first. A command an agent wants to run is shown in full before you can allow it, and one that looks dangerous carries a red mark and the reason. Where the agent offers to remember the choice, **Always allow…** says how far that reaches (a Claude Code rule in this project, a Codex rule for commands that start the same way); it is never offered for a dangerous command. An open task says how it stands and how many files it changed. You answer by typing, by voice, or with the agent's own buttons. A Claude Code, Codex or Hermes task has two views, and a switch in its header picks one. **Terminal** is the agent's own screen, the program you know with all its keys and commands, and nothing over it. Ctrl+V pastes there, a screenshot too: Togle keeps the picture as a file for a week and pastes its path, which Claude Code and Codex attach as a picture. **Chat** is the conversation as the agent keeps it, as a chat: what you said in a card of its own (the latest stays at the top, so you see what the agent works on; a picture you pasted shows small, and opens whole when pressed) and what the agent answered, with the work of each turn out of the way in one line you can open, down to what a command printed and how a file changed, a card for a command, a question or a plan that waits, and a reply box that takes words while the agent works: they wait, and go in when its turn ends (Hermes asks on its screen, and Togle says it waits there). Settings says which view a task opens in. When Togle is in the background, Windows sends one notification per request. Review request opens the task and its full command. The work runs outside the screen, in the agent's own background session, thread or gateway: it goes on when you close the screen or quit Togle. **Hand back** gives you the line to open it in your own terminal. A Claude Code you started in a terminal shows here too, and **Take over** moves it into the background and opens its screen here. `togle run claude` starts one from the command line. In the reply box of a task of an agent you added through ACP, type `/` to see the agent's own commands.

**F10** opens the task box over whatever you are doing. Choose an existing conversation or start a new task in a folder, then type or dictate the instructions. On a to-do item, **Give to an agent** opens this box with the item filled in and links it to the task you choose.

In **Chat**, expand **Activity** for commands and changed files. **Terminal** opens the session’s screen or a project shell for a chat-only agent. New shells start in the agent’s working folder. The desktop shows split panes together, and the phone shows one pane at a time. Only extra panes can be closed.

**YOLO** applies to one running session. It can approve eligible commands, file access and Claude Code connector calls. Sign-ins and questions still require you. Chat shows a sign-in action for a recognized ChatGPT app or directs you to the agent’s Terminal. [Device permissions and sign-in](docs/reach.md) explains remote controls and CLI updates.

When an agent starts waiting or finishes, one notice appears in the corner. It leaves the keyboard with you. The tray icon carries an amber dot until nothing waits.

Any other agent can be added in **Settings → Agents → Add another agent**. Pick one from the list: the agents found on this computer first, then more from the [ACP registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json), which start through `npx` or `uvx` (they fetch the agent the first time). An agent that is not listed is added by a name and the command that starts it, and **Edit** on an added agent changes its command later. A command for ACP, the open standard Hermes uses (it has `acp` in it, such as `gemini --acp`), is talked to directly, and Togle shows its conversation. Any other command runs in a terminal of Togle's own that you read and type into in the task. **Remove** takes an agent off Togle's lists: one you added is forgotten, and one Togle found stays installed with its tasks going on in it, and can be added back. Togle starts each agent's own program and uses the agent's own sign-in. It never reads an agent's login or keys. See [Coding agents on this computer](docs/agents-on-this-computer.md).

### Tasks

**All** combines your daily list with scheduled jobs. Add an item by typing or by holding F9. **Suggested** shows meeting follow-ups you can add or dismiss. **Scheduled** shows when each job runs next, its history and controls to run it now, pause or resume. Use Ask Geni to propose changes and review the profile and device before confirming.

### Inbox

Open an email, Slack, Jira or GitHub agent to ask a question or choose **Run now**. Each agent uses its assigned CLI profile. Open a particular item to draft a private reply or link it to a task. **Mark handled** only changes Inbox. Completing a task in Togle leaves the original message or issue unchanged.

## Keys

| Key | Does |
| --- | --- |
| F9 | Talk: hold, talk, let go (on a Mac or Linux: press to start, again to stop) |
| F8 | Release to crop. Draw a red arrow and speak, then press F8 again to insert both. During a meeting, preview a screenshot for Geni or an agent. |
| F10 | Task: the box to give an agent a task |

They work from any app. Settings can give each other keys: click it and press the keys you want. Keys that would stop working in every other app are refused with the reason. On most Mac keyboards, F keys need Fn held.

F9, F8 and F10 are also debugger keys in VS Code, Visual Studio and JetBrains IDEs. The first time you press one while one of those editors is in front, a notice in the corner offers **Change keys** once; the key still does its job in Togle. The notice never comes back. On a Mac Togle tells the editor by its app (`lsappinfo`), on Linux by its window (`xprop`, X11 and XWayland); neither was tried on those systems yet.

## Your AI plan

Choose an AI service under **Settings → Accounts**. **Sign in with ChatGPT** uses your ChatGPT allowance. **Use a key** connects to Anthropic, Gemini, Grok, Kimi or another OpenAI-compatible service, including a local server. Togle checks the service’s models and selects a chat model. Billing depends on your provider.

Use **Manage AI connections** to keep multiple named sign-ins or keys. Adding a connection leaves your Togle default in place. You can [choose one AI for each Geni workspace](docs/geni.md#keep-work-and-personal-accounts-separate). Each worker, such as Claude Code or Codex, has its own sign-in. Your optional Togle account handles access to Togle services and connected devices.

| | With your plan | Without it |
| --- | --- | --- |
| Voice | Fixes punctuation, drops filler words and follows a correction you make halfway | Types the words as heard |
| Meetings | Writes the notes as soon as a call ends, and gives the call a title | Keeps the transcript. You can give the call to an agent, which writes them |
| Tasks | Offers the action items from each call | You add items yourself |
| Ask Geni | Prioritizes agent work, suggests schedules, prepares meetings and drafts private replies | Manual controls for agents, meetings and to-dos stay available |
| Agents | Puts tasks about the same thing under one heading, from their names and the start of what you asked in each (Settings → Agents turns it off) | No headings |

Your AI model receives relevant text. If you use Geni with a selected screen or screenshot, the vision model can receive images too. Meeting recordings stay on this computer. Your agents keep their own sign-ins.

## When something goes wrong

- **Togle can't type into the box.** Your words are kept for Copy, and the tray lists your last ten dictations.
- **An agent is signed out, or stops by itself.** Its row waits for you and says why. Signed out, it gives the command that signs the agent in again, with **Copy**.
- **No agent is installed.** The Agents screen names the ones Togle knows, each with the line that installs it.
- **No internet, or your plan is at its limit.** Dictation types the words as heard and says which. Transcripts and the to-do list still work.
- **The microphone or the call's sound can't be opened.** The call goes on with the other one and says so, and **Reconnect audio** tries again.

## Setup

Requires Windows 10/11, macOS 14.2+ or Ubuntu 22.04+ (with PulseAudio, or PipeWire's pulse server), and Node 22.12+. Linux execution remains unverified. Mac build commands, permissions, feature differences and the manual acceptance checklist are in [docs/macos.md](docs/macos.md).

```sh
npm ci
npm run dev:legacy      # then Settings → Voice → Install
```

On Windows, `npm run setup:whisper` sets up a development copy in `resources/whisper` instead (~1.9 GB with an NVIDIA GPU), which Togle runs while nothing is installed from Settings. It uses the CUDA build and `large-v3-turbo` when it finds an NVIDIA GPU, otherwise the CPU build and Whisper `small`. You can override both: `npm run setup:whisper -- --cpu --model ggml-medium-q5_0.bin`. It also downloads Parakeet TDT v3 (~670 MB, skip with `--no-parakeet`; Whisper then does everything). Interrupted downloads resume where they stopped.

**A key instead of a plan** (Settings → Accounts → AI plan → Use a key): Claude (Anthropic's own API), Gemini, Grok and Kimi are ready to pick; **Another service** takes the address of any OpenAI-compatible one (OpenRouter, Groq, Ollama, LM Studio). A reasoning model's thinking that comes inside the answer text (`<think>…</think>`) is left out.

**Daily development.** On `build`, `npm run dev` opens the Rust desktop after [Native Dev setup](native/README.md#open-native-dev). Run `npm run dev:all -- my-vps` to start the Rust desktop, connect available Native phones and sync a Rust Linux test host. Use `npm run dev:legacy` to open the existing Electron workspace. [Dev setup and daily controls](docs/development.md)

**Local builds on `build`.** Run `npm run build` for the Rust host and desktop. Run `npm run pack` to create a portable desktop and open the launcher at the printed path. Use `npm run build:android` for both Android packages or `npm run build:ios` on an Apple Silicon Mac for the iPhone simulator. These commands leave installed apps and running sessions alone. See the [build options](docs/development.md#daily-controls) and [release instructions](docs/releasing.md).

## Project layout

The [native Rust migration plan](docs/native-rust-plan.md) covers the session host, desktop and mobile clients, and the checks for switching safely. The original apps remain available for comparison.

```
native/host/           Rust host, CLI terminals, saved work and paired device access
native/session/        Shared Rust messages and session identities
native/terminal/       Desktop window and shared desktop and mobile controls
native/android-replay/ Mobile client and phone navigation
src/main/              Electron main process
  auth/chatgpt.ts      Sign in with ChatGPT: browser PKCE, ID token checks, refresh, revocation
  providers/           the AI: chatgpt.ts (Responses API with ChatGPT plan usage), compat.ts (Chat Completions)
                       and claude.ts (Anthropic's own API, with a key). Togle has no Claude sign-in
  plan.ts              the ChatGPT plan's usage limit
  dictation*.ts        voice typing: the shortcut, the voice bar window, cleanup, inserting the words, history
  stt/                 speech recognition on this computer: Parakeet (main), Whisper (unclear speech), downloads
  hearing.ts           a call's audio to live captions and transcript lines
  ongoing-call.ts      the call as it goes: what was said, in order, voices and names, marks, "I told them"
  call-file.ts         the call so far saved as it goes, so a crash or a restart doesn't lose it
  call-sessions.ts     calls saved encrypted; meeting-notes.ts and call-titles.ts write their notes and titles
  confirm-sound.ts     the one short clip of each voice that Who spoke? plays, deleted within a day
  call-detect.ts       which call app uses the microphone (Windows, Linux; a Mac in mac-audio-processes.ts); call-notice-window.ts, call-strip-window.ts
  runners/             Claude Code, Codex, Hermes and added agents (acp.ts speaks ACP for any agent added):
                       their tasks, requests and stops; hub.ts holds them together; claude-sessions.ts lists
                       Claude Code's own sessions; codex-daemon.ts and codex-link.ts join Codex's shared server
  agent-store.ts       what a call belongs to, with the words calls are heard with
  channel/, cli/       the togle command, and the local channel it reaches Togle on
  todo.ts              the to-do list as a plain text file
  task-box-window.ts   the F10 box; notice-window.ts the corner notice; tray.ts the tray
  microphone-link.ts   Togle Studio, when it's on this computer: found, watched, turned on and off around calls
  reach/               Development-only Togle Pro device connections: keys,
                       the list of your devices, adding one by its code, what passes between them
src/shared/            what the main process and the window share (types, the IPC api, hotkeys, call apps)
src/preload/           the window.togle bridge
src/renderer/src/      React: Shell.tsx (the window), Todo.tsx, Tasks.tsx (Agents), MeetingsPage.tsx,
                       LiveCall.tsx and useCall.ts (a call), ConfirmNames.tsx, SettingsPage.tsx, TaskBox.tsx,
                       DictationBar.tsx; audio/capture.ts opens the microphone and the call's sound
test/                  automated tests
eval/                  the speech evaluation, with real speech on this computer
electron-builder.yml   what a build holds, for Windows, macOS and Linux
```

## Tests

```sh
npm test               # main process and shared code, with fakes: no account, device or plan usage
npm run test:ui        # Tasks, meetings, speaker review and narrow layouts with silent audio
npm run test:geni:ui   # desktop Geni workflows with simulated devices, agents, calendar and meeting media
npm run test:give      # actual desktop IPC with a test worker and loopback model, including approved Geni actions
npm run test:tasks:ui  # Sessions, Terminal, approvals, devices, task box and notices
npm run test:native    # the real main process and window with an isolated profile and the OS keystore
npm run test:tray      # the tray, closing to it, quitting during a call
npm run test:notice    # the corner notice and the tray's amber dot
npm run test:dictation:ui      # the voice bar with a fake microphone
npm run test:dictation:native  # F9 into Togle's own Windows test window (desktop unlocked)
npm run test:voices:clips      # the clips Who spoke? keeps, on public voice samples
npm run speech         # speech recognition with background noise, on this computer only
```

## Sign in with ChatGPT

Togle uses OpenAI's [Sign in with ChatGPT for open-source apps](https://developers.openai.com/siwc/token-sharing-open-source), with ChatGPT plan usage: what Togle uses counts toward your ChatGPT plan, not an API bill. **Sign in with ChatGPT** opens your browser. The first time, ChatGPT asks you to allow Togle to use your plan, and registers Togle for your account and this computer (a random host ID, nothing that identifies you). Later sign-ins reuse that registration.

- The sign-in uses PKCE and comes back to a loopback address on this computer. Togle checks the ID token against OpenAI's published keys, and checks that you allowed plan use, before any request.
- Requests go to the public Responses API (`api.openai.com/v1/responses`): never stored at OpenAI (`store: false`), streamed, and only with the fields that route accepts. Words, never sound.
- What Togle uses of your plan, and any limit you set for it, is in ChatGPT's settings: **Manage usage** opens [chatgpt.com/settings/usage](https://chatgpt.com/settings/usage).
- **Sign out** forgets the tokens here and ends the session at OpenAI. You can also disconnect Togle in ChatGPT's settings.

Tokens and API keys are encrypted with the system's keystore (Electron `safeStorage`: DPAPI on Windows, Keychain on macOS, libsecret on Linux) in Togle's data folder.

## Togle Studio

[Togle Studio](https://studio.togle.app/) is a separate app, not open source, that removes background noise from your voice in every call app, on your computer. Togle works the same without it, and never mentions it during a call.

- **Found by itself.** Togle asks your computer whether Togle Studio is installed: the program its installer puts there. An app that was removed, or a copy run from source and then closed, does not count, and one that never ran does. When Togle Studio runs, it leaves a link file in its own data folder and serves a local socket that only your user can reach. Togle reads the file, proves it with the token in it, and from then on knows whether the clean microphone is on and what it cleans. Only that state travels over the link, never audio. The protocol is in [`src/shared/microphone-link.ts`](src/shared/microphone-link.ts).
- **On for calls.** With **Turn on during calls** (Settings), a call that starts turns it on first, so the call hears the clean microphone, and turns it off again when the call ends, unless it was already on.
- **Studio sign-in.** In Settings, choose **Open Studio** and sign in with your Togle account. The local microphone connection tells Togle only whether someone is signed in to Studio.
- **What your microphone picks up.** Without it, Togle measures your microphone during calls while nobody speaks: how often the background is loud enough to hear, and short sounds such as typing. Only levels are kept, in memory. After a noisy call (at most every few days, never during one), the call's page says for how many minutes the microphone picked up room noise, with one action. **See Studio** opens its website if Studio is missing. **Open Studio** opens the installed app for setup. **Turn on noise cancellation** enables a ready installation. **Mention Togle Studio** in Settings turns that off.

**Device connections** are a development project for Togle Pro. The open-source Togle clients pair and check each request. The hosted service checks the subscription and carries encrypted messages. Device access stays out of packaged releases pending outside security review. [Development status](docs/reach.md)

The link to Togle Studio's site uses `STUDIO_SITE` in [`src/shared/microphone-link.ts`](src/shared/microphone-link.ts): studio.togle.app. Togle's own site is togle.app (`TOGLE_SITE`).

## Be upfront with the people you talk to

Togle writes down what the other side of the call says. The rules for that differ by place, and in some places everyone on the call has to agree. Togle gives you a line to tell them; use it.

## License

[MIT](LICENSE). Togle Studio is not part of this repository and has its own license. Third-party components keep their own licenses, listed in [resources/licenses](resources/licenses) and in each package under `node_modules`.
