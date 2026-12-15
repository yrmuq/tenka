#!/bin/sh
set -eu

channel=${1:?Flatpak channel required}
id=io.github.yrmuq.tenka
manifest=".github/flatpak/$id.yml"
sh shared-ci/desktop/install.sh dbus-daemon weston xvfb xauth x11-utils

work=$(mktemp -d)
cleanup() {
    rm -rf "$work"
    if [ -n "${FLATPAK_USER_DIR:-}" ] && [ -d "$FLATPAK_USER_DIR" ]; then
        find "$FLATPAK_USER_DIR" -depth -delete
    fi
}
trap cleanup EXIT

case "$channel" in
    test)
        export FLATPAK_USER_DIR
        FLATPAK_USER_DIR=$(mktemp -d)
        runtime=$(grep -E "^runtime-version: '[0-9]+\.[0-9]+'" "$manifest" | cut -d"'" -f2)
        test -n "$runtime"
        flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
        flatpak install --user --noninteractive flathub "org.freedesktop.Platform//$runtime"
        flatpak install --user --noninteractive --bundle "dist/Tenka-$(uname -m).flatpak"
        ;;
    stable)
        # release.yml's upgrade job already installed the signed stable ref via verify.sh candidate.
        ;;
    *) exit 1 ;;
esac

dbus-run-session -- sh shared-ci/desktop/gui.sh flatpak wayland "$id//$channel"
dbus-run-session -- xvfb-run -a sh shared-ci/desktop/gui.sh flatpak x11 "$id//$channel"

mkdir -p "$work/input/album"
cp assets/io.github.yrmuq.tenka.png "$work/input/album/image.png"
flatpak run --user --filesystem="$work" "$id//$channel" convert "$work/input" --output "$work/output" \
    --format jxl --mode balance > "$work/report.json" 2> "$work/progress.jsonl"
jq -e '.status == "completed" and .converted == 1 and .files[0].source_status == "kept"' "$work/report.json" >/dev/null
test -s "$work/output/album/image.jxl"
