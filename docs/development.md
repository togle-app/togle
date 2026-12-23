# Develop with Togle Dev

Start the `build` checkout from the repository root.

```sh
npm run dev:all -- my-vps
```

Replace `my-vps` with your SSH alias or omit it for local work. This starts the Rust desktop and the available Native mobile clients. Supply a VPS to build and sync a Rust headless host, or leave it out and ask Geni to set up your VPS in the running app. On a Mac, a booted or explicitly selected iPhone simulator starts with the full stack. A mobile device is optional. For the desktop alone, run `npm run dev`.

The VPS keeps the current revision running until its sessions are idle. The first build on a VPS takes about ten minutes because it optimizes the host. After an edit it takes about half a minute. The VPS and local Rust watchers use your working tree, including uncommitted edits.

## Watch Rust UI changes

| Platform | Command |
| --- | --- |
| Full stack with the configured Android device and an SSH host | `npm run dev:live -- my-vps` |
| Desktop | `npm run dev -- --watch` |
| Android emulator | `npm run dev:android -- --watch --serial emulator-5556` |
| iPhone simulator | `npm run dev:ios -- --watch --simulator "iPhone 17"` |

Use the serial or name of your development emulator or simulator. Source saves are grouped into a build. When the desktop build succeeds, the watcher's window waits for unsaved edits or recording to finish, then reopens the workspace. The host and its terminal sessions stay running. The update bar names the area holding up the reload. **Show edit** takes you back to the editor, including a draft hidden by another tab. It leaves the text and any pending approval unchanged. An unsaved API key or account name under **Settings → Accounts** also holds the reload. The list of AI connections stays open across it. **Clear setup form** asks before clearing local device fields and keeps your account and paired devices connected. Finish the indicated action and leave the editor to apply the build. The replacement window restores navigation and pane selection only when the host still reports the same session and process. Reload never replays keystrokes. If a build fails, the running app remains available.

The desktop and phone watchers also check the source contents every 20 seconds. If the operating system misses a save or an editor replaces a folder, Dev picks up the change and reconnects the file watcher. Dev ignores build output and skips a rebuild when the source contents stay the same. A failed compilation waits for a new save.

On Windows the watcher starts a hidden check of the new client and its terminal library before asking the current window to close. The check leaves the running host, its update record and your open session alone. If startup fails, check the console, fix the problem and save again. A build that arrives during an Inbox reply waits for that reply to finish before the host switches.

The phone watchers update only the selected emulator or simulator. Android opens Dev on startup. Subsequent builds wait while another app has focus, an editor contains unsaved work, or an operation is in progress. Bring Dev back to the foreground and finish the edit to apply the latest build. The watcher identifies the screen that needs attention using a fixed set of labels. It never logs field contents. If you edited a proposed message and left the panel, open **Ask Geni → Review plan**. Send the message when ready or use **Reset message** to discard your edits. Android rechecks the app before installing and keeps its data. A temporary ADB timeout triggers a retry on the same device. If LDPlayer restarts, return to the same Android user and open the same Dev app. Watch mode checks the instance, user, installation path and installed APK contents, then restores any missing local service connections. It leaves an occupied port alone. Start a new watch session to select a different install or user.

Use **Ctrl+C** to stop watching. The desktop window and host stay open.

## Working with an agent and its terminals

Choose **Agents → New session**, then choose the computer, project and CLI profile. The item owns one agent session. **Terminal** opens that CLI directly. **Chat** displays the same conversation. Answer a permission request in Chat or in the CLI. Answer a trust prompt in the CLI.

In **Agents**, expand a computer to see its projects. Right-click a local group or session, or focus it and press **Shift+F10**, to rename it or get more actions. Drag a session onto a group or choose **Move to group**. Hovering over a folded group opens it so you can check the destination before dropping. Both actions change the list and breadcrumb. The session keeps its original project folder, CLI conversation and extra terminals. Removing a group returns its members to their original projects. Use **New task** on the group to choose a CLI profile and review the working folder. If you already have a quick task draft, opening another group brings that draft back with its destination unchanged.

Choose **Settings → Appearance → Task shortcuts open in** to open a new task in **Terminal** (the default) or **Chat**. A new CLI launched from **New task** gets a checklist entry when the host accepts its first request. Replying to an existing agent keeps its current task links. If Togle confirms the message but cannot confirm the checklist entry, check the original agent before sending again.

For a paired computer, the project owner can allow agent setup, share project Tasks and enable **Allow a new agent to add its first request to shared Tasks** in **Settings → Devices**. Creating a task uses that computer’s Chat and Terminal permissions. The checklist stays on the computer running the CLI. Use the separate rename and completion permission to let someone edit existing tasks. **Allow group changes and new tasks in shared subfolders** covers arranging the shared groups and starting an agent in one of their projects. Withdrawing these permissions invalidates earlier requests.

Open a shared task to read its conversation when exactly one linked agent is available and Chat is shared. A task with several linked agents offers a choice. The computer, session and current grant determine where a reply goes. The project tag only displays the last folder name. Use **Filter tasks** to narrow the list by status, device or project. The phone can also show tasks saved on **This phone**.

A green number on a local group counts newly finished turns. Open the agent’s Chat or show its master terminal to mark it read. A regular shell that fills the workspace leaves the badge intact. Waiting agents appear first, then working agents by title, new results and other idle sessions. Expand **Earlier** to see older work.

Each paired computer that shares usage has an **Agent usage** section. Expand it for that computer’s totals or use the chart in the Agents header to compare computers. A grant lets the recipient see usage in one direction. Each computer controls what it shares.

In desktop Agent Chat, the third question brings up a row of marks down the right edge. Hover over one to preview the question and click to go to it. Tab to the highlighted mark, use Up, Down, Home or End to choose another and press Enter to jump. When the marks fill the available height, scroll over them to see more.

For interactive agents, Chat reads the CLI’s saved conversation. A single tick means the host accepted the message. Two ticks mean the CLI saved a matching entry. If the CLI does not publish a supported record, check the terminal before sending the same text again. You can send a reply while the agent works. Togle keeps it in a queue above the reply box until the CLI can take it. There you can edit a waiting message, remove it, use **Send now**, or choose **Interrupt and send**. Stopping the agent pauses the queue. Use Terminal for the CLI’s own commands and menus.

A linked task shows its short opening request under the title. Expand **Activity** or **Earlier steps** for the counts of commands, file activity, searches and tools. Select a web link to inspect its address before opening or copying it. Open **Message options** beside a reply. **Copy** keeps the reply’s source formatting. **Quote** puts a removable excerpt of the visible words above your draft. Switching between the linked task and Chat keeps the draft on the same conversation.

Use a split control on desktop or **Add terminal** on the phone to open a regular shell in that project. One item can contain the agent terminal and five additional shells. Splitting a shell adds a sibling. Closing a shell leaves the other terminals running and keeps their labels. The icon at the left of a desktop pane lets you take or release input. On a phone, tap the terminal to type and use **Stop typing** to see the tabs again. Held modifiers, an unconfirmed paste and unacknowledged input delay a Dev reload.

On the phone, open **Session details → Make task** to create a personal task for the agent. You can do this from any shell. **Open task** and the **Tasks** tab follow the master’s conversation. If several tasks use that agent, select the task to review. Tap **Tasks** again to return to the list. **Open agent** restores the selected terminal if it is still available. Chat and the task review share one reply draft for that session. A revoked project grant closes the shared review.

Choose **Ask Geni → Assistant settings** to change the name for this assistant account. Desktop and paired phone share the saved name. If someone changes it while you are editing, choose **Use saved name** or **Keep my edit**, then review before saving. A reviewed goal message or To-do handoff includes a line such as **Nora · on your behalf**. Your own Chat and Quick Task messages keep the text you entered.

Phone and desktop use one Ask Geni service on the selected computer. Every submitted question uses its configured model, including activity, navigation, skills, goals and schedule requests. A phone sends a single message with references to any conversation, skill or schedule review. The host loads the applicable context and checks permission before it calls the model. On failure the composer keeps the question for a manual retry.

Ask Geni keeps recent questions and answers encrypted on the selected computer. To share them with a paired phone, allow **Ask Geni** for that phone, then choose **Options → Review Ask Geni history → Share Ask Geni history**. This allows the phone to read, add to and clear the same conversation. **Revoke Ask Geni history** leaves ordinary model access in place.

In **Ask Geni → Assistant settings**, choose **Clear this chat** and confirm **Clear chat** to clear the conversation on the computer and approved phones. Agent sessions, open shells, skills, preferences and unsent drafts stay in place. Without shared history, the computer keeps up to six completed exchanges in memory for that phone. The previous reply reference expires after twenty minutes of inactivity or a change of connection or access. Those messages are excluded from saved desktop history.

Use `/settings` or **Assistant settings → What Geni remembers** to manage preferences. `/memory` opens them directly. `/remember Show blockers first` opens a draft. Pick where it applies and save it. If another device saved a change, refresh, review both copies and choose which to keep. Turn off **Learn my habits** to pause both learning and use of saved preferences. Linked phones with Ask Geni access share these settings on this computer.

After three similar requests on at least two days, look under **What Geni remembers** for **Review skill**. Check the name, shortcut and instructions. If a request ended with different quoted names, the draft can use `{input}` so you can supply the name each time. Save the skill to add it to the menu. Clearing the conversation removes the examples behind these suggestions. A phone needs permission to use saved chat.

Type `/` to search shortcuts by key or name. Geni moves up to three recently used skills to the top after two successful uses each. A correction within ten minutes of a saved shortcut answer belongs to that version. Geni adapts after matching corrections on two different answers. Editing the skill resets its ranking and style.

If a live update is waiting for a private draft, open **Ask Geni**. An account change hides the unsent question behind **Review draft**. Restore it to the composer only if it belongs with the current connection. **Show edit** on desktop also brings back an unsaved preference. Saving it or explicitly discarding it releases that update hold.

In **Ask Geni**, type `/model` to check the current connection or `/models` to pick a model for chat and planning. The list comes from the selected computer’s connection. Choose **Automatic** to return to the connection default. The choice leaves every agent’s own CLI, sign-in and model unchanged.

Open **Ask Geni** and type `/checks` to review the desktop’s To-do list. Choose **Hourly**, **Daily** or **Off** and save. Local checks run while the desktop host is open. The daily schedule uses that computer’s local time. An active meeting defers the check.

Choose up to 12 unassigned tasks in the order you want them to run. Review the entire message, agent, project and allowance before starting. **Start task** opens one new CLI and links it to the original task. **Start first and queue** can start one additional agent at each check after the previous one has replied and finished successfully. A batch needs a recent Codex subscription reading above the 10% reserve. Starting work can use the agent’s plan. Saving with no selection clears a queue and leaves started agents running.

On desktop, open **Settings → Devices** and select the phone. Enable control, Chat, Tasks, agent setup and Ask Geni for the shared project. Under **Options**, choose **Review To-do checks access**. Read what the phone can see and choose **Allow To-do checks** if appropriate. The phone can then review unassigned desktop tasks and start them in this project. Personal tasks on the phone stay separate. Revoking this access stops pending submissions and clears the list on the phone.

Use `/updates` to see live agents on the selected computer and paired hosts sharing Chat. Add a search term, such as `/updates pricing`, to filter by title, project, computer, status or agent. On a phone, a remote host must also grant the phone direct access. Opening a row rechecks permission and opens that specific master. It never sends a command.

Use `/skills` to manage shared instructions. Use `/goal Ship the pricing page` to select up to 12 agent sessions. **Show agents on other computers** adds paired desktops and servers with Chat access. Each linked item represents the master CLI, including when an extra shell has focus. **Save goal** keeps track of their status locally. Choose the session count to see the list or **Review blocker** to open a waiting terminal. Resolve any decision in the CLI.

Choose **Plan next steps** to send the goal and a short summary of the selected sessions to the configured Geni model. Check each proposed message. **Send to agent** delivers your edited text to that session once and leaves the Chat draft alone. A phone needs Chat and Ask Geni access for the same project and Terminal access to send. For a session on another computer, that computer must grant Chat to the desktop and the phone directly. Each needs Terminal access there for the phone to send. If the target or its permissions change, refresh and review the session again. Clearing a goal leaves the terminals running. A changed goal or master invalidates the plan. Use **Review edits** to copy or discard any changes you made to the proposed messages. These edits stay in memory on this device and block an automatic Dev reload. Changing the computer or assistant account, or losing access, clears them.

Under **Settings → Devices** on the computer, share project Tasks to show the phone a read-only summary of schedules in that project. Turn on **Allow viewing run history and running, pausing or resuming project schedules** to give that phone control. Run now uses the saved instructions and agent profile and may use paid tokens. The phone shows up to 12 run times and statuses per job. The summary and history exclude instructions, results, service checks and meeting jobs. Revoking Tasks or schedule control closes open menus on the next refresh. The computer checks the grant again for every change.

To create a schedule from a phone, also enable **Allow scheduling new tasks with shared agent names and remaining allowance**. In **Tasks → Scheduled** choose **Schedule a task**. Enter a title that can appear in shared Tasks and private instructions for the worker. Review the computer, agent, allowance, date and time before pressing **Schedule job**. Times refer to the computer’s time zone. A weekday start on a weekend moves to Monday. Removing schedule creation, schedule control or Tasks pauses jobs delegated by that phone. Granting access again leaves them paused. Editing and saving such a job on the computer transfers responsibility to the computer.

On the phone, open **…** on a schedule you created. **Edit schedule** loads the instructions only after the computer checks that the job still belongs to this phone and profile. If someone changed it while you were editing, review the latest version before saving. Moving a paused job keeps it paused. **Remove schedule** asks for confirmation and keeps earlier reports on the computer.

You can also open a draft with **Tasks → + → Schedule a task** or type `/schedule-agent Review QA milestones` in Ask Geni. The Tasks button opens the form directly. In chat, the desktop model responds before the form opens. **Cancel** leaves existing jobs and the original task text unchanged. **Tasks → + → Start with an agent** opens New task on desktop. On a paired phone this action checks the project and agent before opening one master terminal. In **Settings → Devices** on the computer, enable Chat, Terminal, project Tasks, agent setup and the new task permission. Removing Chat, Terminal, Tasks or agent setup clears that last permission. Review the computer, project, profile and instructions on the phone. **Start task** sends one first message and links the new shared task to that master. An uncertain receipt keeps the draft for manual review. Check Agents and Tasks before sending again.

In **Tasks → Scheduled** on the computer, open a schedule and select the run you want. The report stays on that run when another starts. **Open session** shows the recorded conversation for that run. To stop future runs, use **Remove schedule** and confirm on the computer. A change from another window cancels the confirmation. Previous run reports remain available under Recent runs. **Remove agent** ends an Inbox or Calendar agent. An Inbox agent takes its updates and chat with it, and tasks made from them stay. A Calendar agent takes its events, and saved meetings and notes stay. A run has to end before its agent can go.

An ordinary job starts the installed CLI in a separate session with the selected profile. Codex uses `codex exec --sandbox read-only -` and checks whether it trusts the project. For automatic runs the host requires a fresh subscription reading with more than 10% remaining and an available agent. The host currently verifies subscription capacity for Codex only. Other profiles can still run a computer-created job through **Run now**, subject to the profile’s billing. A skipped occurrence appears in history. The scheduled run never continues a foreground agent or opens a shell in that item.

To use the same CLI in an external terminal, choose **Hand back → Copy command** in the local master pane. Run it on the agent’s host in PowerShell on Windows or your shell on Linux or macOS. The command attaches to the running process and takes input only if the writer is free. Press **Ctrl+]** to detach and leave the CLI running. After a continuation, copy a new command.

Use **Manage session → Stop agent → Finish session** in the host window at an empty CLI prompt. This gives the provider time to save its session. Use **Force stop** only if you accept losing work. The host intercepts commands that would detach an attached CLI or replace its conversation, including `/exit --delete` and `/resume`. An idle Ctrl+C leaves the session open. Copying selected terminal output leaves the CLI untouched.

If the CLI exits, its conversation keeps the same item. Existing shells remain available under it. Continue the saved conversation when the CLI supports it to run the agent again. If a provider cannot verify the original session, start a separate item. Rebuilding the window does not automatically launch a second agent.

On a paired phone, open the saved conversation and choose **Continue session** for Claude Code or **Continue** for Codex on a server. The managing computer can also continue an eligible conversation from paired Chat. The host must share that project and grant both Chat and Terminal access to the device. The same agent reopens with its original profile and project. Other shells stay open. Each device keeps its own unsent reply.

For an earlier Codex session, choose **Continue** on the computer that owns it. The first continuation checks the original user and workspace. Togle opens the exact saved thread in the installed CLI under the same Agents item. An open writer, a changed profile, a missing history file or two matching files can prevent continuation. Resolve that issue and retry from the original item. Opening **Terminal** on its own never starts a replacement conversation.

## Preview shared UI components

Run `npm run dev:ui` to open shared task rows, status marks, search, tabs, buttons and dialogs with sample data. Switch between System, Light and Dark, and use Compact to inspect the touch layout. The preview uses the same product fonts and palette as the app and works without a Dev account or host.

## First run

Install Node 24 and Rust. The Dev and build commands need no installed npm packages. Run `npm ci` before `npm run icons`, the local sign-in check, the offline signing kit or the Windows console test. Set `TOGLE_GHOSTTY_VT` to the verified desktop Ghostty 1.1.0 library, in your shell or the ignored `dist-dev/tools.env` file. That file can also set `CARGO_TARGET_DIR` for build caches and `TOGLE_NATIVE_TOOLCHAIN_BIN` for a local compiler toolchain. On Windows, use the MSVC toolchain or a GNU toolchain with a working `dlltool`. [Native Dev setup](../native/README.md#open-native-dev)

Choose the service setup available to you.

- **Local team checkout.** Check out `build` in the internal relay repository in a folder named `togle-private` next to this checkout. Install Docker with Compose and run `npm --prefix ../togle-private/courier/cloudflare ci` once. `dev:all` starts the local database, account service, test mailbox and relay. `npm run dev:services` starts those services separately. Start the Docker engine on Linux.
- **Hosted Dev.** Set `TOGLE_DEV_ACCOUNT_URL`, `TOGLE_DEV_ACCOUNT_KEY` and `TOGLE_DEV_RELAY` in the ignored root `.env.dev`. Use the Dev account project's HTTPS origin, its public client key, and the team's dedicated `wss://…togle.app/v1` endpoint.
- **Local UI only.** The desktop can run without account settings. Mobile pairing and remote sessions need Dev services.

The VPS needs a Linux login over SSH, Rust, C and C++ build tools, OpenSSL development headers, `pkg-config`, `tar`, `flock`, `sha256sum`, and a running systemd user manager. The x86-64 workflow can build the pinned Ghostty library on the VPS. To supply your own verified, architecture-matched library, set `TOGLE_NATIVE_VPS_GHOSTTY_VT` in `dist-dev/tools.env` to its absolute path on the VPS. The workflow uses the `togle-native-dev-workflow-host.service` user service and workspace.

## Pair devices

Open **Settings → Devices** on the desktop, sign in with a test address such as `dev@example.com`, and create a device group. For local services, get the code from the [Dev mailbox](http://127.0.0.1:55434). Use that account on the other Dev devices.

On mobile, sign in and join using a fresh invitation from **Settings → Devices** on the desktop. Approve the phone there and grant it access to a test folder. To pair a Dev VPS:

1. Run `npm run dev:cli -- --host my-vps device-code dev@example.com`.
2. Pass the code through standard input to `npm run dev:cli -- --host my-vps device-verify dev@example.com`.
3. Create a fresh invitation in desktop Settings. Pass the invitation through standard input to `npm run dev:cli -- --host my-vps device-join "My Dev VPS"`, then approve the VPS and choose what to share.

For assisted enrollment, use the managing desktop of your group. If you have no group yet, create one under **Settings → Devices**. Connect Geni and ask it to set up the VPS.

1. Enter the SSH name of your server or pick one from the SSH settings of this computer, then choose **Connect**. The server needs a key that works without a password prompt, and you must have accepted its host key once. Togle builds and installs the Dev host over SSH. The first build can take several minutes. If the connection fails, the page names the reason and Togle tries again. The desktop keeps the server connected while its window is open and connects it again with the next one. A stack started with `npm run dev:live -- my-vps` already connects that server, so choose **Check VPS sign-in** there.
2. Verify the SSH destination, account and server display name. An existing membership or a different account stops enrollment.
3. Choose **Email me a sign-in code** if needed. Enter the code in the private field and select **Sign in on the VPS**. Never send the code to a model.
4. Choose **Create a VPS invitation**, then send it to the displayed alias. The form sends the code and invitation through SSH standard input. It keeps them out of arguments and chat history.
5. Check the name, role and device ID. Choose **Approve this VPS** only for the intended request. Membership and each project or agent permission are separate choices. No agent starts during enrollment.

6. Under **Share a VPS project**, select **This computer** or a paired phone. Choose the views and controls to grant for the shared project. For example, a phone can read calendar briefs without permission to run checks.
7. Select **Review permission changes**. Check the VPS, project, device ID and changes before applying. Wait for **VPS confirmed these permissions**. Repeat for other devices as needed. You can return here on a paired VPS by asking Geni to set it up again.

8. To use Geni on the VPS, select a paired phone under **Share a VPS project**, then **Ask Geni on this VPS**. On an unconfigured VPS, you can review a local Codex profile with an existing sign-in and choose **Connect profile**. This step leaves phone access off. An existing AI connection stays in place.
9. Choose **Allow Ask Geni on this phone** and confirm on the named VPS. On the phone, open Ask Geni and select the VPS. To share the saved conversation, return to the computer and review **Share saved Geni history**. To withdraw history alone, choose **Stop sharing saved Geni history**. **Remove Ask Geni access** withdraws both.

Each review lasts three minutes and applies once. A pairing, project or permission change invalidates it. If the connection drops after confirmation, read the current permissions again. The model and the phone cannot change VPS permissions. Start checks separately after connecting a profile on the server.

The phone and a standalone desktop show a setup guide. Enter an alias there to copy a Dev command. Neither the model nor the phone can select an SSH endpoint for the managing computer. An already running launcher needs a fresh start to pick up changes to the launcher script.

Togle Native Dev keeps its profiles and pairing records apart from an installed Togle or Togle Beta. Connect each device once in Native Dev.

### Android

Use Android API 28 or later on an x86-64 or ARM64 device. Install Android SDK Platform 36, Build Tools 36.0.0, Android NDK and a JDK. Set `ANDROID_HOME`, `JAVA_HOME` and, if needed, `ANDROID_NDK_HOME` in the shell or `dist-dev/tools.env`. On Linux and macOS, APK builds also use PowerShell Core.

Put the verified Ghostty Android library at `dist-dev/native/android/<abi>/libghostty-vt.so`, where the ABI is `x86_64` or `arm64-v8a`. Alternatively, set `TOGLE_NATIVE_ANDROID_GHOSTTY_X86_64` or `TOGLE_NATIVE_ANDROID_GHOSTTY_ARM64` to the corresponding library path.

Run `npm run dev:android` to build and install `app.togle.native.dev`. Use `--serial <serial>` or `ANDROID_SERIAL` to select a device. Use `npm run dev:android -- --prebuilt` to install the cached Native Dev APK. `npm run dev:connect` reopens the installed Native app and restores loopback port forwarding.

On Windows, you can use portrait LDPlayer 9 with local ADB enabled. Set `TOGLE_LDPLAYER_HOME` and `ANDROID_SERIAL` for the selected Dev instance in `dist-dev/tools.env`. If Quick Boot restores a stale clock, set `TOGLE_DEV_SYNC_AVD_CLOCK` to the exact name of the virtual device. Dev checks that name before setting its clock.

### iPhone

Use an Apple Silicon Mac with Xcode and an installed iPhone simulator runtime. Install the Rust target with `rustup target add aarch64-apple-ios-sim`. Run `npm run dev:ios` to build and open `app.togle.native.dev.ios`. Use `npm run dev:ios -- --simulator <name-or-UDID>` or set `TOGLE_DEV_IOS_SIMULATOR` to choose a simulator. The simulator reaches local Dev services through loopback. [Native mobile build commands](../native/README.md)

## Daily controls

| What you need | Command |
| --- | --- |
| Run the full setup | `npm run dev:all -- my-vps` |
| Run the Rust desktop | `npm run dev` or `npm run dev:desktop` |
| Compile the host and desktop without opening a window | `npm run build` |
| Build Android for a phone or emulator without ADB | `npm run build:android` |
| Build the iOS simulator app on a Mac without starting Simulator | `npm run build:ios` |
| Build and open the Native phone on this platform | `npm run dev:mobile` |
| See desktop Dev tasks | `npm run dev:cli -- tasks` |
| Verify local Native sign-in and device pairing | `npm run dev:check` |
| Check the installed Rust VPS host | `npm run dev:cli -- --host my-vps status` |
| Send a single host revision | `npm run dev:vps -- my-vps` |
| Watch Rust host changes without starting the UI | `npm run dev:watch -- my-vps` |
| Run just the local services | `npm run dev:services` |
| Build a portable Rust desktop | `npm run pack` or `npm run pack:dev` |

On `build`, the normal desktop build compiles the native window and its host. The portable Dev package includes the validated public Dev account settings and relay when configured. Loopback services must still be running for pairing. Set all three runtime settings together to use a different Dev instance. A local terminal works without signing in.

The Android build prints paths for both `arm64-v8a` and `x86_64`. To build just one, use `npm run build:android -- --abi arm64-v8a`. For the disposable emulator tests, `npm run build:android -- --abi x86_64 --fixture` produces the separate app `app.togle.native.dev.fixture`. The tests clear that fixture's storage.

For a connected iPhone build on a Mac, install the `aarch64-apple-ios` Rust target, set `TOGLE_NATIVE_IOS_SIGN_IDENTITY` and `TOGLE_NATIVE_IOS_PROVISION`, then run `npm run build:ios -- --device`. This builds and verifies the signed app without installing it. Use Dev services reachable from the phone.

For the local sign-in check, run `npm ci`, build the Native host, and start the loopback services. The first run also builds the last desktop and phone app from before the Rust version, so the checkout needs commit `67b3c08`. The portable bundle launcher path prints when packaging finishes. On `build`, `npm run open` opens the Native workspace from the checkout.

With local services, the watcher forwards account and relay ports 55431 and 18787 over SSH. A one-off sync needs `npm run dev:tunnel -- my-vps` running separately for the VPS to use the local account and relay. A server that you connect in the app gets the same tunnel from the desktop. Keep one tunnel per VPS user. After a network interruption the watcher and the standalone tunnel retry after 10 seconds. The standalone tunnel only forwards ports, so reconnecting it leaves the running host and agent sessions in place. **Ctrl+C** stops retries and closes the tunnel. Use `npm run dev:cli -- --host my-vps shutdown` to ask an idle VPS host to quit. Stop the local service containers with `npm run dev:services -- stop`.

## Environments

| Branch | Desktop | Linux host | Mobile app ID | Updates |
| --- | --- | --- | --- | --- |
| `build` | Togle Native Dev | `togle-native-dev-workflow` | `app.togle.native.dev` on Android, `app.togle.native.dev.ios` on iOS | Local builds and SSH |
| `beta` | Togle Beta | `togle-beta` | `app.togle.mobile` | Signed prereleases |
| `main` | Togle | `togle` | `app.togle.mobile.production` | Stable releases |

The published releases of Togle and Togle Beta still contain the earlier Electron and React Native apps. [Migration status](native-migration-status.md) lists what the Rust apps need before they replace them.

The Beta retains its original mobile ID for in-place upgrades. [Release instructions](releasing.md) cover promotion and signing.
