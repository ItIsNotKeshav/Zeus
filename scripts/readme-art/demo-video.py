#!/usr/bin/env python3
"""Put the demo tour's frames into the README's MacBook and make a GIF and MP4.

    demo-video.py FRAMES_DIR ART_DIR OUT_DIR

FRAMES_DIR comes from `zeus --demo-tour --demo-tour-frames DIR --demo-fps 12`.
ART_DIR holds pro-frame.png and pro-window.json from stills.py. Needs ffmpeg, and
gifsicle if present. Writes demo.gif (small, for the README) and demo.mp4.
"""
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from PIL import Image, ImageDraw

frames_dir, art_dir, out_dir = (Path(p) for p in sys.argv[1:4])
mac = Image.open(art_dir / "pro-frame.png").convert("RGBA")
box = json.loads((art_dir / "pro-window.json").read_text())
size = (box["w"], box["h"])
# round the window's bottom corners like the frame draws them
mask = Image.new("L", size, 0)
ImageDraw.Draw(mask).rounded_rectangle((0, -20, size[0] - 1, size[1] - 1), 11, fill=255)

frames = sorted(frames_dir.glob("frame-*.png"))
with tempfile.TemporaryDirectory() as tmp:
    for i, f in enumerate(frames):
        shot = Image.open(f).convert("RGB").resize(size, Image.LANCZOS)
        canvas = mac.copy()
        canvas.paste(shot, (box["x"], box["y"]), mask)
        canvas.convert("RGB").save(f"{tmp}/{i:05d}.png")
    ff = ["ffmpeg", "-loglevel", "error", "-y", "-framerate", "12", "-i", f"{tmp}/%05d.png"]
    subprocess.run(ff + ["-c:v", "libx264", "-crf", "20", "-pix_fmt", "yuv420p", "-movflags", "+faststart",
                         "-vf", "scale=trunc(iw/2)*2:trunc(ih/2)*2", str(out_dir / "demo.mp4")], check=True)
    # the GIF: every second frame, 60% size, a palette tuned to what moves
    gif = str(out_dir / "demo.gif")
    vf = "select='not(mod(n\\,2))',setpts=N/6/TB,scale=iw*0.6:-1:flags=lanczos,split[a][b];" \
         "[a]palettegen=max_colors=128:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle"
    subprocess.run(ff + ["-filter_complex", vf, "-r", "6", gif], check=True)
    if shutil.which("gifsicle"):
        subprocess.run(["gifsicle", "-O3", "--lossy=40", "-b", gif], check=True)
