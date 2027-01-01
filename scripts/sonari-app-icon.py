"""Makes Sonari's own icon, shell/sonari-bin/assets/mako-sonari.ico, from a large picture of its logo.

    python scripts/sonari-app-icon.py logo.png

`logo.png` is assets/brand/mako-sonari.svg as a browser draws it, 2048 pixels wide and with nothing
behind it: the blurs of its glass are more than the usual converters draw. Needs Pillow.
"""

import io
import struct
import sys
from pathlib import Path

from PIL import Image

# The side of each picture, and of the tile in it: whole pixels on both edges, as in Mako's other icons.
SIZES = {16: 14, 20: 18, 24: 22, 32: 28, 40: 36, 48: 42, 64: 56, 128: 112, 256: 224}
# How much of the drawing the tile takes.
TILE = 436 / 512
ICO = Path(__file__).resolve().parent.parent / "shell" / "sonari-bin" / "assets" / "mako-sonari.ico"


def picture(logo, side, tile):
    """The logo in `side` pixels, its tile in the middle `tile` of them."""
    shown = logo.width * TILE * side / tile
    edge = (logo.width - shown) / 2
    # Premultiplied, or the edge takes a tint from what is not there.
    small = logo.convert("RGBa").resize((side, side), Image.LANCZOS, (edge, edge, edge + shown, edge + shown))
    out = io.BytesIO()
    small.convert("RGBA").save(out, "PNG", optimize=True)
    return out.getvalue()


def main():
    logo = Image.open(sys.argv[1]).convert("RGBA")
    pictures = [(side, picture(logo, side, tile)) for side, tile in SIZES.items()]
    head, at = struct.pack("<HHH", 0, 1, len(pictures)), 6 + 16 * len(pictures)
    for side, png in pictures:
        head += struct.pack("<BBBBHHII", side % 256, side % 256, 0, 0, 1, 32, len(png), at)
        at += len(png)
    ICO.write_bytes(head + b"".join(png for _, png in pictures))


if __name__ == "__main__":
    main()
