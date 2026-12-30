#!/bin/sh
set -eu

id=io.github.yrmuq.tenka
# Verify the same trust anchor for existing installations and new installs.
key=$(cat .github/flatpak/signing-key.base64)
test -n "$key"
test "$key" = "$(base64 -w0 flatpak-repo/tenka.gpg)"
test "$(sed -n 's/^GPGKey=//p' dist/Tenka.flatpakref)" = "$key"

flatpak run --user "$id" --help >/dev/null
ostree --repo=flatpak-repo remote delete --if-exists verify
ostree --repo=flatpak-repo remote add --gpg-import=flatpak-repo/tenka.gpg verify "file://$PWD/flatpak-repo"
for arch in x86_64; do
    ostree --repo=flatpak-repo show --gpg-verify-remote=verify "app/$id/$arch/stable"
done
