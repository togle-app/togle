# Togle on Linux

This page covers the Rust version of Togle. It has a desktop app for X11 and Wayland and a host for servers without a screen.

## Desktop

You need Node 24, Rust 1.92 or later, C and C++ build tools, `pkg-config` and the OpenSSL development headers. A voice build also needs ALSA and the PulseAudio client library. On Ubuntu install `libssl-dev`, `libasound2-dev` and `libpulse-dev`. The Studio meeting option works with PulseAudio or PipeWire-Pulse and stops recording if Togle Microphone disappears.

Togle draws its terminals with Ghostty 1.1.0, which it loads as `libghostty-vt.so`. This script downloads the sources and builds the library on an x86-64 computer.

```sh
bash native/tests/build-linux-ghostty.sh dist-dev/ghostty-linux
```

Set `TOGLE_GHOSTTY_VT` to the absolute path of `dist-dev/ghostty-linux/install/lib/libghostty-vt.so` in `dist-dev/tools.env`, then start Togle.

```sh
npm run dev
```

`npm run pack` makes a folder with the desktop, the host and the library, and prints the path of its `togle-native-dev` launcher. Set `TOGLE_NATIVE_VOICE=1` to include voice. [Native Dev setup](../native/README.md#open-native-dev)

## What works differently from Windows

- **Keys.** The [keys](../README.md#keys) work while the Togle window is in front. **Enable** beside **System quick-task shortcut** in Settings asks the desktop to register a shortcut for the task box. The desktop needs the Global Shortcuts portal for that.
- **Notifications.** Waiting agents send one grouped notification through the Notification portal. It opens Ask Geni.
- **Dictation.** One press starts it and the next one ends it. **Togle listens** under **Settings → Voice & meetings** can change that to holding the key. The words go into fields of the Togle window.
- **Screenshots.** F8 in Chat asks for a picture through the Screenshot portal. You can crop it before you attach it.
- **Saved keys.** The host keeps the key for its encrypted records in the Secret Service, for example GNOME Keyring.

## Servers

A server runs the same host without a window. `npm run dev:vps -- my-vps` builds it on a server that you reach over SSH and starts it as a systemd user service. [Linux without a desktop](reach.md#linux-without-a-desktop) covers pairing and permissions. [Install scripts](releasing.md#native-desktop-previews) cover signed packages.

## Checks

The tests under [native/tests](../native/tests) whose names start with `linux` need a disposable X11 display such as Xvfb. The Native Dev workflow installs, upgrades and rolls back a signed desktop package. `python3 native/tests/linux-audio.py <voice-enabled-host>` checks recording and playback with virtual audio devices. A physical microphone still needs a check.
