#!/usr/bin/env bash
# Builds the speech recogniser (whisper.cpp) and its model. usage: build-speech.sh linux|windows|macos
# The recogniser is built twice, for any 64-bit PC and for PCs with AVX2, and Zigframe picks one at run time.
# Macs get one copy, for the M1 and everything after it.
# All names in the AVX2 copy get a prefix, so the linker cannot mix the two.
set -euo pipefail
T=${1:?linux, windows or macos}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SRC=$ROOT/deps/src; BLD=$ROOT/deps/build-$T; PFX=$ROOT/deps/$T
JOBS=${JOBS:-$(nproc 2>/dev/null || sysctl -n hw.ncpu)}
mkdir -p "$SRC" "$BLD" "$PFX/lib"

if [ ! -d "$SRC/whisper/.git" ]; then
  git -c advice.detachedHead=false clone -q --depth 1 -b v1.9.6 https://github.com/ggml-org/whisper.cpp "$SRC/whisper"
fi
[ "$T" = macos ] && export MACOSX_DEPLOYMENT_TARGET=13.0
P=""; CXX=g++; CM=(); INC=""
if [ "$T" = windows ]; then
  P=x86_64-w64-mingw32-; CXX=${P}g++-posix; INC="-include $ROOT/native/win-compat.h"
  CM=(-DCMAKE_SYSTEM_NAME=Windows -DCMAKE_SYSTEM_PROCESSOR=x86_64 -DCMAKE_C_COMPILER=${P}gcc-posix -DCMAKE_CXX_COMPILER=$CXX -DCMAKE_RC_COMPILER=${P}windres)
fi
CPU=-march
if [ "$T" = macos ]; then CPU=-mcpu; CM=(-DGGML_METAL=OFF -DGGML_BLAS=OFF -DGGML_ACCELERATE=ON); fi
one() { # name processor on|off
  local b=$BLD/whisper-$1
  cmake -S "$SRC/whisper" -B "$b" -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
    -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF -DGGML_SSE42=ON -DGGML_AVX=$3 -DGGML_AVX2=$3 -DGGML_FMA=$3 -DGGML_F16C=$3 -DGGML_BMI2=$3 \
    -DCMAKE_C_FLAGS="$CPU=$2 $INC" -DCMAKE_CXX_FLAGS="$CPU=$2" \
    -DWHISPER_BUILD_EXAMPLES=OFF -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_SERVER=OFF ${CM[@]+"${CM[@]}"} >/dev/null
  cmake --build "$b" -j"$JOBS" >/dev/null
  rm -rf "$b/obj"; mkdir -p "$b/obj"
  $CXX -O2 $CPU=$2 -fPIC -std=c++17 -DZR_SPEECH=zr_speech_$1 -I"$SRC/whisper/include" -I"$SRC/whisper/ggml/include" \
    -c "$ROOT/native/speech.cpp" -o "$b/obj/speech.o"
  # Two folders hold files of the same name, so every object gets a number.
  local n=0 o
  while read -r o; do n=$((n + 1)); cp "$o" "$b/obj/$n-$(basename "$o")"; done \
    < <(find "$b" \( -name '*.o' -o -name '*.obj' \) \( -path '*/ggml.dir/*' -o -path '*/ggml-base.dir/*' -o -path '*/ggml-cpu.dir/*' -o -path '*/whisper.dir/*' \))
  if [ "$1" = avx2 ]; then
    # Constructors sit in groups named C5/D5, which are local names: they need the prefix as well.
    { ${P}nm --defined-only -g "$b"/obj/*.o* | awk 'NF==3 && $3 != "zr_speech_avx2" {print $3}'
      ${P}nm -a "$b"/obj/*.o* | awk '$2 == "n" && $3 ~ /^_Z/ {print $3}'; } | sort -u | awk '{print $1, "zr2_" $1}' > "$b/names"
    for o in "$b"/obj/*.o*; do ${P}objcopy --redefine-syms="$b/names" "$o"; done
  fi
  rm -f "$PFX/lib/libzrspeech_$1.a"; ${P}ar rcs "$PFX/lib/libzrspeech_$1.a" "$b"/obj/*.o*
}
if [ "$T" = macos ]; then
  one base apple-m1 OFF
else
  one base x86-64-v2 OFF
  one avx2 x86-64-v3 ON
  cp "$($CXX -print-file-name=libstdc++.a)" "$PFX/lib/libzrstdcxx.a"
fi
[ "$T" != windows ] || cp /usr/x86_64-w64-mingw32/lib/libwinpthread.a "$PFX/lib/"

M=$ROOT/deps/speech
if [ ! -f "$M/model.bin" ]; then
  # Whisper "base": 99 languages. The weights come from the sherpa-onnx project's release.
  mkdir -p "$M/get"; cd "$M/get"
  curl -fsSL -o base.tar.bz2 https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-whisper-base.tar.bz2
  curl -fsSL -o mel.npz https://raw.githubusercontent.com/openai/whisper/main/whisper/assets/mel_filters.npz
  tar xjf base.tar.bz2 --strip-components 1
  python3 -m venv env && env/bin/pip -q install numpy onnx
  env/bin/python "$ROOT/scripts/speech-model.py" . base mel.npz full.bin
  cmake -S "$SRC/whisper" -B quant -DGGML_METAL=OFF -DGGML_BLAS=OFF -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF >/dev/null
  cmake --build quant -j"$JOBS" --target whisper-quantize >/dev/null
  quant/bin/whisper-quantize full.bin model.bin q5_1 >/dev/null
  mv model.bin "$M/model.bin"; cd "$M"; rm -rf get
fi
echo "speech ready in $PFX"
