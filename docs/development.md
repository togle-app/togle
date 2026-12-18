# Develop with Togle Dev

Use the `build` checkout for everyday work. Run this from the repository root, replacing `my-vps` with your SSH alias.

```sh
npm run dev:all -- my-vps
```

Leave the terminal open. Edit and save. The desktop UI updates through Vite, and phones use Metro Fast Refresh. Changes to Electron's main process restart the Dev desktop. The local relay reloads on Worker edits. The VPS receives a compressed host bundle over SSH only when its revision changes. Your working tree can include uncommitted edits. No Git push, release signing or Beta download is involved.

If you only need the desktop, use `npm run dev`. Omit the SSH alias from `dev:all` for desktop and phone work without a server.

## First run

Use Node 24 and npm. Install Git, OpenSSH and tar. Install Docker with Compose for local account and device testing. Togle Dev starts Docker Desktop on Windows and macOS when needed. On Linux, start the Docker engine. Each developer should use a separate checkout and their own Linux account on a test VPS.

```sh
npm ci
npm --prefix mobile ci
```

Choose the service setup available to you.

- **Local team checkout.** Check out `build` in the internal relay repository alongside this checkout, in a folder named `togle-private`. Run `npm --prefix ../togle-private/courier/cloudflare ci` once. The first `dev:all` starts the local database, account service, test mailbox and relay. Docker downloads the images once.
- **Hosted Dev.** For a team endpoint, put `TOGLE_DEV_ACCOUNT_URL`, `TOGLE_DEV_ACCOUNT_KEY` and `TOGLE_DEV_RELAY` in the ignored root `.env.dev`. Use the Dev account project's HTTPS origin, its public client key, and the team's dedicated `wss://…togle.app/v1` endpoint. The apps embed these values. Never use a service role, database password or signing key. This option skips Docker.
- **Local UI only.** A public checkout can run the desktop without an account service. Phone sign-in and pairing need Dev services.

If the phone shows **Set up Togle Dev**, that build has no account service configured. Choose local or hosted Dev above and start `npm run dev:all`. Leave it running. In another terminal, run `npm run dev:android` for Android or `npm run dev:ios` on a Mac for the iPhone simulator. This replaces a downloaded simulator build with one connected to your checkout. For a physical iPhone, follow the [iPhone steps](#iphone).

On the VPS, use a regular Linux user with a working SSH key, Node 22.12 or newer, npm, tar, flock, sha256sum, bubblewrap and support for unprivileged user namespaces. Building the native terminal module can require Python, make, a C++ compiler and Node headers. Ensure `~/.local/bin` is on PATH. Check that `ssh my-vps node --version` works without an interactive shell. The first sync installs the native dependency from the lockfile. Later syncs reuse it.

## Connect once

1. Start `npm run dev:all -- my-vps`. Wait for the Dev window and the host status.
2. In **Togle Dev → Settings → Accounts**, sign in with a test address such as `dev@example.com`. With local services, open the [Dev mailbox](http://127.0.0.1:55434) on the development computer for each code. Use the same test address on each Dev device.
3. In **Settings → Devices**, enable access and choose **Add a device → Show invitation**. In another terminal, run `ssh -t my-vps togle-dev setup`. Paste the invitation and approve the host on the desktop. Choose a test folder and the permissions you want.
4. Open a fresh invitation for your phone. Sign in on the phone, open **Agents → Connect this phone**, then scan the QR code or paste the invitation. Approve the phone on the desktop.

Pairing persists through restarts. CLI accounts used by Dev start in separate config directories. Sign in to your test agent profiles in Dev. Using the same project directory in different environments still gives them access to the same files.

### Android

Follow the [Android toolchain instructions](../mobile/README.md#build-android). Set `ANDROID_HOME` and `JAVA_HOME`, or put their paths in the local `dist-dev/tools.env`. Connect one USB device with debugging authorized or start an x86-64 emulator. Use `ANDROID_SERIAL` to choose between devices.

While `dev:all` runs, use a second terminal for `npm run dev:android`. It builds, installs and opens Togle Dev. For an existing local debug APK, `npm run dev:android -- --prebuilt` skips Gradle. Later sessions reopen the installed app over USB. `npm run dev:connect` restores forwarding manually. Rebuild after native or dependency changes. The standalone development APK embeds the JavaScript and shares the Dev app ID, so install the debug APK again for Fast Refresh.

If the emulator clock falls behind after Quick Boot, pairing can time out. To let Dev correct the time for your test emulator, add `TOGLE_DEV_SYNC_AVD_CLOCK=Togle_Dev` to `dist-dev/tools.env`, using your exact Android Virtual Device name. Dev checks the emulator serial, virtual hardware and name before setting its clock. It leaves physical phones and other emulators alone.

### iPhone

Use a Mac with [Xcode, CocoaPods and signing set up](../mobile/README.md#build-ios). Run `npm run dev:ios` for the simulator. It can reach the local account service and relay.

For a physical iPhone, configure the team's HTTPS/WSS Dev endpoints first. Start `npm run dev:all -- my-vps --lan` on a trusted Wi-Fi network. Run `npm run dev:ios -- --device --no-bundler` on the Mac for the initial Debug installation. The phone needs access to Metro on port 8081. Set the bundler address to the development computer if Metro runs on a different machine. Rebuild in Xcode when native code changes. JavaScript edits use Fast Refresh.

## Daily controls

| What you need | Command |
| --- | --- |
| Run the full setup | `npm run dev:all -- my-vps` |
| See desktop Dev tasks | `npm run dev:cli -- tasks` |
| Verify local sign-in and a simulated phone invitation | `npm run dev:check` |
| Check the installed host | `ssh my-vps togle-dev status` |
| Send a single host revision | `npm run dev:vps -- my-vps` |
| Watch the host without starting the UI | `npm run dev:watch -- my-vps` |
| Start Metro by itself | `npm run dev:mobile` |
| Run just the local services | `npm run dev:services` |
| Restore sign-in if Docker was closed during testing | `npm run dev:services -- accounts` |
| Package a portable Dev desktop | `npm run pack:dev` |

The VPS watcher retries when the host is busy and reconnects after an SSH interruption. Local mode forwards the account and relay ports (55431 and 18787) over SSH and USB. Keep just one tunnel to that VPS active. A one-off sync with local services needs a separate `npm run dev:tunnel -- my-vps` for pairing or remote sessions. The database and mailbox stay on the development computer.

Stop the session with **Ctrl+C**. The installed Dev host stays on the VPS. Use `ssh my-vps togle-dev shutdown` to stop it. To stop the local containers while retaining test data, run `npm run dev:services -- stop` after closing the session.

## Environments

| Branch | Desktop | Linux host | Mobile app ID | Updates |
| --- | --- | --- | --- | --- |
| `build` | Togle Dev | `togle-dev` | `app.togle.mobile.dev` | Live edits and SSH |
| `beta` | Togle Beta | `togle-beta` | `app.togle.mobile` | Signed prereleases |
| `main` | Togle | `togle` | `app.togle.mobile.production` | Stable releases |

The shipping Beta retains its original mobile ID for in-place upgrades. Confirm the proposed production ID before registering the store apps. App data, device keys, account sessions and local CLI channels are separate. On Windows, Dev uses `%APPDATA%\togle-dev`. Its default shortcuts use Ctrl+Shift+F8, F9 or F10 (Cmd+Shift on macOS). [Release instructions](releasing.md) cover promotion and signing.
