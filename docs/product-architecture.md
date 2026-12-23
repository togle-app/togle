# How Togle is built

Togle’s desktop opens on **Tasks**. **Agents**, **Inbox**, **Meetings** and **Settings** complete its navigation. The global shortcuts are F9 for Talk, F8 for Show and F10 for Task. This guide covers the app components, local storage and what Togle shares with AI services.

## Processes

- **The main process** (`src/main/index.ts` and the modules beside it) owns everything that touches the system: keys, files, accounts, speech recognition, the agents' programs.
- **The window** (`src/renderer/src`, React) draws the four screens. It reaches the main process only through the bridge in `src/preload/index.ts` (`window.togle`, typed in `src/shared/api.ts`). The window and the main process share types and plain functions through `src/shared`.
- **Desktop notifications** on Windows use Notification Center (`windows-notices.ts`). With previews enabled, Windows receives the agent and task names and a short result or request prepared on this computer. With previews hidden, it receives the request type or activity counts. Activation uses an opaque ID mapped to task keys in the local profile, so a click also works after restarting Togle. On macOS and Linux, task and call notices use capture-protected corner windows (`notice-window.ts` and `call-notice-window.ts`).
- **Small windows** include the voice bar (`dictation-window.ts`), call strip (`call-strip-window.ts`), F10 task box (`task-box-window.ts`) and F8 overlay (`show-window.ts`). They are hidden from screen capture. The task box and overlay take keyboard input.
- **Helper processes**: Parakeet and Whisper hear speech (`stt/parakeet-worker.ts`, `stt/whisper-worker.ts`), and a third tells voices apart (`stt/voice-worker.ts`). Each runs in an Electron utility process, so a crash in native code doesn't take Togle down.
- **Programs Togle starts or answers**: the coding agents (below), and the `togle` command (`cli/`).

## Voice

F9 starts and stops dictation (`dictation.ts`). The voice bar's page records the microphone; `dictation-speech.ts` hears it with this computer's speech recognition and, when the person has an AI plan signed in or a key added, has it clean up the words (the quick model, low effort). With neither, the words go in as heard. `dictation-target.ts` types the result into the box the person was in, through a helper that checks the same window and box are still there first (Windows); elsewhere it offers Copy. A terminal gets the words as one line; a window that runs as administrator, which takes no typing from Togle, gets them on the clipboard. The word list and recent dictations are kept per account (`dictation-vocabulary.ts`, `dictation-history.ts`).

F8 Show (`show-window.ts`) remembers the original input on keydown. Releasing the shortcut starts dictation and freezes the display under the pointer. A completed crop selects the red arrow tool. The second press finishes the PNG and dictation. Togle Chat attaches the saved image and inserts the transcript in the draft. When the field is unavailable, the voice bar retains the screenshot and transcript and copies them in one clipboard write. The clipboard contains the PNG, rich text with the image and transcript, and plain text with the saved file path and transcript.

## Meetings

A call can be detected in a desktop app or browser tab. Windows uses UI Automation in `meeting-windows.ps1`. macOS uses the Accessibility API and needs Togle's Accessibility permission. Linux uses the desktop's AT-SPI service. An unlisted app or site can qualify through recognizable hang-up and microphone controls. The reader reports the app category, a locally hashed call identifier and the control state. A confirmed departure ends the notes. Muting, silence, and unavailable controls keep the meeting open. If a browser hides the mic control on a different tab, Togle pauses the local microphone and keeps the other side until it can read the control again.

The reminder, keyboard shortcut, and Write down now all ask the user to confirm that participants agreed before Togle opens either audio input. The old Always preference displays a reminder. Linux can also offer notes from PulseAudio or PipeWire activity and browser titles through `wmctrl` on X11 and XWayland. macOS can use Core Audio activity and browser window titles when screen recording is allowed. For in-person or unrecognized calls, use Write down now and Stop. The live screen provides a manual mic control for those calls.

The window's `audio/capture.ts` cuts the microphone and the computer's sound (the other side of the call) into pieces of speech. `hearing.ts` turns them into live captions and transcript lines on this computer, with Parakeet first and Whisper for unclear speech. `ongoing-call.ts` keeps the call: the lines in the order they were said, the microphone's copy of the other side taken out, the voices and their names, the moments marked, and whether the person told the others. `stt/voices.ts` tells the voices apart; a voice is remembered across calls only when the person turns that on (`stt/voice-memory.ts`).

The call is saved as it goes (`call-file.ts`), encrypted, so a crash or a restart doesn't lose it. Once saved, it is in Meetings (`call-sessions.ts`, encrypted, one file per call). After the call:

- **Who spoke?** (`shared/confirm-names.ts`) asks about the voices it isn't sure of, with a short clip of each. These short clips use `confirm-sound.ts` and are encrypted. They are deleted once the names are answered or skipped, or the next day at the latest.
- **Notes**: `meeting-notes.ts` sends the transcript, the marks and the person's own notes to their AI and keeps the notes it writes; `call-titles.ts` names the call the same way. Nothing goes to an AI during the call.
- **Agents on a call** (`call-agents.ts`): which agent tasks are connected to which call is a plain file of task keys and times (`call-agents.json`), kept under the call's key, which exists before the call starts. **Send what was said** and **Give to an agent** write the call as a plain text file in `shared-calls` (as it stands then, each time) and tell each selected task where it is in one fixed line (`callMessage`). A finished call can also go to a saved conversation using the same handoff as a to-do. A new task starts with the same line and asks before it runs anything (`asks`, for Claude Code and Codex). It goes with the call, or after 14 days.

## Agents

Each coding agent has an adapter in `src/main/runners/`. The hub combines their tasks, status and pending requests. The desktop uses `node-pty` to display an agent's own interactive screen.

- A local desktop Codex session runs the Codex CLI with `--no-daemon` on its primary terminal. Reopening an existing thread uses `resume` with its original thread ID and profile. Chat reads that session's history and sends replies to the same CLI. Codex still supplies short-lived local app-server commands for metadata and account operations. No extra server needs to be installed or managed. Closing the desktop ends its local terminal processes. Dev can reopen the thread on the next launch without submitting the prior prompt.
- Claude Code uses its background sessions and `claude attach`. A local hook with a per-task secret receives permission requests. Togle keeps the hook address between runs so it can hear a session that outlives the desktop.
- Hermes uses its gateway sessions and `hermes --tui`. Togle reads the terminal title to classify activity. Added agents can use ACP, or run directly in a terminal.

Each adapter maps supported activity into the [shared chat format](chat-standard.md). A status update replaces the current working line. The final answer stays in the conversation. Questions, permissions and errors stay actionable in their own right. An agent that exposes only a terminal keeps its native screen.

Togle shows the full command before allowing a one-time approval, with a warning for risky requests. The user can open the owning session to review anything that the list cannot safely display. `attention.ts` drives notices and the tray indicator. Agent setup and sign-in stay in **Settings → Agents**.

The `togle` command reaches the running Togle through `channel/`: a local named pipe (a socket file elsewhere) where both ends prove they hold a secret kept in Togle's data folder. `runners/claude-sessions.ts` lists Claude Code's own sessions for Tasks. It reads the start and end of each session file and removes keys and passwords from titles.

Each agent keeps its own sign-in. Togle can use the configured AI for grouping and for [Geni](geni.md).

## Geni

The desktop owns the manager, its permissions and schedules. The renderer opens one panel with two modes. The mobile tab connects to one explicitly authorized desktop over Reach. Both clients use `shared/geni-client.ts`. The phone protocol excludes live and post-call context, media, calendar authorization and permission grants.

`main/geni/workspace.ts` reads runner state and shared desktop reports. `brain.ts` answers progress requests directly from evidence. For model requests, `tools.ts` selects operations from `shared/geni-operations.ts`. Changes become proposals. A separate user action binds the intended target, revision and current permissions. `jobs.ts` checks the approved destination, sources, schedule and allowance before starting a worker. The desktop records a dispatch before delivery to avoid replaying a possibly successful request on restart.

`main/geni/spaces.ts` binds each manager to the desktop’s AI sign-in or named API connection. The default manager follows AI settings, including the account assigned to each model task. A named workspace pins one source for all tasks. Switching changes the selected client while other authorized workspaces continue to run. A phone selects its own workspace and sees counts only for workspaces that allow it. Changing a context invalidates drafts, pending replies and cached history. The registry and profile list stay on the desktop.

`main/runners/profiles.ts` gives each additional Claude Code or Codex profile a separate configuration folder and runner ID. `signins.ts` binds known session origins to an account reference. Workers use allowlisted public status fields to compare sign-ins. They recheck the active sign-in at dispatch. The local queue, remote reply outbox and receipts preserve reviewed account constraints across deferral. Verified matches share a capacity group, while weaker signals need an explicit usage link. Agent and workspace display names carry no authority.

`main/geni/learning.ts` keeps bounded observations inside the workspace’s encrypted store. It learns from deliberate choices and completed checks, ranks relevant workers and reads, and suggests meeting defaults, skill drafts or schedule changes. `shared/geni-memory.ts` selects up to five applicable preference hints. Togle uses the normal review and dispatch path for approved suggestions. A disabled learning switch stops recording and applying choices. Learned patterns expire after 90 days. See [What Geni learns](geni.md#what-geni-learns) for the thresholds and deletion controls.

During a meeting, `main/geni/media.ts` handles display selection and screenshot previews in the main desktop window. F8 uses the meeting capture flow. A separate consent starts `audio/meeting-recording.ts`, which mixes active inputs and streams audio to `main/geni/clips.ts`. Explicit recordings are independent of speaker confirmation. The minimized strip can end a clip while notes continue.

## Tasks

The [Tasks workspace](prototype/README.md#tasks) starts from saved personal and shared tasks. Linking a session adds its conversation, device and account to the task. Sessions without a task stay in **Agents**. Desktop watches `to-do.md` for outside edits. The phone also keeps a local checklist for the signed-in account. Both clients use `src/shared/task-list.ts` for ordering, filters and review states.

**All** groups work by what needs attention. A new question or decision brings a task to the top of its group without changing the selected chat. An agent that starts or finishes work keeps its place. Streaming text, polls, the clock and device reconnects leave the order alone too. When a device goes offline, its open work remains visible with an Offline label. The list respects reduced motion. **Suggested** and **Scheduled** keep their own searches and actions.

During work the dots on the status ring stay fixed while the solid stroke rotates. One temporary line shows the latest progress. The final answer stays in the conversation. **Ready for review** leaves the task open until the user chooses **Mark as done**. **Undo** and **Reopen task** return it to **Important**.

Project tags use the last folder name, matched case-insensitively across hosts. Two unrelated folders with the same name can appear under one tag. Selecting a device narrows the results. Session identity, commands, account permissions and files always use the original device and task key. The tag neither links folders nor grants access.

**Open agent** switches from the selected conversation in **Tasks** to its terminal in **Agents**. **Open task** returns to the linked conversation and its draft. Desktop keeps the same session component mounted and hides the inactive view from input and accessibility. Mobile uses the same device and task key across the two tabs. Saved conversations keep their Continue or Take over step. A missing permission never opens an unrelated shell.

**Agents** groups sessions by device and project and includes device management. **Agent usage** combines exact measurements from connected devices that share usage. **By agent** groups profiles by program. Seven-day and all-time counters are separate, costs stay in their own currencies and estimates remain identified. Limits belong to individual accounts and are never added together. A device that stops sharing drops out of the total.

## Settings and accounts

`settings.ts` validates `settings.json` on load. `auth/accounts.ts` manages separate ChatGPT profiles, each with its own local sign-in, provider and usage. `auth/api-connections.ts` stores named API and local model connections and encrypts keys separately. A model change preserves the connection identity. An API key replacement gets a new random generation. The desktop prevents automatic removal of a connection still needed by a workspace. Adding a connection leaves the default unchanged.

Claude Code and Codex manage their own sign-ins. Togle can open their sign-in flows in separate configuration directories. `agent-store.ts` keeps each meeting agent and its transcription vocabulary.

The optional Togle account in Settings → Accounts is the same account as Studio. Togle asks the shared account service to email a code and stores the resulting session on this computer. A signed-in user can join or leave the Togle Pro waitlist explicitly. Local tools work signed out. Pairing devices is a separate, development-only action.

## What is kept where

In Togle's data folder (`%APPDATA%\togle` on Windows):

| What | Where | How |
| --- | --- | --- |
| Calls | `call-history/` | encrypted, one file each |
| The call going on | `call.bin` | encrypted, picked up again for 3 days |
| Additional agent profiles, folder choices and session account references | `agent-profiles.bin` | encrypted |
| Workspace names, manager bindings, membership and selected workspaces | `geni-spaces.bin` | encrypted |
| Geni settings, chats, learning, schedules, grants and reports | `geni.bin` or `geni-<namespace>.bin` | encrypted |
| Calendar connections | `geni-calendar-*.bin` | encrypted |
| Explicit meeting recordings | `meeting-clips.bin` and `meeting-clips/` | encrypted index and authenticated audio chunks |
| Clips for Who spoke? | `confirm-sound/` | encrypted, a day at most |
| Calls given to an agent | `shared-calls/` | plain text, 14 days at most |
| Remembered voices | `voices/people.bin` | encrypted, only when turned on |
| F8 pictures | `pictures/` | PNG files |
| The to-do list | `to-do.md` | plain text |
| Togle account session | `studio-account.bin` | encrypted with the system keyring |
| AI sign-ins and keys | `chatgpt-auth.bin`, `accounts/`, `connections/` | encrypted |
| Settings | `settings.json` | plain text, no secrets |
| Agents' task names and records | `runner-titles.json`, `runner-tasks.json` | plain text |
| Task group headings and order in Devices and projects | `runner-subjects.json`, `runner-groups.json` | plain text |
| Pictures pasted into an agent's screen (a screenshot), for the agent to attach | `pasted/` | image files, deleted after a week |
| The channel's secret | `channel/` | a file in the person's own folder (on Mac and Linux, readable by their account alone) |

Speech recognition, the models Togle downloads, is kept apart from the data (`%LOCALAPPDATA%\togle\speech` on Windows).

"Encrypted" means with the system's keystore, through Electron's `safeStorage`. Without one, Togle doesn't write those files in plain text: it doesn't keep them.

## What goes to an AI

- After a call: its words, marks and the person's own notes, to the AI the person set up, for the notes and the title.
- With dictation cleanup on: the dictated words, to the same AI.
- When sorting by subject is enabled in **Settings → Agents**, `subjects.ts` sends task names, the first line of each request with likely secrets removed, and folder names to the configured AI. Togle keeps the resulting group headings. Device and project filters run locally.
- Speech: heard on this computer, always. The sound of a call or of dictation is sent nowhere.
- Geni can include preferences, session summaries, to-do items, relevant tool results and selected conversation excerpts in model requests. Optional background suggestions use changed work signals.
- Meeting help can include the private brief, transcript excerpts, notes, linked sessions, a reviewed screenshot or a snapshot of the selected display. A suggested reply remains a draft. Geni does not send recorded audio to a model.

## Tests

The README lists the test commands. `npm test` covers the main process and shared code with fakes; the window suites run the real window against a fake bridge; `npm run test:native` runs the real main process and window with an isolated profile and the system keystore.
