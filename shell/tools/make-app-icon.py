#!/usr/bin/env python3
"""Draw the OpenVCAD app icon and write it as an .icns.

The icon is a Z-up isometric cube — the shape the Shell renders — in the
viewport's teal, on a dark slate squircle. It is generated rather than drawn by
hand so it can be tweaked and regenerated (this file is the source of truth).

    python3 shell/tools/make-app-icon.py

Writes shell/Resources/AppIcon.icns and needs only Pillow and iconutil.
"""

import math
import os
import shutil
import subprocess
import tempfile

from PIL import Image, ImageDraw, ImageFilter

BG_TOP = (0x33, 0x38, 0x49)
BG_BOTTOM = (0x12, 0x14, 0x1B)
TOP_FACE = (0x74, 0xE2, 0xE6)
LEFT_FACE = (0x2F, 0xA8, 0xB6)
RIGHT_FACE = (0x1B, 0x7C, 0x8A)
GRID = (0xBF, 0xF4, 0xF6, 0x66)

INSET = 0.0880
RADIUS = 0.2248

CUBE_HALF_HEIGHT = 0.305
SS = 4

COS30 = math.cos(math.radians(30))
SIN30 = math.sin(math.radians(30))


def vertical_gradient(size, top, bottom):
    """A top-to-bottom RGB gradient as a `size` × `size` image."""
    strip = Image.new("RGB", (1, size))
    px = strip.load()
    for y in range(size):
        t = y / (size - 1)
        px[0, y] = tuple(round(top[i] * (1 - t) + bottom[i] * t) for i in range(3))
    return strip.resize((size, size), Image.NEAREST)


def project(x, y, z, scale, cx, cy):
    """Z-up isometric projection of a cube corner to screen coordinates.

    `z` points up out of the page, as in the Shell's world; the camera looks
    down the (1, 1, 1) corner so the top, left and right faces are visible.
    """
    sx = cx + (x - y) * COS30 * scale
    sy = cy + ((x + y) * SIN30 - z) * scale
    return (sx, sy)


def shrink_toward_centroid(poly, factor):
    """Pull a polygon in toward its own centroid, leaving a hairline seam."""
    cx = sum(p[0] for p in poly) / len(poly)
    cy = sum(p[1] for p in poly) / len(poly)
    return [(cx + (x - cx) * factor, cy + (y - cy) * factor) for x, y in poly]


def draw_master(size):
    m = INSET * size
    side = size - 2 * m
    radius = RADIUS * side
    box = (m, m, m + side, m + side)

    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).rounded_rectangle(box, radius=radius, fill=255)

    img.paste(vertical_gradient(size, BG_TOP, BG_BOTTOM), (0, 0), mask)

    cx, cy = size / 2, size / 2
    scale = side * CUBE_HALF_HEIGHT

    def P(x, y, z):
        return project(x, y, z, scale, cx, cy)

    top = [P(0, 0, 1), P(1, 0, 1), P(1, 1, 1), P(0, 1, 1)]
    left = [P(0, 1, 0), P(1, 1, 0), P(1, 1, 1), P(0, 1, 1)]
    right = [P(1, 0, 0), P(1, 1, 0), P(1, 1, 1), P(1, 0, 1)]
    silhouette = [P(0, 0, 1), P(1, 0, 1), P(1, 0, 0), P(1, 1, 0),
                  P(0, 1, 0), P(0, 1, 1)]

    shadow = Image.new("L", (size, size), 0)
    ImageDraw.Draw(shadow).polygon(
        [(x + side * 0.012, y + side * 0.028) for x, y in silhouette], fill=150)
    shadow = shadow.filter(ImageFilter.GaussianBlur(side * 0.03))
    shadow = Image.composite(shadow, Image.new("L", (size, size), 0), mask)
    img.paste((0, 0, 0, 255), (0, 0), shadow)

    glow = Image.new("L", (size, size), 0)
    ImageDraw.Draw(glow).polygon(silhouette, fill=90)
    glow = glow.filter(ImageFilter.GaussianBlur(side * 0.11))
    glow = Image.composite(glow, Image.new("L", (size, size), 0), mask)
    img.paste((0x2F, 0xA8, 0xB6, 255), (0, 0), glow)

    d = ImageDraw.Draw(img)
    seams = 0.9915
    d.polygon(shrink_toward_centroid(left, seams), fill=LEFT_FACE + (255,))
    d.polygon(shrink_toward_centroid(right, seams), fill=RIGHT_FACE + (255,))
    d.polygon(shrink_toward_centroid(top, seams), fill=TOP_FACE + (255,))

    for i in (1, 2):
        f = i / 3
        d.line([P(f, 0, 1), P(f, 1, 1)], fill=GRID, width=max(1, int(side * 0.005)))
        d.line([P(0, f, 1), P(1, f, 1)], fill=GRID, width=max(1, int(side * 0.005)))

    return img


ICONSET = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
]


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    resources = os.path.join(os.path.dirname(here), "Resources")
    os.makedirs(resources, exist_ok=True)

    master = draw_master(1024 * SS).resize((1024, 1024), Image.LANCZOS)

    with tempfile.TemporaryDirectory() as tmp:
        iconset = os.path.join(tmp, "AppIcon.iconset")
        os.makedirs(iconset)
        for name, size in ICONSET:
            master.resize((size, size), Image.LANCZOS).save(
                os.path.join(iconset, name))
        icns = os.path.join(resources, "AppIcon.icns")
        subprocess.run(
            ["iconutil", "-c", "icns", iconset, "-o", icns], check=True)
        print("wrote", icns)


if __name__ == "__main__":
    main()
