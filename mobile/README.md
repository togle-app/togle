# Togle for Android and iOS

Togle’s React Native app for following paired devices. Sign in with your Togle account. On the managing computer, open Togle → Settings → Devices → Add a device and choose **Show invitation**. In Agents on your phone, select **Scan QR code**, point the camera at the invitation, then approve the phone on the computer. Agents shows the visible sessions from your paired desktops and the sessions your Linux hosts share. To-do opens a session in Agents when it has a question you can answer.

**Paste invitation** accepts the text from **Copy invitation** on the computer and works without camera access. The Android scanner uses Google Play services. On iOS the scanner uses VisionKit on supported devices and asks for camera access when you scan.

Personal tasks stay on the phone for the signed-in account. Use **Tasks**, **Agents**, **Inbox** and **Meetings** to follow work on paired computers. Open **Session details** for a session’s model, status and measured usage. A meeting’s private transcript and live replies stay on the capturing desktop. The phone can show shared preparation and an explicitly shared recap.

Provider totals and account limits from paired desktop hosts appear in Agents. On a Linux host, run `togle-beta usage-access` to find the phone's ID, then `togle-beta usage-access allow <device ID>`.

When the host has an older page of the shared conversation, **Show earlier** loads it at the top of Chat. New messages keep arriving while you read.

The build uses Togle’s encrypted device connection. The phone can answer a listed Codex question, send a chat message, manage queued messages and stop an eligible session when the test computer allows those actions. One check shows that the host received the message. Two show that it reached the agent.

The mobile client is open source under the repository’s [MIT license](../LICENSE). The hosted device relay requires a Togle account enabled for remote access. Your managing computer must approve the phone before it can see sessions or take actions. Hosted access is a Togle Pro feature and is currently available to approved beta testers.

## Daily development

Use [Togle Dev](../docs/development.md) on `build`. From the repository root start `npm run dev:all -- my-vps`, substituting your SSH alias or omitting it for desktop and phone only. Install once with `npm run dev:android` or, on a Mac, `npm run dev:ios`. Keep Metro running for Fast Refresh. USB Android and the iOS simulator can use the local test mailbox and relay.

## Build Android

Use Node 22.13+, 24.3+, or 26+, and JDK 17. Install Android Platform Tools, Android API 37, Build Tools 37.0.0, NDK 27.1.12297006 and CMake 3.22.1. Run `npm ci` from `mobile/`.

The Dev app reads the root `.env.dev` or the generated local service settings. Run `npm run configure:dev` from `mobile/` for a standalone Dev APK. If you are preparing a Beta release, run `npm run configure` with the following variables instead.

| Variable | Value |
| --- | --- |
| `TOGLE_ACCOUNT_SUPABASE_URL` | Togle account service origin |
| `TOGLE_ACCOUNT_SUPABASE_KEY` | Account service publishable or anon key |

From `mobile/android`, run `./gradlew :app:assembleDevelopment` (`gradlew.bat` on Windows). This bundles the JavaScript into an APK in `app/build/outputs/apk/development/`. The development package ID is `app.togle.mobile.dev`. Pass `-PreactNativeArchitectures=x86_64` for an x86-64 emulator-only build.

Pass `-PtogleDevelopmentSuffix=.qrdev` to build **Togle QR Development** alongside an installed development app. Its separate Android application ID keeps its sign-in and pairing state separate.

Pass `-PtogleDevelopmentSuffix=.terminal` to build **Togle Terminal**, which installs alongside the others. **Terminal** at the top of any development build opens recorded terminals and needs no account. [modules/terminal](modules/terminal/README.md) describes the view. The first Android build fetches its engine, 7 MB.

Open **Terminal** to see one pane at a time. A phone with Chat and task control can watch a shared screen. To type, add a project shell or change YOLO, use **Allow Terminal and YOLO** for that phone and host on the managing computer. [Device permissions](../docs/reach.md) explains how to grant and revoke access. Full terminal output may include secrets. In Chat, sign-ins and questions still need your answer when YOLO is on.

For a loopback smoke test, run `npm run dev:check` in the repository root with local services running. To try a real phone, connect over USB, approve the device in Togle Dev and share a test folder. Use a separate Dev profile for each agent you want to test.

## Build iOS

Togle uses Expo SDK 58 with an iOS 16.4 deployment target. On macOS with Xcode 26.4 or later, run `npm ci` and `bundle install` from `mobile/`, then `bundle exec pod install` from `mobile/ios/`. Return to the repository root and run `npm run dev:ios` to launch the simulator. Debug uses `app.togle.mobile.dev` and disables release updates. For a physical iPhone, follow the [Dev Wi-Fi steps](../docs/development.md#iphone).

`pod install` fetches the [terminal view](modules/terminal/README.md)'s engine and symbols, 20 MB. With `TOGLE_TERMINAL_TRIAL=1` set, the build also carries recorded terminals: **Terminal** at the top of the app opens them and needs no account.

For a local iPhone test, connect the phone to the Mac, open `ios/Togle.xcworkspace` and select the Apple team in the Togle target’s Signing & Capabilities tab. Select the phone as the run destination and run Togle. Xcode supports testing on a personal device with an Apple Account. Pair with a host using the same Togle account and check Chat, approvals, and reconnect. [Apple personal-device testing](https://developer.apple.com/help/account/basics/about-your-developer-account/)

## Expo builds and updates

Run Expo Build commands from `mobile/` after linking the Expo project. `npx eas-cli build --platform android --profile beta` builds an APK. Use `--platform ios` with the same profile and Togle’s Apple Developer Program team to build for TestFlight. The `production` profile builds for Google Play and the App Store. Build Beta from `beta`. Build production from `main` with `TOGLE_MOBILE_UPDATE_CHANNEL=production`, `TOGLE_PRODUCTION_ACCOUNT_URL`, `TOGLE_PRODUCTION_ACCOUNT_KEY` and `TOGLE_PRODUCTION_RELAY`. Re-run `npm run configure` when switching release channels. Use Togle's existing beta Android signing key for APKs so testers can upgrade in place. Keep local signing credentials out of Git. [Apple distribution membership](https://developer.apple.com/help/account/membership/programs-overview/)

Android and iOS release builds check for signed Expo updates at launch and can open while an update downloads for a later launch. The native build selects `beta` by default. The production Expo Build profile sets `TOGLE_MOBILE_UPDATE_CHANNEL=production`. Each platform and channel has its own runtime in `updates/config.json`. Change the runtime when native code or dependencies need a new app build. On iOS, `npm run configure` generates `Expo.plist` with the selected runtime and public signing certificate.

Beta 60 introduces runtime 3 for the native terminal on Android and iOS. Install a new native build to use it. Keep the runtime 1 and 2 feeds available for older installations. Deploy the updated feed worker before publishing a runtime 3 update.

Run `npm run configure` with the account environment variables for the release channel. Export and prepare the update from `mobile/`, then sign it with the existing offline Togle release key named by `TOGLE_UPDATE_SIGNING_KEY_FILE`.

```sh
npx expo export --platform android --output-dir ../dist-mobile-ota-export
npm run update:prepare -- beta ../dist-mobile-ota-export ../dist-mobile-ota-beta
```

For iOS, export with `--platform ios` and pass `ios` as the last argument to `update:prepare`.

Use a GitHub prerelease named `mobile-ota` for the files served by `updates/worker.mjs`. Upload the content-addressed `ota-*` assets first, then replace the channel's `.multipart` manifest. Keep assets referenced by earlier manifests available during rollout. The app verifies the manifest with `updates/certificate.pem` and checks each downloaded asset against its signed SHA-256 hash.

## Third-party notices

- [React Native app template](licenses/react-native-template.txt)
- [Agent icons](assets/icons/agent-icons.txt)
- [Feather](licenses/feather.txt) and [Lucide](licenses/lucide.txt) interface icons
- [Ghostty](licenses/ghostty.txt)'s terminal engine, the Android view adapted from [expo-libghostty](licenses/expo-libghostty.txt) and the [Nerd Fonts](licenses/nerd-fonts.txt) symbols
- [Inter](android/app/src/main/assets/fonts/OFL-Inter.txt) and [Bricolage Grotesque](android/app/src/main/assets/fonts/OFL-Bricolage-Grotesque.txt) fonts
