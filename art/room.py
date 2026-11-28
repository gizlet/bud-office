#!/usr/bin/env python3
"""Reduces an AI room painting to a 640x480 pixel-art backdrop.

The painting is cropped to 4:3, shrunk to 640x480 so one pixel is one
screen pixel, like the characters and props, and reduced to COLOURS colours
without dithering.

Usage: python3 -I art/room.py SOURCE.png OUT.png [COLOURS]   (needs Pillow)
"""

import sys

from PIL import Image


def main():
    src = Image.open(sys.argv[1]).convert("RGB")
    colours = int(sys.argv[3]) if len(sys.argv) > 3 else 64
    w, h = src.size
    if w * 3 > h * 4:
        cw = h * 4 // 3
        src = src.crop(((w - cw) // 2, 0, (w - cw) // 2 + cw, h))
    else:
        ch = w * 3 // 4
        src = src.crop((0, (h - ch) // 2, w, (h - ch) // 2 + ch))
    small = src.resize((640, 480), Image.LANCZOS)
    flat = small.quantize(colors=colours, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE).convert("RGB")
    flat.save(sys.argv[2])
    print(sys.argv[2], flat.size)


if __name__ == "__main__":
    main()
