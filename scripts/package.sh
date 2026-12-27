#!/usr/bin/env bash
# Turns the release binaries into the files people download. Needs dpkg-deb and makensis.
set -euo pipefail
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
LIN=target/linux/release/zigframe
WIN=target/windows/x86_64-pc-windows-gnu/release/zigframe.exe
rm -rf dist; mkdir -p dist

# Linux: the bare program, which can also install itself (zigframe install) ...
install -m755 $LIN "dist/Zigframe-$V-linux-x86_64"

# ... and a Debian/Ubuntu package.
D=$(mktemp -d); trap 'rm -rf "$D"' EXIT; chmod 755 "$D"
install -Dm755 $LIN "$D/usr/bin/zigframe"
install -Dm644 packaging/zigframe.desktop "$D/usr/share/applications/zigframe.desktop"
install -Dm644 packaging/zigframe-mime.xml "$D/usr/share/mime/packages/zigframe.xml"
for s in 16 24 32 48 64 128 256 512; do
  install -Dm644 assets/icons/$s.png "$D/usr/share/icons/hicolor/${s}x$s/apps/zigframe.png"
done
install -Dm644 LICENSE "$D/usr/share/doc/zigframe/copyright"
install -Dm644 THIRD-PARTY.md "$D/usr/share/doc/zigframe/THIRD-PARTY.md"
mkdir "$D/DEBIAN"
cat > "$D/DEBIAN/control" <<C
Package: zigframe
Version: $V
Architecture: amd64
Maintainer: Zigframe <https://github.com/madpaura/zigframe>
Installed-Size: $(du -sk "$D/usr" | cut -f1)
Depends: libc6 (>= 2.35), libgcc-s1
Replaces: zipreel
Conflicts: zipreel
Recommends: libegl1, libgl1, libx11-6, libva2, libva-drm2, va-driver-all
Section: video
Priority: optional
Homepage: https://github.com/madpaura/zigframe
Description: Fast screen recorder and video editor
 Records screen, camera, microphone and computer sound, and edits the result.
C
dpkg-deb --root-owner-group -b "$D" "dist/zigframe_${V}_amd64.deb" >/dev/null

# Windows: installer and portable program.
cp $WIN "dist/Zigframe-$V-windows-portable.exe"
(cd packaging && makensis -V2 -DVERSION="$V" -DEXE="$OLDPWD/$WIN" -DOUT="$OLDPWD/dist/Zigframe-$V-windows-setup.exe" windows.nsi)
ls -la dist
