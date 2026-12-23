# Terminal

The terminal view of Togle's phone app. [Ghostty](https://github.com/ghostty-org/ghostty)'s engine, libghostty-vt, reads a program's output and keeps the grid. This module draws the grid and reads touch and keys. The app decides what is written to the view and where the keys go.

Both phones have the same functions under the name `TogleTerminal`. The app asks `available` before it opens a terminal. On Android the engine needs a 64-bit phone with Android 10 or newer.

## Behaviour

- The app sets the grid's columns and rows. The text is sized to fit the width, and opening the keyboard does not change the grid.
- A tap on the terminal requests the keyboard. The page enables `typing` only for a live writer. Closing the keyboard or losing access clears held keys.
- The recorded trial can switch between its recorded grid sizes with a pinch. A live terminal requests a grid sized to the phone. The host supplies either a dedicated CLI view or wrapped rows from the existing terminal.
- The app gives the colours: light or dark as the phone is, the same as the computer's terminal. On a light screen a letter in a colour too close to its background is darkened until it can be read (`core/readable.h`), because programs pick their own colours for a dark screen.
- `write` adds what a program printed. `show` puts a whole screen in place of what is there: a full reset, then the view's own colours for text, background and cursor, because a reset alone keeps the ones a program set. A computer sends a large screen compressed, and the view unpacks it.
- A vertical swipe scrolls local history first. At the edge, an alternate-screen program with mouse tracking can receive wheel reports from a phone with terminal input access. A long press selects text. Neither gesture requests the keyboard.
- Box lines, blocks and the player symbols are drawn as shapes, to the edges of their cells. A symbol wider than its cell is made to fit.
- The engine's answers to a program's questions are dropped, because the terminal on the computer answers them.
- Several lines are pasted only after a question, because a shell may run each one. A program that takes a paste as one piece, as coding agents do, gets it at once.

## Android

`android/` is adapted from [expo-libghostty](https://github.com/arcboxlabs/expo-libghostty) 0.8.1 (MIT). `ghostty_jni.cpp` and `GhosttyVt.kt` are its code under new names.

`android/build.gradle` fetches the engine once, 7 MB, and checks its SHA-256 digest. It was built from a Ghostty commit before version 1.0. To move to another build, change the address and the digest there, then compare `ghostty_jni.cpp` with the new headers.

## iPhone

- `core/` is the layer over libghostty-vt 1.1.0: plain C++ with a C interface, and nothing of the iPhone in it. Android can move to it when there is an Android build of that version. Android already uses its rule that keeps letters readable.
- `ios/TerminalScreen.swift` draws, `ios/TerminalView.swift` takes touch and keys, and `ios/TerminalModule.swift` offers the view to the app. VoiceOver reads the rows that show.
- `ios/fetch.rb` fetches Ghostty's own release of the engine and the symbol font, 20 MB together, and checks their digests. `pod install` runs it. The engine has no part for a simulator on an Intel Mac.

Two checks need a Mac. `.github/workflows/ios-terminal.yml` runs both and keeps the pictures:

- `ios/check/draw.sh <folder>` compiles the view, draws the recorded terminals into pictures and compares where letters stand. It needs neither the app nor a phone.
- `ios/check/phone.sh <simulator> <folder>` opens the installed Togle Dev app (`app.togle.mobile.dev`). It answers a question, scrolls, pinches, types, copies and pastes, and compares what the terminal says.

## Recorded terminals

`recordings/terminal` lets you try the view without a computer. Each one is what a real program printed in a Windows terminal, at three widths: Claude Code in a scripted conversation, `npm test` and a Vite server. The project in them is a sample.

Android's development builds carry them. For the iPhone simulator, export `TOGLE_RELEASE_CHANNEL=dev` before running `npm ci` in `mobile/`, and set `TOGLE_TERMINAL_TRIAL=1` at `pod install` to include the recordings. Other builds have none, so they show no way into the trial.
