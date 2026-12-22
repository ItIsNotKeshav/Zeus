#!/usr/bin/env python3
"""Put Zeus onto MacBook photographs for the README.

    stills.py STILLS_DIR SHOTS_DIR OUT_DIR

STILLS_DIR holds three photographs supplied by the user (not in this
repository): dock.png (menu bar, a Safari window and the Dock, 2152x1304),
pro.png (dark MacBook Pro with a streaked wallpaper, 1670x1260) and
color.png (MacBook with a colourful wallpaper, 2152x1304). SHOTS_DIR holds
raw demo screenshots. Writes still-dock.png (Zeus over the Safari window,
"Zeus" in the menu bar, Zeus in the Dock in Safari's place), still-color.png,
and pro-frame.png with pro-window.json for demo-video.py.
"""
import json
import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter, ImageFont

stills, shots, out = (Path(p) for p in sys.argv[1:4])
root = Path(__file__).resolve().parents[2]
FONT = str(root / "assets/fonts/Geist.ttf")
ICON = root / "packaging/macos/zeus-1024.png"
# Work at twice the photographs' size, so the app keeps its 2x detail.
K = 2


def photo(name):
    im = Image.open(stills / name).convert("RGBA")
    return im.resize((im.width * K, im.height * K), Image.LANCZOS)


def window(shot, width):
    """A macOS window: title bar with traffic lights over the screenshot.
    Returns (window RGBA, shadow RGBA, offset of the shadow, bar height)."""
    bar = round(width * 0.03)
    h = round(width / shot.width * shot.height)
    s = 2
    win = Image.new("RGBA", (width * s, (h + bar) * s), (0, 0, 0, 0))
    d = ImageDraw.Draw(win)
    r = round(width * 0.011) * s
    d.rounded_rectangle((0, 0, width * s - 1, (h + bar) * s - 1), r, fill=(28, 29, 33, 255))
    win.paste(shot.convert("RGB").resize((width * s, h * s), Image.LANCZOS), (0, bar * s))
    mask = Image.new("L", win.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, win.width - 1, win.height - 1), r, fill=255)
    win.putalpha(mask)
    d = ImageDraw.Draw(win)
    dot = bar * 0.44 * s
    for i, c in enumerate([(255, 95, 87), (254, 188, 46), (40, 200, 64)]):
        cx, cy = bar * 0.6 * s + i * dot * 1.65, bar * s / 2
        d.ellipse((cx - dot / 2, cy - dot / 2, cx + dot / 2, cy + dot / 2), fill=c + (255,))
    d.rounded_rectangle((0, 0, win.width - 1, win.height - 1), r, outline=(255, 255, 255, 40), width=s)
    win = win.resize((width, h + bar), Image.LANCZOS)
    pad = round(width * 0.06)
    shadow = Image.new("RGBA", (win.width + 2 * pad, win.height + 2 * pad), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle((pad, pad + pad // 3, pad + win.width, pad + win.height + pad // 3), r // s, fill=(0, 0, 0, 170))
    shadow = shadow.filter(ImageFilter.GaussianBlur(pad / 2.5))
    return win, shadow, pad, bar


def place(base, shot, x, y, width):
    win, shadow, pad, bar = window(shot, width)
    base.alpha_composite(shadow, (x - pad, y - pad))
    base.alpha_composite(win, (x, y))
    return {"x": x, "y": y + bar, "w": win.width, "h": win.height - bar}


def text(d, xy, s, size, weight=400):
    f = ImageFont.truetype(FONT, size)
    try:
        f.set_variation_by_axes([weight])
    except OSError:
        pass
    d.text(xy, s, font=f, fill=(255, 255, 255, 245), anchor="lm")
    return d.textlength(s, font=f)


# The Dock still: Zeus (Light Messages theme, sized like the Pro & colour stills) over the desktop, with its menus and Dock icon.
dock = photo("dock.png")
place(dock, Image.open(shots / "chat-messages-light.png"), 500 * K, 212 * K, 1080 * K)
patch = dock.crop((312 * K, 86 * K, 716 * K, 120 * K)).filter(ImageFilter.GaussianBlur(9 * K))
dock.paste(patch, (312 * K, 86 * K))
d = ImageDraw.Draw(dock)
x = 322 * K
for i, word in enumerate(["Zeus", "File", "Edit", "View", "Chat", "Window", "Help"]):
    x += text(d, (x, 103 * K), word, 14 * K, 650 if i == 0 else 450) + 21 * K
icon = Image.open(ICON).convert("RGBA")
icon = icon.crop(icon.getbbox()).resize((34 * K, 34 * K), Image.LANCZOS)
# cover Safari's icon with the Dock's own glass, sampled from the gap beside it
glass = dock.getpixel((594 * K, 1047 * K))
ImageDraw.Draw(dock).rounded_rectangle((596 * K, 1029 * K, 634 * K, 1066 * K), 6 * K, fill=glass)
dock.alpha_composite(icon, (598 * K, 1031 * K))
dock.convert("RGB").save(out / "still-dock.png", optimize=True)

# The colourful still: Zeus in Catppuccin over the wallpaper.
color = photo("color.png")
place(color, Image.open(shots / "chat-catppuccin.png"), 500 * K, 250 * K, 1080 * K)
color.convert("RGB").save(out / "still-color.png", optimize=True)

# The Pro still: the frame the demo tour plays in.
pro = photo("pro.png")
black = Image.new("RGBA", (1280, 800), (17, 17, 17, 255))
box = place(pro, black, 300 * K, 215 * K, 1070 * K)
pro.convert("RGB").save(out / "pro-frame.png", optimize=True)
(out / "pro-window.json").write_text(json.dumps(box))
