#!/bin/sh
set -eu

id=io.github.yrmuq.tenka
flatpak run --user "$id" --help >/dev/null
ostree --repo=flatpak-repo remote delete --if-exists verify
ostree --repo=flatpak-repo remote add --gpg-import=flatpak-repo/tenka.gpg verify "file://$PWD/flatpak-repo"
for arch in x86_64; do
    ostree --repo=flatpak-repo show --gpg-verify-remote=verify "app/$id/$arch/stable"
done
