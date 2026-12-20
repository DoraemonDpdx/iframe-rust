#!/bin/bash
# Packs target/Frame.app into target/Frame-<version>.dmg with a laid-out installer window.
set -euo pipefail
if [[ "$(uname -s)" != Darwin ]]; then
    echo 'Run this on macOS after building Frame.app.' >&2
    exit 1
fi
root="$(cd "$(dirname "$0")/../.." && pwd)"
app="$root/target/Frame.app"
output="${1:-}"
if [[ ! -d "$app" ]]; then
    echo 'Build target/Frame.app with scripts/macos-app.sh first.' >&2
    exit 1
fi
output="${output:-$root/target/Frame-$(/usr/bin/plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist").dmg}"
mkdir -p "$(dirname "$output")"
stage="$(mktemp -d)"
mount=""
attached=false
cleanup() {
    if $attached && ! hdiutil detach "$mount" >/dev/null; then
        echo "Detach the verification volume at $mount before removing $stage." >&2
        return
    fi
    rm -rf "$stage"
}
trap cleanup EXIT
# dmgbuild needs Python 3.10 or later; the system's python3 is older.
python=$(command -v python3.12 python3.13 python3.11 python3.14 python3.10 | head -1 || true)
"${python:?Install Python 3.10 or later, for example with brew install python}" -m venv "$stage/venv"
"$stage/venv/bin/python" -m pip --disable-pip-version-check install 'dmgbuild==1.6.7' 'resvg-py==0.5.0'
version=$(/usr/bin/plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")
"$stage/venv/bin/python" "$root/packaging/macos/art.py" "$version" "$stage/background@2x.png"
sips -s format tiff -s dpiWidth 144 -s dpiHeight 144 "$stage/background@2x.png" --out "$stage/background.tiff" >/dev/null
# Attaches an image where Finder will, at /Volumes/Frame, so the background alias is written for the
# path the person installing sees. A custom mount point gave an alias that Finder on macOS 26 never showed.
attach() {
    local plist="$stage/attach.plist"
    hdiutil attach "$@" -nobrowse -noautoopen -plist > "$plist"
    mount="$(/usr/bin/python3 -c 'import plistlib,sys; print(next(e["mount-point"] for e in plistlib.load(open(sys.argv[1],"rb"))["system-entities"] if "mount-point" in e))' "$plist")"
    attached=true
    if [[ "$mount" != /Volumes/Frame ]]; then
        echo "The image mounted at $mount. Eject any other volume named Frame and build again." >&2
        exit 1
    fi
}
# Build writable, fix the Finder window settings, then compress.
"$stage/venv/bin/dmgbuild" -s "$root/packaging/macos/installer.py" -D "app=$app" -D "background=$stage/background.tiff" \
    -D format=UDRW Frame "$stage/Frame-rw.dmg"
attach -readwrite "$stage/Frame-rw.dmg"
"$stage/venv/bin/python" "$root/packaging/macos/finish_dmg.py" patch "$mount" Frame
sync
hdiutil detach "$mount" >/dev/null
attached=false
hdiutil convert "$stage/Frame-rw.dmg" -format UDZO -imagekey zlib-level=9 -o "$stage/Frame.dmg" >/dev/null
hdiutil verify "$stage/Frame.dmg"
attach -readonly "$stage/Frame.dmg"
"$stage/venv/bin/python" "$root/packaging/macos/finish_dmg.py" verify "$mount" Frame
test -s "$mount/.DS_Store"
test "$(readlink "$mount/Applications")" = /Applications
test -s "$mount/.background/background.tiff"
cmp "$app/Contents/Resources/Frame.icns" "$mount/.VolumeIcon.icns"
cmp "$app/Contents/Resources/Frame.icns" "$mount/Frame.app/Contents/Resources/Frame.icns"
hdiutil detach "$mount" >/dev/null
attached=false
mv -f "$stage/Frame.dmg" "$output"
