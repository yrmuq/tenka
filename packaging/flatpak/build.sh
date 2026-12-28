#!/bin/sh
set -eu

arch=${1:?architecture required}
channel=${2:?channel required}
case "$arch" in x86_64) ;; *) exit 1 ;; esac
case "$channel" in stable|test) ;; *) exit 1 ;; esac

CHANNEL=$channel
. packaging/channel.sh
root=$PWD
state=$(mktemp -d "${RUNNER_TEMP:?Missing RUNNER_TEMP}/tenka-flatpak.XXXXXXXX")
trap 'rm -rf "$state"' EXIT
mkdir -p "$state/src/.github" "$state/src/.cargo"
cp -R Cargo.toml Cargo.lock README.md LICENSE VERSION crates assets languages packaging "$state/src/"
cp -R .github/flatpak "$state/src/.github/"
cd "$state/src"
manifest=.github/flatpak/tenka.yml
sed -e "s/^app-id:.*/app-id: $id/" -e "s/CHANNEL_BUILD/$channel/" \
    ".github/flatpak/$stable_id.yml" > "$manifest"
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

cargo vendor --locked --versioned-dirs vendor > .cargo/config.toml
flatpak-builder --user --arch="$arch" --disable-rofiles-fuse --force-clean --state-dir="$state/builder" \
    --repo="$state/repo" --default-branch="$channel" "$state/build" "$manifest"
flatpak build-bundle "$state/repo" "$state/Tenka-$arch.flatpak" "$id" "$channel" --arch="$arch"
mkdir -p "$root/dist"
mv "$state/Tenka-$arch.flatpak" "$root/dist/"
