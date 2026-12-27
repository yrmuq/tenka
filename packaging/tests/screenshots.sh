#!/bin/bash
set -euo pipefail

export LIBGL_ALWAYS_SOFTWARE=1
export XDG_DATA_HOME="$RUNNER_TEMP/tenka-screenshots"
settings="$XDG_DATA_HOME/io.github.yrmuq.tenka.dev"
mkdir -p "$settings" screenshots
chmod +x dist/*.AppImage
dist/*.AppImage --appimage-extract >/dev/null
export APPDIR="$PWD/squashfs-root"
for theme in dark light; do
    printf '{"theme":"%s","language":"en"}\n' "$theme" > "$settings/app.ron"
    "$APPDIR/AppRun" --window &
    pid=$!
    for _ in $(seq 1 100); do
        kill -0 "$pid"
        window=$(xwininfo -root -tree | awk '/"Tenka dev"/ {print $1; exit}')
        if [ -n "$window" ]; then break; fi
        sleep 0.2
    done
    sleep 1
    xwd -silent -id "${window:?missing Tenka window}" |
        magick xwd:- -define webp:lossless=true "screenshots/screenshot-$theme.webp"
    kill "$pid"
    wait "$pid" || true
done
if cmp -s screenshots/screenshot-dark.webp screenshots/screenshot-light.webp; then exit 1; fi
