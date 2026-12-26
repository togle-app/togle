# Releasing Togle

Togle signs every release file with its release key. The key stays off every server and off the computers that build Togle. Its public half is in [native/release-key.pub](../native/release-key.pub), so anyone can check a download.

No Rust release exists yet. The published releases are the earlier app. Commit `67b3c08` is the last one with its build tools. This page covers the Rust packages.

## Promote a build

Everyday testing happens on `build` with [Togle Dev](development.md). Promote a reviewed commit to `beta` for a signed `X.Y.Z-beta.N` prerelease, then to `main` with version `X.Y.Z` for a stable release. Build the packages from the commit that gets the tag.

| Channel | Mac app ID | Android app ID |
| --- | --- | --- |
| Dev | `app.togle.native.dev` | `app.togle.native.dev` |
| Beta | `io.togle.app.beta` | `app.togle.mobile` |
| Stable | `io.togle.app` | `app.togle.mobile.production` |

The Windows and Linux packages install as previews with a workspace of their own. An installed Togle stays as it is. `native/android-replay/build-ios.sh` builds the iPhone app for a simulator, a connected iPhone or distribution. The last two need an Apple signing identity and a provisioning profile.

The Android Beta build has the app ID of the earlier phone app and replaces it. A way back needs a build of the earlier app with the same app ID, the same signing identity and a higher version code. Rehearse it before you offer the Rust app as an update. [Android version codes](https://developer.android.com/studio/publish/versioning)

## Account sign-in

A release build contains the addresses of its account service and relay. [Native README](../native/README.md#replay-on-android-and-ios) lists the settings of the Android channels. Keep a separate account project and relay for production.

Turn on sign-in codes by email in that account project, allow the redirect URL `https://togle.app` and install the Togle email templates. The apps send this redirect with each request for a code. Before a release, check a fresh sign-in on the desktop in **Settings → Account & plan** and on the phone. Check **Sign out** on the phone.

## The key, once

`native/release-key.pub` holds the public key of the current release key. Every host has it built in and accepts only updates with that signature. Create a new key only when the old one is lost or exposed.

On Windows, `node scripts/package-offline-signer.mjs` makes a kit for a separate Windows PC of the same architecture that stays offline. Run `npm ci` first. The ZIP lands in `dist-release-tools/`.

1. Extract the ZIP into a writable folder on the offline PC and open **Togle release signing.cmd**.
2. Bring back the file `togle-release.pub` beside the launcher and put its content into `native/release-key.pub`.
3. Keep an offline backup of the folder `%LOCALAPPDATA%\Togle Release Signing`. It holds the private key.

To sign a file later, drag it onto the same launcher. It writes the `.sig` file and checks it.

On an offline computer with Node, this command creates the key instead.

```sh
node scripts/release-key.mjs keygen <a folder on an offline drive>
```

It writes the private half `togle-release.key` and the public half `togle-release.pub`.

## Each release

1. Build the packages. The [native README](../native/README.md) describes the files that each script needs.

   | Package | Script |
   | --- | --- |
   | Windows | `native/pack-windows-host.ps1 -Desktop -Tag <tag> -Artifacts <folder> -Output <output-folder>` |
   | Linux | `sh native/pack-linux-host.sh --desktop <tag> <folder> <output-folder>` |
   | Mac | `sh native/build-macos.sh <library> --distribution --channel <channel> <tag> <build> <previous-build>`. Notarize and staple the app, then run `sh native/pack-macos-app.sh --channel <channel> <tag> <app> <output-folder>`. |
   | Android | `native/android-replay/build.ps1` with `-ReleaseChannel` |

   Leave out `-Desktop` or `--desktop` to pack the host for a server.

2. On the computer that holds the key, sign every package. Each file gets a `.sig` beside it.

   ```sh
   node scripts/release-key.mjs sign togle-release.key Togle-Native-0.2.0-windows-x64-desktop.zip Togle-Native-0.2.0-linux-x64-host.tar.gz
   ```

3. Create the signed list of the release with its exact tag and all its packages. The command checks each `.sig` and writes `togle-update.json` and `togle-update.json.sig` into the folder.

   ```sh
   node scripts/release-key.mjs manifest togle-release.key v0.2.0 release Togle-Native-0.2.0-windows-x64-desktop.zip Togle-Native-0.2.0-linux-x64-host.tar.gz
   ```

4. Generate the install scripts below.
5. Upload the packages, their signatures, both list files and the install scripts to the GitHub release.

The list accepts these names.

| System | Names |
| --- | --- |
| Windows and Linux | `Togle-Native-<version>-<windows\|linux>-<x64\|arm64>-<host\|desktop>`, as `.zip` or `.tar.gz` |
| Mac | `Togle-Native-<version>-<arm64\|x64>-mac.zip` |
| Android, for a beta tag | `Togle-Native-<version>-<arm64-v8a\|x86_64>.apk` |

The earlier apps look for other names, so a Rust release does not reach them as an update.

To check a download, run `node scripts/release-key.mjs verify togle-release.pub <file>`.

## Native desktop previews

These commands write an install script with the public key and the release built in. With a tag, the script installs that release, also when it is a prerelease. Without a tag, it installs the latest stable release.

```sh
node scripts/release-key.mjs native-windows-installer togle-release.pub <output-folder> <tag>
node scripts/release-key.mjs native-linux-installer togle-release.pub <output-folder> <tag>
node scripts/release-key.mjs native-linux-host-installer togle-release.pub <output-folder> <tag>
```

| Script | What it installs |
| --- | --- |
| `install-native-windows.ps1` | **Togle Native Preview** in `%LOCALAPPDATA%\togle-native-preview`, with the launcher `Open Togle Native Preview.cmd` |
| `install-native-linux.sh` | The desktop app, with **Togle Native Dev** in the applications menu |
| `install-native-linux-host.sh` | The host for a server, as a systemd user service. It also takes `--wait`, `--status`, `--rollback` and `--recover`. |

A script checks the list and the package with the public key before it installs anything. Set `TOGLE_INSTALL_DRY_RUN=1` to stop after that check. Use a disposable workspace to try a first install, an upgrade and a rollback.

The Mac has no install script. `native/install-macos-update.sh` updates an installed Togle Native from a signed package. [Native README](../native/README.md#open-native-dev)

The signatures use RSA-3072 with SHA-256 (PKCS #1 v1.5). Windows PowerShell 5.1, OpenSSL and Node can check them without extra software. `npm test` runs the generated scripts against a stand-in release. [Test](../test/install-scripts.test.mjs)

## Before the first Rust release

- The install commands on togle.app come from `install/channels` on the branch [deploy/windows-install-channels](https://github.com/togle-app/togle/tree/deploy/windows-install-channels/install/channels) and still install the earlier app. Replace those scripts when a Rust release is ready.
- The Windows files have no Authenticode signature.
- No Mac package has been signed and notarized with the release certificate.
- The Rust apps do not look for new releases themselves. Updates come from the install scripts.
- Existing tasks, conversations and pairings need the rehearsals under [open work](native-migration-status.md).
