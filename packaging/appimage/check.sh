#!/bin/sh
set -eu

arch=${ARCH:-$(uname -m)}
asset="dist/Tenka-$arch.AppImage"
test -s "$asset"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/input/album"
cp assets/io.github.yrmuq.tenka.png "$work/input/album/image.png"
env -u DISPLAY -u WAYLAND_DISPLAY -u WAYLAND_SOCKET "./$asset" \
    --appimage-extract-and-run convert "$work/input" --output "$work/output" \
    --format jxl --mode balance > "$work/report.json" 2> "$work/progress.jsonl"
jq -e '.status == "completed" and .converted == 1 and .files[0].source_status == "kept"' "$work/report.json" >/dev/null
jq -s -e 'last | .event == "finished_file" and .completed == 1' "$work/progress.jsonl" >/dev/null
test -s "$work/output/album/image.jxl"
test -s "$work/input/album/image.png"
