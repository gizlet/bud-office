#!/usr/bin/env python3
"""Turns an AI reference sheet into small pixel sprites to clean up by hand.

Usage: python3 -I art/trace.py SHEET.png OUT_DIR [HEIGHT] [COUNT]   (needs Pillow)

With COUNT, the sheet is split into that many figures standing close together.

The sheet holds figures side by side on a flat background. Each figure is
cut out, scaled to HEIGHT pixels (56 by default), its colours reduced to a
small palette, and given a dark outline. Writes figure-N.png at 1x and
preview.png at 8x.
"""

import sys
from pathlib import Path

from PIL import Image

OUTLINE = (58, 38, 48)


def background(img):
    w, h = img.size
    corners = [img.getpixel(p) for p in ((2, 2), (w - 3, 2), (2, h - 3), (w - 3, h - 3))]
    return tuple(sorted(c[i] for c in corners)[1] for i in range(3))


def mask_of(img, bg, tolerance=30):
    px = img.load()
    w, h = img.size
    return [[sum(abs(px[x, y][i] - bg[i]) for i in range(3)) > tolerance for x in range(w)] for y in range(h)]


def spans(mask, min_gap=12):
    w = len(mask[0])
    used = [any(row[x] for row in mask) for x in range(w)]
    found, start, gap = [], None, 0
    for x, on in enumerate(used + [False] * min_gap):
        if on:
            start = x if start is None else start
            gap = 0
        elif start is not None:
            gap += 1
            if gap >= min_gap:
                found.append((start, x - gap))
                start = None
    return [s for s in found if s[1] - s[0] > w // 20]


def split(mask, count):
    """COUNT figures, cut at the emptiest column near each even division."""
    w = len(mask[0])
    used = [sum(row[x] for row in mask) for x in range(w)]
    xs = [x for x in range(w) if used[x]]
    left, right = xs[0], xs[-1]
    step = (right - left) / count
    cuts = [left - 1]
    for k in range(1, count):
        centre = left + step * k
        window = range(int(centre - step * 0.3), int(centre + step * 0.3))
        cuts.append(min(window, key=lambda x: (used[x], abs(x - centre))))
    cuts.append(right + 1)
    found = []
    for a, b in zip(cuts, cuts[1:]):
        cols = [x for x in range(a + 1, b) if used[x]]
        found.append((cols[0], cols[-1]))
    return found


def cut(img, mask, x0, x1):
    rows = [y for y, row in enumerate(mask) if any(row[x0:x1 + 1])]
    alpha = Image.new("L", img.size, 0)
    alpha.putdata([255 if mask[y][x] else 0 for y in range(img.height) for x in range(img.width)])
    figure = img.convert("RGBA")
    figure.putalpha(alpha)
    return figure.crop((x0, rows[0], x1 + 1, rows[-1] + 1))


def pixelate(figure, height, colours):
    """Each output pixel takes the most common colour of the source cell it
    covers, after the figure is reduced to `colours` colours. Averaging
    would blur outlines and eyes; the most common colour keeps them."""
    w0, h0 = figure.size
    width = max(1, round(w0 * height / h0))
    alpha = figure.getchannel("A")
    flat = Image.new("RGB", figure.size, (255, 255, 255))
    flat.paste(figure.convert("RGB"), mask=alpha)
    pal = flat.quantize(colors=colours, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE)
    palette = pal.getpalette()
    src, a = pal.load(), alpha.load()
    lum = [sum(palette[i * 3:i * 3 + 3]) for i in range(colours)]
    out = Image.new("RGBA", (width, height), (0, 0, 0, 0))
    for oy in range(height):
        y0, y1 = int(oy * h0 / height), max(int(oy * h0 / height) + 1, int((oy + 1) * h0 / height))
        for ox in range(width):
            x0, x1 = int(ox * w0 / width), max(int(ox * w0 / width) + 1, int((ox + 1) * w0 / width))
            counts = {}
            opaque = total = 0
            for y in range(y0, y1):
                for x in range(x0, x1):
                    total += 1
                    if a[x, y] > 127:
                        opaque += 1
                        i = src[x, y]
                        counts[i] = counts.get(i, 0) + 1
            if opaque * 2 < total or not counts:
                continue
            # Dark lines are thin: keep them when they cover a third of the cell.
            mode = max(counts, key=counts.get)
            dark = [i for i in counts if lum[i] < 200 and lum[mode] - lum[i] > 120 and counts[i] * 5 >= opaque * 2]
            i = min(dark, key=lambda k: lum[k]) if dark else mode
            out.putpixel((ox, oy), tuple(palette[i * 3:i * 3 + 3]) + (255,))
    # A lone dark pixel inside an even light area is noise from fabric texture.
    snap = out.copy()
    for y in range(1, height - 1):
        for x in range(1, width - 1):
            p = snap.getpixel((x, y))
            around = [snap.getpixel((x + dx, y + dy)) for dx in (-1, 0, 1) for dy in (-1, 0, 1) if dx or dy]
            if p[3] and all(q == around[0] for q in around) and sum(around[0][:3]) > 450 and sum(p[:3]) < sum(around[0][:3]) - 90:
                out.putpixel((x, y), around[0])
    # Close the silhouette with an outline where the art left none.
    src2 = out.copy()
    for y in range(height):
        for x in range(width):
            p = src2.getpixel((x, y))
            if not p[3]:
                continue
            edge = any(not (0 <= x + dx < width and 0 <= y + dy < height) or not src2.getpixel((x + dx, y + dy))[3]
                       for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)))
            if edge and sum(p[:3]) > 300:
                out.putpixel((x, y), OUTLINE + (255,))
    return out


def main():
    sheet = Image.open(sys.argv[1]).convert("RGB")
    out = Path(sys.argv[2])
    height = int(sys.argv[3]) if len(sys.argv) > 3 else 56
    out.mkdir(parents=True, exist_ok=True)
    count = int(sys.argv[4]) if len(sys.argv) > 4 else 0
    mask = mask_of(sheet, background(sheet))
    sprites = []
    for i, (x0, x1) in enumerate(split(mask, count) if count else spans(mask)):
        sprite = pixelate(cut(sheet, mask, x0, x1), height, 40)
        sprite.save(out / f"figure-{i}.png")
        sprites.append(sprite)
    pad = 6
    preview = Image.new("RGBA", (sum(s.width for s in sprites) + pad * (len(sprites) + 1), height + 2 * pad), (246, 240, 230, 255))
    x = pad
    for s in sprites:
        preview.alpha_composite(s, (x, pad))
        x += s.width + pad
    preview.resize((preview.width * 8, preview.height * 8), Image.NEAREST).save(out / "preview.png")
    print(len(sprites), "figures", [s.size for s in sprites])


if __name__ == "__main__":
    main()
