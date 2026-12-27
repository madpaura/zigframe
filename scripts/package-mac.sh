#!/usr/bin/env bash
# Turns the macOS binary into Zipreel.app on a disk image. Runs on a Mac.
# Set ZIPREEL_SIGN to a "Developer ID Application" identity to sign it for other people; without one, macOS asks
# whoever opens it to confirm that in System Settings.
set -euo pipefail
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
BIN=target/macos/aarch64-apple-darwin/release/zipreel
mkdir -p dist
D=$(mktemp -d); trap 'rm -rf "$D"' EXIT
APP=$D/Zipreel.app
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
install -m755 $BIN "$APP/Contents/MacOS/zipreel"
sed "s/@VERSION@/$V/" packaging/Info.plist > "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
cp packaging/zipreel.icns LICENSE THIRD-PARTY.md "$APP/Contents/Resources/"
if [ -n "${ZIPREEL_SIGN:-}" ]; then
  codesign --force --options runtime --timestamp --entitlements packaging/macos.entitlements -s "$ZIPREEL_SIGN" "$APP"
else
  codesign --force -s - "$APP"
fi
codesign --verify --strict "$APP"
ln -s /Applications "$D/Applications"
OUT=dist/Zipreel-$V-macos-apple-silicon.dmg
rm -f "$OUT"
hdiutil create -quiet -volname Zipreel -srcfolder "$D" -format ULFO -ov "$OUT"
ls -la dist
