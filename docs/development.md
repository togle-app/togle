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

Use the serial or name of your development emulator or simulator. Source saves are grouped into a build. When the desktop build succeeds, the watcher's window waits for unsaved edits or recording to finish, then reopens the workspace. The host and its terminal sessions stay running. The update bar names the area holding up the reload. **Show edit** takes you back to the editor, including a draft hidden by another tab. It leaves the text and any pending approval unchanged. An unsaved API key or account name under **Settings → Account & plan** also holds the reload. So do held modifier keys, an unconfirmed paste and input that the host has not confirmed. The list of AI connections stays open across it. **Clear setup form** asks before clearing local device fields and keeps your account and paired devices connected. Finish the indicated action and leave the editor to apply the build. The replacement window restores navigation and pane selection only when the host still reports the same session and process. Reload never replays keystrokes. If a build fails, the running app remains available.

The desktop and phone watchers also check the source contents every 20 seconds. If the operating system misses a save or an editor replaces a folder, Dev picks up the change and reconnects the file watcher. Dev ignores build output and skips a rebuild when the source contents stay the same. A failed compilation waits for a new save.

On Windows the watcher starts a hidden check of the new client and its terminal library before asking the current window to close. The check leaves the running host, its update record and your open session alone. If startup fails, check the console, fix the problem and save again. A build that arrives during an Inbox reply waits for that reply to finish before the host switches.

The phone watchers update only the selected emulator or simulator. Android opens Dev on startup. Subsequent builds wait while another app has focus, an editor contains unsaved work, or an operation is in progress. Bring Dev back to the foreground and finish the edit to apply the latest build. The watcher identifies the screen that needs attention using a fixed set of labels. It never logs field contents. If you edited a proposed message and left the panel, open **Ask Geni → Review plan**. Send the message when ready or use **Reset message** to discard your edits. Android rechecks the app before installing and keeps its data. A temporary ADB timeout triggers a retry on the same device. If LDPlayer restarts, return to the same Android user and open the same Dev app. Watch mode checks the instance, user, installation path and installed APK contents, then restores any missing local service connections. It leaves an occupied port alone. Start a new watch session to select a different install or user.

Use **Ctrl+C** to stop watching. The desktop window and host stay open.

## Guides to the app

| Subject | Page |
| --- | --- |
| Sessions, terminals, profiles, approvals and the `togle` command | [Coding agents on this computer](agents-on-this-computer.md) |
| What Chat shows and how a reply travels | [Chat standard](chat-standard.md) |
| Geni, goals, checks, scheduled jobs and meetings | [Ask Geni](geni.md) |
| Pairing, permissions and recovery | [Togle across your devices](reach.md) |
| Voice | [Dictation](dictation-insertion.md) |
| Which parts nobody has tried yet | [State of the Rust version](native-migration-status.md) |

## Preview shared UI components

Run `npm run dev:ui` to open the shared buttons, switches, fields, task rows, status marks and dialogs with sample data. Switch between System, Light and Dark, and use Compact to see them in the width of a phone. The preview uses the same product fonts and palette as the app and works without a Dev account or host.

## First run

Install Node 24 and Rust. The Dev and build commands need no installed npm packages. Run `npm ci` before `npm run icons`, the local sign-in check, the offline signing kit or the Windows console test. Set `TOGLE_GHOSTTY_VT` to the verified desktop Ghostty 1.1.0 library, in your shell or the ignored `dist-dev/tools.env` file. That file can also set `CARGO_TARGET_DIR` for build caches and `TOGLE_NATIVE_TOOLCHAIN_BIN` for a local compiler toolchain. On Windows, use the MSVC toolchain or a GNU toolchain with a working `dlltool`. [Native Dev setup](../native/README.md#open-native-dev)

Choose the service setup available to you.

- **Local team checkout.** Check out `build` in the internal relay repository in a folder named `togle-private` next to this checkout. Install Docker with Compose and run `npm --prefix ../togle-private/courier/cloudflare ci` once. `dev:all` starts the local database, account service, test mailbox and relay. `npm run dev:services` starts those services separately. Start the Docker engine on Linux.
- **Hosted Dev.** Set `TOGLE_DEV_ACCOUNT_URL`, `TOGLE_DEV_ACCOUNT_KEY` and `TOGLE_DEV_RELAY` in the ignored root `.env.dev`. Use the Dev account project's HTTPS origin, its public client key, and the team's dedicated `wss://…togle.app/v1` endpoint.
- **Local UI only.** The desktop can run without account settings. Mobile pairing and remote sessions need Dev services.

The VPS needs a Linux login over SSH, Rust, C and C++ build tools, OpenSSL development headers, `pkg-config`, `tar`, `flock`, `sha256sum`, and a running systemd user manager. The x86-64 workflow can build the pinned Ghostty library on the VPS. To supply your own verified, architecture-matched library, set `TOGLE_NATIVE_VPS_GHOSTTY_VT` in `dist-dev/tools.env` to its absolute path on the VPS. The workflow uses the `togle-native-dev-workflow-host.service` user service and workspace.

## Pair devices

Open **Settings → Devices & access** on the desktop and sign in with a test address such as `dev@example.com`. The first **Add device** creates the group. For local services, get the code from the [Dev mailbox](http://127.0.0.1:55434). Use that account on the other Dev devices.

To test name suggestions, sign in on two updated installations of the same Dev service. Before pairing, open **Add device** on the managing computer, choose the other device type and search by part of its name. This requires the account service’s `my_togle_devices_v1` function. Without it, paired names and manual invitations still work. After pairing, test **One folder**, **All projects** and **Stop sharing** on the host. A reachable host with sharing off should show **No sessions shared**.

On mobile, sign in and join using a fresh invitation from **Settings → Devices & access → Add device** on the desktop. Approve the phone there and choose what it may do. [Add a device](reach.md#add-a-device) To pair a Dev VPS:

1. Run `npm run dev:cli -- --host my-vps device-code dev@example.com`.
2. Pass the code through standard input to `npm run dev:cli -- --host my-vps device-verify dev@example.com`.
3. Create a fresh invitation in desktop Settings. Pass the invitation through standard input to `npm run dev:cli -- --host my-vps device-join "My Dev VPS"`, then approve the VPS and choose what to share.

For assisted enrollment, use the managing desktop of your group. If you have no group yet, choose **Add device** under **Settings → Devices & access** once. Connect Geni and ask it to set up the VPS.

1. Enter the SSH name of your server or pick one from the SSH settings of this computer, then choose **Connect**. The server needs a key that works without a password prompt, and you must have accepted its host key once. Togle builds and installs the Dev host over SSH. The first build can take several minutes. If the connection fails, the page names the reason and Togle tries again. The desktop keeps the server connected while its window is open and connects it again with the next one. A stack started with `npm run dev:live -- my-vps` already connects that server, so choose **Check VPS sign-in** there.
2. Verify the SSH destination, account and server display name. A server that already belongs to a group, or uses a different account, stops the setup.
3. Choose **Email me a sign-in code** if needed. Enter the code in the private field and select **Sign in on the VPS**. Never send the code to a model.
4. Choose **Create a VPS invitation**, then send it to the displayed alias. The form sends the code and invitation through SSH standard input. It keeps them out of arguments and chat history.
5. Check the name, role and device ID. Choose **Approve this VPS** only for the intended request. Joining the group and each project or agent permission are separate choices. No agent starts during enrollment.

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
