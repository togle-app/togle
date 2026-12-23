# Reach: Togle across your devices

Reach is the development name for Togle Pro’s hosted device connection. The Togle client pairs devices and checks which actions each may take. The relay checks the account entitlement and carries messages encrypted between the devices. The Android pilot uses the Togle mobile app. The separate Studio desktop app handles call audio.

**Status.** Togle Beta connects to the hosted relay for accounts enabled for device testing. Pairing a desktop shares the sessions shown in Agents across projects and gives paired phones access to its agent usage. Choose **Show earlier sessions** on a paired device to load older sessions. Archived and removed sessions stay hidden from the shared list. Use **Allow control** beside a device to give it Chat replies and task controls.

Cloudflare device connections use fresh encryption keys for shared tasks, Chat, and Terminal. Devices marked **Update required** need Togle Beta 24 or later to connect. Update each affected desktop in Settings → Updates or update the Android app through its beta update flow. On a Linux host with a built-in updater, run `togle-beta update --when-idle`. For older Linux hosts, download `install.sh` from the latest beta release and run `sh install.sh --headless` on the server when its tasks are idle. The installer checks the signed release and keeps the existing pairing. [Togle beta releases](https://github.com/togle-app/togle/releases)

## What is built

- **Your devices** in Settings → Devices. Sign in and choose **Enable remote access** on the computer you want to manage the group. Sign in to the same Togle account on the new device, then scan the QR code or paste its invitation from **Show invitation**. Review the name and role on the inviting device. On the managing computer, turn on **Allow control** before clicking **Add device** to share Chat replies and task controls with a new phone or desktop. Leave it off for view-only access. An invitation from another paired device shares the inviter’s access. Choose **Remove** beside a phone or server to revoke its pairing. On a computer, **Remove** can appear under **Options**.
- **Recovery.** Choose **Copy recovery key** on the managing computer and paste the key into your password manager. On a replacement computer, choose **Use recovery key** and paste it there. Save the new key after recovery and pair the devices you still use.
- **Agents across devices.** **This computer** comes first. Each paired computer and server has its own foldable section, including an offline device or one with no recent tasks. Open a task to see its reported state and current request. Paired computers can **Deny** a command or **Stop** a managed task when the host allows it. A desktop with Terminal access or a phone with Chat access can choose **Approve once** or **Deny** in Chat when the host can show the complete approval details.
- **A record** (Settings → Devices): what other devices did on this computer, and a system notice each time.

**YOLO** applies to one running session. Choose **YOLO off** and confirm to approve eligible commands, file access and Claude Code connector calls, including requests already waiting. The agent keeps its sandbox. Choose **YOLO on** to switch it off. If another device enabled it, withdrawing its grant ends that authorization.
A Codex follow-up can appear while the agent continues working. Look for **Question for you**. A device with permission to answer sees the available choices when the question can be shared in full. An answer applies to that question once.


Sign-ins, questions and prompts requiring a person can still interrupt the session. For a supported ChatGPT app, choose **Sign in** in Chat or Terminal, use the same ChatGPT account as the session, then choose **I’ve signed in** or **Skip**. Opening the link alone leaves the question pending. For a prompt the agent handles itself, choose **Open Terminal** in Chat. Togle preserves your draft.

For a Codex connector call, review the server, tool and arguments before choosing **Approve once** or **Deny**. A separate sign-in can follow. A project shell in an isolated profile cannot answer an interactive Codex form. If Togle cannot present the request safely, **Decline request** lets Codex continue without granting access.

**Give to an agent** can target another device. Choose the device and a task that accepts messages. With Terminal access, you can also choose **New task** and an agent installed on that device. The **Folder** picker starts in the shared project or selected group’s project. It can browse inside the shared folder when **Include subfolders** is enabled on the host. The same shortcut is available in the host’s section in Agents.

The release roadmap includes earlier conversation history, synced to-dos and notes, and the public mobile app.

## Linux without a desktop

On a Beta release that includes a signed Linux host archive, the existing Linux install command chooses the background host when run without an X11 or Wayland display. Use `sh -s -- --headless` at the end of the install command to select it explicitly, or `sh -s -- --desktop` to select the graphical app from a terminal without a display. Beta 6's published archives contain only the graphical Linux app.

The installer starts Togle and opens setup in the terminal. Enter the email for your Togle account and the code sent to it. Open **Settings → Devices → Add a device → Show invitation** on a device signed in to that same account. Paste the invitation at the server's terminal prompt and approve the server in Devices. In the server terminal, choose the project folder and confirm remote control. Each paired device can see sessions in the chosen folder. Run `~/.local/bin/togle-beta setup` to resume setup or change remote access. After pairing, the host reconnects with its own device keys.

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

On a Linux host, `togle-beta setup` defaults to view-only. Enable remote control to allow actions from the managing desktop. Setup then offers **Allow remote Terminal from [desktop name]?** as a separate choice. On a new setup, press Enter to keep Terminal off or type `y` to allow it. When you run setup again on a configured host, Enter keeps the current choice. On a desktop host, turn on **Allow control** beside the device, then open **Options**, choose **Allow remote Terminal** and confirm the work folder when prompted. Terminal access gives the named desktop keyboard access to Togle-managed sessions in that folder, including commands and approval prompts. On a phone, tap a writable terminal to type. The grid fits the phone width and history scrolls vertically. Close Terminal or choose Chat to release the keyboard. The agent keeps running. On Linux, use `togle-beta terminal-access` to list paired desktops or `togle-beta terminal-access allow|revoke [device ID]` to change access. With no device ID, these commands target the managing desktop.

To let a paired phone reply or control tasks, open **Settings → Devices** on the managing computer. In the phone’s row, choose the computer or server next to **On**, then turn on **Allow control**. **This computer** changes access on the computer in front of you. Each choice affects only the selected host. A phone with the older **Task controls only** setting can get Chat by turning control off and back on. A host appears when it is connected and allows the managing computer both Chat and task controls. The switch stays disabled if the selected host stops reporting its permissions. The host checks the request again when it saves the change.

**Using Terminal on a phone.** With **Allow control** and Chat, a phone can watch a shared agent screen. Terminal shows everything the agent prints, including paths and secrets. Chat can hide sensitive output. A phone cannot resize the host screen. The host can reopen a closed screen when another client is not using it.

Switch between **Chat** and **Terminal** in the same session to keep the selected pane and its position. The phone keeps the display connected while you read Chat and disables terminal input until you return. Leaving the session closes that view.

With Codex, the phone and desktop each have a screen sized to their window on the same thread. Each authorized device can scroll and type in its own prompt. When using a shared project shell or a CLI that accepts only one client, the host wraps the visible rows for the phone. A remote desktop using that shell must switch to **Chat** before the phone can type there.

To let a phone type, add project shells and change YOLO, open **Settings → Devices** on the managing computer. In the phone’s row, select the host, then choose **Allow Terminal and YOLO**. Review the project folder and the warning. A shell runs with the host user’s permissions. The folder determines which sessions the grant covers and where new shells start. Commands can access other locations available to that user.

Use **Revoke Terminal and YOLO** to stop input while keeping Chat. Turning off **Allow control** or signing out of the Togle account on the host also ends viewing. **Done here from other devices** shows remote actions.

Turning off **Allow control** makes the device view-only on that host and revokes its Terminal access. Turning control on again requires a separate approval for Terminal. Changing the work folder or adding subfolders also requires fresh Terminal approval. Narrowing access to the same folder keeps existing approvals.

Previously paired devices keep their access on upgrade, including devices with task controls only. A desktop that had paused remote actions keeps its devices view-only until you enable them individually. On a headless Linux host, use `togle-beta control-access allow|revoke <device ID>` and `togle-beta chat-access allow|revoke <device ID>` to set the two permissions. Run either command without arguments to list the devices.

On a phone with **Allow control**, Chat replies and Terminal access, open the saved Codex conversation under **Agents** and tap **Continue**. The Linux host must share its terminal sessions and history. Togle uses the original conversation, folder and Codex sign-in. It opens Chat and Terminal without sending a prompt. If another app is using that conversation, close it there first and try again.

On a phone with remote control and Chat replies, choose **Continue session** to reopen an eligible saved Claude Code conversation on a desktop or Linux host that shares its history. If the session is still running outside Togle, the phone shows its conversation and directs replies to the host.

On a managing computer with Chat and task access to a second computer, choose **Continue** for an eligible saved conversation there. The second computer verifies the offer and access again. This action cannot interrupt a live session, approve a folder, or give access to Terminal. A pending question, running command, or host permission change can prevent reopening.

Build a host archive on its target Linux architecture with `npm run build:linux-host`. Use an installed Node distribution with its license at `../LICENSE` relative to the Node binary, or set `TOGLE_NODE_LICENSE` to the distribution's license file. Sign the archive alongside the desktop installers with the offline release key. The `--local-test` build has a separate artifact name and accepts a loopback test relay.

### Set up agents on a device

In **New task**, choose where you want the work to run. If this computer is your only device, Togle selects it for you. If you open the task box from a particular device, it starts there.

For setup on a paired computer or Linux server, use Beta 62 or later on both devices. Use the managing desktop with **Allow control** and **Terminal** access to a shared project. The agent menu shows accounts on the selected device.

- **Already signed in?** Pick a profile marked **Ready** and choose your project folder.
- **No agent installed?** Choose **Install Claude Code** or **Install Codex** where available. Togle downloads the native package, checks its SHA-512 digest and installs it for Togle on that device. Follow the sign-in prompt.
- **Need a second account?** Open the agent menu and choose **+ Add Codex account** or **+ Add Claude Code account**. Sign in to the new profile and use **Rename account…** to give it a name such as Work or Personal. Both profiles can use the same project folder. Each keeps its own sign-in.
- **Already using Hermes?** Choose **Set up Hermes** in the agent menu to select a provider and model, then choose **Back to draft**.

Complete **Sign in with ChatGPT** or **Sign in with Claude** in your desktop browser. If Claude gives you a one-time code, paste it into the Claude sign-in prompt in Togle. The CLI stores the credentials on the device you chose. Your draft waits for you to review and send it.

### Sign in to Codex on a server

On the managing desktop, open **New task** and select the server and **Codex**. If Codex is signed out, choose **Sign in with ChatGPT**. The same button appears in a conversation that stopped at sign-in or above the remote Codex terminal. Browser sign-in needs Togle Beta 60 or later on both devices and Terminal access to the shared project.

**Already have a saved session?** With Beta 61 or later on both devices, open the conversation under the server in **Agents**. Even if it only shows **Failed** and an empty history, you can choose **Sign in with ChatGPT** there. After sign-in, choose **Continue** to open the same saved conversation in Chat and Terminal. Togle leaves the last message for you to review. This requires the managing desktop, shared conversation history, Chat replies and Terminal access. An active turn or a different account prevents reopening. If Codex cannot load the saved conversation, **New Codex task** opens a separate draft on the same server.

With Beta 62, if you sign out during an existing conversation, use **Sign in with ChatGPT** in either Chat or Terminal. If the browser says **Check sign-in in Togle**, return to the conversation. Togle checks the profile on the server before you continue.

### When Codex says the model requires a newer version

The installed CLI and the server running a conversation can have different versions. On the build branch, Togle can offer **Restart Codex** for an older running server or **Update Codex** for an available verified version. Review the target device and versions. Save anything typed directly in Terminal, let active turns finish and close extra project shells first. If the offer requires pinning the server version, review that change before confirming. Reopen the failed message for review and send it when ready.

1. Check the server and profile in Togle. If Codex already shows a browser link in Terminal, press **Esc** to cancel that attempt first.
2. Choose the ChatGPT account you want Codex to use on that server in your desktop browser. The server needs no browser or SSH forwarding.
3. Return to Togle. Your draft stays in **New task**. For a failed conversation, review the message before sending it again. A conversation tied to another account stays paused.

The desktop accepts a single matching browser response on loopback and sends it to the selected server over the encrypted device connection. Codex exchanges the authorization code and stores the credentials on that server. Togle confirms the account before enabling the task. **Cancel**, loss of access, disconnection or a ten-minute timeout ends a pending attempt. Keep browser links and codes private.

If the browser doesn’t open or the callback port is busy, choose **Use device code**, then **Copy code & open ChatGPT**. Paste the code only at `auth.openai.com`. With an older host, choose **Sign in with Device Code** in Terminal or run `codex login --device-auth` as the same user with the same Codex home as the agent.

If device codes are disabled, check **ChatGPT → Settings → Security** or ask your workspace administrator. See [OpenAI’s guide to signing in on headless devices](https://learn.chatgpt.com/docs/auth#login-on-headless-devices).

## Running from source

An installed Beta uses the hosted relay. For development, set `TOGLE_COURIER` to the test relay and configure the matching account service. `TOGLE_GENUINE_QUESTION_SMOKE=1` enables the Codex input tool on new threads for tests that need a live question.

## How it works

The parts are in `src/main/reach/`:

| File | What it does |
| --- | --- |
| `crypto.ts` | Each device's keys (Ed25519 to sign, X25519 to agree on locks), CPace for invitation secrets, AES-256-GCM locks per pair of devices, passes, and proofs for an Allow |
| `book.ts` | The list of your devices each device keeps and checks: the managing computer signs week-long passes and revocations, and each device verifies its pinned signing key |
| `pairing.ts` | The authenticated exchange for an invitation |
| `recovery.ts` | Recovery key creation and proof of possession for a specific replacement computer |
| `link.ts` | The connection to the courier: admission with a credential from the relay, a signed challenge, and trying again after a drop |
| `reach.ts` | All of it together: signing in, invitations, adding and removing, what passes between devices, and acting on a task |
| `access.ts` | Who may do what on this host: what each of your other devices may see here and do here. `test/reach-access.test.mjs` has the rules as a table |
| `share.ts` | What a computer tells your other devices about its tasks: the least they need, with recognized credentials hidden and sensitive commands kept on their host |
| `studio-account.ts` | Signing in to a Togle account with a code sent by email |

**Adding a device.** The managing computer creates a one-time invitation containing a signed room identifier and a pairing secret. Scan the QR code on the phone or copy the invitation from the managing computer into the new device. The devices verify possession of the pairing secret through CPace. The relay receives the signed room identifier and carries the exchange. The managing computer shows the device’s name and role before signing it in. Upgrading a paired device that lacks a Cloudflare pass requires a fresh invitation. Its saved sharing settings carry over when it rejoins the same managing computer. A device that computer removed joins again as a new device. Its pass names the time the managing computer added it: a renewal keeps that time, and adding the device again after a removal gives a new one. A device whose new pass names another time than its saved one starts over. A server comes back with no shared folder and no remote actions, and Remote control, Chat replies and Terminal access the device gave to others are not restored. Every host keeps, with each grant, the time of joining it was given under, and a grant counts while the device’s pass still names that time. What the device held on other hosts is therefore gone too, also on a host that was off during the removal.

**Between devices.** Every message is encrypted for one other device and authenticated with the sender and recipient identities. A device accepts messages from peers with a current pass. A pass holds for a week, from a minute before the time its issuer wrote on it. The relay pass that travels with it and the relay itself count the same way, so clocks that differ by seconds do not undo a pairing. A server only learns about peers that can connect to it and shares its own tasks. An act from another device counts only within two minutes of being made, and only once. The host checks the sender's role, that Togle runs the task, and that the request still waits.

Current clients on Cloudflare use their paired identities to authenticate a Noise KK handshake. Each reconnect creates fresh keys for the two directions, and the receiver rejects duplicate encrypted records. Desktop, Linux hosts, and the phone app share the session implementation. The roster exchange that starts each connection uses the existing pair key. Once a client has verified a peer's signed Noise capability, it requires a Noise session for application messages with that peer. [Noise Protocol Framework](https://noiseprotocol.org/noise.html)

**ML-KEM in the handshake.** X25519 is an elliptic curve, and a large quantum computer would break it. Someone could record traffic today and read it then. The handshake therefore also runs ML-KEM-768 ([FIPS 203](https://csrc.nist.gov/pubs/fips/203/final)), and a recording can only be read by breaking both. `src/shared/noise.ts` follows the Noise authors' [draft for hybrid forward secrecy](https://github.com/noiseprotocol/noise_hfs_spec/blob/master/noise_hfs.md), revision 1, which they mark as unofficial. The protocol name is `Noise_KKhfs_25519+MLKEM768_AESGCM_SHA256`, and the messages are `e, es, e1, ss` and `e, ee, ekem1, se`. The draft's table lists `e1` before `es` for KK. Togle follows the draft's rule, which places it after.

A device signs in its first message that it can do this. When both devices can, they use no other handshake. A relay can't take that out of a signed message, and an older message that it sends again belongs to an older connection, so a handshake on it gets no answer. A device with an older Togle connects without ML-KEM. On a computer at one end of such a connection, Settings → Devices adds **Update Togle on it for stronger encryption** to that device. A phone and a Linux host don't show it. The next connection after the update uses ML-KEM.

This protects what is sent, not who sends it. The devices still prove who they are with X25519 and Ed25519 keys, and the roster exchange still uses the pair key alone. So the device list at the start of each connection has the older protection: the devices' names, kinds and public keys, who added each one and when, removals, the recovery public key, and the relay pass, which names your Togle account. Every device uses the same JavaScript library, [noble-post-quantum](https://github.com/paulmillr/noble-post-quantum). It has had no independent audit. A flaw in it would leave the protection of X25519.

The sending device keeps a short mailbox for task updates, Linux host update status, and supported action refusals. After reconnecting, it encrypts a pending message with the new session keys and waits for the recipient's receipt. The relay forwards the encrypted packets in memory. Chat replies use the device's saved outbox for longer interruptions.

**First setup and recovery.** Each managing computer proves possession of its own key and creates an isolated group. One Togle account supplies Pro access to multiple groups. Account access alone does not grant any device’s permissions or reserve a first-computer slot. The managing computer can add devices, and paired devices can use the agent controls each host enables. Recovery proves possession of the saved key for the old group and binds the proof to the replacement’s fresh challenge and new recovery public key. The relay replaces only that group atomically. The saved old key expires when recovery succeeds.

When the managing computer reconnects and the relay asks it to restore an account-backed directory, it sends signed passes for the devices it still trusts. The relay checks current account membership and removals before adding offline devices to its directory. The managing computer and signed pairing records stay in place during this repair.

The managing computer signs its public recovery key into the encrypted device book. A paired device that saved this key verifies the replacement's signed proof when the relay announces the change. The proof binds the account, relay origin, replacement device keys, and new public recovery key. The recovery seed stays on the managing computer and with the person who saved it.

After entering the saved recovery key, open Togle on your other devices. In **Settings → Devices** on the replacement computer, select the returning devices you recognize and choose **Reconnect selected devices**. Each approved desktop, Android phone, or Linux host verifies its own encrypted approval and reconnects with a fresh pass. The relay checks that the device belonged to the previous group and still has a valid pass. Older clients and devices whose passes have expired can use a new invitation.

Remote control, Chat replies, and Terminal access require approval on their hosts. A Linux host can reconnect before choosing which folder to share with the new group.

**Local confirmation.** Togle prompts for Touch ID on supported Macs. Windows, Linux, and Macs without Touch ID use a native consent dialog. That dialog confirms intent in the active desktop session. Operating-system user verification on those platforms remains future work.

**Limits.** Remote actions require a current relay membership check at dispatch. Hosted application traffic uses negotiated session keys for forward secrecy. Initial roster exchange uses the paired device keys. A peer that cannot negotiate session keys shows **Update required**. Compromising an authorized endpoint exposes whatever that endpoint can access. Public device access depends on completing the security review and hosted relay checks.

**Removal.** The managing computer removes a device, and with it every device that was added from that device with its access. Devices asks first and names them. A removed device is told at once if it is online, and the removal travels with the list of your devices to the others, signed by the computer that removed it. A device removed while it was off learns it the next time it connects. A removed phone or server can't renew its pass, so it runs out within a week everywhere. The relay's notice alone changes nothing a removed device saved. If it is invited again, its new pass tells it that it joins as a new device.

## The courier's messages

The messages between Togle and the courier are in [`src/shared/courier-protocol.ts`](../src/shared/courier-protocol.ts). The hosted Togle Pro service uses that public format. Other implementations can use it too. Each destination device verifies the message and decides whether the action may run.

## Timing a relay connection

Start the desktop app or the Linux host with `TOGLE_REACH_TIMINGS=1` to log local connection timings. Look for `[reach timing]` in the desktop process output or the host's `host.log`. Connection entries show actual retry wait, admission, WebSocket upgrade, challenge, and proof durations. After an open Cloudflare connection drops, the first retry uses about 250 ms with jitter and later retries back off.

On desktop, `tasks-ready` records the time from the start of a connection or reconnect to the first accepted remote task list. Android can capture the same duration through the phone client's optional timing callback. The sample contains only the device type and duration.

A relay that advertises readiness metrics also receives one timing bucket when a viewer accepts its first task list on a connection. The aggregate record includes the device type, the timing bucket, and whether the viewer had previously received a list.

A fresh, visible desktop conversation also records the time from receipt on the desktop connection to arrival in the renderer, the React commit, and the next frame after a paint opportunity. These timings contain durations and outcomes without session content or device identifiers.

## Tests

- `test/reach-crypto.test.mjs`: keys, invitation secrets, locks, passes and proofs.
- `test/reach-noise.test.mjs`: the Noise handshakes against a published vector and a second implementation, and how two devices agree on one.
- `test/reach-book.test.mjs`: the list of devices, adding by invitation (a wrong secret, out of order, tampered), and what is shared about a task.
- `test/reach-cloudflare.test.mjs`: devices through a stand-in for the hosted relay (`test/cloudflare-relay.mjs`): group setup and isolation, invitations, task sharing, Refuse and Stop, revocation, reconnects, and recovery key rotation. `test/reach-host-*.test.mjs` run a host and its controllers through the same relay (`test/host-harness.mjs`).
- `test/tasks-ui.cjs` (`npm run test:tasks:ui`): another device's tasks in Agents, Refuse and Stop, and Settings → Devices.

`scripts/profile.cjs` runs Togle with a data folder of its own, to try two Togles on one computer.
