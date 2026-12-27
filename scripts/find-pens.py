"""Looks for the row of pens in a picture of the screen, where it must be, and in one from the recording, where it must not.
usage, on a Mac: find-pens.py SCREEN.png VIDEO.png"""
import struct, subprocess, sys, tempfile


def pixels(path):
    with tempfile.NamedTemporaryFile(suffix=".bmp") as f:
        subprocess.run(["sips", "-s", "format", "bmp", path, "--out", f.name], check=True, stdout=subprocess.DEVNULL)
        b = open(f.name, "rb").read()
    start, w, h, bits = *struct.unpack_from("<I", b, 10), *struct.unpack_from("<ii", b, 18), *struct.unpack_from("<H", b, 28)
    n = bits // 8
    row = (w * n + 3) // 4 * 4
    for y in range(abs(h)):
        for x in range(w):
            at = start + y * row + x * n
            yield b[at + 2], b[at + 1], b[at]


def pens(path):
    # The yellow and the green pen, as in src/board.rs. Colours shift a little on the way through a video.
    found = [0, 0]
    for p in pixels(path):
        for i, c in enumerate([(255, 214, 10), (48, 209, 88)]):
            found[i] += all(abs(a - b) < 40 for a, b in zip(p, c))
    print(path, "yellow", found[0], "green", found[1])
    return min(found)


screen, video = pens(sys.argv[1]), pens(sys.argv[2])
if screen < 40:
    sys.exit("the pens are not on the screen")
if video > screen // 10:
    sys.exit("the pens are in the video")
print("the pens stay out of the video")
