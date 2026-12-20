# Contributing to Frame for macOS

This fork targets Apple Silicon Macs. Read the [testing guide](MACOS.md) before running the app. Installation is discouraged while native verification is pending.

Use stable Rust and Xcode Command Line Tools. Run the following checks before submitting changes.

```sh
cargo fmt --all -- --check
cargo check --locked --workspace --all-targets --target aarch64-apple-darwin
cargo test --locked -p frame-macos -p frame-scene -p frame-pkg
```

Document safety invariants for native calls. Keep proprietary wallpaper assets out of version control. Include the macOS version, chip, display configuration and test results for changes to playback or the desktop UI.
