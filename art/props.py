#!/usr/bin/env python3
"""Traces a sheet of props at one shared scale, set so the first prop is
WIDTH pixels wide. Writes NAME.png for each prop and preview.png (4x).

Usage: python3 -I art/props.py SHEET.png OUT_DIR WIDTH NAME...
"""

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import trace  # noqa: E402
from PIL import Image  # noqa: E402


def main():
    sheet = Image.open(sys.argv[1]).convert("RGB")
    out = Path(sys.argv[2])
    width = int(sys.argv[3])
    names = sys.argv[4:]
    out.mkdir(parents=True, exist_ok=True)
    mask = trace.mask_of(sheet, trace.background(sheet))
    found = trace.spans(mask, min_gap=20)
    figures = [trace.cut(sheet, mask, x0, x1) for x0, x1 in found]
    scale = width / figures[0].width
    sprites = []
    for i, fig in enumerate(figures):
        height = max(4, round(fig.height * scale))
        sprite = trace.pixelate(fig, height, 48)
        name = names[i] if i < len(names) else f"prop-{i}"
        sprite.save(out / f"{name}.png")
        sprites.append(sprite)
        print(name, sprite.size)
    pad = 6
    w = sum(s.width for s in sprites) + pad * (len(sprites) + 1)
    h = max(s.height for s in sprites) + 2 * pad
    preview = Image.new("RGBA", (w, h), (246, 240, 230, 255))
    x = pad
    for s in sprites:
        preview.alpha_composite(s, (x, h - pad - s.height))
        x += s.width + pad
    preview.resize((w * 4, h * 4), Image.NEAREST).save(out / "preview.png")


if __name__ == "__main__":
    main()
