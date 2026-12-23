# Togle icon

The source is [icon.svg](icon.svg): a rounded white T and mint listening dot on an indigo tile. The broad shapes remain readable at taskbar sizes. The surrounding margin is transparent.

Run `npm ci` once and `npm run icons` after editing the source. It creates:

- `icon.ico`: Windows sizes from 16 through 256 pixels, with alpha.
- `icon.icns`: Mac sizes from 32 through 512 pixels.
- Three Android drawings.

## Where the apps use it

- **Open windows:** `native/terminal/src/app_icon.rs` takes the largest picture from `icon.ico`.
- **Windows program:** `native/terminal/build.rs` puts `icon.ico` and the name of the app into `togle-native-terminal.exe`. It needs no resource compiler.
- **Mac app:** `native/build-macos.sh` copies `icon.icns` into the bundle.
- **Linux menu:** the signed installer saves `icon.svg` beside the app and names it in the menu entry.
- **Android:** `native/android-replay/android/src/main/res` has an adaptive icon. Android cuts the outline, so the background fills its square. The drawing in one color is for themed icons. Every Android version that the app supports shows adaptive icons, so there are no PNG files.
- **iPhone:** `native/android-replay/build-ios.sh` compiles `native/android-replay/ios/Images.xcassets`. The picture there is the tile without its margin, corners and alpha channel. `npm run icons` does not make it, so replace it by hand when the source changes.

Check that the files match the source with `node --test test/native-icons.test.mjs`. To see the icon of a built Windows program, open the properties of `togle-native-terminal.exe` in Explorer.
