#!/usr/bin/env bash
# Turns the macOS binary into Zigframe.app on a disk image. Runs on a Mac.
# Set ZIGFRAME_SIGN to a "Developer ID Application" identity to sign it for other people; without one, macOS asks
# whoever opens it to confirm that in System Settings.
set -euo pipefail
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
BIN=target/macos/aarch64-apple-darwin/release/zigframe
mkdir -p dist
D=$(mktemp -d); trap 'rm -rf "$D"' EXIT
APP=$D/Zigframe.app
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
install -m755 $BIN "$APP/Contents/MacOS/zigframe"
sed "s/@VERSION@/$V/" packaging/Info.plist > "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
cp packaging/zigframe.icns LICENSE THIRD-PARTY.md "$APP/Contents/Resources/"
if [ -n "${ZIGFRAME_SIGN:-}" ]; then
  codesign --force --options runtime --timestamp --entitlements packaging/macos.entitlements -s "$ZIGFRAME_SIGN" "$APP"
else
  codesign --force -s - "$APP"
fi
codesign --verify --strict "$APP"
ln -s /Applications "$D/Applications"
OUT=dist/Zigframe-$V-macos-apple-silicon.dmg
rm -f "$OUT"
hdiutil create -quiet -volname Zigframe -srcfolder "$D" -format ULFO -ov "$OUT"
ls -la dist
