# Togle on macOS

This page covers the Rust version of Togle. It builds for Apple Silicon and Intel. The runtime test in this repository runs on Apple Silicon only.

## Build and run

You need Xcode, Node 24 and Rust 1.92 or later. Togle draws its terminals with Ghostty 1.1.0, which it loads as `libghostty-vt.dylib`. These commands fetch Ghostty’s own release and link the library for Apple Silicon. Use `-arch x86_64` on an Intel Mac.

```sh
ruby native/ghostty/fetch-apple.rb dist-dev/ghostty-apple-1.1.0
xcrun --sdk macosx clang++ -arch arm64 -dynamiclib \
  -Wl,-force_load,dist-dev/ghostty-apple-1.1.0/ghostty-vt.xcframework/macos-arm64_x86_64/libghostty-vt.a \
  -install_name @rpath/libghostty-vt.dylib -o dist-dev/libghostty-vt.dylib
```

Set `TOGLE_GHOSTTY_VT` to the absolute path of that library in `dist-dev/tools.env`, then start Togle.

```sh
npm run dev
```

`npm run pack` builds an app bundle and prints its path. The bundle includes voice. For `npm run dev`, set `TOGLE_NATIVE_VOICE=1` to include it. [Native Dev setup](../native/README.md#open-native-dev)

## What works differently from Windows

- **Keys.** The [keys](../README.md#keys) work while the Togle window is in front. A build without voice opens the task box with **Cmd+Shift+F10**.
- **Menu bar.** The **Togle** item opens the window, Ask Geni and the task box. It shows how many notices are unread. Togle sends no system notifications on a Mac.
- **Dictation.** One press starts it and the next one ends it. **Togle listens** under **Settings → Voice & meetings** can change that to holding the key. The words go into fields of the Togle window.
- **Screenshots.** F8 in Chat opens the screenshot tool of macOS. You can crop the picture before you attach it.
- **Microphone.** The app bundle asks for access when you start dictation or meeting audio. You can change your answer in System Settings under **Privacy & Security → Microphone**.
- **Saved keys.** The host keeps the key for its encrypted records in the Keychain.

## Signed builds and updates

The [native README](../native/README.md#open-native-dev) has the commands for a Developer ID build, notarization, the signed ZIP and an update of an installed app. A signed and notarized Togle has not run on a Mac yet.

## Checks

Nobody has worked with the Rust version on a Mac yet. This script checks what a machine can check. Run it on an Apple Silicon Mac. The script replays the recorded terminals, packages the app and reopens a live terminal after a restart. The logs go into the folder that you name.

```sh
bash native/tests/apple-runtime.sh macos <folder>
```

These parts still need a person at a Mac: VoiceOver, the microphone, Keychain access from a signed app, and an Intel build.
