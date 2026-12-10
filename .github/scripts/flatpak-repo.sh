#!/usr/bin/env bash
set -euo pipefail

id=io.github.yrmuq.tenka
app_ref="app/$id/x86_64/stable"
site_url=https://yrmuq.github.io/tenka
repo_url=$site_url/flatpak
repo=site/flatpak
manifest=".github/flatpak/$id.yml"
key_file=.github/flatpak/signing-key.base64
runtime_repo=https://flathub.org/repo/flathub.flatpakrepo
export GNUPGHOME
GNUPGHOME=$(mktemp -d)
trap 'python3 -c "import shutil, sys; shutil.rmtree(sys.argv[1])" "$GNUPGHOME"' EXIT

: "${FLATPAK_GPG_PRIVATE_KEY:?Missing Flatpak signing key}"
mkdir -p "$repo"
base64 --decode "$key_file" > "$GNUPGHOME/trusted.gpg"
gpg --batch --import "$GNUPGHOME/trusted.gpg"
fingerprint=$(gpg --batch --with-colons --list-keys | awk -F: '$1=="fpr"{print $10}')
[[ "$fingerprint" =~ ^[0-9A-F]{40}$ ]]
gpg --batch --import <<< "$FLATPAK_GPG_PRIVATE_KEY"
unset FLATPAK_GPG_PRIVATE_KEY
test "$(gpg --batch --with-colons --list-secret-keys | awk -F: '$1=="fpr"{print $10}')" = "$fingerprint"

ostree --repo="$repo" init --mode=archive
status=$(curl --silent --show-error --retry 3 --output /dev/null --write-out '%{http_code}' "$repo_url/summary")
case "$status" in
    200)
        ostree --repo="$repo" remote add --gpg-import="$GNUPGHOME/trusted.gpg" \
            --set=gpg-verify-summary=true previous "$repo_url"
        refs=$(ostree --repo="$repo" remote refs previous)
        if grep -Fxq "previous:$app_ref" <<< "$refs"; then
            ostree --repo="$repo" pull previous "$app_ref"
            previous=$(ostree --repo="$repo" rev-parse "previous:$app_ref")
            ostree --repo="$repo" refs --create="$app_ref" "$previous"
        else
            previous=
        fi
        ostree --repo="$repo" remote delete previous
        ;;
    404)
        previous=
        ;;
    *)
        echo "The existing Flatpak repository returned HTTP $status." >&2
        exit 1
        ;;
esac

if [[ $# == 1 ]]; then
    flatpak build-import-bundle --ref="$app_ref" "$repo" "$1"
    if [[ -n "$previous" ]]; then
        ostree --repo="$repo" refs --create=tenka-ci/previous "$previous"
    fi
    flatpak build-sign --gpg-sign="$fingerprint" --gpg-homedir="$GNUPGHOME" "$repo" "$id" stable
fi
flatpak build-update-repo --gpg-sign="$fingerprint" --gpg-homedir="$GNUPGHOME" "$repo"
test -s "$repo/summary.sig"

if [[ $# == 0 ]]; then
    # Bootstrapping may clear an obsolete Pages site, but never a signed app ref.
    test -z "$previous"
    exit 0
fi

cat > "site/$id.flatpakref" <<REF
[Flatpak Ref]
Title=Tenka
Name=$id
Branch=stable
Url=$repo_url
IsRuntime=false
SuggestRemoteName=tenka
GPGKey=$(cat "$key_file")
RuntimeRepo=$runtime_repo
REF

if [[ -n "$previous" ]]; then
    current=$(ostree --repo="$repo" rev-parse "$app_ref")
    # Keep the new commit reachable during the local update rehearsal.
    ostree --repo="$repo" refs --create=tenka-ci/new "$current"
    ostree --repo="$repo" refs --force --create="$app_ref" "$previous"
    flatpak build-update-repo --gpg-sign="$fingerprint" --gpg-homedir="$GNUPGHOME" "$repo"
fi

runtime=$(grep -E "^runtime-version: '[0-9]+\.[0-9]+'" "$manifest" | cut -d"'" -f2)
flatpak remote-add --user --if-not-exists flathub "$runtime_repo"
flatpak install --user --noninteractive -y flathub "org.freedesktop.Platform//$runtime"
flatpak remote-add --user --gpg-import="$GNUPGHOME/trusted.gpg" tenka "file://$PWD/$repo"
flatpak install --user --noninteractive -y tenka "$id//stable"
test "$(flatpak info --user --show-origin "$id")" = tenka
if [[ -n "$previous" ]]; then
    test "$(flatpak info --user --show-commit "$id")" = "$previous"
    state="$HOME/.var/app/$id/config/tenka-ci"
    install -d "$(dirname "$state")"
    printf 'test settings\n' > "$state"
    ostree --repo="$repo" refs --force --create="$app_ref" "$current"
    ostree --repo="$repo" refs --delete tenka-ci/previous tenka-ci/new
    flatpak build-update-repo --gpg-sign="$fingerprint" --gpg-homedir="$GNUPGHOME" "$repo"
    flatpak update --user --noninteractive -y "$id"
    test "$(flatpak info --user --show-origin "$id")" = tenka
    test "$(cat "$state")" = 'test settings'
fi
test "$(flatpak info --user --show-commit "$id")" = "$(ostree --repo="$repo" rev-parse "$app_ref")"

for session in x11 wayland; do
    dbus-run-session -- xvfb-run -a bash .github/scripts/smoke-desktop.sh flatpak "$id//stable" "$session"
done
