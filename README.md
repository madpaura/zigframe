# <picture><source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg"><img src="assets/logo.svg" alt="Zigframe" height="72"></picture>

**Record your screen, edit it and export it for YouTube, all in one app.**
Runs on Windows, Linux and Macs with an Apple chip. One download, nothing else to install.

[**Download**](https://github.com/madpaura/zigframe/releases/latest) · [What it does](#what-it-does) · [Install](#install) · [All features](#record) · [Keys](#keys)

![The Zigframe editor: a screen recording with a camera circle and captions on a moving violet background, and below it a timeline with rows for text, zoom, blur, transitions, clips and sound](docs/editor.webp)

<!-- Video 1: put the cursor on the empty line below and drop zigframe-tour.mp4 -->



https://github.com/user-attachments/assets/d279431f-cb81-4be1-b82b-3754d5ff9af0




<!-- Video 2: put the cursor on the empty line below and drop zigframe-how-to.mp4 -->



https://github.com/user-attachments/assets/798406d1-58a7-4a5d-ba12-0691ce5ebb37




## What it does

### Record, and stay out of the way

The window shrinks to a small bar: pause, stop, draw, mark a chapter, start again. Screen, camera, microphone and
computer sound are kept apart, so you can change each of them later.

![The recording bar over a dashboard, with pause, stop, draw and chapter](docs/bar.webp)

### Zoom where the action is

Zigframe remembers your mouse. It can zoom in on every click, or glide after the pointer all the time.

![The picture zooms in and follows the mouse across a chart](docs/zoom.webp)

### Cut by selecting, or by deleting words

Drag over a part of the timeline to cut it, slow it down, blur it or add text.

![A mistake is selected on the timeline and cut out, then another part is selected and the tools for it are shown](docs/select.webp)

Captions are made on your own computer, without sending your voice anywhere. Delete a word and that moment is gone from the video too.

![Captions are switched on, and an "um" deleted from the text is cut from the video](docs/captions.webp)

Long silences go in one step.

![Six silent parts are marked in red on the timeline and removed](docs/pauses.webp)

### Transitions you can see

Text, zoom, blur, transitions, clips and sound each have their own row. Click the plus between two clips, choose one of
34 effects from moving pictures, and drag its ends to make it longer or shorter.

![A click on the plus between two clips adds a transition, and the Transition panel changes it to Slide, Cube and Film burn](docs/transition-panel.webp)

![Twenty transitions running side by side](docs/transitions.webp)

### Polish in one click

Your theme, zooms on your clicks, no long pauses and an even voice, in one step. One undo takes it back.

![Polish sets the look, the zooms and the cuts of the whole video, then two themes are tried](docs/polish.webp)

### Backgrounds and themes

39 drawn backgrounds in any colours you like. The soft ones can move slowly. Or use a gradient, one colour or your own picture.

![A recording on twelve different backgrounds, one after the other](docs/backgrounds.webp)

<details>
<summary>See all 39</summary>

![All 39 backgrounds with their names](docs/all-backgrounds.webp)

</details>

A theme sets the background, frame, camera, pointer, captions and sound with one click. There are twenty, and you can save and share your own.

![The Themes panel beside a recording with the Silk background](docs/themes.webp)

## Install

Get the files from the [latest release](https://github.com/madpaura/zigframe/releases/latest).

**Windows 10 and 11:** unzip `Zigframe-…-windows-setup.zip` and run what is inside. It needs no administrator rights.
`…-windows-portable.zip` holds the same app without an installer.
The files are not code-signed, so SmartScreen shows a warning the first time: choose *More info*, then *Run anyway*.

**Ubuntu 22.04+, Debian 12+:** `sudo apt install ./zigframe_…_amd64.deb`

**Other Linux (glibc 2.35 or newer):** `chmod +x Zigframe-…-linux-x86_64`, then run it.
`./Zigframe-…-linux-x86_64 install` adds it to your app menu.

Zigframe was called Zipreel up to version 0.6. Your old projects, themes and settings open as before.

**Mac with an Apple chip (M1 or newer), macOS 13+:** unzip `Zigframe-mac.zip`, open the `.dmg` inside and drag Zigframe to Applications.
It is not signed with an Apple developer account, so macOS refuses it the first time: click *Done*, then open *System Settings,
Privacy & Security*, scroll down and choose *Open Anyway*. The first recording asks for the screen, and for the microphone and camera if you
use them. After allowing the screen, close Zigframe and open it again.

## Record

When a recording starts, Zigframe shrinks to a small bar at the top of the screen: microphone, pause, stop, draw, chapter,
notes, start again and delete. Drag it anywhere, or fold it up. It is left out of the video on Windows and on Linux desktops
with X11 and window effects. Elsewhere it steps aside while it would be in the picture, unless you choose *Always show the control bar*.
Stopping opens the recording in the editor.

- Whole screen, one window, or an area you drag
- Microphone and computer sound, kept as separate tracks
- One or more cameras, kept as separate videos so you can move, hide or switch them later
- The mouse is recorded separately, so its size and effects can be changed later
- The shortcuts you press can be shown in the video. What you type is never written down
- Draw on the screen while recording: pen, arrow, box, five colours
- Notes window with scrolling text. On Windows it does not show up in the recording
- 30 or 60 fps, pause and resume, countdown, start at a set time, stop after a set time
- `Ctrl+Alt+R` starts and stops, `Ctrl+Alt+P` pauses, `Ctrl+Alt+A` draws

On Wayland, clicks are private to each app, so *Zoom on clicks* needs X11 or Windows; following the mouse works
on GNOME and KDE. The desktop shows its own dialog to pick the screen. Wayland does not let apps claim global
shortcuts, so bind `zigframe toggle`, `zigframe pause` and `zigframe draw` to keys in your desktop settings.

If the app or the computer goes down while recording, the take is under *Your videos* the next time you open Zigframe.

## Edit

- **Select a part of the timeline** by dragging over a clip. The tools above it then work on that part: cut it out, keep only it,
  slow it down or speed it up, zoom, blur, add text, highlight, mute, export. Right-click has the same list
- **Polish** puts on your theme, zooms in on your clicks, cuts the pauses and evens out your voice in one step. One undo takes it back
- **A row for each kind of thing:** text, zoom, blur, transitions, clips and sound, each with its own colour and a plus to add one more.
  Drag the ends of a block to change how long it lasts
- `Ctrl+K` finds any action by name, and `F1` lists all keys
- Split, trim, reorder, copy and paste, freeze a frame, crop, adjust colours
- Speed from slow motion to fast forward, also changing along the way (voices keep their pitch)
- 34 transitions in their own row: soft, moving, zooming, shapes, in space and special ones such as glitch, page turn and
  light leak, with length, direction and an optional whoosh
- **Captions:** speech is turned into text on your own computer, word by word, in about a hundred languages, with an
  English translation if you want one. Cut the video by deleting words. Save the subtitles as SRT
- **Remove pauses:** finds the silent parts and cuts them all at once
- **Follow the mouse:** zoom in on every click, or glide after the mouse all the time
- Pointer size and smoothing, click rings and ripples, glow, spotlight, hide when it rests
- Titles, name tags, shapes, arrows; zoom in on a spot; blur something private and have the blur follow it
- Camera as a circle, rounded or square, side by side, or full screen: any size and place, five
  formats, outline, shadow, mirror, zoom
- **Remove what is behind you**, or blur it, without a green screen. Green screens work too
- Backgrounds: 39 drawn scenes in any colours, some of which can move, or a glow, a gradient, one colour, your own
  pictures or the blurred screen, with space, corners and shadow to your taste; a window, browser, laptop or phone frame around the screen
- Record your voice over the finished video
- Sound: background noise and echo removal, bass, middle and treble, even loudness, click and transition sounds,
  music that gets quieter while you talk
- **Themes:** twenty ready-made ones, and any look you make can be saved as your own. A theme holds the background, frame, camera,
  pointer, captions, text colours and sound, and optionally your intro texts and pictures. Rename, copy, delete, or
  save one as a file to share, and choose the one every new recording starts with
- Chapters, copied in the form YouTube reads

### Keys

| Key | Does |
|---|---|
| Space or K | Play, pause |
| J, L | Five seconds back, forward |
| ← →, with Shift | One frame, one second |
| S | Split at the playhead |
| X | Add a transition at the nearest cut |
| Q, W | Trim before, after the playhead |
| I, O | Start and end of the selected part |
| T, Z, B | Add text, zoom, blur |
| M | Chapter here |
| Ctrl+C, Ctrl+V, Ctrl+D | Copy, paste, duplicate |
| Delete | Remove and close the gap |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo |
| Ctrl+S, Ctrl+E | Save, export |
| Ctrl+K, F1 | Find an action, show all keys |

### Saving

Zigframe asks before it closes a project you have not saved. Your edits are also written down as you go, so nothing is lost if the
computer stops: the project is marked *Not saved* under *Your videos* and opens where you left it.

### Colours of the app

*Settings* has eight colour sets, dark and light, and you can mix your own.

## Export

MP4 with H.264, HEVC or AV1 video and AAC sound, from 480p to 4K, in 16:9, 9:16 for Shorts, or 1:1. Choose a quality from 0 to 100 and see
the file size it will give, or set the largest file you want. Sound is matched to YouTube's
loudness of -14 LUFS. NVIDIA, AMD and Intel video encoders are used when they work, otherwise the CPU.
Several exports can wait in line, and you can keep editing meanwhile. Export the whole video or a part of it.

## Graphics card

The first time it starts, Zigframe tries your graphics card in a separate process: it draws the same test pictures on the
card and on the processor, and compares the looks and the speed. A card that passes draws all effects, in the preview and in
the export, and its video encoder is used when that passes its own test. If there is no card, the driver is broken, or the
processor is faster, the processor does the work, and it takes over if the card fails later. The result is the same
either way.

At the start of an export both sides draw some frames in turn, and the faster one does the rest.

Intel and AMD cards on Linux need a video driver to encode: `sudo apt install va-driver-all`. The state is shown in *Settings*, where you can also switch it off. `zigframe devices` prints it, `export --cpu` does
one export without the card, and the environment variable `ZIGFRAME_GPU=off` keeps Zigframe away from it. Vulkan is used on Linux, Metal on a Mac, Vulkan or
Direct3D 12 on Windows. The app's own window needs no graphics driver on Windows, so it also opens in a virtual machine. Finding a speaker's outline, for removing what is behind you, always runs on the processor.

## Build it yourself

```sh
# Linux binary, in a container with an old glibc so it runs on many systems
docker build -t zigframe-linux - < scripts/linux.Dockerfile
#   inside it: scripts/build-deps.sh linux && scripts/build.sh linux

# Windows binary, from Linux with mingw-w64, nasm and meson installed
scripts/build-deps.sh windows && scripts/build.sh windows

# macOS, on a Mac with an Apple chip: Xcode's command line tools, Rust, pkg-config, meson, ninja and a cmake below 4
scripts/build-deps.sh macos && scripts/build.sh macos && scripts/package-mac.sh

scripts/package.sh   # writes dist/
```

The code: `native/` wraps FFmpeg in a few C functions, `src/capture/` reads the screen, `src/record.rs`
writes takes, `src/render.rs` draws a frame for both the preview and the export
(`src/canvas.rs` hands each step to the processor or to `src/gpu.rs`), `src/ui/` is the window.

## Feedback

Zigframe is new. It has been tested on a Linux laptop with X11, on a MacBook Air M1 and on Windows 11 in a virtual machine, not yet on
a real Windows laptop. Reports from Windows and from Linux with Wayland help the most.

- [Tell me what you think](https://github.com/madpaura/zigframe/issues/new?template=feedback.yml), also if you stopped using it
- [Something is broken](https://github.com/madpaura/zigframe/issues/new?template=bug.yml)

## How it is made

I decide what Zigframe does and try it out. Most of the code is written by Claude, an AI model, and the commits say so.

## Licence

GPL-3.0-or-later. See [THIRD-PARTY.md](THIRD-PARTY.md) for what is built in.
