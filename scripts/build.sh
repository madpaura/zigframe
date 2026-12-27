#!/usr/bin/env bash
# Release binaries. usage: build.sh linux|windows|macos
# Linux: run inside the container from scripts/linux.Dockerfile. Windows: needs mingw-w64.
# macOS: on a Mac with an Apple chip.
set -euo pipefail
cd "$(dirname "$0")/.."
case ${1:?linux, windows or macos} in
  linux) cargo build --release --locked --target-dir target/linux ;;
  macos)
    export MACOSX_DEPLOYMENT_TARGET=13.0
    cargo build --release --locked --target-dir target/macos --target aarch64-apple-darwin ;;
  windows)
    export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
    cargo build --release --locked --target-dir target/windows --target x86_64-pc-windows-gnu ;;
esac
