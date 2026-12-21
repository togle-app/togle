# Togle Native Dev

The Rust workspace develops the local session host and client described in the [migration plan](../docs/native-rust-plan.md).

## Open Native Dev

From a project folder, set `TOGLE_GHOSTTY_VT` to the verified Ghostty 1.1.0 library. Run `native/dev.ps1` on Windows or `sh native/dev.sh` on Linux or macOS from the checkout. The launcher builds incrementally, starts the local host if needed and opens the workspace. Close the window to leave its host running. Native Dev stores profile names and CLI state in its own data directory. Use an absolute `TOGLE_NATIVE_DEV_DATA` path to give a test its own directory.

In **New session**, choose **This computer**, the folder and an installed agent. Add a profile with a name such as **Personal** or **Company**. Codex has browser and device-code sign-in for that profile. Claude Code and Hermes open in their own terminals for sign-in. Use `TOGLE_NATIVE_CODEX`, `TOGLE_NATIVE_CLAUDE` or `TOGLE_NATIVE_HERMES` on the host to point to an executable outside its normal search paths. Start the host with those variables set.

Choose **Other program** to run an executable in the project terminal. Enable **Agent Client Protocol** to connect an installed ACP v1 agent. ACP Chat queues prompts and presents eligible command decisions. Its Terminal opens a shell in the same project. Closed ACP conversations retain their local Chat and draft.

For a named Hermes profile, **Start in Chat** uses the installed CLI's `hermes acp` mode. For Claude Code, install the Claude Agent ACP adapter or set `TOGLE_NATIVE_CLAUDE_ACP` to its executable on the host. Both routes use the selected Native Dev profile directory. **Start in Terminal** opens the provider CLI in the same project. [Claude Agent ACP](https://zed.dev/acp/agent/claude-agent)

**Continue** appears for a named Claude Code or Hermes Chat created in Native Dev when the adapter supports reopening its session. Togle uses the original project folder and profile directory, keeps its saved Chat and draft, and leaves uncertain sends for review. Signing in again from Togle or changing a tracked local credential or configuration file leaves the saved Chat readable and disables Continue. ACP session setup does not provide a verified billing account identity. [ACP session setup](https://agentclientprotocol.com/protocol/v1/session-setup)

The Windows launcher stages an updated host while work is active. It switches automatically once the host is idle while the Dev window is open. If you close the window first, the next launch can apply the staged update. Settings shows the active revision, waiting reason and work holding up the update. **Close terminal…** reviews one terminal before closing it. Terminals held by another window or paired device stay open. Use `native/dev.ps1 -RollbackHost` to reopen the previous compatible host with the same Native Dev data.

On Windows, the desktop and Android build caches default to `%LOCALAPPDATA%/togle-native-build` and `%LOCALAPPDATA%/togle-native-android-build`. Set an absolute `CARGO_TARGET_DIR` to choose a different cache. The Android builder reuses an existing Dev debug signing identity when moving from the checkout's cache.

To prepare a signed Native Windows host update, run `native/pack-windows-host.ps1 -Tag <release-tag> -Artifacts <artifact-directory> -Output <output-directory>`, where the artifact directory contains `togle-native-host.exe` and `ghostty-vt.dll` for the same architecture. Sign the archive and include it in the [existing release manifest](../docs/releasing.md#each-release). On the Dev computer, dot-source `native/update-windows.ps1` and call `Set-TogleNativeHost -SignedBundle <bundle> -ReleaseTag <release-tag> -Manifest <togle-update.json> -Signature <togle-update.json.sig> -Endpoint <pipe-name> -PassThru`. The installed host verifies the private copy with its pinned key before staging it. If the result is pending, `Wait-TogleNativeHost -Endpoint <pipe-name> -Revision <revision>` waits for idle.

For a fresh Windows Native Dev host, add `-Bootstrap` to that signed command and run it from a trusted Togle checkout. Use an unused pipe name and an empty Native Dev data directory. The updater verifies the copied manifest and archive with the checkout's pinned release key before extracting the candidate. The first host also verifies the same archive with its embedded key. Later signed updates use the installed host. [Windows CNG signature verification](https://learn.microsoft.com/en-us/windows/win32/api/bcrypt/nf-bcrypt-bcryptverifysignature)

To package the signed Windows desktop, add `-Desktop` to the packing command and include `togle-native-terminal.exe` for the same architecture in the artifact directory. Install the bundle with the same signed update command. When the update is pending, pass its `Revision` and `DesktopRevision` to `Wait-TogleNativeHost -Endpoint <pipe-name> -Revision <revision> -DesktopRevision <desktop-revision>`.

Run `native/start-windows-desktop.ps1 -Endpoint <pipe-name>` to open the installed desktop without Cargo. Use the same Native Dev data directory you selected at install. The launcher can recover a recorded update after an interrupted activation. To restore the previous signed client and host, run `Set-TogleNativeHost -Endpoint <pipe-name> -RollbackDesktop -PassThru`, wait for idle if needed, then reopen the desktop. Rollback keeps the same workspace.

The checkout launcher on Linux and macOS caches each host and its Ghostty library under `native/target/unix-dev-hosts` or the configured `CARGO_TARGET_DIR`. Keep the Dev window open to apply a staged host once its work finishes. Settings shows the active revision and any waiting reason. To roll back, run `sh native/dev.sh --host-revision <cached revision>` using the full cache directory name. If a host started by an earlier launcher has no cached revision, the new window can connect while it waits. Close that host using the `shutdown` command once its work is idle, and the open window can start the staged host.

On a Mac with Xcode, run `sh native/build-macos.sh <ghostty-vt.dylib> --launch` to package and open the versioned Native Dev app. It contains the desktop client, host helper and Ghostty library. A staged host switches when idle while the new window is open. Settings shows the waiting reason. If the candidate fails validation, the launcher reopens the previous bundle with the same workspace. Open an earlier compatible bundle to roll back. Set `TOGLE_NATIVE_MAC_SIGN_IDENTITY` to use an existing Apple signing identity. The default creates a local ad-hoc Dev signature. [Apple code signing guide](https://developer.apple.com/library/archive/technotes/tn2206/_index.html)

For signed Mac updates, set `TOGLE_NATIVE_MAC_SIGN_IDENTITY` to your Developer ID Application identity and use `sh native/build-macos.sh <ghostty-vt.dylib> --distribution`. Notarize and staple the resulting app, then package it with `sh native/pack-macos-app.sh <release-tag> <notarized-app> <output-folder>`. Include the ZIP in the signed Togle update manifest. [Apple notarization workflow](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow)

An installed Developer ID-signed Native Dev app provides the release verifier for `sh native/install-macos-update.sh <release-tag> <manifest> <signature> <bundle> <trusted-app> --launch`. The installer checks the signed manifest, bundle identifier, signing team, architecture and Apple distribution policy before opening the staged app. Use Apple's distribution workflow for the initial trusted app.

## Test the host

Use Rust 1.92 or later. Run Cargo from `native/` so it loads the workspace’s linker settings. The restart test launches its own host and a disposable PTY program, kills the input client and reconnects to the same process. Set `TOGLE_GHOSTTY_VT` to include the fresh viewport and scrollback checks.

On Windows, use the MSVC Rust toolchain with Visual Studio C++ Build Tools, or the GNU Rust toolchain with MinGW import-library tools. The workspace selects the bundled LLVM linker for the x64 GNU target.

```sh
cargo test --locked --workspace
```

## Open a local Dev session

On Windows, start the host in a PowerShell window. Use a distinct local pipe name for the trial.

```powershell
cargo run --locked -- togle-native-local-dev serve
```

In another PowerShell window, start a shell in the current directory and read its output. The first session on a fresh host has ID 1.

```powershell
$togleShell = (Get-Command powershell.exe).Source
cargo run --locked -- togle-native-local-dev start (Get-Location).Path $togleShell -NoLogo -NoProfile
cargo run --locked -- togle-native-local-dev input 1 'Get-Location'
cargo run --locked -- togle-native-local-dev read 1
cargo run --locked -- togle-native-local-dev stop 1
```

On Linux, use an absolute socket path such as `"$XDG_RUNTIME_DIR/togle-native-dev/host.sock"` and an executable such as `/bin/sh`. The host creates the private endpoint directory if its parent exists. After the last session ends, send `shutdown` to stop the host.

For the headless systemd trial, place the Linux `togle-native-host` release binary and the matching `libghostty-vt.so` in a temporary directory on the VPS. Use `deploy-linux.sh` with that directory and the two expected SHA-256 values. It checks the files, installs a versioned copy, and opens a private Unix socket in the user's runtime directory. If the Native Dev service is already running, it stages the new files for a later switch.

Use `sh deploy-linux.sh --activate "$incoming" "$host_sha256" "$ghostty_sha256"` to switch an idle host. Add `--wait` before `--activate` to keep the deployment running until the host is idle. Run `sh deploy-linux.sh --status` from another SSH session to see the active revision, staged revision and waiting reason. Use the host CLI’s `update-work` command to list the activity holding up the switch. The candidate starts with changes paused until its health check confirms the revision. Use `sh deploy-linux.sh --rollback` to switch back to the previous compatible revision, with `--wait` before `--rollback` if needed. Both revisions open the same Native Dev workspace in turn. Run `togle-native-host "$XDG_RUNTIME_DIR/togle-native-dev/host.sock" status` to inspect the active revision and data format. The upgrade rehearsal uses a named `TOGLE_NATIVE_DEPLOY_INSTANCE` with its own service and data directory.

If the SSH session ends during activation, run `sh deploy-linux.sh --status` to check the live revision. Run `sh deploy-linux.sh --recover` to finish recovery, or retry the deployment to recover before switching. Recovery retains the previous service until activation commits. Once activation commits, recovery keeps the new revision and its workspace edits.

Run `python3 native/tests/linux-upgrade.py "$incoming"` on a Linux system with a systemd user manager to rehearse idle activation, rollback and recovery from an unhealthy candidate in a disposable workspace.

Input receipts from this tool mean the host accepted bytes for its PTY writer. The host retains a bounded output window in memory. This Dev interface opens programs explicitly chosen by the local user.

A trusted existing Native host can check a signed installer with `verify-update <manifest> <manifest.sig> <expected-release-tag> <installer>`. It uses the existing pinned Togle release key and checks that the named installer matches the manifest’s size and SHA-256 before it is used. The command reports the verified metadata.

On the target Linux architecture, run `sh native/pack-linux-host.sh <release-tag> <artifact-directory> <output-directory>` to package the Native host and Ghostty library. Sign the resulting bundle and include it in the update manifest using the [existing release signing workflow](../docs/releasing.md#each-release). On a machine with a trusted Native Dev host installed, run `sh deploy-linux.sh --signed <release-tag> <togle-update.json> <togle-update.json.sig> <bundle>`. The installed host verifies the exact tag and a private copy of the bundle before it is staged. Add `--wait` before `--signed` to wait for the host to become idle. The same health check and rollback apply to the verified bundle.

For Linux desktop, include `togle-native-terminal` in the artifact directory and pass `--desktop` before the release tag. Sign the resulting desktop bundle and its update manifest using the same release signing workflow. Run `sh native/install-linux-desktop.sh --signed <release-tag> <manifest> <signature> <bundle> <trusted-host>` for the first install. Use the absolute path to an existing trusted Native host. For subsequent updates omit `<trusted-host>` to use the installed verifier.

Run the printed `togle-native-dev` launcher to open the selected version. The launcher stages the matching host and waits for active work to finish. Pass `--rollback` to the launcher to select the previous version, then open it normally. Both versions use the same workspace in turn.

## Open the Ghostty window

Use the Ghostty 1.1.0 shared library for your platform. The Windows x64 archive is `ghostty-vt-1.1.0-x86_64-windows-gnu.zip`. The SHA-256 of the archive used for this Dev build is `60682358c929102311e06f73581359bbf2f14deb6aa146ceb56d013755a2d7c`. Point `TOGLE_GHOSTTY_VT` at the extracted `bin/ghostty-vt.dll`. [Ghostty installation guide](https://lib.ghostty.org/vt/installing.html)

```powershell
cargo run --locked -p togle-native-terminal --features window -- $env:TOGLE_GHOSTTY_VT replay ../mobile/modules/terminal/recordings/terminal/agent-64.json allow
cargo test --locked -p togle-native-terminal --test replay -- --ignored
```

To open a live terminal, replace `replay <recording> allow` with `attach togle-native-local-dev 1` while session 1 is running. Select **Take input** to type. Use **Split terminal** to open a shell in the same folder. Enter `exit` to remove its pane. Close the window and run the same command to restore the running panes. Set `TOGLE_GHOSTTY_VT` before starting the host to make it own the screen, answer terminal queries and provide a fresh viewport when a client reconnects.

## Start a Native Dev Codex session

To use the CLI diagnostics, set `TOGLE_NATIVE_CODEX` to the absolute path to the Codex executable. On Windows use the actual `codex.exe`. While the Native Dev host is stopped, sign in to a disposable profile. Start the host before running `codex-start`. Use `--device-auth` after the executable path for Codex’s device-code sign-in.

```powershell
cargo run --locked -- togle-native-local-dev codex-login Personal $env:TOGLE_NATIVE_CODEX
cargo run --locked -- togle-native-local-dev codex-start Personal (Get-Location).Path $env:TOGLE_NATIVE_CODEX
cargo run --locked -p togle-native-terminal --features window -- $env:TOGLE_GHOSTTY_VT attach togle-native-local-dev 1
```

Use the session number printed by `codex-start`. Native Dev launches Codex in read-only sandbox mode with on-request approvals. Chat keeps its pending questions, approval requests and draft in the host. Send the first message to create the provider’s saved thread, then open **Terminal** to show that thread in Codex. Chat offers **Approve once** and **Deny** when it can show the complete command and folder. Review other requests in Terminal.

To exercise the full flow with Codex and a local scripted model, build the host with Cargo and run `node native/tests/codex-live.cjs` from the repository root with `TOGLE_NATIVE_CODEX` set. The test covers two profiles in the same folder, reconnect, a pending question, an unsent draft, a linked terminal and a split shell.

## Tasks and Ask Geni

**Tasks → Scheduled** can run a job once, daily, or on weekdays. Choose the profile and project folder when saving it. **Run now** starts a separate background conversation. The picker shows installed Codex profiles and Claude Code or Hermes profiles with an available ACP adapter. Automatic Codex runs require a verified subscription and a recent included-usage reading above the host's reserve. Claude Code and Hermes schedules use the selected profile's configured model and billing. An interrupted run stays in the job's record for review.

Open a task to link a saved agent conversation or remove the task. Removing the task leaves its linked conversations available in Agents. A link opens the conversation from either the Open or Done list. To import a copy of a Markdown checklist, use the local host command `import-tasks <absolute-path> --preview`. Use `--apply` to add its checkboxes and keep their original agent references. A task links to a copied conversation once the original profile and thread both match. Importing the same copy again leaves existing edits and link choices intact.

With the host stopped, use `export-workspace <absolute-new-file>` to copy task links, schedules and meeting records. Use `restore-workspace <absolute-file> --preview` to inspect the copy, or `--apply` with an empty Native Dev workspace. Restored schedules and meeting preparation sharing start paused. Keep the matching session and profile stores available for linked conversations and scheduled jobs.

For a rollback to the Markdown checklist, keep the original checklist copy and export a Native workspace baseline just after importing and linking its tasks. With the Native host stopped, run `togle-native-host <endpoint> prepare-task-rollback <native-baseline> <original-checklist> <current-checklist-copy> <new-checklist>` with absolute paths. Review the generated checklist before switching. It merges independent title and completion edits, preserves existing row IDs and links, and assigns stable checklist IDs to new Native tasks that have only a title and checkbox state. It carries over removals when the row has a stable ID in the baseline and the copied title, checkbox and link still agree. Keep the Native workspace copy with those IDs for future recovery. The result also flags changed schedule and meeting data. Notes and link changes, conflicting edits and other workspace records need separate recovery before switching stores.

Use `import-agent-profiles <absolute-file> --preview` to review a JSON copy of the previous installation's named profiles, then `--apply` while the Native host is stopped. The imported Codex and Claude Code profiles keep their names and IDs and use separate Native Dev sign-ins.

Copy `agent-profiles.bin` and the installation's `Local State` file, when present, into a private temporary directory. Run `electron native/tools/export-legacy-profiles.cjs <absolute-bin> <absolute-new-json> "Togle Dev"` as the OS user who owns the original installation. Use its actual app name for the final argument. The export contains profile names and IDs.

Use the companion `export-legacy-schedules.cjs` with a copy of `geni.bin` for jobs assigned to local Codex profiles with an identifiable project. Import the profile names first, then run `import-legacy-schedules <absolute-json> --preview` or `--apply`. The preview counts jobs that need review, including jobs assigned to a remote device. Imported jobs are paused and use the selected Native Dev profiles.

For saved Chat, run `node native/tools/export-legacy-conversation.cjs <codex|claude|hermes> <profile-id> <absolute-transcript-copy> <absolute-export-file> [absolute-project-directory]`. Use a copied Codex rollout or Claude Code JSONL file, or a copied Hermes session JSON export. Run `togle-native-host <endpoint> import-legacy-conversation <absolute-export-file> --preview` to check the thread, then use `--apply` while the Native host is stopped. The local archive uses the original thread and message IDs and opens a project shell in the saved folder.

While the original Dev conversation is open, choose **Manage session → Export draft and receipts**. Add `--window-copy <absolute-window-copy-file>` to the export command above. The exporter checks that both files belong to the same agent, profile and thread. It includes PNG and JPEG images attached to the draft and pending sends when their files are still available to that window.

The exporter also copies embedded PNG and JPEG images from earlier messages in supported transcripts. To include locally referenced images, copy the intended files into a directory and use `--image-directory <absolute-directory>`. The exporter reads matching filenames only from that directory and reports images it could not recover. Imports support up to four images per message, 8 MB per image, 16 MB from the window, and 32 MB of images per combined transcript and window copy.

Use **Save copy** in Native Chat to recover an archived image. Staging a copied Codex session gives its draft and unconfirmed messages separate working files. Imported pending sends stay unconfirmed for review. An existing archive can receive missing images, its draft and its receipts before promotion. Receipts lost before export are outside this handoff.

To continue an imported Codex conversation, stop the original session and keep a private copy of its rollout under its original filename. Import the matching profile name and ID. With the original installation's copied `agent-profiles.bin` and `Local State` together, export its saved account binding, then stage the copied rollout while the Native host is stopped.

```text
electron native/tools/export-legacy-codex-owner.cjs <absolute-agent-profiles-copy> <absolute-owner-export> "Togle Dev" <original-profile-id> <original-thread-id>
togle-native-host <endpoint> stage-legacy-codex <native-session-id> <absolute-owner-export> <absolute-rollout-copy> --preview
togle-native-host <endpoint> stage-legacy-codex <native-session-id> <absolute-owner-export> <absolute-rollout-copy> --apply
```

Sign in to the original account and workspace in the Native profile, then choose **Continue**. The host compares the selected Codex identity with the saved binding before opening the rollout. Use the archive for conversations with missing or email-only bindings. Native Dev keeps the archive and resume data separately, so earlier hosts can still show the archive. The staging command holds the Native data lock and preserves the local task link, draft and uncertain messages in the copy.

To continue an imported Claude Code conversation, stop the original session and use its copied JSONL transcript. Install Claude Code and its ACP adapter on the host. Import the original profile, sign in to the same Claude account and organization, and stage the transcript while the Native host is stopped.

```text
electron native/tools/export-legacy-claude-owner.cjs <absolute-agent-profiles-copy> <absolute-owner-export> "Togle Dev" <original-profile-id> <original-thread-id>
togle-native-host <endpoint> stage-legacy-claude <native-session-id> <absolute-owner-export> <absolute-transcript-copy> --preview
togle-native-host <endpoint> stage-legacy-claude <native-session-id> <absolute-owner-export> <absolute-transcript-copy> --apply
```

Choose **Continue** in Chat. The host checks the recorded account and organization against `claude auth status --json` for the selected profile. It verifies the original project path and waits for the adapter to replay a saved user message from that thread. The Native draft and pending sends stay available for review. Use **Save copy** to recover a copied draft image before removing it to send text in ACP Chat. Conversations with no verified binding or replay stay available as archives. [Claude Code CLI reference](https://code.claude.com/docs/en/cli-reference) · [ACP session setup](https://agentclientprotocol.com/protocol/v1/session-setup)

**Ctrl+Shift+F10** opens quick task entry while Native Dev is running on Windows. On Linux and macOS, use the shortcut inside the Native Dev window with **Ctrl** or **Cmd** respectively. Send to an existing Codex session or start one with a named profile. The draft stays in the box if the session fails to start.

On Linux desktops with the Global Shortcuts portal, **Settings → Enable system quick-task shortcut** lets the desktop register the shortcut. The Notification portal can open Ask Geni from an alert. On macOS, the Togle menu bar item opens the workspace, Ask Geni and quick task entry.

**Ask Geni** shows active agent questions and approvals. Reading an alert clears its unread badge. **Answer** or **Review** opens Chat and moves keyboard focus to that request. The alert disappears after the request resolves.

Connect an OpenAI API model in **Settings** to ask Geni open-ended questions. Native Dev saves the key in the system credential store. Type `/` for setup skills. **Connect profile**, **Email**, **Slack**, **Jira** and **Calendar** open the corresponding setup forms. Confirm the named worker that already has the service's authorized MCP connection. You can choose a different profile for each service. Choose automatic checks during setup to schedule them after the first successful check verifies the service account. The host publishes ACP reports after a completed turn and a valid structured response. [ACP prompt turn](https://agentclientprotocol.com/protocol/v1/prompt-turn)

Choose **Codex subscription** in the AI connection settings to use a named Codex profile for Ask Geni. The host verifies the account and requires Codex to confirm an isolated thread before sending the question. Meeting Chat and voice use the OpenAI API connection.

## Meetings and microphone clips

Open a calendar event or create a meeting. Select the agent conversations and inbox reports to use for preparation, then choose the profile that should prepare it. **Ask Geni** keeps a private conversation with that meeting. You can choose whether to include the preparation sources.

To let the phone trigger another preparation, enable **Allow paired devices to prepare this meeting** on the host after preparing that calendar event. The phone needs Calendar and Agent Setup access, plus access to any Chat or Inbox sources in the preparation. If a source changes, review the selection again on the host. Review the new preparation before sharing its excerpt. Open Togle on your desktop for the meeting’s Geni conversation, recording and live captions.

Build a voice-enabled Windows desktop with `native/dev.ps1 -Voice`. On Linux or macOS, use `TOGLE_NATIVE_VOICE=1 sh native/dev.sh` with the platform audio dependencies installed. In Chat, **F8** opens screenshot review and crop. Hold **F9** to dictate with a configured OpenAI connection. Release it to transcribe into the draft.

Use **Meeting audio** after participants agree. **Start recording** saves microphone audio locally. **Start with live captions** streams microphone audio to OpenAI. Pause or stop from the recording controls. Closing the window stops capture. Capture continues across two-minute clips while recording space is available. The host encrypts recoverable clips and transcripts using the system credential store. Use **Play** to listen on the host. Choose whether to include a transcript when asking Geni about that meeting.

On Linux, run `python3 native/tests/linux-audio.py <voice-enabled-host>` with PulseAudio tools, the ALSA Pulse plugin, D-Bus and GNOME Keyring installed. The fixture uses a private session bus, virtual input and output, and generated tones to check recording, pause, window disconnect, recovery and playback. Physical microphone permissions and live provider transcription still need interactive checks.

Build a headless Linux host with `--features reach-setup,agent-install,geni-api` to configure an AI provider on it. Run `togle-native-host <endpoint> geni-ai-connect <model-id>` with the OpenAI API key on redirected standard input. The headless host seals the credential using its private user key.

## Device enrollment

Set the Native Dev host's `TOGLE_NATIVE_ACCOUNT_URL`, `TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY` and `TOGLE_NATIVE_RELAY_URL` from the Dev account service configuration. Open **Settings → Devices** to sign in by email. Create your device group on its managing computer, then choose **Invite a device**. Paste the invitation on the other device and review the displayed name and role on the managing computer before approving. The host keeps the resulting credentials and device book encrypted under the Native Dev data root.

Save the recovery key from the managing computer somewhere private. On a fresh computer, sign in to the same Togle account and use **Recover a device group**. Save the rotated recovery key and issue new invitations. A device with an existing membership uses **Pair with replacement** and verifies the recovery proof against its saved group before saving the new membership.

Set `TOGLE_NATIVE_SHARED_FOLDER` to the absolute project folder this host can share. Paired devices can read session reports for that folder. In **Settings → Devices**, allow Chat and approvals for the phone that needs to respond. Terminal access has a separate switch. Revoke it to stop the phone's terminal lease. The Native phone shows one pane at a time.

Use **Allow Chat and approvals** for a paired computer that needs to reply, answer a question or decide a command. The sharing host checks the grant and request before accepting the action. Paired desktop Chat shows host and agent delivery receipts. The local Native host keeps encrypted drafts and unresolved replies across restarts when the sharing host can verify the conversation's provider identity. An unresolved reply keeps its delivery state until a matching receipt arrives or the user copies and clears it. Peers that supply only a session number retain drafts within the current window.

In native mobile Chat, use **Attach image** to pick one PNG or JPEG before sending. A Native host offers uploads for running Codex sessions with Chat access. The draft keeps the image during backgrounding and can be edited again after a definite rejection. An uncertain send stays visible until the agent confirms delivery or you discard the local image.

In **Agents**, use the device picker to browse shared sessions and read Chat from a paired computer or server. Start local sessions under **This computer**. On a paired host, **Allow agent setup** lets the selected device see installed agents, add named profiles and start a session in the shared project. Codex sign-in shows a device code for approval in ChatGPT on the device you are using. Enable device-code authorization in your ChatGPT account if prompted. Account credentials stay on the host.

Use `devices`, `device-code`, `device-verify` and `device-join` with the local host CLI for enrollment on a headless host. Use `device-rejoin` for an invitation from a verified replacement computer. Verification codes and invitations are read from redirected standard input. After enrollment, `device-agent-access <device-id> on` enables agent setup for that device. Use `off` to revoke access and cancel a pending remote sign-in. A headless installation can read its configuration from the Native Dev data directory's `reach.env`.

On headless Linux, a new enrollment keeps its encryption key in a private file under `${XDG_CONFIG_HOME:-$HOME/.config}/togle-native-dev-keys`. Keep access to that directory restricted to the host user. Preserve the key separately when backing up the device records. The deployer checks that the candidate host can open this credential store before switching revisions.

`cargo test --locked -p togle-native-reach` checks signed membership, invitation proofs and encrypted records with fixture identities. With the repository's JavaScript dependencies present, run `cargo test --locked -p togle-native-reach opens_a_record_from_the_existing_typescript_responder -- --ignored` for the existing-client wire check.

## Replay on Android and iOS

Build the Android replay on Windows with Android SDK Platform 36, Build Tools 36.0.0, the NDK, JDK 17 and the Ghostty 1.1.0 library for the selected ABI. Use x86‑64 for LDPlayer and ARM64 for a compatible physical phone. The replay uses its own Android package, `app.togle.native.dev.replay`. The script finds Gradle 9.4.1 in the local wrapper cache or downloads the verified release to the Native Dev build cache. Pass `-Gradle` to use an existing installation.

```powershell
./android-replay/build.ps1 -Sdk $sdk -Ndk $ndk -Jdk $jdk -Ghostty $androidGhostty -Abi x86_64
```

Add `-Workspace` for the paired Android app. It uses `app.togle.native.dev`. With the local Dev account service and relay, use ADB reverse for ports 55431 and 18787 in LDPlayer. The loopback fixture in `native/tests/reach-live.mjs` checks folder scope and grant revocation with disposable accounts.

Build with `-Fixture` and install the resulting `Togle-Native-Dev-Fixture.apk` to run the LDPlayer pairing test. The fixture uses `app.togle.native.dev.fixture` and starts with fresh app data for each run. The paired workspace uses its own app storage on the same emulator. Set `TOGLE_NATIVE_TEST_CLIPBOARD=1` to exercise copy and paste with the emulator clipboard. Set `TOGLE_NATIVE_TEST_CHAT_RECEIPTS=1` to exercise a phone reply queued behind an agent decision and follow it through delivery.

The Android app uses GameActivity for the Rust window and Android text input. AccessKit exposes the UI to Android accessibility services. The Dev APK retains its package ID and signing key during this activity change. [GameActivity integration](https://developer.android.com/games/agdk/game-activity) · [AccessKit](https://github.com/AccessKit/accesskit)

Set `TOGLE_NATIVE_TEST_PREPARATION=1` and point `TOGLE_NATIVE_CODEX` at the installed Codex executable to check preparation from the phone through a scripted local model.

Native phone drafts are stored in encrypted app storage with the paired account and device. Switching between Chat and Terminal for the same session keeps the existing device connection. Phones with the host's Chat grant can open earlier messages for shared conversations. Revocation clears those pages on refresh.

**Update required** means the app and host use different protocol versions. Update the app or selected host, then check again on desktop or refresh the host list on the phone. The app checks compatibility before sending changes.

In the phone's Terminal, tap **Select** and then tap a row or drag over several cells. **Copy** puts the selected text on the system clipboard. **Paste** inserts a single line of plain text. Press **Enter** when you're ready to submit it.

Enable **Share project Tasks** for a paired phone from the host's **Settings → Devices**. The phone can read titles of tasks linked entirely to the shared project and the status of that project's scheduled jobs. It can refresh Tasks and returns to Agents if the grant is withdrawn.

Inbox and Calendar each have their own project-sharing grant. The phone reads the resulting project reports. A phone with both Chat and Terminal access can also receive a separate session YOLO grant. The active phone terminal lease controls that permission.

On an Apple Silicon Mac with Xcode, pass an iOS simulator build of the Ghostty 1.1.0 library to the replay packaging script. Give the script a simulator device ID to install and launch it there. Use the `workspace` mode for pairing, calendar and meeting preparation.

To build for a physical iPhone, pass the device build of the library and use `build-ios.sh <dylib> <device-id> workspace device`. Set `TOGLE_NATIVE_IOS_SIGN_IDENTITY` to an Apple Development identity and `TOGLE_NATIVE_IOS_PROVISION` to a development profile for `app.togle.native.dev.ios` that includes the device. Use an empty device ID to package without installing. [Apple device command line](https://developer.apple.com/documentation/xcode/interacting-with-devices-using-the-command-line) · [Apple provisioning profiles](https://developer.apple.com/documentation/Technotes/tn3125-inside-code-signing-provisioning-profiles)

```sh
rustup target add aarch64-apple-ios-sim
sh android-replay/build-ios.sh "$ghostty_ios_simulator" "$simulator_id"
```

Pass `workspace` as the third argument to build the paired iOS app. The packager uses the Dev account URL, public key and relay from `.env.dev` or local `dist-dev/services.env`. You can also set `TOGLE_NATIVE_ACCOUNT_URL`, `TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY` and `TOGLE_NATIVE_RELAY_URL` for the build.

The Native Rust Dev workflow runs `bash native/tests/apple-runtime.sh ios <output-folder>` on an Apple Silicon runner. It uses the pinned Ghostty archive, checks that both simulator apps can initialize, and saves screenshots of the replay and workspace sign-in screen. Run the same command with `macos` to check terminal replay and reopen a live terminal after replacing the desktop window.
