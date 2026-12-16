# Terminal

The terminal view of Togle's Android app. [Ghostty](https://github.com/ghostty-org/ghostty)'s engine, libghostty-vt, reads a program's output and keeps the grid. This module draws the grid and reads touch and keys. The app decides what is written to the view and where the keys go.

The iPhone app does not use this module. The engine needs a 64-bit phone with Android 10 or newer. The app asks `available` before it opens a terminal.

## Where it comes from

Adapted from [expo-libghostty](https://github.com/arcboxlabs/expo-libghostty) 0.8.1 (MIT). `ghostty_jni.cpp` and `GhosttyVt.kt` are its code under new names. `TerminalView.kt` differs in these points:

- The app sets the grid's columns and rows. The text is sized to fit the width, and opening the keyboard does not change the grid.
- Keys reach the terminal only while `typing` is on. Until then the view only shows.
- A pinch asks the app for larger or smaller text.
- Box lines and block characters are drawn to the edges of their cells (`CellShapes.kt`). A symbol wider than its cell is made to fit.
- The engine's answers to a program's questions are dropped, because the terminal on the computer answers them.

## The engine

`android/build.gradle` fetches the engine once, 7 MB, and checks its SHA-256 digest. To move to another build of Ghostty, change the address and the digest there, then compare `ghostty_jni.cpp` with the new headers.

## Recorded terminals

A development build carries recordings in `mobile/android/app/src/development/assets/terminal`. They let you try the view without a computer. No other build has them, so no other build shows the trial.

Each one is what a real program printed in a Windows terminal, at three widths: Claude Code in a scripted conversation, `npm test` and a Vite server. The project in them is a sample.
