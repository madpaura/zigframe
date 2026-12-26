#!/usr/bin/env bash
# Copies the few window-system client libraries that some desktops do not ship.
# Everything else is linked into the binary or part of any graphical Linux system.
set -euo pipefail
out=$1; mkdir -p "$out"
for l in libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1 libXcursor.so.1 libXi.so.6 libXrandr.so.2 libXrender.so.1 libXfixes.so.3; do
  cp -L "/usr/lib/x86_64-linux-gnu/$l" "$out/"
done
