#!/usr/bin/env bash
# What GitHub's Mac does for packaging/github-mac.yml: build, package, test, and use the app.
# The end of every log is repeated as a note on the run, so a failure can be read without downloading anything.
set -uo pipefail
cd "$(dirname "$0")/.."
mkdir -p out; bad=0
note() { # error|notice title file
  local t; t=$(tail -c 3500 "$3" | tr -d '\r' | sed 's/%/%25/g' | awk '{printf "%s%%0A", $0}')
  echo "::$1 title=$2::$t"
}
step() { # name command...
  local n=$1; shift
  echo "::group::$n"
  if "$@" 2>&1 | tee "out/step-$n.txt"; then echo "::endgroup::"; note notice "$n" "out/step-$n.txt"; return 0; fi
  echo "::endgroup::"; note error "$n" "out/step-$n.txt"; bad=1; return 1
}
tools() {
  python3 -m venv "$HOME/zr-tools" && "$HOME/zr-tools/bin/pip" -q install "cmake<4" meson ninja || return 1
  command -v pkg-config || brew install -q pkgconf || return 1
  # GitHub's Mac comes with Rust; asking for an update only adds a download that can fail.
  cargo --version && rustup target list --installed | grep -qx aarch64-apple-darwin || rustup toolchain install stable --profile minimal --target aarch64-apple-darwin
}
export PATH="$HOME/zr-tools/bin:$PATH" MACOSX_DEPLOYMENT_TARGET=13.0
step tools tools && step libraries ./scripts/build-deps.sh macos && step app ./scripts/build.sh macos && step package ./scripts/package-mac.sh || exit 1
step tests cargo test --release --locked --target-dir target/macos --target aarch64-apple-darwin
step use ./scripts/try-on-mac.sh
exit $bad
