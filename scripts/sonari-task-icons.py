"""Draws the icons of Sonari's menu in Windows' taskbar, into shell/sonari-bin/assets.

    python scripts/sonari-task-icons.py

`private.ico` is the face of a private window's page (`sonari/private_face.rs`, whose numbers these
are), and at the small sizes only its hat and its glasses, bolder: that is what a menu shows.
`new-tab.ico` is a plus on the same disc. Needs Pillow and numpy.
"""

import io
import struct
from pathlib import Path

import numpy as np
from PIL import Image

SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 256]
# Up to here an icon is too small for the whole face.
SMALL = 32
TAPS = 8
ASSETS = Path(__file__).resolve().parent.parent / "shell" / "sonari-bin" / "assets"

DISC, BOX = 100.0, 102.0
DISC_TONES, EDGE, GLYPH_TONES = (0x7C7C84, 0x48484D), 0x9E9EA4, (0xFFFFFF, 0xE4E4EA)

CROWN = ((-41, -33), [
    [(-40, -42), (-37, -55), (-33, -66)], [(-30, -75), (-22, -79), (-13, -76)],
    [(-5, -73), (4, -73), (12, -77)], [(22, -82), (31, -77), (34, -67)],
    [(38, -55), (40, -42), (41, -33)], [(41.6, -28), (39, -25.6), (34, -25)],
    [(12, -22), (-12, -22), (-34, -25)], [(-39, -25.6), (-41.6, -28), (-41, -33)],
])
RIBBON = ((-41, -41), [[(-14, -36.5), (14, -36.5), (41, -41)]])
BRIM = ((-70, -19), [[(-46, -7), (46, -7), (70, -19)]])
BRIDGE = ((-9, 17), [[(-5, 12.5), (5, 12.5), (9, 17)]])
SMILE = ((-21, 60), [[(-6, 70), (17, 69), (29, 53)]])


def points(line, steps=24):
    at, curves = line
    out = [at]
    for a, b, c in curves:
        for n in range(1, steps + 1):
            t = n / steps
            u = 1 - t
            out.append(tuple(u**3 * at[i] + 3 * u * u * t * a[i] + 3 * u * t * t * b[i] + t**3 * c[i] for i in (0, 1)))
        at = c
    return np.array(out, float)


def away(x, y, line):
    """How far each point is from the line."""
    p = points(line)
    best = np.full(x.shape, 1e9)
    for (ax, ay), (bx, by) in zip(p, p[1:]):
        dx, dy = bx - ax, by - ay
        t = np.clip(((x - ax) * dx + (y - ay) * dy) / max(dx * dx + dy * dy, 1e-9), 0, 1)
        best = np.minimum(best, np.hypot(x - ax - t * dx, y - ay - t * dy))
    return best


def inside(x, y, line):
    p = points(line)
    odd = np.zeros(x.shape, bool)
    for (ax, ay), (bx, by) in zip(p, np.roll(p, -1, axis=0)):
        crosses = (ay > y) != (by > y)
        with np.errstate(divide="ignore", invalid="ignore"):
            odd ^= crosses & (x < (bx - ax) * (y - ay) / (by - ay) + ax)
    return odd


def face(x, y):
    lens = [np.hypot(x - side * 27.5, y - 22) for side in (-1, 1)]
    hat = (inside(x, y, CROWN) & (away(x, y, RIBBON) > 1.7)) | (away(x, y, BRIM) < 5.4)
    rims = (abs(lens[0] - 19) < 3.7) | (abs(lens[1] - 19) < 3.7) | (np.minimum(*lens) < 6)
    return hat | rims | (away(x, y, BRIDGE) < 3.4) | (away(x, y, SMILE) < 3.7)


def hat_and_glasses(x, y):
    # A little larger, and lower: there is no smile under it.
    x, y = x / 1.06, (y - 14) / 1.06
    lens = np.minimum(np.hypot(x + 28, y - 26), np.hypot(x - 28, y - 26))
    hat = inside(x, y, CROWN) | (away(x, y, BRIM) < 7.5)
    return hat | (lens < 21) | ((abs(x) < 12) & (abs(y - 21) < 5))


def plus(x, y, side):
    x, y = abs(x), abs(y)
    # Never thinner than two pixels.
    long, wide = 46, max(8.5, 2 * BOX / side)
    arm = lambda a, b: np.hypot(np.maximum(a - (long - wide), 0), b) < wide
    return arm(x, y) | arm(y, x)


def tone(tones, t):
    t = np.clip(t, 0, 1)[..., None]
    a, b = (np.array([c >> 16 & 255, c >> 8 & 255, c & 255], float) for c in tones)
    return a + (b - a) * t


def drawn(side, glyph):
    n = side * TAPS
    at = ((np.arange(n) + 0.5) / n * 2 - 1) * BOX
    x, y = np.meshgrid(at, at)
    far = np.hypot(x, y)
    disc = far < DISC
    color = tone(DISC_TONES, (y + DISC) / (2 * DISC))
    edge = np.clip(1 - abs(far - DISC + 0.8) / 1.1, 0, 1) * np.clip(-y / DISC, 0, 1)
    color += (tone((EDGE, EDGE), y) - color) * edge[..., None]
    ink = glyph(x, y)
    color[ink] = tone(GLYPH_TONES, (y + 70) / 140)[ink]
    alpha = disc.astype(float)
    mean = lambda a: a.reshape(side, TAPS, side, TAPS, -1).mean((1, 3))
    a = mean(alpha)
    rgb = mean(color * alpha[..., None]) / np.maximum(a, 1e-6)
    return Image.fromarray(np.concatenate([rgb, a * 255], -1).round().clip(0, 255).astype("uint8"), "RGBA")


def write(name, glyph_of):
    pictures = []
    for side in SIZES:
        file = io.BytesIO()
        drawn(side, glyph_of(side)).save(file, "PNG", optimize=True)
        pictures.append((side, file.getvalue()))
    head, at = struct.pack("<HHH", 0, 1, len(pictures)), 6 + 16 * len(pictures)
    for side, png in pictures:
        head += struct.pack("<BBBBHHII", side % 256, side % 256, 0, 0, 1, 32, len(png), at)
        at += len(png)
    (ASSETS / name).write_bytes(head + b"".join(png for _, png in pictures))
    print(name, at, "bytes")


if __name__ == "__main__":
    write("private.ico", lambda side: hat_and_glasses if side <= SMALL else face)
    write("new-tab.ico", lambda side: lambda x, y: plus(x, y, side))
