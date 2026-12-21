# Frame for macOS

[aliumutidiz’s frame-rust](https://github.com/aliumutidiz/frame-rust) provides the original code and almost the entire backend. Dpdx adapted the UI and platform-specific code for Apple Silicon and created the DMG packaging. About links to both developers and the original licenses.

The Mac app is written in Rust and calls AppKit, WebKit, AVFoundation, Core Audio and Metal. It uses NSGlassEffectView on macOS 26 and NSVisualEffectView on older systems. Seal informed the navigation, settings and credits. Silky Player served only as a visual reference for buttons and sliders.

## Build on an Apple Silicon Mac

Use an arm64 terminal, Xcode Command Line Tools and stable Rust installed with rustup. For Liquid Glass, use the macOS 26 SDK and run on macOS 26. The deployment target is macOS 11. Run these commands from the source directory.

```sh
sh scripts/macos-app.sh
open target/Frame.app
```

To build the installer, install Python 3.12 and run the following command after building the app. The packaging tool installs dmgbuild and the Rust SVG renderer bindings in a temporary virtual environment. Eject any existing Frame volume first.

```sh
bash packaging/macos/build-dmg.sh
```

The resulting `target/Frame-2.3.2.dmg` contains Frame.app and an Applications shortcut. Drag Frame to Applications, then eject the volume. The app is signed locally. Developer ID signing and notarization require separate credentials.

The Apple Silicon GitHub Actions workflow can also build the app and disk image. It opens each UI page, mounts the disk image, checks the Finder background alias and verifies both icons and the Applications shortcut. See [installer sources and licensing](packaging/macos/NOTICE.md).

## Using Frame

- **Wallpapers** offers six built-in backgrounds. Select all displays or one display, then choose Apply. The star adds a favorite. The menu bar item can pause, mute, change wallpapers or reopen the window.
- **Open wallpaper** accepts a file, project folder, ZIP or 7z archive. Open only trusted projects. Local web wallpapers can run JavaScript and read their project folder.
- **Discover** searches Wallhaven, NASA and Wikimedia. Provider limits, direct HTTPS URLs and macOS codecs affect availability. Use Source to check attribution and licenses.
- **Customize** edits project properties. Press Return to commit text. Wallpaper Engine colors use space-separated RGB values from 0 to 1.
- **Settings → General** controls automatic pausing, launch at login on macOS 13 or later and Control + Option shortcuts. P pauses, M mutes and N advances. Shortcuts may require Input Monitoring permission.
- **Rendering** controls Metal frame rate, scale, particles, shadows and effects. Video and WebKit use their own timing.
- **Playback** controls volume, alignment and speed where supported. System audio is off at launch. On macOS 14.2 or later, enable capture and grant system audio recording permission to drive scene and local web reactions. Capture sends spectrum values to local wallpaper scripts and keeps audio samples in memory. It does not use the microphone.
- **Library** adds folders, chooses Wallpaper Engine assets and configures rotation. Zero minutes disables rotation. Favorites-only and shuffle work with the library or a named playlist in settings.
- **Look & Feel** offers System, Light and Dark appearance plus Graphite, Ocean, Aurora and Sunset tints.

The app stores settings, appearance and downloads in `~/Library/Application Support/frame-rust/`. Quit through the menu bar or press Command + Q to remove the desktop windows.

## Lock Screen on macOS 26

1. Open **Settings → Look & Feel → Lock Screen** and select a display.
2. Choose **Preview current still**. Frame reads the wallpaper itself, without taking a screenshot of other apps or desktop icons. Check the preview for sensitive information, especially on web wallpapers.
3. Choose **Use Still** to change the system desktop picture for that display. Cancel leaves it unchanged. Press **Control + Command + Q** to check the result.

The live desktop continues to run over the picture. macOS controls the secure Lock Screen, including whether the picture appears, its crop and any blur. Frame cannot play a live wallpaper behind authentication or change the FileVault startup screen. The still persists across quitting and does not update with playlist changes.

Use **Restore previous picture** on the same display while its current picture is still managed by Frame. This restores the previous file when macOS supplied one. For dynamic wallpaper, missing files or other Spaces, use **System Settings → Wallpaper**. Saved stills and their restore records remain in `~/Library/Application Support/frame-rust/Lock Screen/`. Switch to a different system picture before deleting a still.

Frame pauses playback and stops its audio tap on detected lock, display sleep or session switch. Unlocking and returning to the session respects manual pause and other playback rules. To test, check each display separately, cancel a preview, apply twice, restore, and verify manual pause survives sleep and unlock.

## Wallpaper compatibility

| Source | Mac playback |
| --- | --- |
| Wallpaper Engine scenes | The upstream renderer runs through wgpu Metal. Open a project, scene.pkg, another .pkg or scene.json. Embedded MP4 layers use AVFoundation. |
| Live2D | Open a .model3.json file, its project folder, ZIP or 7z. The renderer tracks the pointer and passes clicks to model hit areas. |
| Images and GIF | AppKit decodes supported image formats. |
| MP4, MOV and M4V | AVFoundation loops system-supported codecs. |
| HTML, HTTPS and WebM | WebKit loads pages and compatible WebM media. The CLI accepts HTTPS URLs. |
| Workshop presets | Place the numeric dependency folder next to the preset. Scene presets merge saved overrides. |

For projects that depend on stock Wallpaper Engine shaders, select your own assets directory in Library or set `FRAME_WE_ASSETS`. Local Steam libraries are discovered from the standard Mac Steam folder or `STEAM_PATH`. The app does not include proprietary assets.

### Remaining differences

Workshop support is limited to locally installed items. Video support depends on system codecs. Web pause support depends on page behavior. Displays can mirror or use separate assignments. A single stretched desktop across displays is unavailable. Embedded MP4 texture decoding is synchronous and may slow complex scenes. Native controls vary by OS version.

## Command line and verification

```sh
bin=target/Frame.app/Contents/MacOS/Frame
"$bin" --list
"$bin" --library
"$bin" --search nasa "earth"
"$bin" synthwave-horizon
```

Use `--download PROVIDER QUERY ID` with an ID from the current results. Run `cargo test --locked -p frame-macos -p frame-scene -p frame-pkg` for portable tests. Run `FRAME_UI_SMOKE=1 target/Frame.app/Contents/MacOS/Frame aurora-borealis` to exercise the native UI.

The development environment was Linux. Apple Silicon cross-target checks cannot confirm native linking, Finder layout, appearance, media playback, GPU output or permissions. On a Mac, check desktop icons, display changes, scene and model playback, system sound, sleep and resume, and quitting.
