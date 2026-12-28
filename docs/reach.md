# Togle across your devices

Togle can show and control the sessions of your other computers, servers and phones. In the code this part is called Reach. A relay passes encrypted messages between the devices and cannot read them. Togle’s own relay needs an account with Pro, an active trial or an invitation. Work on each computer goes on without it. [Free and Pro](../README.md#free-and-pro)

A development build needs the addresses of an account service and a relay. [Device enrollment](../native/README.md#device-enrollment) lists the settings. Togle Native Dev keeps its own pairing records, so connect each device there once even if an installed Togle knows it already.

## Add a device

1. On the computer that will manage the group, open **Settings → Devices & access** and sign in with the code from the email. This is also possible under **Account & plan**.
2. Open Togle on the other device and sign in to the same account. On the managing computer choose **Add device**, then **Computer** or **Phone**. Open **Device name** or start typing to filter the list. Choose the device you want. A device marked **Paired** opens its access settings.
3. Choose **Add computer** or **Review pairing**. The first time, this creates the group. If your device is missing from the list, leave the field blank to use its own name or type a nickname.
4. For a computer, choose **Copy invitation**. On the other computer, open **Settings → Devices & access → Use this computer in an existing group**. Keep the suggested name or edit it, paste the invitation and choose **Join device group**. For a phone, choose **Paste invitation** on the phone or scan the QR code if the app offers it.
5. On the managing computer, check that the request matches the name on the new device. Choose **Approve computer** or **Approve phone**. Any nickname you chose takes effect after approval.
6. Choose what to share. Every switch starts off.

Under **Settings → Devices & access**, open **Find a device** or start typing a name or device type to select a computer or phone. The list includes devices in the group and requests waiting for approval. A new device appears in the group after it answers an invitation. The **Add device** list can also show signed-in devices before pairing. Both installations and their account service need to support name suggestions. A name alone grants no access. If you selected a name and the reply differs, check the name on the other device and start a new invitation.

A group has one phone. Remove it before you pair another one. A phone can also invite a computer. Open **Add device** in the app, select a signed-in computer when available, then tap **Share invitation**. The new device needs a name that no other device in the group has. It then shares the access of that phone and leaves the group together with it. A server cannot invite anyone.

[Pair devices](development.md#pair-devices) has the steps for the Dev account and a server.

## What another device may do

A new device can see the shared sessions and read their Chat. The computer that runs the work decides about everything else, separately for each device. Set it there under **Settings → Devices & access**.

On the computer running the sessions, open **Settings → Devices & access**. Select the computer or phone that should see them. Under **Share** check the two device names, then choose how much this device can see.

- **One folder** shares sessions and chats from that folder and its subfolders.
- **All projects** shares sessions and chats across this computer. Pick a starting folder for new sessions.
- **Stop sharing** hides this computer’s sessions while keeping the devices paired.

Review the choice and confirm it. A change resets the permissions of that device. To apply one choice to all current and future devices, select this computer and use **Sharing for all devices**. Confirming that change replaces individual choices and resets permissions across the group on this computer.

For remote control, select the other device and turn on **Share tasks and chat** and **Allow terminal input**. The folder limits which projects appear. Terminal input can run commands with the permissions of your user account.

If a computer shows **No sessions shared**, check its own project selection and make sure it has a session in that folder. A computer that answers is online even when it shares no projects. To see sessions in the opposite direction, set up sharing on the computer that runs those sessions too. Before the first choice, the desktop uses its launcher settings. A server uses its configured shared folder and `TOGLE_NATIVE_SHARE_ALL`.

If the phone shows **No reply** or **No session list received**, the connection opened but the session list took too long to arrive. Check **Settings → Updates** on that computer. If a host update is waiting, save your work before closing the terminals listed there. Keep Togle open. On the phone, open **Settings → Devices & access**, select that computer and tap **Reconnect**. This retries just that computer and keeps the existing pairing.

| Switch | What it allows |
| --- | --- |
| **Share tasks and chat** | Read the shared tasks, send Chat replies, stop a turn, decide approvals and watch terminals. **More permissions** has the two halves, **Reply in Chat** and **Share project tasks**. |
| **Allow terminal input** | Type in terminals and open a shell in the shared folder. Claude Code, Codex and Hermes need this for Chat replies and approvals too, because Togle types them into their terminal. |
| **Set up agents** | See the installed agents, add accounts and start sessions. |
| **Add tasks with a new agent** | Add tasks and start an agent for them. |
| **Allow scheduled jobs** | See the jobs, their earlier runs and control them. **Schedule new tasks** also adds jobs. |
| **Share Inbox** and **Share Calendar** | Read the reports and events. Private Inbox chats, brief requests and the setup of checks are further switches. |
| **Share agent usage** | See the limits of the agents on this computer. |

A phone has more switches.

| Switch | What it allows |
| --- | --- |
| **Allow Geni on phone** | Ask Geni on this computer. Questions use the AI connection and the allowance of the computer. |
| **Share Ask Geni history** | Read, add to and clear the saved conversation. |
| **Allow automatic tasks** | Have Geni work through tasks that you request from the phone. |
| **Allow YOLO on phone** | Switch YOLO for a session. |

A terminal shows everything that an agent prints, including paths and secrets. Chat hides credentials that it recognizes. An approval reaches another device only when that device can show all of it. The device can refuse any other command, and it says why you can’t approve it there. [Chat standard](chat-standard.md)

**Stop** ends the turn that the other device showed. If the agent works on a new turn by the time the request arrives, that turn goes on and the device says so.

A change of the shared folder ends the permissions that were given for the old one. A switch that needs another one stays locked until that one is on. Removing a permission also removes those that depend on it. A server gets no rights over other devices.

## Linux without a desktop

A server runs the Togle host as a systemd user service, without a window. It can run agents and share them with your other devices.

- For a Dev server that you reach over SSH, ask Geni on the managing desktop to set it up, or run `npm run dev:vps -- my-vps`. [Pair devices](development.md#pair-devices)
- For a signed package, use the Linux host installer. [Install scripts](releasing.md#native-desktop-previews)

The server signs in and joins with the commands `device-code`, `device-verify` and `device-join`. It reads the code and the invitation from standard input. Approve it on the managing computer. Then give each device its permissions on the server, with **Share a VPS project** on the desktop or with the [host commands](../native/README.md#device-enrollment).

A server has no desktop keyring. Its key stays in a private file under `${XDG_CONFIG_HOME:-$HOME/.config}/togle-native-dev-keys`. Back it up apart from the data folder.

## Remove a device or replace the managing computer

On the managing computer, choose the device under **Settings → Devices & access**, then **Review** and **Remove** with its name. This also removes the devices that joined through it. The managing computer signs the removal and passes it to the others at once. A device that is away gets it as soon as it and the managing computer are both connected again. While the managing computer is off, nobody else can pass the removal on. A device that missed it then trusts the removed one until its membership runs out. That takes at most seven days, because only the managing computer renews a membership.

Work that a device started stops when its access ends. Its goals and schedules pause, and its sign-in for an agent ends. Messages that still waited stay in the conversation as not sent. You can resume a goal yourself, or edit such a message and send it. The same happens when you turn off the permission that the work needs. Old work stays paused after you give the access back. When you remove a computer, the rights between its sessions and yours end as well. Allow them again after you pair it.

A device that was away for more than a week pairs again. Remove its old entry on the managing computer and choose **Add device**. On the device, use the new invitation under **Pair this computer again** or **Pair this phone again**. On a server, use the host command `device-rejoin`. The phone keeps its unsent drafts when it pairs with the same managing computer. Replies that waited stay unsent until you send them.

Choose **Recovery options → Copy recovery key** on the managing computer and keep the key in a password manager. On a new computer, sign in to the same account, open **Use this computer in an existing group**, enter the key and choose **Replace managing computer**. This gives you a new recovery key. Your other devices join again with **Pair this computer again** or **Pair this phone again**. They check that the new computer proved the saved key of their old group.

## How the connection is protected

- Every device has an Ed25519 key to sign and an X25519 key to agree on secrets. The host encrypts them with a key from the credential store of the system.
- An invitation works once. The two devices prove that they know its secret through CPace, and the relay that carries the exchange does not learn it.
- Each connection starts with the handshake `Noise_KKhfs_25519+MLKEM768_AESGCM_SHA256` and gets new keys. It combines X25519 with ML-KEM-768 ([FIPS 203](https://csrc.nist.gov/pubs/fips/203/final)), so a recording stays closed as long as one of the two holds. The design follows the [draft for hybrid forward secrecy](https://github.com/noiseprotocol/noise_hfs_spec/blob/master/noise_hfs.md) of the Noise authors, which they mark as unofficial.
- The messages that open the handshake are protected by X25519 alone. An earlier Togle also sends its device list that way.
- A device accepts each record once. The host checks membership and permission again before it acts.
- The relay knows the account, the devices of the group and which of them are online.
- For name suggestions the account service stores the display name and device type with the sign-in. Other installations on the same account and service can see those labels. Removing the sign-in from the service removes its suggestion. Paired names come from the group.

The `snow` and `ml-kem` libraries have had no independent audit. Someone who controls a paired device can use everything that device may do.

A device with an incompatible version shows **Update required**.

## Code and tests

| Part | Where |
| --- | --- |
| Keys, invitations and the device list | [identity.rs](../native/reach/src/identity.rs), [cpace.rs](../native/reach/src/cpace.rs), [pairing.rs](../native/reach/src/pairing.rs), [roster.rs](../native/reach/src/roster.rs) |
| Creating and recovering a group | [group.rs](../native/reach/src/group.rs) |
| Handshake and encrypted records | [noise.rs](../native/reach/src/noise.rs), [peer.rs](../native/reach/src/peer.rs) |
| Account and relay | [account.rs](../native/reach/src/account.rs), [relay.rs](../native/reach/src/relay.rs) |
| Permissions | [permissions.rs](../native/reach/src/permissions.rs) |
| Requests to another device | [reader.rs](../native/reach/src/reader.rs), [terminal.rs](../native/reach/src/terminal.rs) |
| What a host shares and accepts | [reach_setup](../native/host/src/reach_setup) |

`cargo test --locked -p togle-native-reach` runs the unit tests from `native/`. `npm run dev:check` pairs real hosts through local services. It also connects the last desktop and phone app from before the Rust version, which it builds from commit `67b3c08`.
