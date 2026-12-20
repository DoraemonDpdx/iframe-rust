#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
[ "$(uname -s)-$(uname -m)" = Darwin-arm64 ] || { echo "Build on an Apple Silicon Mac using a native arm64 terminal." >&2; exit 1; }
target=aarch64-apple-darwin
export MACOSX_DEPLOYMENT_TARGET=11.0
cargo build --locked --release --target "$target" -p frame-macos --target-dir target
app=target/Frame.app
resources="$app/Contents/Resources"
mkdir -p "$app/Contents/MacOS" "$resources"
icons=target/Frame.iconset
mkdir -p "$icons"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" crates/ui/assets/logo.png --out "$icons/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" crates/ui/assets/logo.png --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$resources/Frame.icns"
cp LICENSE-MIT LICENSE-APACHE THIRD_PARTY_NOTICES.txt "$resources/"
version=$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)
cp "target/$target/release/frame-macos" "$app/Contents/MacOS/Frame"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>Frame</string>
<key>CFBundleName</key><string>Frame</string>
<key>CFBundleIdentifier</key><string>in.dpdx.frame</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleIconFile</key><string>Frame.icns</string>
<key>NSHumanReadableCopyright</key><string>frame-rust by aliumutidiz. macOS port by Dpdx.</string>
<key>CFBundleVersion</key><string>1</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>NSAudioCaptureUsageDescription</key><string>Frame uses system sound to animate audio-reactive wallpapers when you enable audio capture.</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify "$app"
echo "Built $app"
