#!/usr/bin/env bash
# Installs the app from the disk image on a real Mac and uses it. What needs a permission that a hosted machine
# cannot give is only reported.
set -uo pipefail
cd "$(dirname "$0")/.."
mkdir -p out; bad=0
M=$(mktemp -d)
hdiutil attach -quiet -nobrowse -mountpoint "$M" dist/Zigframe-*-macos-apple-silicon.dmg || exit 1
rm -rf out/Zigframe.app; cp -R "$M/Zigframe.app" out/; hdiutil detach -quiet "$M"
Z=$PWD/out/Zigframe.app/Contents/MacOS/zigframe
# Only what every Mac has may be needed to start.
if otool -L "$Z" | tail -n +2 | grep -vE '^\s+(/usr/lib/|/System/Library/)'; then echo "needs something that is not part of macOS"; bad=1; fi

run() { # must|may name seconds arguments...
  local how=$1 name=$2 most=$3; shift 3; was=$bad
  "$Z" "$@" > "out/$name.txt" 2>&1 & local p=$! t=0
  while kill -0 $p 2>/dev/null && [ $t -lt "$most" ]; do sleep 1; t=$((t + 1)); done
  kill $p 2>/dev/null && echo "stopped after $most s" >> "out/$name.txt"
  wait $p; local r=$?
  echo "== $name (exit $r, $how work)"; cat "out/$name.txt"
  [ $r = 0 ] || [ "$how" = may ] || bad=1
  return $r
}
run must devices 90 devices
say -o out/voice.aiff "This is Zigframe on a Mac. It wrote these words down by itself."
afconvert -f WAVE -d LEI16@48000 out/voice.aiff out/voice.wav
cp assets/icons/512.png out/picture.png
run must new 60 new out/p.zigframe out/picture.png out/voice.wav
for f in h264 hevc; do
  run must "export-$f" 180 export out/p.zigframe "out/$f.mp4" --height 1080 --format $f
  grep -q failed "out/export-$f.txt" && { echo "the media engine failed, see why:"; ZR_TRACE=1 "$Z" export out/p.zigframe out/why.mp4 --height 1080 --format $f 2>&1 | grep -iE 'videotoolbox|error' | head -20; bad=1; }
  run must "export-$f-cpu" 180 export out/p.zigframe "out/$f-cpu.mp4" --height 1080 --format $f --cpu
done
run must still 60 still out/p.zigframe 1 out/still.png
run must listen 180 listen out/voice.wav --lang en
grep -qi "words down" <(awk '{printf "%s ", $3}' out/listen.txt) || { echo "the words are wrong"; bad=1; }
if run may record 60 record --seconds 5 --fps 60 --keys --out out/take; then
  run must take 60 new out/take.zigframe out/take
  run must take-export 120 export out/take.zigframe out/take.mp4
fi
run may record-sound 60 record --seconds 3 --system --out out/take-sound

# The window, opened the way the Finder does it.
open -a "$PWD/out/Zigframe.app" "$PWD/out/p.zigframe"; sleep 12
pgrep -fl Zigframe.app || { echo "the app is not running"; bad=1; }
screencapture -x out/window.png || true
pkill -f Zigframe.app/Contents/MacOS || true

# The app under the commands of a second one: start, pause for 4 s, go on, draw, stop. It gets settings of its own.
# A window that opens below the drawing must not be in the video, and neither must the pens (check-drawing.py).
H=$PWD/out/home; C="$H/Library/Application Support/zigframe"; rm -rf "$H"; mkdir -p "$C"
echo "{\"folder\":\"$H/videos\",\"mic\":false,\"system\":false,\"countdown\":false}" > "$C/settings.json"
run must pause-without-app 10 pause && { echo "it should say that the app is not running"; bad=1; } || bad=$was
HOME=$H "$Z" > out/driven.txt 2>&1 & app=$!; sleep 8
run must toggle 10 toggle; sleep 5
run must pause 10 pause; sleep 4; run must go-on 10 pause; sleep 1
python3 scripts/check-drawing.py pink out/pink.png
run must draw 10 draw; sleep 6
open -a Preview out/pink.png; sleep 6
screencapture -x out/drawing.png
run must stop 10 toggle; sleep 6
kill $app; wait $app 2>/dev/null; cat out/driven.txt; sleep 1
screencapture -x out/drawing-after.png; pkill -x Preview
take=$(ls -d "$H"/videos/*/ | head -1); cat "$take"/*.json | head -c 600; echo
run must drawing-take 60 new out/drawing.zigframe "$take"
# The last frames show the end of it.
at=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["duration"] - 1.5)' "$take/recording.json")
run must drawing-still 60 still out/drawing.zigframe "$at" out/drawing-video.png
python3 scripts/check-drawing.py out/drawing.png out/drawing-video.png out/drawing-after.png || bad=1

ls ~/Library/Logs/DiagnosticReports 2>/dev/null | grep -i zigframe && { cat ~/Library/Logs/DiagnosticReports/zigframe* | head -c 20000; bad=1; }
exit $bad
