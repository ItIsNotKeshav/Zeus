#!/usr/bin/env python3
"""Draw the README's desktop wallpaper: a lightning bolt made of light streaks.

Original artwork made here with NumPy and Pillow, so there is no third-party
image or licence to track. Usage: wallpaper.py out.png [WIDTHxHEIGHT]
"""
import sys
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

W, H = (int(v) for v in (sys.argv[2] if len(sys.argv) > 2 else "2560x1600").split("x"))
rng = np.random.default_rng(7)

# A bolt across the screen, in fractions of the width and height.
BOLT = [(0.86, -0.05), (0.62, 0.50), (0.76, 0.50), (0.64, 1.05), (0.98, 0.38), (0.82, 0.38), (0.96, -0.05)]

# One brightness per column: layered noise, so the streaks read as fine threads.
x = np.arange(W)
cols = np.zeros(W)
for period, weight in ((3, 0.35), (9, 0.3), (37, 0.25), (160, 0.4)):
    n = rng.random(W // period + 2)
    cols += weight * np.interp(x / period, np.arange(len(n)), n)
cols = (cols - cols.min()) / (cols.max() - cols.min())
cols = cols ** 1.6

# Streaks fade towards the middle of each bolt arm and glow at the edges.
y = np.linspace(0, 1, H)[:, None]
field = cols[None, :] * (0.55 + 0.45 * np.cos(y * np.pi * 2.2 + cols[None, :] * 2) ** 2)

mask = Image.new("L", (W, H), 0)
ImageDraw.Draw(mask).polygon([(px * W, py * H) for px, py in BOLT], fill=255)
mask = np.asarray(mask.filter(ImageFilter.GaussianBlur(W * 0.002)), dtype=float) / 255
glow = np.asarray(Image.fromarray((mask * 255).astype("uint8")).filter(ImageFilter.GaussianBlur(W * 0.06)), dtype=float) / 255

ice = np.array([220, 233, 255]) / 255
blue = np.array([47, 123, 255]) / 255
img = np.zeros((H, W, 3))
img += (field * mask)[..., None] * ice * 1.15
img += (glow * 0.45)[..., None] * blue
# a few warm threads, as on the landing page's accents
for c in rng.choice(W, 9, replace=False):
    img[:, c:c + 2] += (mask[:, c:c + 2] * 0.5)[..., None] * np.array([1.0, 0.6, 0.25])
# deep night behind it
sky = np.linspace(0, 1, H)[:, None, None]
img += (1 - mask[..., None]) * (np.array([14, 37, 71]) / 255 * (1 - sky) * 0.55 + np.array([8, 9, 12]) / 255)

Image.fromarray((np.clip(img, 0, 1) * 255).astype("uint8")).save(sys.argv[1], optimize=True)
