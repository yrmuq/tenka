#!/usr/bin/env bash
set -euo pipefail

app=$1
export XDG_DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
preferences="$XDG_DATA_HOME/io.github.yrmuq.tenka/app.ron"
mkdir -p "$(dirname "$preferences")"
printf '{"language":"ru","theme":"dark","output_format":"webp"}\n' > "$preferences"
cp "$preferences" "$RUNNER_TEMP/tenka-preferences.ron"

gear_lever() {
    flatpak run --user it.mijorus.gearlever "$@"
}
installed_app() {
    gear_lever --list-installed --json | jq -er '
        .installed | if length == 1 then .[0].path else error("Expected one installed AppImage") end'
}

gear_lever --integrate "$app" --yes
installed=$(installed_app)
xvfb-run -a bash .github/scripts/smoke-desktop.sh appimage "$installed" x11
gear_lever --update "$installed" --yes
updated=$(installed_app)
printf '%s  %s\n' "$EXPECTED_DIGEST" "$updated" | sha256sum --check
xvfb-run -a bash .github/scripts/smoke-desktop.sh appimage "$updated" wayland
cmp "$preferences" "$RUNNER_TEMP/tenka-preferences.ron"
