# Togle across your devices

Togle can show and control the sessions of your other computers, servers and phones. In the code this part is called Reach. A relay passes encrypted messages between the devices and cannot read them.

A development build needs the addresses of an account service and a relay. [Device enrollment](../native/README.md#device-enrollment) lists the settings. Togle Native Dev keeps its own pairing records, so connect each device there once even if an installed Togle knows it already.

## Add a device

1. On the computer that will manage the group, open **Settings → Devices**. Sign in with the code from the email and choose **Create device group**.
2. Choose **Invite a device**. Scan the QR code with the phone app, or choose **Copy invitation** for a computer.
3. On the other device, sign in to the same Togle account and paste the invitation.
4. Back on the first computer, check the name and role and choose **Add device**.

A paired phone can add devices too, from **Add device** in the app. The new device then shares the access of that phone and leaves the group together with it. A server cannot invite anyone.

[Pair devices](development.md#pair-devices) has the steps for the Dev account and a server.

## What another device may do

A new device can see the shared sessions and read their Chat. The computer that runs the work decides about everything else, separately for each device. Its shared folder sets the scope. With `TOGLE_NATIVE_SHARE_ALL=1`, a permission covers every project on that computer.

| Choice in Settings → Devices | What it allows |
| --- | --- |
| **Allow control** | Stop a turn, send Chat replies and decide approvals. A phone can also watch terminals. |
| **Allow remote Terminal** | Type in terminals. Claude Code, Codex and Hermes need this for Chat replies and approvals too, because Togle types them into their terminal. |
| **Allow session YOLO** | Switch YOLO for a session while its terminal is open on that device. |
| **Allow agent setup in the shared project** | See the installed agents, add accounts and start sessions. |
| **Share project Tasks**, **Share project Inbox** and **Share project calendar** | Read each of these. Schedules, private Inbox chats and the setup of background agents are further choices. |
| **Review Geni access** | Ask Geni on this computer from the phone. Its saved conversation is a separate choice. |

A terminal shows everything that an agent prints, including paths and secrets. Chat hides credentials that it recognizes. An approval reaches another device only when that device can show all of it. [Chat standard](chat-standard.md)

A change of the shared folder ends the permissions that were given for the old one. Removing a permission also removes those that depend on it. A server gets no rights over other devices.

## Linux without a desktop

A server runs the Togle host as a systemd user service, without a window. It can run agents and share them with your other devices.

- For a Dev server that you reach over SSH, ask Geni on the managing desktop to set it up, or run `npm run dev:vps -- my-vps`. [Pair devices](development.md#pair-devices)
- For a signed package, use the Linux host installer. [Install scripts](releasing.md#native-desktop-previews)

The server signs in and joins with the commands `device-code`, `device-verify` and `device-join`. It reads the code and the invitation from standard input. Approve it on the managing computer. Then give each device its permissions on the server, with **Share a VPS project** on the desktop or with the [host commands](../native/README.md#device-enrollment).

A server has no desktop keyring. Its key stays in a private file under `${XDG_CONFIG_HOME:-$HOME/.config}/togle-native-dev-keys`. Back it up apart from the data folder.

## Remove a device or replace the managing computer

**Remove** beside a device ends its membership, and that of the devices that joined through it. The managing computer signs the removal and passes it to the others. A membership lasts seven days and only the managing computer can renew it, so a removed device that was offline also loses access within a week.

Choose **Copy recovery key** on the managing computer and keep the key in a password manager. On a new computer, sign in to the same account, open **Recover a device group** and choose **Replace managing computer**. This gives you a new recovery key. Your other computers join again with **Pair with replacement**. They check that the new computer proved the saved key of their old group.

## How the connection is protected

- Every device has an Ed25519 key to sign and an X25519 key to agree on secrets. The host encrypts them with a key from the credential store of the system.
- An invitation works once. The two devices prove that they know its secret through CPace, and the relay that carries the exchange does not learn it.
- Each connection starts with the handshake `Noise_KKhfs_25519+MLKEM768_AESGCM_SHA256` and gets new keys. It combines X25519 with ML-KEM-768 ([FIPS 203](https://csrc.nist.gov/pubs/fips/203/final)), so a recording stays closed as long as one of the two holds. The design follows the [draft for hybrid forward secrecy](https://github.com/noiseprotocol/noise_hfs_spec/blob/master/noise_hfs.md) of the Noise authors, which they mark as unofficial.
- The messages that open the handshake are protected by X25519 alone. An earlier Togle also sends its device list that way.
- A device accepts each record once. The host checks membership and permission again before it acts.
- The relay knows the account, the devices of the group and which of them are online.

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
