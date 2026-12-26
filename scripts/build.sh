#!/usr/bin/env bash
# Release binaries. usage: build.sh linux|windows
# Linux: run inside the container from scripts/linux.Dockerfile. Windows: needs mingw-w64.
set -euo pipefail
cd "$(dirname "$0")/.."
case ${1:?linux or windows} in
  linux) cargo build --release --locked --target-dir target/linux ;;
  windows)
    export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
    cargo build --release --locked --target-dir target/windows --target x86_64-pc-windows-gnu ;;
esac
