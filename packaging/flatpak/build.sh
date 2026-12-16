#!/bin/sh
set -eu

arch=${1:?architecture required}
channel=${2:?channel required}
case "$arch" in x86_64) ;; *) exit 1 ;; esac
case "$channel" in stable|test) ;; *) exit 1 ;; esac

id=io.github.yrmuq.tenka
manifest=".github/flatpak/$id.yml"
if [ -n "${FREEDESKTOP_RUNTIME:-}" ]; then
    sed -i "s/^runtime-version: '[0-9][0-9]*\.[0-9][0-9]*'/runtime-version: '$FREEDESKTOP_RUNTIME'/" "$manifest"
fi
runtime=$(grep -E "^runtime-version: '[0-9]+\.[0-9]+'" "$manifest" | cut -d"'" -f2)
test -n "$runtime"

flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user --noninteractive --arch="$arch" flathub \
    "org.freedesktop.Platform//$runtime" "org.freedesktop.Sdk//$runtime" \
    "org.freedesktop.Sdk.Extension.rust-stable//$runtime"
flatpak update --user --noninteractive \
    "org.freedesktop.Platform//$runtime" "org.freedesktop.Sdk//$runtime" \
    "org.freedesktop.Sdk.Extension.rust-stable//$runtime"

version=$(cat VERSION)
metadata=".github/flatpak/$id.metainfo.xml"
if ! grep -Fq "<release version=\"$version\"" "$metadata"; then
    sed -i "/<releases>/a\    <release version=\"$version\" date=\"$(date -u +%F)\"/>" "$metadata"
fi
mkdir -p .cargo dist
cargo vendor --locked --versioned-dirs vendor > .cargo/config.toml
state="$RUNNER_TEMP/tenka-flatpak"
mkdir -p "$state"
flatpak-builder --user --arch="$arch" --disable-rofiles-fuse --force-clean --state-dir="$state/builder" \
    --repo="$state/repo" --default-branch="$channel" "$state/build" "$manifest"
flatpak build-bundle "$state/repo" "dist/Tenka-$arch.flatpak" "$id" "$channel" --arch="$arch"
rm -rf "$state/build"
