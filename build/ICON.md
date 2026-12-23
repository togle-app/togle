# Togle icon

The source is [icon.svg](icon.svg): a rounded white T and mint listening dot on an indigo tile. The broad shapes remain readable at taskbar sizes. The surrounding margin is transparent.

The artwork is authored as vector code and rasterized locally with Electron. Two image-service generation attempts failed with network errors, so the delivered artwork uses this reproducible local workflow.

Run `npm run icons` after editing the source. It creates:

- `icon.png`: 1024 pixels, used by Linux packaging and as a runtime asset.
- `icon-32.png`: a small preview.
- `icon.ico`: Windows sizes from 16 through 256 pixels, with alpha.
- `icon.icns`: Mac sizes from 32 through 512 pixels, for the Rust app.
- Three Android drawings, for the Rust phone app.

The renderer and favicon use the SVG. Native windows use the packaged PNG or ICO. Windows executable and installer resources use the ICO; macOS packaging converts the 1024-pixel PNG to ICNS.

For an unsigned Windows development build, keep resource editing enabled:

```sh
npm run pack -- --config.win.signExecutable=false
node test/verify-package-icon.cjs dist/win-unpacked/Togle.exe
```

`signAndEditExecutable=false` also disables icon embedding. The verification command checks the primary executable icon against the source at every size and checks the runtime assets.

## The Rust apps

- **Open windows:** `native/terminal/src/app_icon.rs` takes the largest picture from `icon.ico`.
- **Windows program:** `native/terminal/build.rs` puts `icon.ico` and the name of the app into `togle-native-terminal.exe`. It needs no resource compiler.
- **Mac app:** `native/build-macos.sh` copies `icon.icns` into the bundle.
- **Linux menu:** the signed installer saves `icon.svg` beside the app and names it in the menu entry.
- **Android:** `native/android-replay/android/src/main/res` has an adaptive icon. Android cuts the outline, so the background fills its square. The drawing in one color is for themed icons. Every Android version that the app supports shows adaptive icons, so there are no PNG files.
- **iPhone:** `native/android-replay/build-ios.sh` compiles `mobile/ios/Togle/Images.xcassets`. The picture there is the tile without its margin, corners and alpha channel. `npm run icons` does not make it, so replace it by hand when the source changes.

Check that the files match the source with `node --test test/native-icons.test.mjs`. To see the icon of a built Windows program, open the properties of `togle-native-terminal.exe` in Explorer.

## The name and icon Windows shows

Notifications and the taskbar take Togle's name and icon from the Start menu shortcut that carries Togle's id, `io.togle.app` (the builder's `appId`). If they show Electron's, another shortcut carries the id too, and Windows picked it. Check:

```powershell
Get-StartApps | Where-Object AppID -eq io.togle.app
```

It lists one entry, named Togle. Togle run from the source (`app.isPackaged` is false) uses `io.togle.app.source` so it can't take the id (`src/main/app-id.ts`, tested in `test/app-id.test.mjs`). A taskbar button that is already open keeps its old icon until Togle restarts.
