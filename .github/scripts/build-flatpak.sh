#!/usr/bin/env bash
set -euo pipefail

branch=$1
case "$branch" in
    stable|test) ;;
    *) exit 2 ;;
esac
id=io.github.yrmuq.tenka
manifest=".github/flatpak/$id.yml"
runtime=$(grep -E "^runtime-version: '[0-9]+\.[0-9]+'" "$manifest" | cut -d"'" -f2)
test -n "$runtime"

sudo apt-get update
sudo apt-get install -y --no-install-recommends flatpak flatpak-builder ostree dbus-x11 weston xauth xdotool xvfb
flatpak remote-add --user --if-not-exists flathub https://flathub.org/repo/flathub.flatpakrepo
flatpak install --user --noninteractive -y flathub \
    "org.freedesktop.Platform//$runtime" "org.freedesktop.Sdk//$runtime" \
    "org.freedesktop.Sdk.Extension.rust-stable//$runtime"

mkdir -p .cargo dist "$RUNNER_TEMP/tenka-flatpak"
cargo vendor --locked --versioned-dirs vendor > .cargo/config.toml
state="$RUNNER_TEMP/tenka-flatpak"
flatpak-builder --user --disable-rofiles-fuse --force-clean --state-dir="$state/builder" \
    --repo="$state/repo" --default-branch="$branch" "$state/build" "$manifest"
if [[ "$branch" == test ]]; then
    flatpak build-bundle "$state/repo" dist/Tenka-x86_64.flatpak "$id" test
    flatpak install --user --noninteractive --bundle dist/Tenka-x86_64.flatpak
else
    flatpak build-bundle "$state/repo" dist/Tenka-x86_64.flatpak "$id" stable
    flatpak remote-add --user --no-gpg-verify tenka-ci "$state/repo"
    flatpak install --user --noninteractive -y tenka-ci "$id//stable"
fi

for session in x11 wayland; do
    dbus-run-session -- xvfb-run -a bash .github/scripts/smoke-desktop.sh flatpak "$id//$branch" "$session"
done
(cd dist && sha256sum Tenka-x86_64.flatpak > SHA256SUMS)
