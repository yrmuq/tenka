#!/usr/bin/env bash
set -euo pipefail

dist=$1
flatpak=$2
id=io.github.yrmuq.tenka
ref="$dist/Tenka.flatpakref"
key=$(cat .github/flatpak/signing-key.base64)

(cd "$dist" && sha256sum --check SHA256SUMS)
(cd "$flatpak" && sha256sum --check SHA256SUMS)
cp "$flatpak/Tenka-x86_64.flatpak" "$dist/"
curl --fail --silent --show-error --retry 5 --retry-all-errors \
    "https://yrmuq.github.io/tenka/$id.flatpakref" --output "$ref"
grep -Fxq "Name=$id" "$ref"
grep -Fxq 'Branch=stable' "$ref"
grep -Fxq 'SuggestRemoteName=tenka' "$ref"
grep -Fxq 'RuntimeRepo=https://flathub.org/repo/flathub.flatpakrepo' "$ref"
grep -Fxq 'Url=https://yrmuq.github.io/tenka/flatpak' "$ref"
grep -Fxq "GPGKey=$key" "$ref"

cd "$dist"
sha256sum Tenka-x86_64.AppImage Tenka-x86_64.AppImage.zsync \
    Tenka.flatpakref Tenka-x86_64.flatpak > SHA256SUMS
