#!/usr/bin/env bash
# Builds the static media libraries (FFmpeg, x264, dav1d) that Zipreel links in.
# usage: build-deps.sh linux|windows
set -euo pipefail
T=${1:?linux or windows}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SRC=$ROOT/deps/src; BLD=$ROOT/deps/build-$T; PFX=$ROOT/deps/$T
JOBS=${JOBS:-$(nproc)}
mkdir -p "$SRC" "$BLD" "$PFX/lib/pkgconfig" "$PFX/include"
export PKG_CONFIG_LIBDIR=$PFX/lib/pkgconfig

fetch() { # name url ref
  [ -d "$SRC/$1/.git" ] && return
  git init -q "$SRC/$1"
  git -C "$SRC/$1" fetch -q --depth 1 "$2" "$3"
  git -C "$SRC/$1" -c advice.detachedHead=false checkout -q FETCH_HEAD
}
fetch ffmpeg https://github.com/FFmpeg/FFmpeg refs/tags/n8.1.4
fetch x264 https://github.com/mirror/x264 c24e06c2e184345ceb33eb20a15d1024d9fd3497
fetch dav1d https://github.com/videolan/dav1d refs/tags/1.5.1
fetch nv-codec-headers https://github.com/FFmpeg/nv-codec-headers refs/tags/n13.0.19.0
[ "$T" = linux ] && fetch implib https://github.com/yugr/Implib.so HEAD
if [ "$T" = windows ] && [ ! -d "$SRC/AMF/.git" ]; then
  git clone -q --depth 1 --filter=blob:none --sparse -b v1.4.36 \
    https://github.com/GPUOpen-LibrariesAndSDKs/AMF "$SRC/AMF"
  git -C "$SRC/AMF" sparse-checkout set amf/public/include
fi

CROSS=""; X264_HOST=""; MESON_CROSS=(); FF=()
if [ "$T" = windows ]; then
  CROSS=x86_64-w64-mingw32-
  X264_HOST="--host=x86_64-w64-mingw32 --cross-prefix=$CROSS"
  cat > "$BLD/cross.ini" <<I
[binaries]
c = '${CROSS}gcc'
ar = '${CROSS}ar'
strip = '${CROSS}strip'
windres = '${CROSS}windres'
[host_machine]
system = 'windows'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
I
  MESON_CROSS=(--cross-file "$BLD/cross.ini")
fi

make -s -C "$SRC/nv-codec-headers" PREFIX="$PFX" install

if [ ! -f "$PFX/lib/libx264.a" ]; then
  mkdir -p "$BLD/x264"; cd "$BLD/x264"
  "$SRC/x264/configure" --prefix="$PFX" --enable-static --enable-pic --disable-cli --disable-opencl --bit-depth=8 $X264_HOST
  make -j"$JOBS" && make install
fi
if [ ! -f "$PFX/lib/libdav1d.a" ]; then

  meson setup "$BLD/dav1d" "$SRC/dav1d" --prefix "$PFX" --libdir lib --default-library static \
    --buildtype release -Denable_tools=false -Denable_tests=false "${MESON_CROSS[@]}"
  ninja -C "$BLD/dav1d" install
fi

if [ "$T" = linux ]; then
  # libva is loaded on demand: generate trampolines so the app starts without it.
  mkdir -p "$BLD/va"; cd "$BLD/va"
  for l in va va-drm; do
    so=$(readlink -f /usr/lib/x86_64-linux-gnu/lib$l.so.2)
    python3 "$SRC/implib/implib-gen.py" --target x86_64-linux-gnu --dlopen --lazy-load \
      --library-load-name lib$l.so.2 "$so"
    b=$(basename "$so")
    gcc -O2 -fPIC -c "$b.tramp.S" -o $l.t.o && gcc -O2 -fPIC -c "$b.init.c" -o $l.i.o
    ar rcs "$PFX/lib/lib$l.a" $l.t.o $l.i.o
  done
  cp -r /usr/include/va "$PFX/include/"
  V=$(PKG_CONFIG_LIBDIR=/usr/lib/x86_64-linux-gnu/pkgconfig pkg-config --modversion libva)
  for l in libva:va libva-drm:va-drm; do
    printf 'Name: %s\nDescription: lazy stub\nVersion: %s\nLibs: -L%s -l%s -ldl\nCflags: -I%s\n' \
      "${l%%:*}" "$V" "$PFX/lib" "${l##*:}" "$PFX/include" > "$PFX/lib/pkgconfig/${l%%:*}.pc"
  done
  cp /usr/lib/x86_64-linux-gnu/libz.a "$PFX/lib/"
  # Small window-system libraries that some desktops lack; the binary carries them (src/bundled.rs).
  mkdir -p "$PFX/bundled"
  for l in libxkbcommon.so.0 libxcb-xkb.so.1 libxkbcommon-x11.so.0 libXrender.so.1 libXfixes.so.3 libXcursor.so.1 libXi.so.6 libXrandr.so.2; do
    cp -L "/usr/lib/x86_64-linux-gnu/$l" "$PFX/bundled/"
  done
  FF=(--enable-vaapi --enable-pthreads --enable-indev=v4l2 --enable-encoder=h264_vaapi)
else
  mkdir -p "$PFX/include/AMF"; cp -r "$SRC/AMF/amf/public/include/." "$PFX/include/AMF/"
  cp /usr/x86_64-w64-mingw32/lib/libz.a "$PFX/lib/"
  cp /usr/x86_64-w64-mingw32/include/z{lib,conf}.h "$PFX/include/"
  FF=(--enable-cross-compile --cross-prefix=$CROSS --target-os=mingw32 --arch=x86_64 --pkg-config=pkg-config
      --enable-w32threads --disable-pthreads --enable-amf --enable-mediafoundation --enable-d3d11va
      --enable-indev=dshow --enable-indev=gdigrab --enable-filter=ddagrab
      --enable-encoder=h264_mf --enable-encoder=h264_amf)
fi

if [ ! -f "$PFX/lib/libavcodec.a" ]; then
  mkdir -p "$BLD/ffmpeg"; cd "$BLD/ffmpeg"
  "$SRC/ffmpeg/configure" --prefix="$PFX" --enable-gpl --enable-static --disable-shared --enable-pic \
    --disable-autodetect --disable-programs --disable-doc --disable-debug --disable-network \
    --disable-encoders --disable-muxers --disable-filters --disable-devices --disable-bsfs --disable-protocols \
    --enable-zlib --enable-libx264 --enable-libdav1d --enable-ffnvcodec --enable-nvenc \
    --enable-encoder=libx264,h264_nvenc,aac,png,mjpeg,rawvideo,pcm_s16le --enable-protocol=file \
    --enable-muxer=matroska,mp4,mov,image2,wav \
    --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,aac_adtstoasc,extract_extradata,vp9_superframe,vp9_superframe_split,av1_frame_split,null \
    --enable-filter=scale,format,hwdownload,hwupload,null,buffer,buffersink,aresample \
    --extra-cflags="-I$PFX/include" --extra-ldflags="-L$PFX/lib" --pkg-config-flags=--static "${FF[@]}"
  make -j"$JOBS" && make install
fi
"$ROOT/scripts/build-speech.sh" "$T"
echo "deps ready in $PFX"
