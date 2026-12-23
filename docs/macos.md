# Togle on macOS

Use macOS 14.2 or later for native system-audio capture. Build on the architecture you want to ship: Apple silicon (`arm64`) or Intel (`x64`). The app uses Electron, Sherpa ONNX, Koffi and node-pty native binaries for that architecture. An Apple-silicon build must not be relabeled as an Intel build.

## Build and run

Use Node 22.12 or later; `.nvmrc` selects Node 24 for development and CI. Packaging also uses Apple's Command Line Tools for `lipo` (`xcode-select --install` if they are missing).

```sh
nvm use
npm ci
node node_modules/electron/install.js
npm run dev:legacy
```

The explicit Electron install downloads the runtime before the first launch. It is useful when dependencies were installed without network access or before the runtime was cached. No local Whisper installation is needed to open Togle.

For a packaged app on the current Mac:

```sh
npm run pack -- --mac
npm run open
```

Apple silicon produces `dist/mac-arm64/Togle.app`; Intel produces `dist/mac/Togle.app`. `npm run dist -- --mac` makes a DMG and a ZIP for the same architecture. Togle installs no audio driver: it hears the other side of the call through macOS's own system-audio capture. Run these builds on matching Macs with matching Node installations and native dependencies. Build and test the other architecture separately. Cross-compilation and universal bundles are not verified by this workflow.

Packaging automatically verifies build provenance and resources, then checks the actual Mach-O architectures of Electron, its framework, Claude, Sherpa ONNX and Koffi. It also verifies the native Togle icon, minimum macOS version and microphone/system-audio descriptions in `Info.plist`. To repeat the Mac bundle checks independently:

```sh
node scripts/verify-macos.cjs dist/mac-arm64/Togle.app arm64
# Intel: node scripts/verify-macos.cjs dist/mac/Togle.app x64
```

## Distribution

Build the tagged source on each target architecture with a **Developer ID Application** identity and Apple notarization configured for electron-builder. With the certificate and notarization credentials configured, run `npm run dist:release -- --mac`. [electron-builder signing and notarization](https://www.electron.build/v26/docs/features/code-signing/notarization/)

Extract the final ZIP with `ditto -x -k` into a temporary folder. Run `xcrun stapler validate` and `syspolicy_check distribution` on the extracted `Togle.app`. Use `Togle-<version>-arm64-mac.zip` for Apple silicon and `Togle-<version>-mac.zip` or `Togle-<version>-x64-mac.zip` for Intel. Sign the verified ZIPs with Togle's release key and attach them with their `.sig` files to the tagged GitHub release. [Apple packaging guide](https://developer.apple.com/documentation/xcode/packaging-mac-software-for-distribution) · [Togle releases](releasing.md)

## Permissions and behavior

- **Microphone:** write down a call or dictate, and allow the macOS prompt. If denied, use System Settings → Privacy & Security → Microphone, then quit and reopen Togle.
- **The computer's sound:** allow the prompt the first time Togle writes down a call. Check System Settings → Privacy & Security → Screen & System Audio Recording if capture is unavailable. Development runs can appear as Electron; the packaged app appears as Togle. Test the packaged app's permissions separately.
- **Screen sharing:** Togle shows in screenshots and screen sharing unless **Keep Togle out of screenshots and screen sharing** is on (Settings → Appearance, off by default). Modern apps using ScreenCaptureKit can capture Togle even when it is on, so share a specific call or document window rather than relying on that setting. The voice bar, the notices and the call strip are always left out where the system allows it.
- **Dictation:** hold F9 (with Fn on most Mac keyboards), talk and let go: Togle pastes the words where the cursor is and puts back what was on the clipboard. In a terminal they go in as one line. The first time, macOS asks whether Togle may control the computer (Privacy & Security → Accessibility). Until that is allowed, the words are copied and the bar says to press ⌘V. If macOS reads the key as let go at once (it can without Input Monitoring), one press starts dictation and the next stops it. Choose another shortcut in Settings if macOS uses F9. Not tried on a Mac yet.
- **Call notice:** when Zoom, Teams, Webex, Skype or Slack starts recording from the microphone, Togle offers to write the call down. It reads Core Audio's list of the processes that record (macOS 14.2 and later), which asks for nothing. A call in a browser (Meet, or another app on the web) is told by the window's title once screen recording is allowed. Not tried on a Mac yet.
- **Shortcuts:** F9 (Talk) and F10 (Task) need Fn held on most Mac keyboards; Settings can give them other keys. The native Edit menu provides Command + C/V/X/A and undo/redo. Command + W follows the window's normal close-to-menu-bar behavior; Command + Q uses Togle's existing confirmation and save flow.
- **Local speech:** choose On this computer under Settings → Speech → Advanced speech settings → Call transcription, then install it there. `npm run setup:whisper` is a Windows-only development helper.

## Verification

For a single command that runs the complete suite and creates the DMG and ZIP, quit Togle, stop any dev server with Ctrl+C, then run this in a normal Mac terminal:

```sh
npm run test:macos
```

It continues through independent checks after a failure and saves each command's output and a JSON report in `test/.work/macos/`. A report only establishes success when every check passes, `complete` is true, and `sourceUnchanged` is true. The runner uses isolated fixtures and disables automatic discovery of signing identities for the development package. GUI tests may abort before startup in an agent sandbox even when Electron runs correctly from Terminal.

Run the deterministic checks without signing into a provider:

```sh
npm run typecheck
npm test
npm run test:ui
npm run test:native
npm run test:tray
npm run test:dictation:ui
npm run pack -- --mac
```

The native and UI suites use isolated test profiles and scripted accounts, transcripts and audio. They cover the production renderer, IPC, OS encryption, saved calls and the native Mac Edit menu without using real provider credentials or recording the microphone. The UI fixture uses the host platform so Mac-specific settings and copy behavior are exercised. One unit test binds a loopback WebSocket server; a sandbox that forbids local listeners cannot run that test.

The macOS GitHub Actions workflow builds separately on Apple silicon and Intel. It runs type checking, unit tests, UI/native integration, tray and dictation UI checks, and DMG/ZIP packaging. The installers and reports are separate workflow artifacts, retained for 14 days; installers are uploaded only after every check passes. It runs for pull requests, pushes to `main`, and manual dispatch. Check both reports; a successful build does not certify physical audio hardware.

Removing background noise from your microphone for every call app is Togle Studio's job, a separate app with its own driver. When it's installed, Togle finds it by itself, shows whether it's on, and can turn it on for calls (Settings → Togle Studio).

Before treating a build as ready for daily calls, complete these checks on the packaged app:

1. Open the app, edit text with Command shortcuts, close and reopen it from the menu bar and Dock, and quit during an active call to check confirmation and recovery.
2. Grant microphone and system-audio access. With headphones, confirm that You and Call are both heard and written down. Deny a permission, verify the explanation, then grant it and retry after restarting.
3. Connect the AI you intend to use. Verify the notes after a call. Hold F9 in another app before and after allowing Accessibility: first the words are copied, then they go in where the cursor is. Start a call in Zoom or Meet and check the notice.
4. If using local speech, install and exercise the Metal Whisper framework and Parakeet on a real recording.

Live audio, provider sign-in, model downloads, permissions and Intel execution require these additional checks; passing scripted tests alone does not verify them.
