# Zipreel

A fast screen recorder and video editor for people who make YouTube videos.
Runs on Windows and Linux laptops. One download, nothing else to install.

## Install

**Windows 10 and 11:** run `Zipreel-…-windows-setup.exe`. It needs no administrator rights.
`…-windows-portable.exe` is the same app without an installer.
The files are not code-signed, so SmartScreen shows a warning the first time: choose *More info*, then *Run anyway*.

**Ubuntu 22.04+, Debian 12+:** `sudo apt install ./zipreel_…_amd64.deb`

**Other Linux (glibc 2.35 or newer):** `chmod +x Zipreel-…-linux-x86_64`, then run it.
`./Zipreel-…-linux-x86_64 install` adds it to your app menu.

## Record

- Whole screen, one window, or an area you drag
- Microphone and computer sound, kept as separate tracks
- Camera, kept as a separate video so you can move or hide it later
- The mouse is recorded separately, so its size and effects can be changed later
- 30 or 60 fps, pause and resume, countdown
- `Ctrl+Alt+R` starts and stops, `Ctrl+Alt+P` pauses

On Wayland, clicks are private to each app, so *Zoom on clicks* needs X11 or Windows; following the mouse works
on GNOME and KDE. The desktop shows its own dialog to pick the screen. Wayland does not let apps claim global
shortcuts, so bind `zipreel toggle` and `zipreel pause` to keys in your desktop settings.

If the app or the computer goes down while recording, the take is under *Recent* the next time you open Zipreel.

## Edit

- Split, trim, reorder, change speed (voices keep their pitch), fade
- **Remove pauses:** finds the silent parts and cuts them all at once
- **Follow the mouse:** zoom in on every click, or glide after the mouse all the time
- Pointer size and smoothing, click rings and ripples, glow, spotlight, hide when it rests
- Titles, name tags and captions; zoom in on a spot; blur something private
- Camera as a circle, rounded or square, side by side, or full screen: any size and place, five
  formats, outline, shadow, mirror, zoom
- Backgrounds: ready-made, your own colours, a picture, or the blurred screen, with border, corners and shadow
- Music that gets quieter while you talk
- Background noise removal
- Chapters, copied in the form YouTube reads

| Key | Does |
|---|---|
| Space or K | Play, pause |
| J, L | Back, forward |
| ← → | One frame |
| S | Split at the playhead |
| Q, W | Trim before, after the playhead |
| M | Chapter here |
| Delete | Remove and close the gap |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo |
| Ctrl+E | Export |

## Export

MP4 (H.264 and AAC) from 480p to 4K, in 16:9, 9:16 for Shorts, or 1:1. Choose a quality from 0 to 100 and see
the file size it will give, or set the largest file you want. Sound is matched to YouTube's
loudness of -14 LUFS. NVIDIA, AMD and Intel video encoders are used when they work, otherwise the CPU.

## Build it yourself

```sh
# Linux binary, in a container with an old glibc so it runs on many systems
docker build -t zipreel-linux - < scripts/linux.Dockerfile
#   inside it: scripts/build-deps.sh linux && scripts/build.sh linux

# Windows binary, from Linux with mingw-w64, nasm and meson installed
scripts/build-deps.sh windows && scripts/build.sh windows

scripts/package.sh   # writes dist/
```

The code: `native/` wraps FFmpeg in a few C functions, `src/capture/` reads the screen, `src/record.rs`
writes takes, `src/render.rs` draws a frame for both the preview and the export, `src/ui/` is the window.

## Licence

GPL-3.0-or-later. See [THIRD-PARTY.md](THIRD-PARTY.md) for what is built in.
