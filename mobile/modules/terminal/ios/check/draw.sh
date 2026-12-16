#!/bin/bash
# Draws the recorded terminals into pictures on a Mac: ios/check/draw.sh <folder for the pictures>
set -euo pipefail
out="$(mkdir -p "$1" && cd "$1" && pwd)"
cd "$(dirname "$0")/../.."
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
ruby ios/fetch.rb
engine=engine/1.1.0/ghostty-vt.xcframework/macos-arm64_x86_64
clang++ -std=c++17 -O2 -Wall -Wextra -Werror -DGHOSTTY_STATIC -I "$engine/Headers" -c core/terminal_core.cpp -o "$work/core.o"
swiftc -O -swift-version 5 -import-objc-header core/terminal_core.h \
  ios/CellShapes.swift ios/TerminalScreen.swift ios/check/draw/main.swift \
  "$work/core.o" "$engine/libghostty-vt.a" -lc++ -o "$work/draw"
"$work/draw" recordings/terminal engine/1.1.0/SymbolsNerdFontMono-Regular.ttf "$out"
