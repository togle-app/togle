# Reach: Togle across your devices

Reach is the development name for Togle Pro’s hosted device connection. The Togle client pairs devices and checks which actions each may take. The relay checks the account entitlement and carries messages encrypted between the devices. The Android pilot uses the Togle mobile app. The separate Studio desktop app handles call audio.

**Status.** Togle Beta connects to the hosted relay for accounts enabled for device testing. Use Settings → Devices to choose a shared folder and enable remote actions on each host you want to control. Public Togle keeps device access off until the security review and relay readiness checks are complete. Togle account sign-in and the Pro waitlist are available separately.

Cloudflare device connections use fresh encryption keys for shared tasks, Chat, and Terminal. Devices marked **Update required** need Togle Beta 24 or later to connect. Update each affected desktop in Settings → Updates or update the Android app through its beta update flow. On a Linux host with a built-in updater, run `togle-beta update --when-idle`. For older Linux hosts, download `install.sh` from the latest beta release and run `sh install.sh --headless` on the server when its tasks are idle. The installer checks the signed release and keeps the existing pairing. [Togle beta releases](https://github.com/togle-app/togle/releases)

## What is built

- **Your devices** in Settings → Devices. Sign in and choose **Enable remote access** on the computer you want to manage the group. Choose **Show invitation** to add a device. Scan the QR code with your phone or copy the invitation to paste into Togle on the new device. Confirm the device’s name and role on the managing computer. A new phone or desktop starts with view-only access. Select **Allow remote control on this computer** at pairing to give it remote control and any supported Chat replies on the managing computer. Use **Remove** to revoke the device.
- **Recovery.** Choose **Copy recovery key** on the managing computer and paste the key into your password manager. On a replacement computer, choose **Use recovery key** and paste it there. Save the new key after recovery and pair the devices you still use.
- **Agents across devices.** **This computer** comes first. Each paired computer and server has its own foldable section, including an offline device or one with no recent tasks. Open a task to see its reported state and current request. Paired computers can **Refuse** a command or **Stop** a managed task when the host allows it. A desktop with Terminal access can also choose **Allow once** in Chat for a supported command or file change whose details are shown in full.
- **A record** (Settings → Devices): what other devices did on this computer, and a system notice each time.

Use **YOLO off** in a supported session’s header to enable automatic approval of eligible commands and file access. The confirmation also covers pending approvals. The setting applies to the running session and the agent keeps its sandbox. **YOLO on** turns it off. A desktop with Terminal access can change the same setting for a shared session. Turning off remote control or revoking that desktop’s access ends YOLO when it was enabled remotely.

**Give to an agent** can target another device. Choose the device and a task that accepts messages. With Terminal access, you can also choose **New task** and an agent installed on that device. The **Folder** picker starts in the shared project or selected group’s project. It can browse inside the shared folder when **Include subfolders** is enabled on the host. The same shortcut is available in the host’s section in Agents.

The release roadmap includes earlier conversation history, synced to-dos and notes, and the public mobile app.

## Linux without a desktop

On a Beta release that includes a signed Linux host archive, the existing Linux install command chooses the background host when run without an X11 or Wayland display. Use `sh -s -- --headless` at the end of the install command to select it explicitly, or `sh -s -- --desktop` to select the graphical app from a terminal without a display. Beta 6's published archives contain only the graphical Linux app.

The installer starts Togle and opens setup in the terminal. On your managing computer, sign in and open **Settings → Devices → Add a device → Show invitation**. Copy the invitation, paste it at the server's terminal prompt, then approve the server in Devices. In the server terminal, choose the project folder and confirm remote control. It starts selected for new setups. Each paired device can see sessions in the chosen folder. Remote control applies to Togle-managed sessions. Run `~/.local/bin/togle-beta setup` to resume setup or change the folder and remote control. The host reconnects with its own device keys and keeps its agent records in its private profile.

Run the Linux host as a regular user with your distribution’s `bubblewrap` package and user namespaces available. Togle starts agent processes in a separate Linux user and mount namespace. The sandbox keeps the host profile and its device keys private while allowing project access, saved conversations, provider credentials, and received attachments. An upgrade uses the existing device identity. The installer checks the sandbox before restarting the host. Existing conversations can be reopened as protected sessions.

```sh
~/.local/bin/togle-beta status
~/.local/bin/togle-beta pair
~/.local/bin/togle-beta share "$PWD"
~/.local/bin/togle-beta actions on
~/.local/bin/togle-beta run codex "Tell me which project folder is open."
```

Share a specific project folder. In setup, choose **Include sessions in subfolders?** to include projects beneath it and **Share recent conversations from terminal sessions?** to let paired devices read those conversations. For the same setup from the command line, use `togle-beta share --include-subfolders --include-terminal-history "$PWD"`. Use `--include-terminal` for titles and status only. Sessions managed by Togle also support optional remote actions. To see task and request IDs locally, use `togle-beta tasks` and `togle-beta show <task>`. You can answer requests directly on the host with `togle-beta answer`. The host stays up after closing the terminal. Use `togle-beta start` after a reboot and `togle-beta shutdown` to stop it. The release host connects to the same relay as the desktop Beta.

On the computer that manages the device group, choose **Continue** to resume a saved Claude Code conversation, or **Take control** to move a running Claude Code session into Togle. For a working session, choose **Stop turn and take control** to confirm that Togle may interrupt the turn. A session waiting for an answer or running background commands or monitors becomes eligible once those clear. The Linux host reopens the saved conversation so you can continue it from your desktop.

An existing Claude background job reopens with its saved settings and requires Terminal access. If the job has its own permission prompts, answer them in Terminal. When a managed agent needs model setup, the setup terminal also accepts its native commands, including `/exit`.

On a Linux host, `togle-beta setup` defaults to view-only. Enable remote control to allow actions from the managing desktop. Setup then offers **Allow remote Terminal from [desktop name]?** as a separate choice. On a new setup, press Enter to keep Terminal off or type `y` to allow it. When you run setup again on a configured host, Enter keeps the current choice. Terminal access gives the named desktop keyboard access to shared agent terminals, including commands and approval prompts. On a desktop host, share a folder and enable remote control for the desktop in Devices, then choose **Allow remote Terminal** and confirm. The host limits access to Togle-managed sessions in the selected folder and gives the keyboard to one desktop at a time. Close Terminal or choose Chat to release the keyboard. The agent keeps running. On Linux, use `togle-beta terminal-access` to list paired desktops or `togle-beta terminal-access allow|revoke [device ID]` to change access. With no device ID, these commands target the managing desktop.

Use **Remote control** beside a device in Settings → Devices to choose what it can do on this computer. Turning it off makes the device view-only here and closes its active Terminal. **Other devices may act on this computer** enables the permissions you’ve granted on this host. On Linux, run `togle-beta control-access` to list the paired devices, then `togle-beta control-access allow <device ID>` or `togle-beta control-access revoke <device ID>`.

On the managing PC or Mac, open **Settings → Devices → Phone access on [device]**. Choose **Allow replies and task controls** beside a paired phone to let it reply in Chat, answer questions and stop shared tasks on that device. Choose **Make view only** to revoke those actions. This works for the managing computer’s own sessions and for paired Windows, macOS and Linux hosts that allow Chat replies and remote control from it. Each host applies its own remote-actions setting.

Use **Chat replies** to choose which devices with remote control may send messages to shared sessions. On Linux, run `togle-beta chat-access` to see those settings, then `togle-beta chat-access allow <device ID>` or `togle-beta chat-access revoke <device ID>`. On upgrade, previously paired devices keep their existing access on each host.

Build a host archive on its target Linux architecture with `npm run build:linux-host`. Use an installed Node distribution with its license at `../LICENSE` relative to the Node binary, or set `TOGLE_NODE_LICENSE` to the distribution's license file. Sign the archive alongside the desktop installers with the offline release key. The `--local-test` build has a separate artifact name and accepts a loopback test relay.

## Private device control pilot

Run the desktop host from source with a fresh Togle profile, a local development courier and an account with pilot access. Configure these variables before starting Electron.

| Variable | Value |
| --- | --- |
| `TOGLE_COURIER` | Local pilot courier WebSocket URL |
| `TOGLE_ACCOUNT_SUPABASE_URL`, `TOGLE_ACCOUNT_SUPABASE_KEY` | Local pilot account URL and public client key |
| `TOGLE_PHONE_PILOT` | `1` to let a paired computer or phone select a listed Codex answer |
| `TOGLE_PHONE_PILOT_FOLDER` | Full path to a new temporary demo folder. Start the test task in this exact folder to share it. |
| `TOGLE_PHONE_PILOT_ACTIVITY` | `1` to let a paired pilot phone open recent activity and usage for managed sessions in the configured folder |
| `TOGLE_PILOT_ACCOUNT_USAGE` | `1` to also share provider-wide totals and account limits with paired controllers |
| `TOGLE_PHONE_PILOT_MESSAGES` | `1` to enable the phone’s composer, queue controls and Stop for eligible sessions in that folder |
| `TOGLE_DESKTOP_PILOT_ACTIVITY` | `1` to share the latest conversation, model and session usage from that folder with paired computers |
| `TOGLE_GENUINE_QUESTION_SMOKE` | `1` to enable the Codex input tool on new threads for this test |

Sign in under **Settings → Accounts → Togle account**. In **Settings → Devices**, choose **Enable remote access** and confirm on the computer. Choose **Show QR code** and scan it from the phone after signing in there. Confirm the phone’s name and role on the computer. Enable **Other devices may act on this computer**.

Start a Codex task in the demo folder. Ask it to offer **Which color should I print?** with **Blue** and **Green**, then print the chosen color. Open the task from **Agents** on another paired computer, or open the question on the paired Android pilot. Select **Green** and verify the result on the host. Each computer can host and answer in the same group. To try the reverse direction, configure the same development pilot settings on the second computer and start a task there.

Both controllers send the option index, task key and current request ID in an encrypted action. The host checks the caller, its permissions and the live request before accepting an answer. A question gets a fresh ID on each occurrence and accepts a single answer. Android receives the eligible question and its title from the configured workspace. Desktop also sees shared task status and supported controls.

With activity sharing enabled, the phone lists recent managed sessions in the configured folder and fetches their model, messages, work counts and session usage as you open them. The report leaves out separate command and file entries and hides common secret patterns from conversation text. With `TOGLE_PILOT_ACCOUNT_USAGE=1`, Agent usage also shows the host's provider totals and account limits across folders. The host can continue sharing these read-only reports with remote actions turned off.

Enable message sharing alongside activity sharing to try the composer. The desktop records messages in the same task conversation. When the task is waiting for an answer or the agent needs to finish its turn, the message goes into the desktop’s queue. The phone can remove queued messages and send them when the task is ready. The desktop’s remote-actions setting governs these controls.

With desktop activity enabled on a host, open one of its managed tasks under **Agents** on a paired computer. The conversation opens with its model and session usage. Account-wide limits follow the host’s account-usage setting. It refreshes while it is open. The view is available when remote actions are turned off on the host. Enable desktop activity on each pilot computer that should share its conversation.

When the receiving device is offline, desktop and Android can keep a Chat reply on the sending device. They check the current session and permissions again before delivery. Task lists and open conversations catch up when the connection returns. Terminal input and remote approvals apply to a live session. If both devices support receipt recovery, a reconnect can confirm a forwarded action by its original ID without running it again.

## How it works

The parts are in `src/main/reach/`:

| File | What it does |
| --- | --- |
| `crypto.ts` | Each device's keys (Ed25519 to sign, X25519 to agree on locks), CPace for codes, AES-256-GCM locks per pair of devices, passes, and proofs for an Allow |
| `book.ts` | The list of your devices each device keeps and checks: the managing computer signs week-long passes and revocations, and each device verifies its pinned signing key |
| `pairing.ts` | The authenticated exchange for a QR invitation or typed code |
| `recovery.ts` | Recovery key creation and proof of possession for a specific replacement computer |
| `link.ts` | The connection to the courier: hello with this device's public keys, a signed challenge, and trying again after a drop |
| `reach.ts` | All of it together: signing in, codes, adding and removing, what passes between devices, and acting on a task |
| `access.ts` | Who may do what on this host: what each of your other devices may see here and do here. `test/reach-access.test.mjs` has the rules as a table |
| `share.ts` | What a computer tells your other devices about its tasks: the least they need, with recognized credentials hidden and sensitive commands kept on their host |
| `studio-account.ts` | Signing in to a Togle account with a code sent by email |

**Adding a device.** The managing computer creates a one-time invitation containing a signed room identifier and a pairing secret. Scan the QR code on the phone or copy the invitation from the managing computer into the new device. The devices verify possession of the pairing secret through CPace. The relay receives the signed room identifier and carries the exchange. The managing computer shows the device’s name and role before signing it in. Upgrading a paired device that lacks a Cloudflare pass requires a fresh invitation. Its saved sharing settings carry over when it rejoins the same managing computer.

**Between devices.** Every message is encrypted for one other device and authenticated with the sender and recipient identities. A device accepts messages from peers with a current pass. A server only learns about peers that can connect to it and shares its own tasks. An act from another device counts only within two minutes of being made, and only once. The host checks the sender's role, that Togle runs the task, and that the request still waits.

Current clients on Cloudflare use their paired identities to authenticate a Noise KK handshake. Each reconnect creates fresh keys for the two directions, and the receiver rejects duplicate encrypted records. Desktop, Linux hosts, and Android share the session implementation. Initial roster exchange and traffic with older clients use the existing pair key. Once a client has verified a peer's signed Noise capability, it requires a Noise session for application messages with that peer. [Noise Protocol Framework](https://noiseprotocol.org/noise.html)

**First setup and recovery.** Each managing computer proves possession of its own key and creates an isolated group. One Togle account supplies Pro access to multiple groups. Account access alone does not grant any device’s permissions or reserve a first-computer slot. The managing computer can add devices, and paired devices can use the agent controls each host enables. Recovery proves possession of the saved key for the old group and binds the proof to the replacement’s fresh challenge and new recovery public key. The relay replaces only that group atomically. The saved old key expires when recovery succeeds.

When the managing computer reconnects and the relay asks it to restore an account-backed directory, it sends signed passes for the devices it still trusts. The relay checks current account membership and removals before adding offline devices to its directory. The managing computer and signed pairing records stay in place during this repair.

The managing computer signs its public recovery key into the encrypted device book. A paired device that saved this key verifies the replacement's signed proof when the relay announces the change. The proof binds the account, relay origin, replacement device keys, and new public recovery key. The recovery seed stays on the managing computer and with the person who saved it.

After entering the saved recovery key, open Togle on your other devices. In **Settings → Devices** on the replacement computer, select the returning devices you recognize and choose **Reconnect selected devices**. Each approved desktop, Android phone, or Linux host verifies its own encrypted approval and reconnects with a fresh pass. The relay checks that the device belonged to the previous group and still has a valid pass. Older clients and devices whose passes have expired can use a new invitation.

Remote control, Chat replies, and Terminal access require approval on their hosts. A Linux host can reconnect before choosing which folder to share with the new group.

**Local confirmation.** Togle prompts for Touch ID on supported Macs. Windows, Linux, and Macs without Touch ID use a native consent dialog. That dialog confirms intent in the active desktop session. Operating-system user verification on those platforms remains future work.

**Limits.** Remote actions require a current relay membership check at dispatch. Hosted application traffic uses negotiated session keys for forward secrecy. Initial roster exchange uses the paired device keys. A peer that cannot negotiate session keys shows **Update required**. Compromising an authorized endpoint exposes whatever that endpoint can access. Public device access depends on completing the security review and hosted relay checks.

**Removal.** A removed device is told at once if it is online, and the removal travels with the list of your devices to the others, signed by the computer that removed it. A device removed while it was off learns it the next time it connects. A removed phone or server can't renew its pass, so it runs out within a week everywhere.

## The courier's messages

The messages between Togle and the courier are in [`src/shared/courier-protocol.ts`](../src/shared/courier-protocol.ts). The hosted Togle Pro service uses that public format. Other implementations can use it too. Each destination device verifies the message and decides whether the action may run.

## Timing a relay connection

Start the desktop app or the Linux host with `TOGLE_REACH_TIMINGS=1` to log local connection timings. Look for `[reach timing]` in the desktop process output or the host's `host.log`. Connection entries show actual retry wait, admission, WebSocket upgrade, challenge, and proof durations. After an open Cloudflare connection drops, the first retry uses about 250 ms with jitter and later retries back off.

On desktop, `tasks-ready` records the time from the start of a connection or reconnect to the first accepted remote task list. Android can capture the same duration through the phone client's optional timing callback. The sample contains only the device type and duration.

A fresh, visible desktop conversation also records the time from receipt on the desktop connection to arrival in the renderer, the React commit, and the next frame after a paint opportunity. These timings contain durations and outcomes without session content or device identifiers.

## Tests

- `test/reach-crypto.test.mjs`: keys, codes, locks, passes and proofs.
- `test/reach-book.test.mjs`: the list of devices, adding by code (a wrong code, out of order, tampered), and what is shared about a task.
- `test/reach-service.test.mjs`: three devices through a stand-in courier (`test/fake-courier.mjs`): group enrollment and isolation, typed pairing, task sharing, Refuse and Stop, revocation, reconnects, and recovery key rotation.
- `test/tasks-ui.cjs` (`npm run test:tasks:ui`): another device's tasks in Agents, Refuse and Stop, and Settings → Devices.

`scripts/profile.cjs` runs Togle with a data folder of its own, to try two Togles on one computer.
