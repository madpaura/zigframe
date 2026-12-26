# Old glibc (2.35) on purpose: binaries built here run on Ubuntu 22.04+, Debian 12+, Fedora 36+.
FROM ubuntu:22.04
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    build-essential nasm pkg-config python3 python3-venv cmake meson ninja-build git ca-certificates curl \
    libva-dev libpipewire-0.3-dev libpulse-dev zlib1g-dev file \
    libxkbcommon-x11-0 libxkbcommon0 libxcursor1 libxi6 libxrandr2 libpulse0 \
 && rm -rf /var/lib/apt/lists/*
