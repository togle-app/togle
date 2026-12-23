# Releasing Togle

Every update is signed with Togle's release key, and Togle checks the signature before it installs anything. The key
is kept off every server and off the computers that build Togle. Its public half is published, so anyone can check a
download.

## Promote a build

Everyday testing happens on `build` with [Togle Dev](development.md). The `dev:all` command starts the Rust desktop, mobile and headless workflow. The Electron and Expo workflow is available through `dev:legacy:all`. Promote a reviewed commit to `beta` for a signed `X.Y.Z-beta.N` prerelease, then to `main` with version `X.Y.Z` for a stable release. Keep both package version files in sync. Build from the corresponding branch at the intended commit. The desktop and Linux release scripts reject a mismatched version, branch or channel.

Keep the shipping Beta mobile ID `app.togle.mobile`. Provision separate store registrations, provisioning profiles and credentials for `app.togle.mobile.production` before the first production build. Android and iOS Dev use `app.togle.mobile.dev` with release updates disabled.

For an opt-in Android Native Beta build, sign the exact `Togle-Native-<beta-version>-<abi>.apk` and include it in the same signed release manifest as the Expo APK. The Expo updater selects `Togle-Android-<beta-version>.apk`. Keep it available for Android API 24–27 until their Native compatibility is verified.

Rehearse an in-place return to Expo with the same app ID and signing identity, and an Expo build whose version code is greater than the installed Native version. Confirm that Expo can reopen the preserved device records before switching the update feed. [Android version codes](https://developer.android.com/studio/publish/versioning)

## Update channels

Togle checks GitHub's latest public release. Togle Beta checks published `vX.Y.Z-beta.N` prereleases and selects the newest signed build available for its platform. Settings → Updates shows download progress and offers **Check for updates** and **Restart to update**. Updates install **Manually** by default. **When I quit** installs a verified update during a normal quit. **Automatically** also restarts Togle to apply a verified update after a minute of inactivity, once active calls, dictation and agent tasks are finished. [GitHub release endpoints](https://docs.github.com/en/rest/releases/releases)

In-app updates and command-line installs require `togle-update.json` and `togle-update.json.sig`. The signed manifest binds the release tag to each installer's filename, size and SHA-256 checksum. Existing Beta builds that look at `togle.app/beta/release.json` need that listing pointed at the first release with the new updater. Once upgraded, Beta uses the GitHub prerelease listing directly.

## Togle account sign-in and the Pro waitlist

For Beta, set `TOGLE_ACCOUNT_SUPABASE_URL` and `TOGLE_ACCOUNT_SUPABASE_KEY` to the Beta account origin and its public client key. For production, provision a separate account project and relay. Set `TOGLE_PRODUCTION_ACCOUNT_URL`, `TOGLE_PRODUCTION_ACCOUNT_KEY` and `TOGLE_PRODUCTION_RELAY` for all three clients. The Linux host needs these settings for pairing. An unconfigured production desktop supports local work. The mobile build uses `TOGLE_MOBILE_UPDATE_CHANNEL=beta` or `production`. The existing [mobile release instructions](../mobile/README.md#expo-builds-and-updates) cover native builds and signed bundles.

On that project, configure email OTP, allow the redirect URL `https://togle.app`, and install the shared Togle confirmation and sign-in email templates. The desktop asks for this redirect to select its code-only email. Apply the authenticated `my_pro_waitlist`, `join_pro_waitlist` and `leave_pro_waitlist` RPCs. Verify a fresh sign-in, joining, leaving and sign-out in Settings → Accounts. The account service is independent of the development courier.

For local development, see [Dev services and smoke checks](development.md#first-run).

## The key, once

On Windows, the build PC can prepare a portable maintainer kit with `node scripts/package-offline-signer.mjs`. Transfer the ZIP from `dist-release-tools/` to a separate Windows PC of the same architecture that stays offline. Extract the ZIP into a writable folder and double-click **Togle release signing.cmd**. Bring back the **togle-release.pub** file beside the launcher. The private key stays in the offline PC's local Windows profile. When the installer is ready, drag it onto the same launcher on the offline PC to produce and verify its `.sig` file.

For an offline computer that already has Node, the equivalent key-generation command is

```sh
node scripts/release-key.mjs keygen <a folder on an offline drive>
```

This writes `togle-release.key` (the private half: keep it offline, with a copy somewhere safe) and `togle-release.pub`.
Put the contents of `togle-release.pub` into `src/main/release-key.ts` and include the public key on the release page. Until that file
holds a key, Togle doesn't look for updates.

## First Windows beta on GitHub

GitHub Releases can serve the entire Windows install, including before the Togle website goes live. Use the public `togle-app/togle` repository.

1. Choose the beta version, commit the source and its public release key, and build the Windows installer from that commit. Tag that same commit. The example below uses `v0.1.0-beta.1`.
2. Sign the final Windows installer and create the signed update manifest on the computer that holds the offline key. Use the exact release tag and the versioned installer filename when creating the manifest.
3. Generate the install script using the public key and the exact release tag.

   ```sh
   node scripts/release-key.mjs installers togle-release.pub beta-install v0.1.0-beta.1
   ```

4. Create a GitHub prerelease for that tag. Attach the Windows setup `.exe`, its `.exe.sig`, the two manifest files, and the generated `beta-install/install.ps1` (uploaded as `install.ps1`). Publish it when ready for testers. An anonymous visitor can then install from a fresh Command Prompt with the line below. Substitute the published tag when it differs.

   ```cmd
   powershell -NoProfile -Command "iex (irm https://github.com/togle-app/togle/releases/download/v0.1.0-beta.1/install.ps1 -ErrorAction Stop)"
   ```

Copy the command into the published release notes. Verify it from a signed-out Windows PC. Set `TOGLE_INSTALL_DRY_RUN=1` beforehand for a download and signature check, or leave it unset for a per-user installation.

The tag matters because GitHub's latest-release endpoint skips prereleases. For the stable website command, generate the scripts without a tag so they follow the latest stable release. [GitHub release API](https://docs.github.com/en/rest/releases/releases#get-the-latest-release)

## Togle Beta builds

Starting with `v0.1.0-beta.5`, build prereleases with `TOGLE_RELEASE_CHANNEL=beta` and the exact prerelease version in
`package.json` and `package-lock.json`. Togle Beta has its own app identity, application data, and menu entry. The
installed command is `togle-beta`. Stable builds use the regular Togle identity and `togle` command.

```powershell
$env:TOGLE_RELEASE_CHANNEL = 'beta'
npm run dist:release -- --win --x64 --config.directories.output=dist-beta
Remove-Item Env:TOGLE_RELEASE_CHANNEL
```

```sh
TOGLE_RELEASE_CHANNEL=beta npm run dist:release -- --linux AppImage --x64 --config.directories.output=dist-beta
```

The public asset names still follow `Togle.Setup.<version>.exe` and `Togle-<version>.AppImage`. Installing from the
beta shell command places the Linux app in `$XDG_DATA_HOME/togle-beta`, or `~/.local/share/togle-beta`, with a separate
**Togle Beta** launcher. The stable install remains available from **Togle**. The first four published beta builds
used the regular install identity and keep that behavior when their install scripts are regenerated from the tag.

## Each release

1. Check out the release branch at the commit you intend to tag. Use `npm run dist:release -- --linux AppImage --x64` on an x64 Linux system. The release command keeps the installers, update metadata and build manifest in the output folder and removes its temporary packaging files on success or failure. Follow the [macOS distribution steps](macos.md#distribution) for Apple silicon and Intel ZIPs.
2. On the computer that holds the key, sign every file the release offers:

   ```sh
   node scripts/release-key.mjs sign togle-release.key Togle.Setup.0.2.0.exe Togle-0.2.0-arm64-mac.zip Togle-0.2.0-mac.zip Togle-0.2.0.AppImage
   ```

   Each file gets a `.sig` beside it. Upload both to the GitHub release for manual verification. The signing tool checks each installer's `.sig` before adding it to the signed manifest.
3. On the signing computer, create the update manifest from those same signed installers. Pass the exact release tag and include each platform's installers together. Upload both `togle-update.json` and `togle-update.json.sig` to the release before publishing.

   ```sh
   node scripts/release-key.mjs manifest togle-release.key v0.2.0 release Togle.Setup.0.2.0.exe Togle-0.2.0-arm64-mac.zip Togle-0.2.0.AppImage
   ```

4. Generate the PowerShell and shell scripts with the same public release key. Pin the beta scripts to the tested beta tag. Generate the stable scripts without a tag so they follow GitHub's latest stable release. Copy the generated files to the `beta/` and `stable/` folders in the [install channel deployment](https://github.com/togle-app/togle/tree/deploy/windows-install-channels/install/channels).

   ```sh
   node scripts/release-key.mjs installers togle-release.pub <beta-folder> <beta-tag>
   node scripts/release-key.mjs installers togle-release.pub <stable-folder>
   ```

5. For a published download and signature check without installing, set `TOGLE_INSTALL_DRY_RUN=1` before running the installer.

   ```cmd
   set "TOGLE_INSTALL_DRY_RUN=1"
   powershell -NoProfile -Command "iex (irm https://togle.app/stable/install.ps1 -ErrorAction Stop)"
   set "TOGLE_INSTALL_DRY_RUN="
   ```

   ```sh
   curl -fsSL https://togle.app/beta/install.sh | TOGLE_INSTALL_DRY_RUN=1 sh
   ```

## Native desktop previews

Generate the Native preview installers for a specific tested tag with the public release key.

```sh
node scripts/release-key.mjs native-windows-installer togle-release.pub <output-folder> <tag>
node scripts/release-key.mjs native-linux-installer togle-release.pub <output-folder> <tag>
```

The scripts select the signed `Togle-Native-<version>-<platform>-<arch>-desktop` archives from that release. Include each tested archive and its detached signature in the release assets and bind the archives in the signed update manifest. Windows installs the Preview launcher in `%LOCALAPPDATA%\togle-native-preview` and uses a separate workspace. Linux adds a **Togle Native Dev** entry to the applications menu. Use `TOGLE_INSTALL_DRY_RUN=1` to verify downloads, then use a disposable workspace for first-install, upgrade, and rollback checks. [Native packaging](../native/README.md)

The opt-in Native Mac build accepts an explicit Beta or stable channel. Package it after notarization and stapling, and use the signed updater only with a trusted Native app of that channel. Verify first installation, legacy workspace recovery, and release account services before replacing Electron. [Native Mac packaging](../native/README.md#open-native-dev)

For a headless Native preview, generate `install-native-linux-host.sh` with `node scripts/release-key.mjs native-linux-host-installer togle-release.pub <output-folder> <tag>`. Include the signed Native host archive and update manifest. The installer starts a systemd user service with its own preview workspace. [Native host packaging](../native/README.md#open-a-local-dev-session)

## What runs where

| | Install | Update |
| --- | --- | --- |
| Windows Command Prompt | `powershell -NoProfile -Command "iex (irm https://togle.app/stable/install.ps1 -ErrorAction Stop)"` checks the installer with PowerShell's own RSA, then runs it quietly for the current user. | Togle checks the installer, then runs it quietly once it has quit; it opens again |
| Mac | `curl -fsSL https://togle.app/stable/install.sh \| sh` verifies the ZIP and runs Apple's Gatekeeper check before installing to `~/Applications`. | Electron's macOS updater applies the verified ZIP to the signed app when Togle quits. [Electron macOS updates](https://www.electronjs.org/docs/latest/api/auto-updater#macos) |
| Linux | The same command verifies the x64 AppImage and adds Togle to the user's applications menu. | A writable AppImage is replaced after quit is confirmed. Other installs can open the verified download in the file manager. |

The Beta Linux installer selects the signed host archive when no display is present. Run `npm run build:linux-host` on the target Linux architecture before rebuilding native dependencies for Electron. Sign the host archive with the same release key and attach it with its signature. See [Linux without a desktop](reach.md#linux-without-a-desktop).

## winget and Homebrew

`winget install togle` and `brew install togle` need Togle listed there: a manifest in microsoft/winget-pkgs (the
installer's address and its SHA-256) and a cask in Homebrew. Both point at the signed files of the GitHub release.
The installers also need Windows code signing (Authenticode) and Apple's Developer ID with notarization, which take
the maintainer's own certificates.

Signatures are RSA-3072 with SHA-256 (PKCS #1 v1.5), which Windows PowerShell 5.1, openssl and Node all check without
anything to install. `npm test` runs both install scripts against a stand-in release (`test/install-scripts.test.mjs`).
