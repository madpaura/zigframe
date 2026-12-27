"""Checks a recording made while the drawing board was open, on a Mac.
The board shows a frozen picture of the screen with a row of pens. While it is open a pink window opens below it.

usage: check-drawing.py pink OUT.png              makes the picture for the pink window
       check-drawing.py SCREEN.png VIDEO.png AFTER.png
SCREEN is the screen at that time, VIDEO the same moment in the recording, AFTER the screen without the board."""
import struct
import subprocess
import sys
import tempfile
import zlib

YELLOW, GREEN, BLUE = (255, 214, 10), (48, 209, 88), (64, 156, 255)  # as in src/board.rs
PINK = (255, 0, 200)


def png(path, w, h, color):
    part = lambda name, d: struct.pack(">I", len(d)) + name + d + struct.pack(">I", zlib.crc32(name + d))
    rows = (b"\0" + bytes(color) * w) * h
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + part(b"IDAT", zlib.compress(rows)) + part(b"IEND", b""))


def places(path, colors):
    """For each colour, the set of (x, y) that have it."""
    with tempfile.NamedTemporaryFile(suffix=".bmp") as f:
        subprocess.run(["sips", "-s", "format", "bmp", path, "--out", f.name], check=True, stdout=subprocess.DEVNULL)
        b = open(f.name, "rb").read()
    start = struct.unpack_from("<I", b, 10)[0]
    w, h = struct.unpack_from("<ii", b, 18)
    n = struct.unpack_from("<H", b, 28)[0] // 8
    row, found = (w * n + 3) // 4 * 4, [set() for _ in colors]
    for y in range(abs(h)):
        for x in range(w):
            at = start + y * row + x * n
            p = b[at + 2], b[at + 1], b[at]
            for c, s in zip(colors, found):
                # Colours shift a little on the way through a video.
                if all(abs(i - j) < 40 for i, j in zip(p, c)):
                    s.add((x, y))
    return found


def look(path):
    """Points of the yellow pen, and of the pink window."""
    yellow, green, blue, pink = places(path, [YELLOW, GREEN, BLUE, PINK])
    # Window buttons are yellow and green too. The pens have a blue one next, equally far away.
    pens = sum(any((x + d, y) in green and (x + 2 * d, y) in blue for d in range(15, 90)) for x, y in yellow)
    print(f"{path}: pens {pens}, pink {len(pink)}")
    return pens, len(pink)


if sys.argv[1] == "pink":
    png(sys.argv[2], 700, 450, PINK)
    sys.exit()
(pens, under), (video_pens, video_under), (_, after) = map(look, sys.argv[1:4])
bad = []
if pens < 40:
    bad.append("the pens are not on the screen")
if video_pens:
    bad.append("the pens are in the video")
if after < 10000 or under:
    bad.append("the pink window did not open below the board, so this says nothing about the drawing")
elif video_under:
    bad.append("the drawing is not in the video")
sys.exit("\n".join(bad) or print("the video has the drawing, without the pens"))
