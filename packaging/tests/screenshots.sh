#!/bin/bash
set -euo pipefail

export APPIMAGE_EXTRACT_AND_RUN=1 LIBGL_ALWAYS_SOFTWARE=1
export XDG_DATA_HOME="$RUNNER_TEMP/tenka-screenshots"
settings="$XDG_DATA_HOME/io.github.yrmuq.tenka.dev"
mkdir -p "$settings" screenshots
chmod +x dist/*.AppImage
for theme in dark light; do
    printf '{"theme":"%s","language":"en"}\n' "$theme" > "$settings/app.ron"
    dist/*.AppImage --window &
    pid=$!
    for _ in $(seq 1 100); do
        kill -0 "$pid"
        window=$(xwininfo -root -tree | awk '/"Tenka dev"/ {print $1; exit}')
        if [ -n "$window" ]; then break; fi
        sleep 0.2
    done
    sleep 1
    import -window "${window:?missing Tenka window}" -define webp:lossless=true "screenshots/screenshot-$theme.webp"
    kill "$pid"
    wait "$pid" || true
done
if cmp -s screenshots/screenshot-dark.webp screenshots/screenshot-light.webp; then exit 1; fi
