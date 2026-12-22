#!/usr/bin/env bash
# Rebuilds the README pictures: demo screenshots, each framed in a MacBook.
# Needs a release demo build (cargo build --release --features demo), xvfb,
# Node with Playwright and ffmpeg; ZEUS_BIN=target/debug/zeus uses a
# debug demo build instead.
#   scripts/readme-shots.sh [out-dir]
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-docs/readme}"
bin="${ZEUS_BIN:-./target/release/zeus}"
raw="$(mktemp -d)"
mkdir -p "$out"

# name | --demo-page flags
shots=(
  "chat-dark|chat,zeus,mode-dark,loaded"
  "chat-light|chat,zeus,mode-light,loaded"
  "chat-dracula|chat,dracula,mode-dark,loaded"
  "chat-catppuccin|chat,catppuccin,mode-dark,loaded"
  "chat-nord|chat,nord,mode-dark,loaded"
  "chat-messages|chat,messages,mode-dark,loaded"
  "chat-messages-light|chat,messages,mode-light,loaded"
  "chat-dracula-light|chat,dracula,mode-light,loaded"
  "chat-catppuccin-light|chat,catppuccin,mode-light,loaded"
  "chat-nord-light|chat,nord,mode-light,loaded"
  "doodles|chat,zeus,mode-light,loaded,doodles-accent,doodle-style-travel,doodle-intensity-200"
  "composer|chat,zeus,mode-dark,loaded,composer-tools"
  "reactions|chat,zeus,mode-dark,loaded,reactions"
  "markdown|chat,messages,mode-dark,loaded,markdown"
  "markdown-light|chat,messages,mode-light,loaded,markdown"
  "markdown-source|chat,messages,mode-dark,loaded,markdown-source"
  "chat-search|chat,zeus,mode-light,loaded,chat-search"
  "settings-appearance|settings,zeus,mode-dark,section-0"
  "settings-chats|settings,zeus,mode-light,section-1"
  "settings-notifications|settings,dracula,mode-dark,section-2"
  "settings-camera|camera-settings,zeus,mode-dark"
  "settings-app-icon|zeus,mode-light,settings-search=App icon"
)

for entry in "${shots[@]}"; do
  name="${entry%%|*}"; page="${entry#*|}"
  xvfb-run -a -s "-screen 0 1600x1000x24" \
    "$bin" --demo-size 1600x1000 --demo-shot "$raw/$name.png" --demo-page "$page"
  bg=dark; [[ "$page" == *mode-light* ]] && bg=light
  python3 -I scripts/macbook-mockup.py "$raw/$name.png" "$out/$name.png" --bg "$bg"
done
# The README's artwork, in the landing page's style. ZEUS_STILLS names a folder
# with the MacBook photographs stills.py puts Zeus on (dock.png, pro.png,
# color.png; not kept in this repository). stills.py composes them,
# landing.html is rendered with Playwright (Node), and the demo tour plays
# inside the Pro as demo.gif and demo.mp4.
if [[ -n "${ZEUS_STILLS:-}" ]]; then
  art=(
    "chat-messages|chat,messages,mode-dark,loaded" "chat-messages-light|chat,messages,mode-light,loaded"
    "chat-dracula|chat,dracula,mode-dark,loaded" "chat-dracula-light|chat,dracula,mode-light,loaded"
    "chat-catppuccin|chat,catppuccin,mode-dark,loaded" "chat-catppuccin-light|chat,catppuccin,mode-light,loaded"
    "chat-nord|chat,nord,mode-dark,loaded" "chat-nord-light|chat,nord,mode-light,loaded"
    "markdown|chat,messages,mode-dark,loaded,markdown"
    "markdown-source|chat,messages,mode-dark,loaded,markdown-source"
  )
  mkdir -p "$raw/art" "$raw/out" "$raw/tour"
  # at 2x (3200x2000 pixels), so the artwork stays sharp on high-density screens
  for entry in "${art[@]}"; do
    WINIT_X11_SCALE_FACTOR=2 xvfb-run -a -s "-screen 0 3400x2200x24" \
      "$bin" --demo-size 1600x1000 --demo-shot "$raw/art/${entry%%|*}.png" --demo-page "${entry#*|}"
  done
  python3 -I scripts/readme-art/stills.py "$ZEUS_STILLS" "$raw/art" "$raw/out"
  node scripts/readme-art/render.js "$raw/art" "$raw/out/still-dock.png" "$raw/out"
  WINIT_X11_SCALE_FACTOR=2 xvfb-run -a -s "-screen 0 2800x1800x24" \
    "$bin" --demo-tour --demo-size 1280x800 --demo-fps 12 --demo-tour-frames "$raw/tour"
  python3 -I scripts/readme-art/demo-video.py "$raw/tour" "$raw/out" "$out"
  cp "$raw/out/"{hero,lights,reader,themes,features}.png "$out/"
  python3 -I -c 'import sys; from PIL import Image; im = Image.open(sys.argv[1]); im.resize((3000, round(im.height * 3000 / im.width)), Image.LANCZOS).save(sys.argv[2], quality=90, optimize=True)' \
    "$raw/out/still-color.png" "$out/still-color.jpg"
  # The flat artwork shrinks well with pngquant (if installed); the photo does not.
  if command -v pngquant >/dev/null; then
    pngquant --quality 80-95 --speed 1 --force --ext .png "$out"/{lights,reader,themes,features}.png
  fi
fi
rm -rf "$raw"
