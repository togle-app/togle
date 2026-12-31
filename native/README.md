# Togle Native Dev

This Rust workspace holds Togle’s session host, the desktop window, and the Android and iOS apps. The [migration plan](../docs/native-rust-plan.md) describes the design and the open work. In this guide, the earlier app means the Togle releases from before the Rust version.

## Graphics on computers without a dedicated GPU

The session host can run without a display. The desktop uses wgpu and normally lets the operating system select an adapter, including integrated graphics. To request CPU rendering, set `TOGLE_SOFTWARE_RENDERING=1` before starting the desktop launcher or pass `--software` as the first argument to `togle-native-terminal`. A compatible software adapter such as Windows WARP or Mesa software Vulkan and a working display are still required.

Run `togle-native-terminal --check-renderer` to check the normal renderer, or `togle-native-terminal --software --check-renderer` to test CPU rendering. The command initializes a hidden window, prints the adapter type and backend, and exits without connecting to a host or opening a project. If a forced CPU check fails, remove the flag and clear the environment variable to return to normal selection.

## Open Native Dev

**Tasks** shows linked conversations, recent activity and the reply box. A working agent’s latest update appears beside the moving dots until the agent answers. **Open agent** follows the link to the terminal in **Sessions**. Use **Open task** to return to the conversation.

On Windows, a Codex session already running in the earlier desktop can keep its original terminal. Native Dev checks the writer of the exact thread and the lifetime of the process before attaching. **Manage session → Hand back** disconnects the viewer, and **Open original terminal** connects it again. A missing or ambiguous writer leaves the conversation available to read. If the connection ends, choose **Reconnect** once the original program is available. This local view leaves the original terminal size and permissions in place. It gives paired devices no extra access.

When a Windows host update has to wait for a running terminal, the new desktop can still display that computer’s external sessions with its own readers. The existing host keeps its terminals and device connections. Reopening the same build restores its window from the tray.

### Open the Windows desktop from a shortcut

From the checkout, choose an existing package in `dist-native-dev` and run `.\scripts\install-native-dev-shortcut.ps1 -Bundle <folder-name>`. Add `-SharedFolder <path>` to share a particular project directory. Without it the installer keeps the one of the existing shortcut, and `-SharedFolder ''` shares none. The installer copies that build into `%LOCALAPPDATA%\Programs\Togle Native` and adds **Togle Native** to the Desktop and Start menu. Run the installer again with another package to switch builds.

The shortcut opens the existing Native Dev workspace or brings its window back from the tray. It needs no compiler, Node, local relay, VPS or emulator to open. If startup fails, the shortcut shows an error. Desktop logs are in `%LOCALAPPDATA%\togle-native-build\logs`.

If something goes wrong in the window or it ends by itself, look in `window-notes.txt` in the Native Dev data directory, on Windows `%LOCALAPPDATA%\togle-native-dev`. It keeps the last 50 notes about panics, errors of the graphics or the window, and windows that ended without closing. The window can go on after a panic, so only a note that says “ended without closing” is about an end. A note has the time, the build, the thread, the place in the code, the functions on the way there and, when the launcher saw it, the exit code. The text of a panic can hold words from a conversation, so a note has only its kind, and only for texts from a fixed list. The same fault in one window gets one note with its first and its last time. In the log folder, `open-desktop.err` has the error output of the last start. It names the place of a panic and leaves out its text, unless `RUST_BACKTRACE` is set. `open-desktop.last.err` has the output of the last start before it that had any. A window that ran out of stack or was ended from outside gets its note at the next start.

To open directly from the checkout, run `.\scripts\open-native-dev.ps1 -Bundle <folder-name>`. Add `-Vps <SSH-alias> -AndroidUser <profile-number>` to start the local services, tunnel and previously paired LDPlayer profile after the desktop opens. Add `-CheckOnly` to check the desktop and any requested tunnel and local services without starting them.

### Install the Dev build on another computer

Clone the repository there, stay on the `build` branch and run `node scripts/install-dev-fleet.mjs --settings <file> --check`. The file has the three public `TOGLE_DEV_…` values of the shared Dev service and nothing else. The computer needs Git, Node.js 22 or later and Rust from rustup. Windows also needs the Visual Studio Build Tools with “Desktop development with C++”, and a Mac needs Xcode. No npm packages are needed. The check says what is missing, such as a compiler or a blocked script policy on Windows. Without `--check` it builds the newest commit of GitHub and installs it for your user. On an Apple Silicon Mac, `--iphone` also installs the app in an iPhone simulator. It changes no checkout, stops no session and signs nobody in. A new install shares only the folder that you choose with paired devices, not all projects.

### Read an earlier Ask Geni conversation on Windows

If the account cannot be matched, keep the conversation separate. With the owner’s approval, use a disposable copy of the earlier desktop’s encrypted `geni.bin` and its matching `Local State` in a private directory. Set `TOGLE_NATIVE_DEV_DATA` to the existing Native Dev data directory. From the checkout run the local preview with the same Windows user.

```powershell
node .\native\tools\import-legacy-geni.cjs $copiedGeniBin $nativeHostExe --archive --preview
```

Both input paths must be absolute. Check the exchange and link counts. Replace `--preview` with `--apply <review>` using the code from that preview. A second preview reports `already_archived` for a matching copy. A different conversation cannot overwrite the first. Remove the disposable copies when finished.

Open **Ask Geni → Earlier on this PC**. The Windows-protected archive belongs to the local user and Native Dev directory. It has no composer. Questions and answers stay out of model context, paired history and exports. A saved page link opens its page only when selected. **Back to chat** returns to the current account.

### Start a new session

Set `TOGLE_GHOSTTY_VT` to the verified Ghostty 1.1.0 library, then run `npm run dev` from the checkout. You can set the library path in the ignored `dist-dev/tools.env` file when using npm. The command uses `native/dev.ps1` on Windows and `native/dev.sh` on Linux and macOS. The launcher builds incrementally, starts the local host if needed and opens the workspace. Close the window to leave its host running. Native Dev stores profile names and CLI state in its own data directory. Use an absolute `TOGLE_NATIVE_DEV_DATA` path to give a test its own directory.

In **New session**, choose **This computer**, the folder and an installed agent. Add a profile with a name such as **Personal** or **Company**. Codex has browser and device-code sign-in for that profile. Claude Code and Hermes open in their own terminals for sign-in. Use `TOGLE_NATIVE_CODEX`, `TOGLE_NATIVE_CLAUDE` or `TOGLE_NATIVE_HERMES` on the host to point to an executable outside its normal search paths. Start the host with those variables set.

In **Settings → Agent profiles**, **Remove** hides a profile from the launcher. On the computer that owns the profile, choose **Restore** to bring it back or **Delete permanently** to remove it from Togle. End active sessions and move scheduled jobs to another profile first. After confirmation you can reuse the name, but you can’t restore the old profile. The agent’s own account, files and saved conversations stay on disk.

**New session → Start agent** starts Codex, Claude Code, Hermes, Grok or Antigravity CLI directly in the selected project. Antigravity uses the computer’s signed-in profile. To run another executable, open **Settings → Tasks & terminal → Start a terminal**, enter its path under **Other program** and choose **Run in Terminal**. No agent protocol setup is required.

For Grok and Antigravity, choose an entry with a profile name to get Chat and **Continue**. If you see only **Terminal only**, check **Settings → Updates** on the computer running the agents. A host update can wait for active terminals to close. Sessions already launched as plain terminals have no saved link to a conversation.

Each item in **Sessions** has one master terminal running the selected CLI. Its title identifies the provider. Use it for sign-in, commands, permission prompts and interactive editing. **New shell tab** opens an ordinary shell in the same project. On the desktop, **Split right** and **Split down** open one beside or below the pane. Each of the five possible extra shells belongs directly to the original item, even when you split another shell. Closing a shell never replaces the master.

A task created on the phone from **Manage session → Make task** points to that computer and its master session. **Open task** shows the conversation beside the task. The task and Chat share the same reply draft. With **Open agent** you can return to your previous shell. Sessions with the same name on one computer have numbered labels in the picker. Names and tab positions never determine where a command goes.

On the desktop, click a pane and type. The first key takes the input from a phone or another window that nobody is typing in. On a phone, tap the screen or **Open keyboard** to type, and use **Stop typing** to put the keys away. Scroll the shortcut row for more keys. A held Ctrl or Alt applies to one key and clears when you leave that terminal.

Several devices can show the same terminal at once, each with its own size, letters and colors. The program has the size of the largest computer that shows it. Several times a second it also draws for each other device, so tables and boxes fit there too. Whoever types on a device sees each letter there at once. A program that does not fill the screen prints each line only once. It draws for the other devices when it rests. While it writes, they show its lines, and a long one goes on in the next row at the edge. An editor can lose its place on a small screen. Then it keeps its size, and the other devices show the part of the large picture that has room, around the cursor. Everyone scrolls alone: if you go up, you read in a drawing that stands still until you are back at the end. A pager or an editor has only one place, so it moves for everyone. Update Togle on every device for this. An older app goes back to the end when the program writes something.

In **Sessions**, expand **Archived** under the computer that owns a session to see its archived items. Each computer’s list opens independently. The sidebar uses the host’s archive flag even while displaying a cached list. Older hosts that omit this flag cannot identify which sessions belong in **Archived**.

If the desktop loses its connection to a local terminal, it keeps the last screen visible and reconnects automatically to the same process. Togle never replays unconfirmed keystrokes. If you see a warning about the last input, check the terminal before typing it again. If the program has changed, open it from **Sessions**.

When a paired terminal loses its connection, keep the pane visible. Togle retries while the other computer is unavailable, waiting up to eight seconds between attempts. If the connection keeps dropping, check the last line before typing again. Togle discards queued keys on repeated interruptions. If the other computer refuses access, check **Settings → Devices & access** there.

While Codex is working, you can click an answer on its question card or type one and choose **Send answer**. The card leaves the terminal editor at its original size. If Togle cannot confirm the draft, check the terminal before submitting again.

On a phone, swipe to read earlier output and tap **Jump to latest** to return to the end. The host keeps the last 5,000 lines of each terminal. In a program that fills the screen, such as Claude Code, Codex or an editor, a swipe moves the text of that program. Pinch to change the text size, or open **Manage session → Terminal colors and text** to choose the colors and the size. The phone remembers both. When you switch to another agent or tab, you see its last screen until the live one arrives.

On the computer running the agent, choose **Manage session → Hand back → Copy command**. Run the command in PowerShell on Windows or a shell on Linux or macOS. You can type into the same running CLI while the other panes stay open. Press **Ctrl+]** to detach, then click the master in Togle and type there again.

The host keeps commands such as `/resume` and `/exit` from switching or closing an attached CLI. Choose a different item in **Sessions** to work on a different session. To finish cleanly, use **Manage session → Stop agent → Finish session** on the host at an empty prompt. **Force stop** can lose unsaved work. If the CLI exits while another shell is open, you can keep using the shell under the same item.

Chat and Quick Task put a message into the CLI at its empty prompt. While an agent works, a text message goes in when that CLI accepts words then. A message with pictures waits for the prompt. During a question or an unfinished line, messages wait in Togle and go in together afterwards. You can edit or remove a waiting message, send it now, or interrupt the agent and send it. If you stop the agent, the queue pauses until you go on. Codex must show each selected picture in its editor before Togle sends the message. In Claude Code and Hermes, the prompt refers to the saved image path.

**Continue** opens the original CLI thread when Togle can verify its profile, project and saved session. Codex reports its thread ID on a clean exit. Claude Code uses its assigned session ID. For a new Hermes chat, Togle checks the session ID, unique title and nonempty message count in the CLI’s exit summary. Continue uses that exact ID in the original project. Changing a sign-in or configuration can disable Continue. Older Hermes archives without this information stay readable. Saved Togle messages and drafts remain available independently of the live process. Reopening a saved conversation never starts a new shell or resends a prompt.

Grok uses its assigned session ID. Antigravity uses the conversation ID verified from the running CLI or its exit instructions. If you stop or finish either agent at the welcome screen before sending a message, **Continue** can reopen the empty session with the same profile and folder. Once you submit a message, Togle requires the original conversation to continue.

A paired phone or the managing computer can continue a verified Claude Code, Codex or Hermes conversation on a shared computer or server. Both Chat and Terminal access must be enabled on that device. Open the conversation and choose **Continue session** or **Continue**. Opening a shell or viewing Chat never resumes an agent automatically. Continue imported and unverified older records on the computer that owns them. Taking over a running program on a server remains a separate action for the managing computer.

Use `npm run dev -- --watch` to rebuild on save. Windows tests that the staged client can load its terminal library before it requests a clean reload. If an editor needs attention, **Show edit** returns to it. A replacement window restores only the session and process it can still verify. Changes during compilation trigger another build. Touching unchanged files during startup checks leaves that build usable.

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

For an opt-in Beta or stable distribution build, run `sh native/build-macos.sh <ghostty-vt.dylib> --distribution --channel <beta|stable> <release-tag> <build> <previous-build>`. Use the previous numeric build from the maintained record for that channel. The Beta build uses `io.togle.app.beta` and stable uses `io.togle.app`. The app binds the release tag and channel in its signed bundle and uses a separate Native workspace and socket for each channel.

Pass `--channel <beta|stable>` before the tag to both the packaging and installation scripts. A signed update requires a trusted Native app for the same channel and signing team, and its build must advance. Replacing the earlier app requires a separate first-install and data migration rehearsal. Beta and stable Native Mac packages currently support local work. Their account and pairing services still require release configuration.

## Start work from any program

Press **Ctrl+Shift+F10** in any app to open the task box. It opens over the app in front, on the screen with the pointer, and remembers the last agent and folder. Enter starts the agent, and the box closes. A draft you did not send is there the next time.

From a terminal, `togle run claude Fix the login page` starts an agent in the current folder, and `togle tasks` lists the open agents. Without a task, `togle run claude` opens the task box in the open window. The host writes this command to `bin` in the Native Dev data folder. Add that folder to your `PATH` once.

Opening Togle again brings the open window of the same build to the front. Dev reload still replaces it.

## Test the host

Use Rust 1.92 or later. Run Cargo from `native/` so it loads the workspace’s linker settings. The restart test launches its own host and a disposable PTY program, kills the input client and reconnects to the same process. Set `TOGLE_GHOSTTY_VT` to include the fresh viewport and scrollback checks.

On Windows, use the MSVC Rust toolchain with Visual Studio C++ Build Tools, or the GNU Rust toolchain with a C compiler and MinGW import-library tools. The host builds SQLite for read-only Hermes history. For portable Windows Dev, the npm launcher also accepts a complete Zig installation via `TOGLE_DEV_ZIG` in `dist-dev/tools.env`. Keep the matching `lib` directory beside `zig.exe`. The workspace selects the bundled LLVM linker for the x64 GNU target.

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

For a clean headless installation, generate `install-native-linux-host.sh` with `node scripts/release-key.mjs native-linux-host-installer <public-key> <output-folder> <release-tag>`. Include the signed `Togle-Native-<version>-linux-<arch>-host.tar.gz`, its detached signature and the signed update manifest in the release. Run the generated script from the target user's Linux session with a running systemd user manager. It verifies the archive and starts an isolated Beta or stable preview service. Upgrades reuse the installed verifier. Pass `--wait` to activate when idle, or `--status`, `--rollback` or `--recover` to manage the local service.

For Linux desktop, include `togle-native-terminal` in the artifact directory and pass `--desktop` before the release tag. Sign the resulting desktop bundle and its update manifest using the same release signing workflow. Run `sh native/install-linux-desktop.sh --signed <release-tag> <manifest> <signature> <bundle> <trusted-host>` for the first install. Use the absolute path to an existing trusted Native host. For subsequent updates omit `<trusted-host>` to use the installed verifier. Before selecting the release, the installer checks that the signed host executable can start and report its workspace format.

For an install on a clean computer, generate the opt-in script with `node scripts/release-key.mjs native-linux-installer <public-key> <output-folder> <release-tag>`. The release needs the signed Native desktop bundle, its detached `.sig`, and the signed update manifest. The generated `install-native-linux.sh` uses the pinned public key before starting the bundled host. An update also checks the existing installed verifier.

Run the printed `togle-native-dev` launcher to open the selected version. The launcher stages the matching host and waits for active work to finish. Pass `--rollback` to the launcher to select the previous version, then open it normally. Both versions use the same workspace in turn.

On a disposable X11 display, run `python3 native/tests/linux-desktop-release.py <previous-host> <previous-client> <ghostty-library> <fixture-key> --candidate <new-host> <new-client>`. Build both hosts with the public key for the disposable signing key. The rehearsal checks an active shell, a saved Chat draft, linked task and meeting records, and a named profile with a future schedule across the upgrade and rollback.

## Open the Ghostty window

Use the Ghostty 1.1.0 shared library for your platform. The Windows x64 archive is `ghostty-vt-1.1.0-x86_64-windows-gnu.zip`. The SHA-256 of the archive used for this Dev build is `60682358c929102311e06f73581359bbf2f14deeb6aa146ceb56d013755a2d7c`. Point `TOGLE_GHOSTTY_VT` at the extracted `bin/ghostty-vt.dll`. [Ghostty installation guide](https://lib.ghostty.org/vt/installing.html)

```powershell
cargo run --locked -p togle-native-terminal --features window -- $env:TOGLE_GHOSTTY_VT replay terminal/tests/recordings/agent-64.json allow
cargo test --locked -p togle-native-terminal --test replay -- --ignored
```

To open a live terminal, replace `replay <recording> allow` with `attach togle-native-local-dev 1` while session 1 is running. Click the terminal and type. **Split right** and **Split down** open a shell in the same folder. Enter `exit` or choose **Close Terminal 2** to remove its pane. Close the window and run the same command to restore the running panes. Set `TOGLE_GHOSTTY_VT` before starting the host to make it own the screen, answer terminal queries and provide a fresh viewport when a client reconnects.

## Start a Native Dev Codex session

To use the CLI diagnostics, set `TOGLE_NATIVE_CODEX` to the absolute path to the Codex executable. On Windows use the actual `codex.exe`. While the Native Dev host is stopped, sign in to a disposable profile. Start the host before running `codex-start`. Use `--device-auth` after the executable path for Codex’s device-code sign-in.

```powershell
cargo run --locked -- togle-native-local-dev codex-login Personal $env:TOGLE_NATIVE_CODEX
cargo run --locked -- togle-native-local-dev codex-start Personal (Get-Location).Path $env:TOGLE_NATIVE_CODEX
cargo run --locked -p togle-native-terminal --features window -- $env:TOGLE_GHOSTTY_VT attach togle-native-local-dev 1
```

Use the session number printed by `codex-start`. The terminal attaches to the same running Codex CLI. The profile's Codex settings control approvals and sandboxing. Answer questions and review commands in the live terminal. A second client can view the screen without taking the input lease.

To exercise this flow without a live model account, build the host with Cargo and run `node native/tests/codex-live.cjs` from the repository root with `TOGLE_NATIVE_CODEX` set. The test runs the installed CLI against a local scripted model. It checks two profiles in one folder, two picture attachments, reconnect during a question, an unsent draft, a split shell and verified thread resume.

To include recovery of an earlier desktop thread, run `cargo build --locked -p togle-native-host --example codex-owner-fixture` in `native` and set `TOGLE_NATIVE_TEST_CODEX_OWNER` to the absolute path of that example before running the test. It supplies a local account check. The installed CLI resumes the original test thread. The same variable enables account mismatch, writer lock, duplicate rollout, changed profile and restart checks in the host's `copied_codex_resume` integration test.

## Copy personal phone tasks

Use this when the previous Togle app and Togle Native are both installed on the same phone. The sending side is in the last version of the previous app in this repository, commit `67b3c08`. No published release includes it. Sign in to the same account in both apps. Connect the computers that own any linked sessions before starting.

1. In Togle Native, open **Tasks → Import phone tasks**. Choose **Copy transfer request** and note the check code.
2. In the previous app, open **Tasks → Task options → Transfer to Togle Native**. If the codes match, choose **Copy encrypted tasks**.
3. Return to Togle Native within ten minutes and choose **Paste encrypted tasks**. Review the titles, completion status and links. Choose **Import** with the displayed count to save them.

The original list stays on the phone. The preview skips tasks already imported by ID and duplicate session links. If Native cannot verify that you can read a linked session, the preview offers the task without its link. Close the preview and reconnect the computer before starting again if you want to keep that link.

## Tasks and Ask Geni

**Tasks → Scheduled** can run a job once, daily, on weekdays or weekly. Choose the profile and project folder when saving it. **Details → Run now** starts a separate background conversation. The picker shows named profiles for installed CLIs. For scheduled Claude Code and Hermes jobs the host sends instructions over standard input and reads the noninteractive result. Automatic ordinary jobs require a verified subscription and a recent included-usage reading above the host's reserve. Use **Run now** for a manual run on a local profile without eligible allowance. Its configured billing may apply. An interrupted run stays in the job's record for review.

A paired desktop or phone can use **Tasks → Scheduled** with the execution host's [device grants](#device-enrollment). Words such as “Review builds every weekday at 9 AM” save a job at once, on a paired server if it can take the job. To request a particular worker, add “on VEGA” or “on my VPS” after the time. If no host matches, check the name and access before trying again. To choose the agent, shared project, date, time zone and instructions yourself, type `/schedule-agent` with the work in Ask Geni and finish with **Schedule job**. Geni stays on its original host. A profile reserved for service checks stays out of automatic task selection even if its check is paused. Keep a separate profile available for ordinary jobs.

Open **Ask Geni → Automatic tasks** with `/checks` to change the local interval or review a batch. Select up to 12 unassigned desktop tasks in order. The host checks the exact item and agent revisions, project, account, usage and any phone grant before each launch and before sending text to the new CLI. A queue requires a recent Codex subscription reading above 10%. The next task waits for a matching receipt, a reply, a successful CLI completion and an idle prompt. If delivery is uncertain, check the linked master before trying again. Clearing the queue leaves all started terminals open.

To rehearse two tasks locally, set `TOGLE_GHOSTTY_VT` to the Ghostty library and run `cargo test -p togle-native-host --features geni-api --lib one_confirmed_task_at_a_time -- --nocapture` from `native`. The test runs a disposable terminal fixture with its own profile, writer locks, transcripts, tasks and usage readings. It advances only the test’s next check time.

Open a task to link a saved agent conversation or remove the task. Removing the task leaves its linked conversations available in Sessions. A link opens the conversation from either the Open or Done list. To import a copy of a Markdown checklist, use the local host command `import-tasks <absolute-path> --preview`. Use `--apply` to add its checkboxes and keep their original agent references. A task links to a copied conversation once the original profile and thread both match. Importing the same copy again leaves existing edits and link choices intact.

Before importing a legacy checklist, run `togle-native-host <endpoint> prepare-checklist-copy <legacy-checklist> <new-checklist>` with absolute paths. It writes a separate copy with stable task IDs and keeps existing agent links. Import the prepared copy and keep it as the original checklist for rollback. Use a duplicate of that prepared copy for any checklist edits you want to merge later.

With the host stopped, use `export-workspace <absolute-new-file>` to copy task links, schedules and meeting records. Use `restore-workspace <absolute-file> --preview` to inspect the copy, or `--apply` with an empty Native Dev workspace. Restored schedules and meeting preparation sharing start paused. Keep the matching session and profile stores available for linked conversations and scheduled jobs.

For a rollback to the Markdown checklist, keep the original checklist copy and export a Native workspace baseline just after importing and linking its tasks. With the Native host stopped, run `togle-native-host <endpoint> prepare-task-rollback <native-baseline> <original-checklist> <current-checklist-copy> <new-checklist>` with absolute paths. Review the generated checklist before switching. It merges independent title and completion edits, preserves existing row IDs and links, and assigns stable checklist IDs to new Native tasks that have only a title and checkbox state. It carries over removals when the row has a stable ID in the baseline and the copied title, checkbox and link still agree. Keep the Native workspace copy with those IDs for future recovery. The result also flags changed schedule and meeting data. Notes and link changes, conflicting edits and other workspace records need separate recovery before switching stores.

Use `import-agent-profiles <absolute-file> --preview` to review a JSON copy of the previous installation's named profiles, then `--apply` while the Native host is stopped. The imported Codex and Claude Code profiles keep their names and IDs and use separate Native Dev sign-ins.

Copy `agent-profiles.bin` and the installation's `Local State` file, when present, into a private temporary directory. Run `node native/tools/export-legacy-profiles.cjs <absolute-bin> <absolute-new-json> "Togle Dev"` as the OS user who owns the original installation. Use its actual app name for the final argument. The export contains profile names and IDs.

Use the companion `export-legacy-schedules.cjs` with a copy of `geni.bin` for jobs assigned to local Codex profiles with an identifiable project. Import the profile names first, then run `import-legacy-schedules <absolute-json> --preview` or `--apply`. The preview counts jobs that need review, including jobs assigned to a remote device and one-time jobs whose run time has passed. Imported jobs are paused and use the selected Native Dev profiles.

For saved Chat, run `node native/tools/export-legacy-conversation.cjs <codex|claude|hermes> <profile-id> <absolute-transcript-copy> <absolute-export-file> [absolute-project-directory]`. Use a copied Codex rollout or Claude Code JSONL file, or a copied Hermes session JSON export. Run `togle-native-host <endpoint> import-legacy-conversation <absolute-export-file> --preview` to check the thread, then use `--apply` while the Native host is stopped. The local archive uses the original thread and message IDs and opens a project shell in the saved folder.

The last Dev version of the earlier desktop app, commit `67b3c08`, can also export an open conversation’s draft and receipts with **Manage session → Export draft and receipts**. Add `--window-copy <absolute-window-copy-file>` to the export command above to include that file. The exporter checks that both files belong to the same agent, profile and thread. It includes PNG and JPEG images attached to the draft and pending sends when their files are still available to that window.

The exporter also copies embedded PNG and JPEG images from earlier messages in supported transcripts. To include locally referenced images, copy the intended files into a directory and use `--image-directory <absolute-directory>`. The exporter reads matching filenames only from that directory and reports images it could not recover. Imports support up to four images per message, 8 MB per image, 16 MB from the window, and 32 MB of images per combined transcript and window copy.

Use **Save copy** in Native Chat to recover an archived image. Staging a copied Codex session gives its draft and unconfirmed messages separate working files. Imported pending sends stay unconfirmed for review. An existing archive can receive missing images, its draft and its receipts before promotion. Receipts lost before export are outside this handoff.

To continue an imported Codex conversation, stop the original session and keep a private copy of its rollout under its original filename. Import the matching profile name and ID. With the original installation's copied `agent-profiles.bin` and `Local State` together, export its saved account binding, then stage the copied rollout while the Native host is stopped.

```text
node native/tools/export-legacy-codex-owner.cjs <absolute-agent-profiles-copy> <absolute-owner-export> "Togle Dev" <original-profile-id> <original-thread-id>
togle-native-host <endpoint> stage-legacy-codex <native-session-id> <absolute-owner-export> <absolute-rollout-copy> --preview
togle-native-host <endpoint> stage-legacy-codex <native-session-id> <absolute-owner-export> <absolute-rollout-copy> --apply
```

Sign in to the original account and workspace in the Native profile, then choose **Continue**. The host compares the selected Codex identity with the saved binding before opening the rollout. Use the archive for conversations with missing or email-only bindings. Native Dev keeps the archive and resume data separately, so earlier hosts can still show the archive. The staging command holds the Native data lock and preserves the local task link, draft and uncertain messages in the copy.

The first continuation of a staged or earlier desktop Codex conversation uses the local sign-in service to check the original user and workspace. It then opens `codex --no-daemon resume --sandbox read-only --ask-for-approval on-request <thread-id>` in the original project. The CLI owns the interactive conversation. The host keeps its terminal journal in `codex-terminal-resumes`, separate from the earlier checkpoint. Later continuations check the original profile, project, thread, rollout header and writer lock. The existing task links and draft stay with the same Agents item. Review unconfirmed messages before choosing whether to send them.

To continue an imported Claude Code conversation, stop the original session and use its copied JSONL transcript. Install Claude Code on the host. Import the original profile, sign in to the same Claude account and organization, and stage the transcript while the Native host is stopped.

```text
node native/tools/export-legacy-claude-owner.cjs <absolute-agent-profiles-copy> <absolute-owner-export> "Togle Dev" <original-profile-id> <original-thread-id>
togle-native-host <endpoint> stage-legacy-claude <native-session-id> <absolute-owner-export> <absolute-transcript-copy> --preview
togle-native-host <endpoint> stage-legacy-claude <native-session-id> <absolute-owner-export> <absolute-transcript-copy> --apply
```

Choose **Continue** in Chat. The host checks the recorded account and organization with `claude auth status --json`, verifies the project, checks the staged transcript and opens the matching Claude Code thread in Terminal. The draft and any uncertain sends remain available for review. Use **Save copy** before removing an imported draft image. Conversations with unverifiable ownership or transcripts remain readable as archives.

**Ctrl+Shift+F10** opens quick task entry while Native Dev is running on Windows. On Linux and macOS, use the shortcut inside the Native Dev window with **Ctrl** or **Cmd** respectively. Send to an existing agent session or start one with a named profile. The draft stays in the box if the session fails to start.

On Linux desktops with the Global Shortcuts portal, **Enable** beside **System quick-task shortcut** in **Settings → Keyboard shortcuts** lets the desktop register the shortcut. The Notification portal can open Ask Geni from an alert. On macOS, the Togle menu bar item opens the workspace, Ask Geni and quick task entry.

**Ask Geni** shows waiting agents above the conversation input on a paired phone. To see those alerts, turn on **Share tasks and chat**, **Allow phone terminal input** and **Allow Geni on phone** on the selected desktop. Reading a visible alert clears its unread count on that computer. **Review** selects the master terminal even when you last used an extra shell. Answer the prompt in the CLI to clear the alert. The prompt and terminal output stay out of Geni’s model requests.

On the phone, tap the slash button or type `/` to see shortcuts. Use `/activity` to check the agent and schedule counts or `/model` to check the connection. Each submitted question, including a shortcut or a schedule confirmation, goes to the selected desktop’s Geni service and calls its configured model. A failed request leaves the question available for review. The desktop supplies schedule reviews and receipts separately from generated text.

The phone sends its current message and references for any shared history, selected shortcut or schedule review. The desktop reconstructs the last six complete exchanges from its own conversation. Without shared history it keeps a separate in-memory context for the exact phone, account, grant and connection. This expires after twenty minutes of inactivity. Switching computers never forwards earlier context to the other computer.

Open **Settings → Ask Geni** to change the assistant name for this computer and account. When another device saved a name meanwhile, the page shows both and saves yours only after **Save my name**. A reviewed goal or To-do handoff shows the assistant's name above your message. Renaming the assistant invalidates earlier handoff approvals. Ordinary Chat and Quick Task messages keep their original text.

Use `/memory` in **Ask Geni** to open this account’s preferences and habits in the settings. Type `/remember` followed by a preference to review it first. Choose **Managing agents**, **Meetings** or **Everywhere**, then **Save preference**. Keep private details and links out of them. If another device changed the same preference, the form shows the saved version. **Keep my edit** still requires a separate save. A phone names the computer that keeps the preferences.

A computer with a window is the only place that changes its name, chat model, preferences and skills. A server has no window. A phone with Ask Geni access changes the name, the chat model and the skills of a server in its own **Settings → Ask Geni**, while Ask Geni is open.

For a regular Ask Geni or meeting question, up to five relevant preferences and learned style hints go to the selected AI. The host learns answer length and format only from direct corrections. Two matching corrections activate a hint and a contrary correction suspends it. **Ignore** stops learning and using a pattern. Turning off **Remember preferences** pauses both collection and use of preferences. **Reset memory** requires confirmation and preserves the learning switch, chats, skills, goals and schedules. Agent commands, goal planning and private Inbox questions do not use these hints.

When a different assistant account becomes active, **Review draft** lets you inspect an unsent question locally. Choose **Use draft here** to return it to the composer or **Discard draft** to remove it. Sending is separate. When changing computers on a phone, choose **Keep my draft** to stay with the original host or **Discard draft and switch** to open the other host without forwarding the question.

Type `/models` in **Ask Geni** to choose the account and the model for chat and planning. It opens the list under **Settings → Account & plan → Models by task**. **Automatic** uses the usual model of the account. **Refresh the list** asks the provider for its current models. Agent terminals, scheduled jobs, meetings and Inbox keep their own settings.

Use `/updates` or `/updates pricing` to list the live agents on the selected computer in the conversation. The host rechecks the session and grant when you open one. On a phone without Terminal access the row opens Chat. A shell never gets its own entry.

Use `/skills` to see the skills in the settings or `/create` to add one. A paired phone can use them. If another device updates one first, your change is refused and you open the current version.

Use `/goal` followed by an outcome to plan it for two agents. A goal that you saved before Tasks planned them stays above the conversation on the desktop until you clear it. **Edit goal** links it to up to 12 agent sessions. **Show agents on other computers** includes paired computers and servers that share Chat with the managing desktop. **Save goal** records the selected masters on this desktop. Extra shells stay with their master. Choose the session count to see the linked items, or **Review blocker** to open the waiting session.

A shared goal needs Chat access on each owner. A phone needs direct access to the same agents as well as Chat and Ask Geni on the managing desktop. Terminal access on both routes is required to open the remote terminal or deliver a message. If a computer is unavailable, the desktop flags its missing links. A phone with incomplete access cannot view or edit that goal. Restoring a revoked Chat grant on the managing desktop’s route requires reviewing the affected links again.

**Save & plan** or **Plan next steps** asks the configured model to review the goal and the selected sessions. The host includes up to two recent confirmed excerpts from each session. It leaves out unsent drafts, pending input, screenshots and prior Geni conversations. Review up to five suggested messages and send each one individually to the original CLI. A goal never marks itself complete when the agents become idle. If the selection changes, **Review edits** keeps only your edited text for copying or discarding. It does not hold a send authorization. An interrupted send requires a check in Chat before trying again.

Open **Settings → Account & plan** and choose the AI account Geni uses. Sign in with ChatGPT, or select **Use a key** for Claude, OpenAI, Gemini, Grok, Kimi, OpenRouter, another compatible service or a model on this computer. Togle saves a key after its service lists a model with it. All connections stay in one encrypted file. **Add ChatGPT** and **Add API key** add more accounts. **Manage** beside an account changes its model or key, renames it or removes it. **Models by task** gives replies, screenshots and AI suggestions a model of their own. Type `/` for the setup commands. `/connect-profile`, `/email-agent`, `/slack-agent`, `/jira-agent`, `/github-agent` and `/calendar` open the corresponding setup forms. Confirm the named worker that already has the service's authorized MCP connection. You can choose a different profile for each service. Choose automatic checks during setup to schedule them after the first successful check verifies the service account. The host publishes a service report only after the job finishes with a valid structured response.

Geni can answer with the ChatGPT plan of a named Codex profile. The host verifies the account and requires Codex to confirm an isolated thread before sending the question. Live captions, online transcription and online dictation need an OpenAI key. This computer can write the transcripts of recordings without any account.

## Background checks in Ask Geni

Ask “Set up my email” or “Set up my calendar”. Ask for both with “Set up my Inbox and Calendar” and review each service in its own tab. Shortcuts include `/email-agent`, `/slack-agent`, `/jira-agent`, `/github-agent`, `/calendar` and `/setup-vps`. The selected Geni host uses its model first. The setup panel then checks eligible profiles on the computers and servers that grant this device access. An existing connection takes priority. A new job prefers an eligible VPS. Review **Run on**, the project, account, time zone and cadence. To choose a different host, use **Choose another computer or profile**. Changing this selection leaves Geni on the same computer.

Use a signed-in Codex profile with the intended service connected through MCP. The host needs a current subscription reading above the reserve and an idle worker. **Check once** does one read. **Check now and schedule** starts with that same read and enables the schedule after a successful account check. Email, Slack, Jira and GitHub run at 09:00 on weekdays. Calendar runs every 30 minutes. The job runs in the selected project through an ephemeral CLI. Togle stores the validated summary and the job result. The phone receives reports from the source and keeps live meeting controls off.

Open **Check status** in Inbox or Calendar for the latest run and the time of the last published update. A source can have a successful report followed by a failed check. The times are local to the viewer. **Manage with Geni** prepares an editable question about that host. With a named destination, only matching hosts receive requests for service setup options. **Show all devices** and **Choose another computer or profile** expand the search.

GitHub checks look for review requests and failed checks. They use the MCP connection of the profile, or the GitHub CLI of the host when a person chose it in the setup. For GitHub CLI, the [host](host/src/github.rs) runs a fixed set of read-only `gh` calls with an argument list. Each call has a time limit and a limit on its output. The repository comes from the remotes of the project, and its name and the branch are checked before they become arguments. The agent gets the result as data and no tools. `gh` keeps its own sign-in. Set `TOGLE_NATIVE_GH` to the full path of another `gh`.

The host limits every check of a service on the command line of the CLI, whatever the settings of the profile allow. [One list](session/src/reading.rs) names the MCP tools that a check may use.

| CLI | Limits during a check |
| --- | --- |
| Codex | No shell, web search, plugins, apps, hooks or project settings. `enabled_tools` holds each MCP server to the list. Servers without a listed tool are off. A `profile` that `config.toml` selects gets the same limits. It runs in an empty folder. |
| Claude Code | `--restricted` and `--tools ""` remove its own tools and settings files. `--permission-mode dontAsk` with `--allowedTools` holds the MCP servers to the list. A sign-in through a helper or variables in its settings doesn’t work in a check. |
| Hermes | `--toolsets` leaves its MCP servers and its to-do list. Single tools of a server can’t be taken away, so these checks don’t run while workers may only read. |

A CLI that doesn’t know these options fails the check with a notice to update it. Schedules that a person wrote keep the rights of their profile.

If an eligible worker has been idle, the service setup form, the schedule editor and an approved scheduled run can ask its local Codex account for a current allowance. This requires a previously verified account on the host. Togle checks the account before and after the request, uses the most restrictive available window and stops if the provider cannot confirm included usage. A result lasts up to four minutes or until the earliest reset. The lookup sends no prompt and opens no agent thread. Reading a shared task list does not start an allowance lookup. The schedule editor uses the current creation grant, and the host checks delegated access before an automatic lookup and again before launching work.

On a paired device, grant read access first in **Settings → Devices & access**, then turn on **Set up Email, Slack and Jira checks**, **Set up GitHub checks** or **Set up calendar checks** under **More permissions**. **Allow background check setup** turns on all of them that apply. Enabling Email, Slack and Jira does not authorize GitHub. This shares eligible profile names and subscription allowance with that device. Revoking setup or read access pauses the checks that device set up. Restoring access alone leaves the job paused. The same device can request a fresh verification on the same profile. A different tenant fails the check and leaves the previous report in place. Each connection remains on its original host. See [assisted enrollment](../docs/development.md#pair-devices) or [device enrollment](#device-enrollment) for the VPS commands.

Manual service checks on the desktop also support Claude Code and Hermes. Automatic service checks require a Codex profile with verifiable allowance. A manual check leaves the next scheduled time alone.

## Meetings and microphone clips

Open a calendar event or create a meeting. Select the agent conversations and inbox reports to use for preparation, then choose the profile that should prepare it. **Ask about event** keeps a private conversation about that meeting. You can choose whether to include the preparation sources.

To let a phone request another brief, prepare a calendar event on its host and check the saved profile and folder beside **Allow paired devices to prepare this meeting**. Enable it for that event. A phone needs **Share Calendar with phone** and **Allow brief requests**, plus access to any Chat or Inbox sources in the brief. Revisit the saved selection if evidence changes. A changed project, CLI installation, profile configuration or sign-in can require a new approval. Older grants without this information must be approved again.

The host starts one private CLI request. Togle keeps its inputs and answer out of the Sessions list. The phone sees the review status. Use **Share brief** to release an excerpt. Each new result starts private. Changing the meeting or its sources while the request runs discards the outdated answer. The meeting’s Geni conversation, recording and live captions remain on desktop.

Build a voice-enabled Windows desktop with `native/dev.ps1 -Voice`. On Linux or macOS, use `TOGLE_NATIVE_VOICE=1 sh native/dev.sh` with the platform audio dependencies installed. Hold **Ctrl+Shift+F9** in any Windows app, or **F9** in Togle’s window, and speak. The words go into the field that has the cursor. On Linux and macOS one press starts dictation and the next one ends it by default, and the keys work while Togle’s window is in front. On Windows, **Ctrl+Shift+F8** also freezes the screen so you can draw on it while you speak. On other systems, and in a build without voice, **F8** in Chat takes a screenshot that you can crop and attach.

On macOS and Linux, the voice bar sits in the title bar beside **Jump to**. To hide it between dictations, turn off **Settings → Voice & meetings → Keep the voice bar on screen**.

This computer hears the speech unless you choose your AI service in **Settings → Voice & meetings**. Native Dev uses the speech engine and models that the earlier app installed in `%LOCALAPPDATA%\togle\speech` on Windows, `~/Library/Application Support/togle/speech` on macOS or `~/.local/share/togle/speech` on Linux. It cannot download them yet. Set `TOGLE_SPEECH_HOME` to use another folder. [How dictation reaches the field](../docs/dictation-insertion.md)

After participants agree, choose **Start notes** and review the input before recording. Togle saves microphone audio on this computer. Enabling live captions also sends that audio to the OpenAI account you reviewed. If the connection changes, review it again. Pause or stop from the recording controls. Closing the window stops capture. One recording can have 16 hours. At 48 kHz an hour takes about 346 MB, and the window shows the number for your microphone while it records. The host saves the sound in encrypted two-minute files with a key in the system credential store, so a crash loses seconds at the most. The meeting shows them as one recording. From 15 minutes before the limit or a full disk, the window says when the recording stops. The host stops it with 500 MB left on the disk and keeps what it recorded. Use **Play** to listen on the host, and **Back 5 min** or **Forward 5 min** in a long recording.

After a meeting this computer can write the transcript itself, and the recording stays there. Without an OpenAI key the transcript starts when the recording ends. With one, choose **Transcribe locally** or **Transcribe with OpenAI**, which sends the recording to OpenAI. If speech recognition is missing, the page offers the download with its size and starts it only after a click. The host checks each file against a SHA-256 value. It transcribes one recording at a time with a low priority, waits while someone records or dictates, and goes on after a restart. **Stop** ends it. After a failure the recording is still there, and **Try again** starts over. Choose whether to include the transcript when asking Geni about the meeting.

For optional noise removal, install Togle Studio, sign in there and turn on **Settings → Voice & meetings → Use Togle Studio for meetings**. This preference starts off on every host. Use a voice-enabled desktop build (`TOGLE_NATIVE_VOICE=1` with the native development launcher). Start a portable copy of Studio yourself. The [local client](host/src/voice/studio.rs) can start a system installation in the background.

Togle requests cleanup only when meeting capture starts or resumes. It opens the exact Togle Microphone input, even if the system default differs. Linux uses `libpulse` to bind the recording to the selected source and checks that source before passing audio to the recorder. If Studio is unavailable, the microphone disappears or you sign out of Studio, Togle stops capture and shows an error. Pause, stop and disconnect release the request. An already running manual microphone stays on. The control connection never carries audio. The same recording and live caption consent rules apply with cleanup enabled.

On Linux, run `python3 native/tests/linux-audio.py <voice-enabled-host>` with PulseAudio tools, the ALSA Pulse plugin, D-Bus and GNOME Keyring installed. The fixture uses a private session bus, virtual input and output, and generated tones to check recording, pause, window disconnect, recovery and playback. Physical microphone permissions and live provider transcription still need interactive checks.

A computer or a headless Linux host can run Geni for a paired phone. Build the Linux host with `--features reach-setup,agent-install,geni-api`. Select a signed-in local Codex profile with `geni-use-profile <profile-id>` or pass an API key on redirected standard input to `geni-ai-connect <model-id>`. The headless host seals the credential using its private user key. Check `geni-ai-status` on that host.

## Real agent sessions

Togle supplies its [session tools](../docs/geni.md#let-two-sessions-work-together) when it launches Claude Code or Codex. Agents can exchange messages across projects and paired computers without any per-session setup or separate MCP installation. Open **Agent messages** in the session menu for receipts and optional **Progress sharing**. A message grants no access to a private conversation or terminal.

With `TOGLE_NATIVE_FIND_AGENTS=1` the host finds the agent programs and accounts of this computer, and Sessions lists their saved and running conversations. Togle reads each conversation from the record its agent keeps. It never copies or changes that record. **Continue here** resumes a saved conversation in Togle's own terminal. A conversation that is open in another window stays read only until it is closed there.

`npm run dev:live`, `native/dev.ps1`, `native/dev.sh` and the watched VPS worker turn on `TOGLE_NATIVE_FIND_AGENTS` and `TOGLE_NATIVE_SHARE_ALL`. Set either one to `0` in `dist-dev/tools.env` before you start the Dev stack to keep it closed. A host that you start yourself from a debug build leaves both off, so tests never read real sessions. A packaged Dev app with bundled service settings also offers installed Grok and Antigravity CLI accounts for interactive sessions unless you explicitly set `TOGLE_NATIVE_FIND_AGENTS=0`. It does not import their external conversations. Release builds turn on both. A headless release host shares all projects only when you set `TOGLE_NATIVE_SHARE_ALL=1`.

## Device enrollment

Set the Native Dev host's `TOGLE_NATIVE_ACCOUNT_URL`, `TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY` and `TOGLE_NATIVE_RELAY_URL` from the Dev account service configuration. Open **Settings → Devices & access** to sign in by email. Create your device group on its managing computer, then choose **Add device**. Paste the invitation on the other device and review the displayed name and role on the managing computer before approving. The host keeps the resulting credentials and device book encrypted under the Native Dev data root.

A computer or phone keeps a sign-in and a device group for each account service and relay. The first service keeps the record names that earlier versions read. Every other service gets names or a folder of its own. When you change the addresses and start again, the old group stays in place, and it's back once you set the old addresses again. Messages and schedules of its devices wait until then. Device passes last a week. Only the connected managing computer renews them, and only in their last day, so a device may have to pair again after more than a day away.

Save the recovery key from the managing computer somewhere private. On a fresh computer, sign in to the same Togle account, open **Use this computer in an existing group**, enter the key and choose **Replace managing computer**. Save the rotated recovery key and issue new invitations. A device with an existing membership uses **Pair this computer again** or **Pair this phone again** and verifies the recovery proof against its saved group before saving the new membership. A device whose membership ran out or was removed uses the same form with a new invitation from its managing computer.

In **Settings → Devices & access** on the computer running the sessions, select the receiving computer or phone. Choose **One folder**, **All projects** or **Stop sharing**. **Sharing for all devices** on this computer’s own tile replaces individual choices. A desktop host saves these choices in `device-sharing.json` in its data directory. They take precedence over launcher defaults, including after an update. Changing a choice resets permissions for the affected devices. The host answers a paired device with an empty session list even when sharing is off. Select the other device and turn on **Share tasks and chat** and **Allow terminal input** for interactive agent input. For a phone, the second switch is **Allow phone terminal input**. Revoking access ends the remote input lease. The phone shows one terminal pane at a time.

For a server or a desktop without a saved choice, set `TOGLE_NATIVE_SHARED_FOLDER` to the absolute folder where other devices start new work on this host. With `TOGLE_NATIVE_SHARE_ALL=1` a permission covers the sessions, tasks and meetings of every project on the host. With `0` it covers the shared folder. Without a starting folder, the host shares no sessions.

Use Terminal on the paired device to answer a question or decide a command in the CLI. A paired Chat receipt confirms delivery to the host. It cannot confirm the result of a command. The sending host keeps encrypted drafts and unresolved replies across restarts for a verified conversation. An unresolved reply stays visible until a matching receipt arrives or the user copies and clears it. Peers that supply only a session number retain drafts within the current window.

In native mobile Chat, use **Attach image** to pick one PNG or JPEG before sending. A Native host offers uploads for eligible sessions with a ready prompt and the required grants. The draft keeps the image during backgrounding and can be edited again after a definite rejection. An uncertain send stays visible until the host confirms delivery or you discard the local image.

In **Sessions**, filter the list by device to browse the shared sessions of a paired computer or server and read their conversations. **New session** starts a session on this computer. On a paired host, **Set up agents** lets the selected device see installed agents, add named profiles and start a session in the shared project. Codex sign-in shows a device code for approval in ChatGPT on the device you are using. Enable device-code authorization in your ChatGPT account if prompted. Account credentials stay on the host.

Use `devices`, `device-code`, `device-verify` and `device-join` with the local host CLI for enrollment on a headless host. Use `device-rejoin` for a new invitation when the server was part of a group before. Verification codes and invitations are read from redirected standard input. After enrollment, `device-agent-access <device-id> on` enables agent setup for that device. Use `off` to revoke access and cancel a pending remote sign-in. A headless installation can read its configuration from the Native Dev data directory's `reach.env`.

On the managing desktop, ask Geni to [set up a VPS](../docs/development.md#pair-devices). Enter its SSH name and choose **Connect**. The desktop installs the Dev host over SSH, keeps the server connected while the window is open and continues with the sign-in. When pairing finishes, choose this computer or a phone under **Share a VPS project**. To revisit the permissions on an existing server, open the same page again. Enable just the views and controls that device needs. Select **Review permission changes**, check the VPS, project and receiving device, then choose **Apply on** followed by the server name. The server confirms the saved permissions. If confirmation is missing, check access again before changing anything.

You can let a phone read Inbox, calendar briefs and Tasks independently. Inbox and calendar checks each require their own additional permission. Reading Tasks can also enable a separate choice to control schedules, then another to create them. Removing a prerequisite removes the controls that depend on it. Affected jobs created by this device pause on the VPS. A project review cannot start an agent, grant terminal control, share a private discussion or turn on Geni access.

Select a paired phone and open **Ask Geni on this VPS** for the separate assistant review. When the server has no AI connection and no previous phone grants, it can offer up to six existing Codex sign-ins with unique, shareable profile names. The server verifies the selected profile and its settings before connecting it. The form cannot change an existing AI connection. Use the CLI on the VPS for other profiles or account changes. No credentials, profile IDs or paths cross the setup channel.

**Allow Ask Geni on this phone** lets that phone use the VPS assistant. **Share saved Geni history** also allows reading, adding to and clearing the saved conversation. Each choice requires its own confirmation. You can stop sharing history or remove Geni access from the same screen. Confirming an earlier review after a change to the connection, grant or pairing fails. These reviews leave the device’s project permissions alone.

For a watched VPS, prefix host commands with `node scripts/dev.mjs cli --host <ssh-alias>` from the repository root. Use `devices` to check the device group and find the exact device ID. After pairing, grant only the required access on the source host. Each command takes a device ID followed by `on` or `off`.

| Command | What the recipient can do |
| --- | --- |
| `device-geni-access` | Ask the selected host's Geni from a paired phone. |
| `device-geni-history` | Continue or clear the saved Geni conversation from that phone. |
| `device-task-access` | Read shared project tasks. |
| `device-schedule-access` | See run history, run, pause and resume shared jobs. Requires Tasks access. |
| `device-create-schedules` | See eligible agents and remaining allowance, create jobs, and edit or remove jobs created by this device. Requires schedule access. |
| `device-inbox-access` | See that project's updates in the group Inbox. |
| `device-inbox-chat` | Open private discussions and mark shared updates handled. Requires Inbox access. |
| `device-inbox-agents` | Set up, run and pause Email, Slack and Jira checks. Requires Inbox access. |
| `device-github-agents` | Set up, run and pause GitHub checks. Requires Inbox access. |
| `device-calendar-access` | See the project's calendar and any shared preparation in Meetings. |
| `device-calendar-agents` | Set up, run and pause calendar checks. Requires calendar access. |

A VPS can supply reports to paired phones and computers. It cannot initiate a request to read another computer's workspace. Opening Inbox or Meetings from Ask Geni collects each allowed report on the requesting device. See [One device group](../docs/device-group.md) for how Togle chooses where work runs. Keep sign-in codes, invitations, keys and recovery data out of chat.

On headless Linux, a new enrollment keeps its encryption key in a private file under `${XDG_CONFIG_HOME:-$HOME/.config}/togle-native-dev-keys`. Keep access to that directory restricted to the host user. Preserve the key separately when backing up the device records. The deployer checks that the candidate host can open this credential store before switching revisions.

`cargo test --locked -p togle-native-reach` checks signed membership, invitation proofs and encrypted records with fixture identities. With Git, Node 24 and the packages from `npm ci`, run `cargo test --locked -p togle-native-reach opens_a_record_from_the_apps_before_the_rust_version -- --ignored` to check the wire format against the earlier app’s source in commit `67b3c08`.

## Replay on Android and iOS

Build the Android replay on Windows with Android SDK Platform 36, Build Tools 36.0.0, the NDK, JDK 17 and the Ghostty 1.1.0 library for the selected ABI. Use x86‑64 for LDPlayer and ARM64 for a compatible physical phone. The replay uses its own Android package, `app.togle.native.dev.replay`. The script finds Gradle 9.4.1 in the local wrapper cache or downloads the verified release to the Native Dev build cache. Pass `-Gradle` to use an existing installation.

```powershell
./android-replay/build.ps1 -Sdk $sdk -Ndk $ndk -Jdk $jdk -Ghostty $androidGhostty -Abi x86_64
```

Add `-Workspace` for the paired Android app. It uses `app.togle.native.dev`. With the local Dev account service and relay, use ADB reverse for ports 55431 and 18787 in LDPlayer. The loopback fixture in `native/tests/reach-live.mjs` checks folder scope and grant revocation with disposable accounts.

Build with `-Fixture` and install the resulting `Togle-Native-Dev-Fixture.apk` to run the LDPlayer pairing test. The fixture uses `app.togle.native.dev.fixture` and starts with fresh app data for each run. The paired workspace uses its own app storage on the same emulator. Set `TOGLE_NATIVE_TEST_CLIPBOARD=1` to exercise copy and paste with the emulator clipboard. Set `TOGLE_NATIVE_TEST_CHAT_RECEIPTS=1` to exercise a phone reply queued behind an agent decision and follow it through delivery.

Set `TOGLE_NATIVE_TEST_TERMINAL_RESUME=1` to focus the fixture on returning to Terminal after Android Home. It checks that the selected split and primary shell keep their processes and accessible output, input resumes once, and a revoked Terminal grant clears the view when the app returns.

Run `npm ci` once before `native/tests/reach-live.mjs`. The test pairs the host with the last versions of the earlier desktop and phone apps. Its first run bundles them from commit `67b3c08d0bf302d68001daef4fb05dea792489ae` into `test/.build`, so the checkout needs that commit in its history.

For an agent test, set `TOGLE_NATIVE_TEST_ANDROID` to the ADB executable and select the running LDPlayer instance with `TOGLE_NATIVE_TEST_ANDROID_SERIAL` and `TOGLE_NATIVE_TEST_ANDROID_USER`. Run `node native/tests/reach-live.mjs` from the repository root with the following flags.

| Environment variable | Additional coverage |
| --- | --- |
| `TOGLE_NATIVE_TEST_AGENT_LAUNCH=1` | Launch the fixture CLI, add two extra shells and follow a shared task through revocation and a new grant. |
| `TOGLE_NATIVE_TEST_TERMINAL_RELOAD=1` | With agent launch, restart the Dev view on the task and on the third terminal. Check the master ID, all process IDs and the destination of each keystroke. |
| `TOGLE_NATIVE_TEST_AGENT_PHONE_TASK=1` | With agent launch, create a task on the phone instead of sharing one. Complete, reopen and review it. Check that an unsent reply stays with the agent through a tab change. |
| `TOGLE_NATIVE_TEST_CHAT_RECEIPTS=1` | Check delivery and reject a repeated input. |
| `TOGLE_NATIVE_TEST_ANDROID_GENI=1` | Run separately from agent launch. Check local shortcuts, two consecutive CLI prompts, read counts, the master and sibling process IDs, and access revocation. |
| `TOGLE_NATIVE_TEST_SERVICE_AGENTS=1` | With `TOGLE_NATIVE_TEST_ANDROID_GENI=1` and the disposable model, check setup permissions, a one-time check, pause, resume, revocation and the VPS guide. |
| `TOGLE_NATIVE_TEST_ANDROID_DRAFT=1` | With `TOGLE_NATIVE_TEST_ANDROID_GENI=1`, check the desktop picker, connection changes, revoked access and the Dev reload guard for an unsent question. |
| `TOGLE_NATIVE_TEST_ANDROID_MEMORY=1` | With `TOGLE_NATIVE_TEST_ANDROID_GENI=1`, check teaching, concurrent edits, pausing, confirmation and draft recovery. Run separately from the draft test. |

To test server continuation, set `TOGLE_NATIVE_TEST_OWNER=1` and `TOGLE_NATIVE_TEST_VPS_AGENT` to the SSH alias of a Linux server running the watched Native Dev build. Keep the loopback Dev account and relay forwards active on ports 55431 and 18787. Run `node native/tests/reach-live.mjs`. The test starts a separate host in a temporary directory, pairs a disposable desktop, and reopens a saved thread in a scripted Codex CLI. It checks both sibling shell processes and the private draft. Set the Android variables above to repeat the handoff on LDPlayer, reject a stale desktop action and revoke the open phone terminal. The server needs Python 3 and SSH forwarding to a Unix socket.

To test one Inbox and agenda, set `TOGLE_NATIVE_TEST_VPS_GOAL_MODEL` to an absolute path to the Linux build of the `geni-goal-fixture` example in the server test. It starts a separate host on the VPS and checks access from the computer. With the disposable Android app it also opens Inbox through Geni on the VPS, reviews both hosts’ reports and withdraws access. The fixture uses synthetic mail, events and model replies. To check a Windows Geni with a separate VPS worker, supply the local `TOGLE_NATIVE_TEST_GOAL_MODEL` as well. The test seeds a second eligible profile, verifies the recommended device and counts model calls and service checks on each host.

To check a goal across Windows and the server, add `TOGLE_NATIVE_TEST_GOAL_MODEL` from the next paragraph to the server continuation test. It creates two masters with identical names and session numbers, verifies that only the intended CLI receives a reviewed message and rejects an earlier grant. The optional LDPlayer run follows the verified continuation, opens the VPS master from a selected shell, checks a pending decision and revokes the phone’s access.

To test Ask Geni locally, run `cargo build --locked -p togle-native-host --example geni-goal-fixture` from `native`. Set `TOGLE_NATIVE_TEST_GOAL_MODEL` to the absolute path of the resulting executable. Use it with `TOGLE_NATIVE_TEST_ANDROID_GENI=1` on LDPlayer or `TOGLE_NATIVE_TEST_OWNER=1 TOGLE_NATIVE_TEST_GENI=1` for a local paired test without a phone. The fixture accepts only a disposable profile and communicates over a local socket. The tests check the selected evidence, the edited message, independent desktop draft and single delivery. The paired test also checks duplicate receipts, changed access, project isolation and the exact hints sent to the local test model when learning is active, ignored or paused. The same fixture lets `native/tests/linux-geni-review.py` exercise activity, model selection, updates, goals and scheduling in a desktop window. The desktop test checks stale selections and reset. LDPlayer checks which model received the request and verifies both terminal process IDs stayed the same.

To test conversations from outside Togle, run `cargo build --locked -p togle-native-host --example made-up-home` from `native` and set `TOGLE_NATIVE_TEST_MADE_UP_HOME` to the absolute path of the resulting executable. It fills a temporary folder with the accounts and conversations of a made-up person who used Claude Code, Codex and Hermes. The host of the test looks there instead of in your own home folder. With `TOGLE_NATIVE_TEST_OWNER=1`, `node native/tests/reach-live.mjs` checks what another paired computer and a paired phone list, read and continue, and with the Android variables above it does the same on LDPlayer. On Linux the same variable adds `native/tests/linux-found-sessions.py` to the desktop window test. That script also takes a conversation over from a terminal and opens one that runs in the background. `cargo test -p togle-native-host --test session` runs the same person's computer without a window or a phone.

For the desktop chat test set `TOGLE_NATIVE_TEST_SCHEDULE_DESKTOP=1` and `TOGLE_NATIVE_TEST_GOAL_MODEL` and run `node native/tests/reach-live.mjs`. For paired Android tests use the disposable fixture APK, `TOGLE_NATIVE_TEST_ANDROID_GENI=1` and the same desktop model fixture. Set `TOGLE_NATIVE_TEST_SCHEDULE_CHAT=1` to exercise schedule approval or `TOGLE_NATIVE_TEST_ANDROID_HISTORY=1` to continue a conversation in both directions. The model fixture uses a separate temporary desktop profile and refuses to run against an ordinary account.

The Android app uses GameActivity for the Rust window and Android text input. AccessKit exposes the UI to Android accessibility services. The Dev APK retains its package ID and signing key during this activity change. [GameActivity integration](https://developer.android.com/games/agdk/game-activity) · [AccessKit](https://github.com/AccessKit/accesskit)

For an Android release candidate, pass `-ReleaseChannel beta` or `-ReleaseChannel production` with `-VersionName`, `-VersionCode`, and `-PreviousVersionCode`. Use the highest published code for that application ID as the previous code. Beta builds a signed APK for `app.togle.mobile` and production builds an AAB for `app.togle.mobile.production`. Release builds default to ARM64 and target API 36.

Supply the existing signing identity through `TOGLE_NATIVE_ANDROID_RELEASE_KEYSTORE`, `TOGLE_NATIVE_ANDROID_RELEASE_KEY_ALIAS`, `TOGLE_NATIVE_ANDROID_RELEASE_STORE_PASSWORD`, and `TOGLE_NATIVE_ANDROID_RELEASE_KEY_PASSWORD`. Use the Beta account settings `TOGLE_ACCOUNT_SUPABASE_URL` and `TOGLE_ACCOUNT_SUPABASE_KEY`, or the production settings `TOGLE_PRODUCTION_ACCOUNT_URL`, `TOGLE_PRODUCTION_ACCOUNT_KEY`, and `TOGLE_PRODUCTION_RELAY` for the chosen channel. A production build accepts only `wss://prod-relay.togle.app/v1` as its relay. Native release builds require API 28. Phones with API 24–27 can only run the earlier signed app.

In an Android Beta upgrade using the existing app ID and signer, a fresh sign-in can recover the earlier app’s current pairing, saved by Keychain 11 in its Android DataStore. Older storage formats, user-authenticated records, expired memberships and accounts in another realm require pairing again. The native app preserves the original credential store for rollback. [Android upgrade fixture](tests/android-expo-pairing.ps1)

Set `TOGLE_NATIVE_TEST_PREPARATION=1` and point `TOGLE_NATIVE_CODEX` at the installed Codex executable to check preparation from the phone through a scripted local model.

Native phone drafts are stored in encrypted app storage with the paired account and device. Switching between Chat and Terminal for the same session keeps the existing device connection. Phones with the host's Chat grant can open earlier messages for shared conversations. Revocation clears those pages on refresh.

**Update required** means the app and host use different protocol versions. Update the app or selected host, then check again on desktop or refresh the host list on the phone. The app checks compatibility before sending changes.

In the phone's Terminal, tap **Select** below the screen and then tap a row or drag over several cells. **Copy** puts the selected text on the system clipboard. **Paste** inserts a single line of plain text. Press **Enter** when you're ready to submit it.

Turn on **More permissions → Share project tasks** for a paired phone in the host's **Settings → Devices & access**. The phone can read titles of tasks linked entirely to the shared project and the status of that project's scheduled jobs. It can refresh Tasks and returns to Sessions if the grant is withdrawn.

Inbox and Calendar each have their own project-sharing grant. The phone reads the resulting project reports. A phone with both Chat and Terminal access can also receive a separate session YOLO grant. The active phone terminal lease controls that permission.

On an Apple Silicon Mac with Xcode and an iPhone simulator runtime, install the Rust target with `rustup target add aarch64-apple-ios-sim` and run `npm run dev:ios` from the checkout. The launcher builds the paired Rust workspace with Ghostty 1.1.0 and opens `app.togle.native.dev.ios` in the simulator. It reuses a booted iPhone simulator when available. Choose a specific simulator with `npm run dev:ios -- --simulator <name-or-UDID>` or set `TOGLE_DEV_IOS_SIMULATOR` in the ignored `dist-dev/tools.env` file.

From the repository root, run `bash native/tests/ios-phone.sh` to test the phone client on a booted simulator. The test executable uses its own Keychain group and leaves the installed Dev app in place. To select a simulator and run only session tests, use `bash native/tests/ios-phone.sh <UDID> phone::agents::`.

To build for a physical iPhone, pass the device build of the library and use `build-ios.sh <dylib> <device-id> workspace device`. Set `TOGLE_NATIVE_IOS_SIGN_IDENTITY` to an Apple Development identity and `TOGLE_NATIVE_IOS_PROVISION` to a development profile for `app.togle.native.dev.ios` that includes the device. Use an empty device ID to package without installing. [Apple device command line](https://developer.apple.com/documentation/xcode/interacting-with-devices-using-the-command-line) · [Apple provisioning profiles](https://developer.apple.com/documentation/Technotes/tn3125-inside-code-signing-provisioning-profiles)

```sh
rustup target add aarch64-apple-ios-sim
sh android-replay/build-ios.sh "$ghostty_ios_simulator" "$simulator_id"
```

Pass `workspace` as the third argument to build the paired iOS app. The packager uses the Dev account URL, public key and relay from `.env.dev` or local `dist-dev/services.env`. You can also set `TOGLE_NATIVE_ACCOUNT_URL`, `TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY` and `TOGLE_NATIVE_RELAY_URL` for the build.

For a local iOS distribution signing check, run `sh native/android-replay/build-ios.sh <iphoneos-dylib> '' workspace distribution` from the repository root. Export `TOGLE_NATIVE_IOS_RELEASE_CHANNEL` (`beta` or `production`), `TOGLE_NATIVE_IOS_VERSION`, `TOGLE_NATIVE_IOS_BUILD_VERSION` and `TOGLE_NATIVE_IOS_PREVIOUS_BUILD_VERSION`. Use the release account settings for the selected channel listed above for Android. Set `TOGLE_NATIVE_IOS_TEAM`, `TOGLE_NATIVE_IOS_SIGN_IDENTITY` and `TOGLE_NATIVE_IOS_PROVISION` to the Apple team, installed Apple Distribution identity and the App Store Connect profile for that bundle ID.

The preflight checks the version increase, profile, certificate and Keychain entitlement. The local output is a signed `.app` for validation. App Store archive preparation and distribution verification are separate release steps. [Apple provisioning profiles](https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles)

After a same-app iOS Beta upgrade, a fresh sign-in can recover the earlier app’s current pairing from the existing Keychain group. The simulator fixture verifies the original device ID and leaves the earlier entries available for rollback. Match the production distribution profile's Keychain group to the shipped app before rollout. [iOS upgrade fixture](tests/ios-expo-pairing.sh)

The Native Rust Dev workflow runs `bash native/tests/apple-runtime.sh ios <output-folder>` on an Apple Silicon runner. It fetches the pinned Ghostty archive with `ruby native/ghostty/fetch-apple.rb <folder>`, checks that both simulator apps can initialize, and saves screenshots of the replay and workspace sign-in screen. Run the same command with `macos` to check terminal replay and reopen a live terminal after replacing the desktop window.
