# Frame for macOS

> [!WARNING]
> **Still in testing — installation is not advised.**
>
> This Apple Silicon port has passed cross-compilation checks, but we haven’t verified the app or installer on a Mac. Desktop behavior, playback, permissions and the Finder installation window still need testing.

<p align="center">
  <img src="crates/ui/assets/logo.png" alt="Frame app icon" width="100">
</p>

<h2 align="center">Live wallpapers for Apple Silicon</h2>

<p align="center">
  A Rust port of <a href="https://github.com/aliumutidiz/frame-rust">aliumutidiz’s frame-rust</a> with a native Mac interface.
</p>

<p align="center">
  <img alt="Status: Testing" src="https://img.shields.io/badge/status-testing-D97706?style=flat-square">
  <img alt="Apple Silicon only" src="https://img.shields.io/badge/Mac-Apple%20Silicon-24292F?style=flat-square&amp;logo=apple">
  <img alt="Rust 2024" src="https://img.shields.io/badge/Rust-2024-A34828?style=flat-square&amp;logo=rust">
  <img alt="Graphics: Metal" src="https://img.shields.io/badge/graphics-Metal-4464B0?style=flat-square">
</p>

<p align="center">
  <a href="#whats-in-the-port">Features</a> ·
  <a href="#testing-status">Testing status</a> ·
  <a href="MACOS.md">Developer notes</a> ·
  <a href="#credits">Credits</a>
</p>

## What’s in the port

Frame places animated wallpapers behind your desktop icons. Choose a different wallpaper for each display, rotate through favorites, or pause playback from the menu bar.

| Area | Implemented for testing |
| --- | --- |
| **Wallpaper library** | Six built-in wallpapers, local projects, ZIP and 7z imports, plus search across Wallhaven, NASA and Wikimedia Commons |
| **Scenes and Live2D** | The original Rust renderer running through wgpu and Metal, with pointer tracking and editable project properties |
| **Video and web** | Looping video through AVFoundation, animated images through AppKit and web wallpapers through WebKit |
| **Mac controls** | Liquid Glass on macOS 26, light and dark appearances, four window tints and a menu bar shortcut |
| **Playback** | Per-display assignments, playlists, frame-rate controls and pause rules for fullscreen apps and battery power |
| **Audio reactions** | Opt-in system audio capture on macOS 14.2 or later, with permission from macOS |

Some Wallpaper Engine scenes need shaders and assets from your own installation. Frame does not include those assets. Windows executable wallpapers, direct Steam subscription management and Windows media-session integration are unavailable on Mac.

## Testing status

**44 portable tests passed.** The app, renderer, audio and scripting crates also passed Rust’s target checks for Apple Silicon. Those checks do not run the app on macOS.

| Native verification | Still to check |
| --- | --- |
| Desktop | Finder icon interaction, Spaces, display changes and wake from sleep |
| Rendering | Metal output, Live2D motion, video looping and sustained resource use |
| Interface | Liquid Glass, keyboard shortcuts and system audio permissions |
| Packaging | App launch, DMG mounting and Finder layout |

Developers can follow the [macOS testing guide](MACOS.md) or inspect the [Apple Silicon workflow](.github/workflows/macos.yml). When recording a test failure, include your Mac model, macOS version, wallpaper format and steps to reproduce.

<details>
<summary><strong>Preview the installer artwork</strong></summary>

<p align="center">
  <img src="docs/assets/frame-installer.png" width="705" alt="Frame installer background with a blue grid and an arrow pointing toward the Applications folder position">
</p>

This is the background artwork. Finder adds the app and Applications icons when the disk image opens.

</details>

## Credits

**[aliumutidiz](https://github.com/aliumutidiz) · Original author**<br>
All original project code and almost the entire backend come from [frame-rust](https://github.com/aliumutidiz/frame-rust). That includes the scene renderer, Live2D support, scripting engine and wallpaper formats.

**[Dpdx](https://github.com/DoraemonDpdx) · macOS port**<br>
I adapted the interface and platform-specific code for Apple Silicon and created the DMG packaging. The settings and installer design follow [Seal for macOS](https://github.com/DoraemonDpdx/Seal-MacOS).

## Licensing

Frame retains the upstream [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE) license. See the [third-party notices](THIRD_PARTY_NOTICES.txt) and [separate installer tooling license](packaging/macos/NOTICE.md).

Looking for the Windows version? See the [original project](https://github.com/aliumutidiz/frame-rust) and [Windows documentation](WINDOWS.md).
