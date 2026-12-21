# Togle’s native Rust migration

**Status** — Native Dev runs on Windows, TSOL and portrait LDPlayer from `build`. The [native Dev workspace](../native/README.md) documents the launchers and isolated data paths. The [current apps](product-architecture.md) remain the default in [Togle Dev](development.md).

The host reconnect test passes on Windows and Linux. Windows passed 20 consecutive restarts with a live terminal, fresh screen and independent scrollback. All 12 replay paths render on Windows and in portrait on LDPlayer. Native Android replay packages build for both x86‑64 and ARM64. The Linux trial accepted keyboard input under X11 and rendered a surface under Wayland. The hosted macOS desktop reconnect and iPhone simulator replay passed. Device input, signed Apple delivery and interactive accessibility still need release verification.

A real Codex CLI driven by a scripted model passed the question and split-pane demo on Windows. Two profiles started independently in the same folder. The test checked the Waiting count, one accepted answer, the delivery receipt, and preservation of the unsent draft while the window was disconnected. The opt-in launcher discovers local Codex, Claude Code and Hermes executables and stores display names separately from profile IDs. Named Claude Code and Hermes profiles can also use their respective ACP adapters.

The isolated Native Dev host is running on TSOL and passed a headless shell and viewport check over SSH. Native Tasks persist locally. The schedule journal advances each occurrence before starting its agent, and records an interrupted run on reopening the host. The first scheduled-job check used the Company profile in a separate Codex conversation.

On TSOL, a separate rehearsal instance rejected a replacement while a shell was running. The upgrade and rollback preserved its task, profile and schedule. On Windows, a separate instance rejected a busy switch and preserved a task link and an edit made after rollback. Both rehearsals used compatible Native Dev builds and SHA-256-verified artifacts.

A disposable headless instance on TSOL enrolled through the Dev relay using the Linux headless credential store. The phone saw the shared shell, needed its Terminal grant to type, and lost the lease when that grant was withdrawn.

The Windows upgrade rehearsal kept the active revision while a shell was open and switched automatically after the shell exited. It verified that an older retry could not activate after a newer launch superseded it. The same Settings window displayed the waiting reason and then the new active revision.

The Windows updater binds revisions and interrupted validation to their workspace. In the disposable pipe rehearsal, a different workspace could neither take over a live host nor release its validation gate. The original workspace resumed the same staged process and kept its rollback revision. For older records, the updater checks that the named-pipe server owns the requested workspace lock. [Named-pipe server process ID](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getnamedpipeserverprocessid) · [Restart Manager file owners](https://learn.microsoft.com/en-us/windows/win32/api/restartmanager/nf-restartmanager-rmgetlist)

Windows signed host bundles use the installed Native host’s release verifier and the existing workspace-bound updater. The disposable pipe rehearsal used a fixture signing identity to reject altered bytes, a mismatched release tag and an archive with an extra path. A valid bundle staged while a shell was running, then activated and rolled back with the fixture task, profile and schedule intact.

Windows PowerShell 5.1 now supports the first signed Native Dev host install from a trusted checkout. The fixture rejected altered signatures and archives, a mismatched tag, existing installations, and an unused endpoint targeting a populated workspace or legacy cache. It bootstrapped an empty workspace, then used the installed verifier for the next signed revision and preserved saved work through rollback. [Windows CNG signature verification](https://learn.microsoft.com/en-us/windows/win32/api/bcrypt/nf-bcrypt-bcryptverifysignature)

The signed Windows x64 desktop bundle installs the client, host and Ghostty together. In a disposable workspace, the installed client connected and initialized its hidden renderer without Cargo. The updater rejected an altered archive and an incompatible client, waited for an active shell before replacing the pair, and retained drafts saved both before and after the upgrade through rollback. The launcher recovered interruptions before candidate startup on both sides of the validation gate write, and adopted an already running gated host after commit. A client-only signed update kept the host process and shell running.

Settings lists sessions and other work holding up a staged host update. The desktop fixture reviewed two terminals, canceled once and then closed the selected terminal. The second shell continued accepting input. Host tests rejected a stale selection and attempts to close a terminal held by another window or a paired device. On headless hosts, the CLI can list the same active work.

The macOS bundle launcher has an idle retry, a read-only validation step and a fallback to the previous bundle. Linux rehearsals of the same launcher kept a busy shell open, skipped a superseded revision, resumed interrupted validation and preserved a saved task through rollback. Running the signed bundle and verifying Keychain access still requires a Mac.

The signed Mac update rehearsal used the installed Rust verifier with a disposable signing identity. It rejected altered archives, the wrong tag, extra paths, symlinks and a missing stapled ticket. A staged bundle replaced the fixture host after its shell exited, and rollback retained an edit made on the new revision. Gatekeeper, LaunchServices and actual notarization still require a Mac. [Apple notarization workflow](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow)

The Linux checkout launcher now stages each host with its Ghostty library. The X11 rehearsal kept a shell running after the window received a hangup, waited for an active shell before switching, recovered from an invalid candidate and reopened a cached revision through `dev.sh`.

The TSOL upgrade rehearsal kept the old revision available during a busy wait and switched after the fixture shell exited. A separate candidate crashed during validation. The deployer cleared that service's systemd start limit and restored the prior revision with the fixture task, profile and schedule intact. [systemctl reset-failed](https://www.freedesktop.org/software/systemd/man/latest/systemctl.html#reset-failed%20%5BPATTERN%E2%80%A6%5D)

The disposable TSOL systemd service also passed three interrupted activations. Recovery preserved a busy shell before handoff, restored the previous revision while the candidate was still read-only, and retained a saved edit after the candidate had committed.

The Linux deployer accepts signed Native host bundles through the existing release manifest format. A disposable TSOL service used a temporary signing identity to verify and activate a compatible bundle, defer while a shell was busy, and roll back with the fixture workspace intact. It rejected modified content, a mismatched release tag and a signed archive with an extra file before staging.

The Windows fixture checked a background inbox result and prepared a meeting using both an agent conversation and an inbox report. After restart the host returned the saved preparation and the unsent Codex draft. The native Geni panel bundles setup skills and opens the corresponding service forms. The voice feature has microphone controls and encrypted clip storage. Synthetic recovery checks passed. Physical microphone capture and live provider transcription still need interactive checks.

The Native Windows host signed in and paired through the Dev services. The phone fixture listed only the shared project, needed a separate Terminal grant to type, and lost the lease when access was revoked. The Native desktop listed sessions and read Chat from the existing desktop. The host accepted each read ticket only from the local client that requested it. Native Android on LDPlayer paired, read Chat from the existing desktop host, and closed an exited shell split before typing into the original Native Windows shell. The ARM64 Android package built. The macOS desktop and paired iOS workspace compiled for their Apple Silicon targets.

The Linux desktop test accepted keyboard input under X11 and under Weston running Wayland. The shell remained running after the window closed on both. X11 displayed six panes and delivered keyboard input to each.

The X11 terminal fixture used the accessible Maximize and Restore controls, verified the larger PTY viewport, and typed in the original primary shell after the maximized split exited. Windows compiled the same controls.

The long-Chat X11 fixture opened an earlier page and displayed agent delivery marks. A paired client could open earlier pages only while its Chat grant was active. Windows UI Automation found ten named, keyboard-focusable controls in the open Native Dev workspace.

Paired desktop Chat refreshes in place and clears its cached messages if a host stops confirming access. The Windows test covers a delayed response, a fresh response and the host withdrawing access.

Two disposable Native Windows desktops exercised an explicit Chat grant, a Codex question, ACP command approval and denial, and queued and delivered reply receipts. The receiving host rejected an expired decision and stopped accepting actions when the grant was withdrawn. When the sharing host verifies a provider conversation, the local host keeps its paired drafts and unresolved replies encrypted across restarts. The fixture restarted the sender twice, rejected stale edits, confirmed only a matching delivery receipt, and preserved the original Codex draft when a different provider thread used the same numeric session ID. Reports with no verified conversation identity use same-window drafts.

The X11 Geni fixture opened each alert at its Chat approval card and moved keyboard focus to the card's heading. It approved one request, denied the other and verified that each notice cleared when its request resolved. The desktop regression also checks that a stale alert cannot select a different request in the same session.

On X11, Orca announced the workspace navigation as focus moved by Tab. Pressing Enter on Tasks opened that page, and Orca announced Scheduled and New task. The fixture captured the generated speech through a virtual speaker. [Orca debugging output](https://orca.gnome.org/debugging)

Desktop terminal panes expose their visible Ghostty rows as named, read-only text. The Windows accessibility test checked clipped rows and columns, keyboard focus and Unicode. The X11 window exposed the same terminal text through AT-SPI and accepted keyboard input in all six panes. A narrated Windows session remains pending. [Windows UI Automation document control](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-supportdocumentcontroltype)

Live meeting support runs on desktop. The meeting’s live Geni conversation, recordings and captions are available on the desktop host. Mobile Meetings shows calendar events, can request preparation and can read preparation the host has shared. Live audio with a configured provider and Apple device packaging still need interactive verification.

The ACP fixture ran in the selected project and accepted one command decision in Chat. Task links recovered after a host restart. F8 screenshot review and F9 dictation are available in desktop Chat. Live meeting captions use an explicit capture option, and the transcript can be included in that meeting's Geni conversation. Recorded clips can be played locally.

ACP Chat shows agent-reported context use and session cost. The Windows fixture kept the reading scoped to its original conversation, ignored an update for a different thread and recovered the saved reading after a host restart. [ACP usage update schema](https://agentclientprotocol.com/protocol/v1/schema#usageupdate)

The Linux virtual audio fixture verified capture, pause, resume, and playback through the desktop audio backend. Pause closed the microphone stream, and closing the controlling window ended capture. After restarting the host, playback contained the tones recorded before and after pause. The tone played during pause was absent, and the recording stayed scoped to its original meeting. [ALSA PCM pause support](https://www.alsa-project.org/alsa-doc/alsa-lib/group___p_c_m.html)

The Windows and Linux WebSocket fixtures verified that live captions wait for the provider to confirm its transcription configuration before sending audio. Pausing clears uncommitted audio and hides its preview. Finished captions follow the order of committed audio segments, including when the provider finishes later segments first. The host waits for outstanding final captions when capture stops. [OpenAI Realtime transcription](https://developers.openai.com/api/docs/guides/realtime-transcription)

The Windows and Linux fixtures also verified that Stop flushes the final queued frames from the active desktop capture and discards frames from before a pause.

The Native phone displays linked project Tasks, Inbox summaries and Calendar results under separate grants. LDPlayer cleared Tasks after revocation. The paired agent setup flow lists installed agents and named profiles from the selected device. A Codex device-code attempt is tied to the requesting pair membership. The installed Codex CLI returned a device code from the expected authorization page in a fresh profile and accepted cancellation without storing an account. A full authorization with a disposable ChatGPT account is still pending.

The service fixture connected through the Company profile, checked the Inbox, verified the connected account and enabled the selected recurring schedule. A second setup request for the same service, profile and project was rejected. Phone YOLO has its own revocable terminal lease. The host fixture verified that revocation stopped it from approving the next command.

Tasks, service checks and meeting preparation can use named Codex, Claude Code or Hermes profiles. The Claude Code and Hermes adapter fixtures checked separate calendars with the same profile ID. An incomplete turn left the last verified report available. Hermes prepared a meeting and a recurring calendar occurrence ran once across two host restarts. A background task waited for the user's exact command decision. The X11 Inbox picker distinguished three profiles with the same display name. TSOL ran its assigned Hermes fixture once and recovered the completed occurrence after restart. Live MCP permission and sign-in rehearsals still need authorized test accounts.

The Windows copy rehearsal preserved task IDs, session links, profile assignments and schedules. Restored schedules start paused. Separate fixtures exported two account names and a local schedule from the encrypted workspace copies. The account names and IDs imported once, and the schedule stayed paused. Source stores kept their existing credentials and conversation files.

The Hermes ACP fixture kept the selected project and isolated profile environment. A phone with Chat access read a shared ACP conversation, queued a prompt and applied a command approval once. Calendar sharing can include an explicitly shared preparation excerpt. A new preparation stays private until shared again.

LDPlayer started an approved meeting preparation through a named profile and an installed Codex CLI with a scripted model. The host ran it once and kept the result private until explicitly shared. The phone displayed the shared excerpt and cleared the event when Calendar access was revoked.

Native mobile refreshes paired workspace grants when the app returns to the foreground before restoring a calendar, inbox or Chat view. The LDPlayer fixture restored a granted calendar after Home and cleared its event and controls when the grant changed while the phone was away. After the Chat grant was revoked, the fixture returned to the conversation in read-only mode without its composer or decision controls. The host still showed the pending approval. The regular signed Dev package updated in place and reopened on LDPlayer. Both iOS Rust targets passed compile and lint checks for the lifecycle code.

The managing Native Windows fixture created its own group on the Dev relay, reviewed a phone's membership, paired it with no workspace grants and removed it. The replacement computer rotated the recovery key and re-enrolled LDPlayer with a verified proof against its saved group. The expired-lease test also requires this proof.

The local archive importer preserves source thread and message IDs from copied Codex, Claude Code and Hermes transcripts. A Windows rollback rehearsal reopened all 301 messages of a copied Chat in order, with its draft and an unconfirmed message intact. Copied tasks can link to an archive with the same legacy profile and thread.

Codex migration can stage a copied rollout for the exact original profile and project while retaining the archive's session ID. Tests blocked a different user, a different workspace and an email-only binding. The installed Codex reopened a copy in the Native profile's session directory with the original thread ID and no extra model call. An earlier Windows host reopened the archive with its draft and unconfirmed message during rollback. TSOL previewed and staged a separate copy and recognized the repeated import. The identity and rollout checks used disposable fixtures. They still need a rehearsal with a signed-in test account and its original binding.

Windows and TSOL fixtures reopened named Claude Code and Hermes conversations through ACP after host restart. Each kept its original thread ID, project, profile, Chat and draft, and rejected old decisions and resumes after local settings changed. Managed sign-in also disables Continue for the earlier profile setup. ACP session setup does not provide a verified billing account identity. [ACP session setup](https://agentclientprotocol.com/protocol/v1/session-setup)

On TSOL, Codex 0.179 initially rejected its shared local socket directory because it was mode `0755`. After tightening the current user's directory to `0700`, the isolated lifecycle fixture passed with Codex, Claude Code and Hermes. [Codex socket directory validation](https://github.com/openai/codex/blob/rust-v0.179.0/codex-rs/uds/src/daemon_directory.rs)

The original Dev session menu can copy a draft and pending delivery receipts while the window still has them. The Windows rehearsal merged a window copy into an existing archive. It retained the draft and four prior delivery states across a host rollback and return to the new build, with every send held for review. The exporter requires the transcript and window copy to match by provider, profile and thread. The importer preserves edits already saved in Native Dev.

The checklist rollback command makes a detached Markdown copy. It merges independent title and completion edits and assigns stable checklist IDs to new Native tasks that have only a title and checkbox state. A task removed in Native Dev can be removed from the candidate when its original checklist ID, title, checkbox and link still match. Windows and Linux tests verified exact retries, reimport without a duplicate task, preservation of unrelated checklist edits and agent links, rejection of conflicting removals and cleanup of a task's links after an interrupted removal. Restoring a workspace preserves those IDs through writes by an earlier compatible host. An interrupted restore can resume from the matching copy. The command flags changed schedule and meeting data for review. Notes, link changes and other workspace records still need separate recovery.

Windows UI Automation exercised the Native Tasks removal confirmation. Cancel kept the task. Confirming removed it from the list and the saved workspace.

The Dev window copy includes its PNG and JPEG draft images. Native Dev can save a local copy from archived Chat. Staging a copied Codex conversation gives its resumed draft separate working files, so editing that draft cannot remove the archived copy.

Copied transcripts from Codex, Claude Code and Hermes can retain earlier embedded PNG and JPEG images. The exporter can also include referenced files from an explicitly selected copy directory. The Dev window export retains PNG and JPEG images still available to pending sends. A Native archive keeps each image with its original message and holds pending sends for review.

The Native host's paired Chat reports offer pictures only after Codex confirms the exact user message. An isolated fixture retrieved the original PNG through the existing phone protocol, verified the saved message binding, rejected a different session and stopped serving an earlier picture once Chat access was withdrawn. A fresh view-only read could still display recent messages and their confirmed pictures.

The Windows and TSOL Claude Code copy rehearsals reopened the same thread after restart and recovered its draft, picture and unconfirmed send. Both rollback checks reopened the original archive. The fixture refused a different organization, an email-only identity and an ACP response without replay from the same thread. The installed Claude Code and its ACP adapter replayed a disposable transcript without a model call. A full sign-in rehearsal with the original verified account is pending. [Claude Code CLI reference](https://code.claude.com/docs/en/cli-reference)

Native Android exposes labeled controls through AccessKit. On LDPlayer, Android accessibility actions selected Refuse and restored Allow in the terminal replay. Touch input still worked after the accessibility service disconnected. The Dev workspace APKs build for x86‑64 and ARM64 with the existing Dev signing configuration. A narrated screen-reader check and a physical ARM64 run remain open. [AccessKit](https://github.com/AccessKit/accesskit)

Android reinstalls its AccessKit adapter when eframe recreates the window. The LDPlayer fixture stayed in the same process across three Home returns. Android exposed the restored Calendar event, the Agents controls after Calendar revocation, and read-only Chat after Chat revocation. A touch on the accessible Chat navigation returned to Agents. The regular signed APK updated in place on LDPlayer, retained its pairing, and exposed the Device group control after Home and resume in the same process. The updated ARM64 APK also built. [AccessKit platform support](https://github.com/AccessKit/accesskit)

The iOS workspace and replay use the UIKit AccessKit adapter for controls, focus, and visible terminal text. The conversion tests checked Unicode text runs and selection, preserved node IDs, and rejected actions for a different accessibility tree. Both modes passed Rust checks for the simulator and device targets and ran in the hosted iPhone simulator. VoiceOver navigation and App Store signing still need device and release verification. [AccessKit for UIKit](https://docs.rs/accesskit_ios/0.3.0/accesskit_ios/)

The LDPlayer workspace kept its saved device group through a signed upgrade, rollback and reapply. Returning from the Android home screen resumed the same process. The saved group pointed to a stopped fixture host when checking the remote agent list.

The isolated LDPlayer pairing fixture verified keyboard input during sign-in and in the shared Terminal. It closed an exited split, returned to the primary pane and recorded a longer command once. The Android build filters GameTextInput's debug messages before packaging. [Android logging guidance](https://developer.android.com/privacy-and-security/risks/log-info-disclosure)

The LDPlayer clipboard fixture copied a row from a paired Terminal through Android's system clipboard and pasted it back into the remote shell. The shell ran the resulting command after Enter. A Rust test covers copying across phone-wrapped rows and preserving wide and combining characters. The iOS clipboard code compiles for the simulator and iPhone targets. [Android clipboard](https://developer.android.com/develop/ui/views/touch-and-input/copy-paste) · [UIKit pasteboard](https://developer.apple.com/documentation/uikit/uipasteboard)

Android exposes visible terminal output as a read-only text document. LDPlayer read the same shell output through accessibility before and after Home and reconnect. Select, Copy, and Paste remained available. An exited split stayed closed across reconnect. [Android accessibility guidance](https://developer.android.com/guide/topics/ui/accessibility/views/apps-views)

Native phone Chat saves the outgoing reply locally before sending and keeps it available while delivery is unconfirmed. A host-queued reply shows one tick. A provider message confirms delivery through the reply's exact ID. The paired-host fixture distinguished two identical replies, rejected duplicate dispatch, and ended access to receipt details when the Chat grant was revoked. LDPlayer displayed one tick on a queued reply and two when the same reply reached the agent.

Native mobile Chat opens paired images on demand. The signed LDPlayer fixture rendered an image-only Codex message, closed the image when the app went to the background and reopened it from the refreshed conversation. The regular APK used the tested Rust and Ghostty binaries, installed over the existing signing identity and reopened with its saved device group. The ARM64 APK was also signed. Both Android builds omit microphone permission, and the calendar fixture requested preparation through the assigned Codex profile. The iPhone and simulator Rust targets compiled.

Android can also attach an image to a reply in a paired Native Codex conversation. The signed LDPlayer fixture selected a PNG through Android's picker, displayed it in portrait, kept the draft after a foreground change and grant withdrawal, and sent it when access returned. The host delivered the exact image bytes and preserved the desktop's separate draft. The fixture also rejected view-only uploads and partial uploads whose grant was withdrawn.

iOS uses its document picker for the same encrypted attachment drafts and paired upload flow. Both iPhone and simulator targets passed strict Rust lint. The signed Android regression also passed the shared draft and upload path with the system picker. The regular signed Dev update reopened on LDPlayer with its existing device group, and the ARM64 package built and verified. The iOS picker still needs a runtime check.

The Windows workspace showed **Update required** for a host with a different local protocol and sent only read-only probes. The same window reopened the workspace after compatibility returned. LDPlayer showed the notice for an incompatible paired host and then opened a compatible host. The host rejected incompatible terminal input before dispatch and preserved the sequence number for the next compatible input. The paired version check accepts the original version 1 message format without a version marker.

The version checks also passed in the Linux release build. The TSOL Dev service activated revision `c39052f4b3e6` while idle and captured output from a disposable shell. Windows staged its candidate while existing sessions were active. The signed LDPlayer build kept its saved device group after installation.

TSOL Native Dev activated revision `d8cba922325f` with the confirmed-picture host changes and checklist recovery command. A disposable shell returned process output and its Ghostty viewport on the new revision. The Windows host candidate staged and reported active sessions as its waiting reason.

TSOL activated revision `a31df79733a1` with the new paired Chat grants and Android uploads. A disposable shell returned its process output and Ghostty viewport. Windows staged the matching host changes while active sessions continued running. The signed x86-64 Dev APK installed in place on LDPlayer and reopened with its existing device group. The matching ARM64 APK built and verified, and both packages omit microphone permission.

TSOL later activated revision `f316c0f6f835` and retained `a31df79733a1` for rollback. A disposable shell returned the same marker in its raw process output and Ghostty viewport on the active revision.

Windows Dev activated host revision `82243c49eb9e` with the updated Tasks capability. TSOL Dev activated revision `9ebb7d000511` with `f316c0f6f835` available for rollback. On TSOL the new host returned a temporary shell's marker in both raw PTY output and the Ghostty viewport. The existing LDPlayer installation reopened in portrait and exposed its saved device group.

Windows Dev activated host revision `aa68ace96003` while idle. In the paired Chat rehearsal a forced host stop also ended its Codex app-server. After restart a new app-server reopened the exact saved profile and thread, including the earlier reply, without sending another prompt. The Windows Claude copy test also opened the original conversation and preserved the draft, image and pending send with a transcript path longer than 260 characters.

On the hosted Mac, all 12 Ghostty replay paths rendered, and reopening the Native desktop preserved access to the original shell. The iPhone simulator rendered the recorded terminal and launched the paired workspace. Physical-device input, VoiceOver and signed Apple distribution remain separate release checks. [macOS runtime job](https://github.com/togle-app/togle/actions/runs/50744843114/job/156588157810) · [iPhone simulator job](https://github.com/togle-app/togle/actions/runs/50744305535/job/156586464233)

The Windows Hermes fixture reopened a Native ACP conversation after restarting the host. It required the loaded conversation ID, and an empty load response left sending disabled while retaining the Chat and draft. Imported terminal-origin Hermes conversations open as archives with a prompt to start a fresh task. Continuing an original terminal-origin thread requires the original provider store and a verified binding between the thread, workspace and inference account. Receipts and image files that disappeared before export remain unavailable. Provider sign-in, Apple device runs, physical ARM64 input, interactive accessibility, live provider audio and signed delivery remain release gates. [Windows Hermes ACP source](https://github.com/NousResearch/hermes-agent/blob/32dbc1dcda2/acp_adapter/server.py) · [TSOL Hermes ACP source](https://github.com/NousResearch/hermes-agent/blob/79445a49/acp_adapter/server.py)

**First demo** — Start a Codex session on Windows, open a PowerShell split, then close and reopen the entire Togle window while both are busy. The same two processes should still be running. Switch between Chat and Terminal, answer a queued question once, and type `exit` in the split. The split should disappear and the original agent should keep its screen, draft and working directory.

**First review** — Timebox the Windows demo and Android replay experiment to ten engineering days. At review, show what runs, list any failures and estimate the next stage from the results. This is a proposed time budget. The full migration has no committed ship date.

## What we are building

Write Togle’s host, agent adapters, data model, UI and drawing code in Rust. Ship native clients for Windows, macOS, Linux, Android and iOS, plus a headless Linux host. The finished clients will run without Electron, Tauri, a WebView, React, React Native or a bundled Node runtime.

We will keep **Ghostty** as a native dependency. Its terminal engine is written in Zig and exposes a [C interface](https://lib.ghostty.org/vt/index.html). “Rust” here describes the application code. OS entry points, platform services, speech libraries and external agent CLIs may still require their own runtimes. Leave the private account service and relay in place.

| Proposed component | Responsibility |
| --- | --- |
| Shared Rust library | Session identities, Chat records, device capabilities, task states, request IDs and versioned messages. No graphics or process launching. |
| Per-user host | Own the agent processes, pseudoterminals (PTYs), profile directories, live terminal state, permissions, queues and scheduled work. Run independently of the window. |
| Desktop app | Draw the workspace, attach to local and paired hosts, handle shortcuts and present trusted OS prompts. |
| Phone app | Display authorized sessions, keep drafts, send permitted actions and reconnect after suspension. Leave continuous work on the desktop or VPS. |
| Headless Linux build | Use the same host without a window system, GPU, microphone or desktop login. Preserve folder restrictions and process isolation. |

### How a session survives an update

1. Start one host per OS user and Togle channel. Use a user-restricted named pipe on Windows or Unix socket elsewhere. Authenticate local clients. Keep remote access on the existing [paired-device protocol](reach.md).
2. Identify a session by host, profile and provider session ID. The host owns the only writer to the agent. A window or phone subscribes to a snapshot and ordered changes. Reconnect from the last confirmed revision or request a fresh snapshot after a gap.
3. Separate **Close window** from **Stop host**. Closing the UI drops its input lease. A compatible replacement UI reconnects without spawning the CLI or replaying a prompt. Test a forced window crash too.
4. Stage host updates separately. Wait for agents, shells, pending decisions and active capture to be safe before replacing the host. Offer an explicit stop with the affected work listed. A host crash or reboot may require resuming a saved thread. Report interrupted work and never resend uncertain input automatically.

## First engineering cycle

Use one Cargo workspace under `native/`. Keep release scripts and the existing Dev launcher working throughout. The tools below are candidates for the trial.

**First change to land.** Create the workspace, a library for session events and a test that launches a disposable CLI outside the UI process. Open two clients. Disconnect the writer, reconnect from its last revision and prove that one input reached the CLI once. Run this test in Windows and Linux CI before adding graphics.

| Order | Deliverable | Evidence required to move on |
| --- | --- | --- |
| 1 | Create the Rust workspace, session event library and isolated test targets. | A clean checkout runs the fixture tests without a provider account. |
| 2 | Start a persistent host with a test CLI and real shell. Try [portable-pty](https://docs.rs/portable-pty/latest/portable_pty/) behind a small interface. | On Windows and Linux, kill the client and reconnect to the same process with its folder, output and input ownership intact. Stop cleans up descendants. A second client cannot duplicate input. |
| 3 | Wrap Ghostty and draw a terminal in a native Rust window. | Replay all 12 paths in the nine [terminal recordings](../mobile/modules/terminal/recordings/terminal), including allow and refuse at each width. Verify cell contents, cursor, colors, selection and scrollback. Run the same inputs in portrait on Android. |
| 4 | Add one real Codex adapter, Chat and terminal splits. | Pass the first demo with a disposable profile. Show the question even while work continues. A second answer is rejected. No command runs twice. |
| 5 | After the first review, build the same native trial on macOS, iOS and Linux desktop. | Verify input, accessibility and performance on the target matrix before porting the rest of each client. Publish results with the tested revisions. |

Steps 2 and 3 can proceed independently once the workspace is ready. Join them at step 4. Keep the experiment under a distinct Dev data path, IPC endpoint and test app identifier. Use synthetic histories and dedicated CLI homes. Never attach a second writer to someone’s existing session.

### Terminal and UI decisions

- **Engine.** Pin one tested Ghostty 1.x version, its headers, build toolchain and artifact checksums. The [current mobile module](../mobile/modules/terminal/README.md) uses an older Android interface and 1.1.0 on iOS. Keep unsafe calls in one Rust module and test allocation, resize, thread ownership and teardown.
- **Drawing.** Ghostty supplies [rows, cells, styles and cursor state](https://lib.ghostty.org/vt/group__render.html). Togle draws them. Prototype [wgpu](https://wgpu.rs/) for the terminal and [egui](https://github.com/emilk/egui) with [winit](https://docs.rs/winit/latest/winit/) for the surrounding UI. Draw changed rows, cache glyphs and stop repainting idle panes. Test font fallback, wide characters, combining marks, emoji, box drawing and light/dark contrast.
- **One authoritative screen.** Only the host answers terminal queries. Keep terminal bytes separate from Chat events. Send bounded updates to visible clients and resynchronize slow clients from a fresh screen. Use Togle’s versioned messages across devices because [Ghostty snapshot formats can change](https://lib.ghostty.org/vt/stability.html).
- **Phone.** Show a single pane at a time. Tapping the prompt opens the keyboard. Vertical swipes scroll history. Use a dedicated narrow view where the agent supports it, otherwise wrap the host view without resizing the desktop. Keep focus, selection and scroll position across Chat and Terminal switches.
- **Decision point.** Prove keyboard composition, screen readers, selection, clipboard, scaling, suspend/resume and graphics recovery before committing to a widget toolkit. If any fails, isolate the failing input or drawing component and retain the working client on that OS.

## Rollout after the first demo

Each stage ends with a working Dev build. Keep a capability disabled on a client until its host can validate the action.

| Stage | Work | Acceptance test |
| --- | --- | --- |
| 1. Agents and profiles | Port device discovery, installed CLI detection, install and sign-in, profile names and usage. Add Claude Code, Hermes, ACP and terminal-only programs after Codex. Preserve the [session formats](session-formats.md). | Personal and Company run in the same folder with independent sign-ins. Test zero, one and multiple profiles, expired credentials and browserless VPS sign-in. A changed account blocks resume. |
| 2. Chat and control | Port the [Chat standard](chat-standard.md), attachments, per-session drafts, queue controls, receipts, status, approvals and YOLO. Keep the primary pane attached. | A queued question appears in Chat and the Waiting list while work continues. Answering it clears both. An approval shows the exact action and accepts one decision. A sign-in still requires the person. |
| 3. Devices and Linux host | Interoperate with the existing relay, CLI and paired clients. Port invitation, recovery, revocation, sharing boundaries, headless updates and terminal control. | Connect current phone to new host and new phone to current host. Revoke control mid-request. A view-only device cannot type or approve. A phone with Chat access can decide eligible requests. Terminal input and YOLO require their own grant. |
| 4. Workspace and Geni | Port Tasks, Inbox, calendar and Meetings, then the chat-only Geni experience, skills and schedules. Keep background email, Slack, Jira and calendar sessions separate from coding sessions. | Geni opens the requested screen. A badge opens the same outstanding action as Chat and clears on resolution. Run now and recurring checks use the assigned profile. A restart cannot dispatch a recorded occurrence twice. |
| 5. Voice and live meetings | Port desktop F8, F9, F10, tray, notifications, audio capture, transcription, notes and local history. Keep speech workers isolated. Mobile supports calendar and preparation. | Prepare with several agents and use one desktop Geni session per live meeting. Verify consent, mute, pause, recording recovery and private transcript boundaries. A UI restart must never silently resume capture. |
| 6. Default switch | Prove installation, upgrades, recovery and signed delivery on each target. Retire the old runtime one platform at a time. | A fresh install, a populated upgrade and a rollback all pass. No lost drafts, duplicate jobs, changed account ownership or broadened access. |

### UX that must survive the port

- Start with the existing Togle navigation and visual design. On desktop show all splits, on mobile let the user switch between them. An extra shell starts in the agent’s folder. Exiting a maximized split restores the primary pane.
- Keep user messages left aligned and sticky within their reply section, with no extra viewport of blank space. Preserve the queue. Show one tick for host receipt and two for agent delivery. Display uncertain delivery until fresh evidence arrives.
- Keep Chat and Terminal attached to the same session. Use provider events, hooks and verified session history to identify requests. If the adapter cannot safely reconstruct a decision, guide the user to the live screen. Never turn arbitrary terminal text into permission to execute.
- Preserve [Geni’s workspace boundaries](geni.md). A grant to a phone, a service agent or a scheduled job applies only to its authorized scope. Expired requests and disconnected devices lose actionable controls. Bind YOLO to the running session and revoke it when its authorizing grant ends.

## Native acceptance checks

Use an isolated profile and a deterministic test agent. Repeat the busy-window restart 20 times with zero lost sessions or duplicate actions. Verify typing and scrolling with six panes and long Chat histories. Disconnect during a send, revoke control during review and interrupt a scheduled dispatch. Check that receipts remain accurate and stale actions are rejected.

| Target | Extra checks |
| --- | --- |
| Windows | ConPTY, PowerShell quoting, process ownership after UI exit, focus, scaling and screen reader navigation. |
| Linux desktop and headless VPS | Test desktop input under Wayland and X11. Run the host without a display. Check restricted folders, idle update and rollback over SSH. |
| macOS | Test window and host lifecycle, shortcuts, accessibility, keychain access and capture permissions on a Mac. |
| Android | Use portrait LDPlayer for rapid checks. Verify graphics, keyboard composition, selection, scrolling and reconnect on a physical ARM64 phone before release. |
| iOS | Build on macOS with Xcode. Use the simulator for replay, then verify VoiceOver, keyboard, suspend/resume, device credentials and pairing on an iPhone. |

## Deployment and rollback

1. **Develop on `build`.** Keep the current apps runnable. Add opt-in native launch targets with incremental Cargo builds. Restart only the changed client, sync changed host artifacts to the Dev VPS over SSH and wait for an idle host before switching. Show the active revision and the reason for any pending update.
2. **Rehearse on copies.** Test migration with a disposable populated profile. Preserve stable session IDs, task links, schedules, encrypted records and OS key references. Verify one active owner per profile and one scheduler per workspace. Keep the previous store intact. If a key cannot be opened, stop and offer explicit recovery.
3. **Switch one device at a time.** Start with a Windows Dev client, a Dev VPS and Android. Validate macOS, Linux desktop and iOS independently. Check that mixed-version devices reconnect with the correct sessions, receipts and permissions. Hide unsupported actions. If the protocol is incompatible, show **Update required** and block writes.
4. **Roll back safely.** For a UI-only regression, reattach a compatible native client. To return to Electron or replace an incompatible host, pause dispatches, drain work and reconcile receipts. Verify that changes since the backup can be exported and restored before switching stores. If this fails, keep writes paused and retain both copies. Recheck profile ownership and pending requests before enabling writes. Never run both schedulers during recovery.
5. **Promote separately.** Follow the [release process](releasing.md) for reviewed builds on `beta` and then `main`. Preserve the installed signing identity and app ID for each channel. Keep data, keychain entries and update feeds separate. Deliver native mobile changes in signed app builds. Maintain the existing Expo feeds for clients still using them.
