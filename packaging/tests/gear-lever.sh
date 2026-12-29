#!/bin/sh
set -eu

# Gear Lever installs and removes applications in the current user's account.
if [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ] || [ "${GITHUB_ACTIONS:-}" != true ]; then
    echo "[E256] Gear Lever checks require a disposable GitHub-hosted runner" >&2
    exit 1
fi
profile=$(mktemp -d "${RUNNER_TEMP:?Missing RUNNER_TEMP}/tenka-gear.XXXXXXXX")
trap 'rm -rf "$profile"' EXIT
export FLATPAK_USER_DIR="${FLATPAK_USER_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/flatpak}"
export XDG_DATA_HOME="$profile/data" XDG_CONFIG_HOME="$profile/config" XDG_CACHE_HOME="$profile/cache"

sh shared-ci/desktop/install.sh \
    libgl1 libegl1 libopengl0 libgl1-mesa-dri libegl-mesa0 libglx-mesa0 libvulkan1 \
    libfontconfig1 libwayland-client0 libx11-6 libxcb1 libxcursor1 libxi6 libxrandr2 \
    libfreetype6 zlib1g fonts-dejavu-core weston x11-utils labwc wlrctl

latest=${RELEASE_TAG:?Missing RELEASE_TAG}
latest_json=$(gh api "repos/$GITHUB_REPOSITORY/releases/latest")
latest_tag=$(printf '%s\n' "$latest_json" | jq -er .tag_name)
test "$latest_tag" = "$latest"
expected_digest=$(printf '%s\n' "$latest_json" | jq -er '.assets[] | select(.name == "Tenka-x86_64.AppImage") | .digest | sub("^sha256:"; "")')

history=$(gh api --paginate "repos/$GITHUB_REPOSITORY/releases?per_page=100" --jq '
    .[] | select(.draft == false and .prerelease == false) | [.tag_name,.published_at] | @tsv
') || { echo "[E257] Could not query stable release history" >&2; exit 1; }
printf '%s\n' "$history" | awk -v latest="$latest_tag" '$1 == latest {found=1} END {exit !found}' || {
    echo "[E257] Current tag missing from release history" >&2
    exit 1
}
previous=$(printf '%s\n' "$history" | awk -v latest="$latest_tag" '$1 != latest' | sort -rk2 | awk 'NR == 1 {print $1}')

gear_lever() {
    flatpak run --user it.mijorus.gearlever "$@"
}
installed_app() {
    gear_lever --list-installed --json | jq -er '
        .installed | if length == 1 then .[0].path else error("Expected one installed AppImage") end'
}

preferences="$XDG_DATA_HOME/io.github.yrmuq.tenka/app.ron"
mkdir -p "$(dirname "$preferences")"
printf '{"language":"ru","theme":"dark","output_format":"webp"}\n' > "$preferences"
check_settings() {
    for pair in language:ru theme:dark output_format:webp; do
        grep -Eq "\"${pair%:*}\"[[:space:]]*:[[:space:]]*\"${pair#*:}\"" "$preferences"
    done
}

if [ -n "$previous" ]; then
    work="$profile/previous"
    mkdir -p "$work"
    gh release download "$previous" --repo "$GITHUB_REPOSITORY" --dir "$work" --pattern Tenka-x86_64.AppImage --pattern SHA256SUMS
    (cd "$work" && awk '$2 == "Tenka-x86_64.AppImage"' SHA256SUMS | sha256sum --check)
    gear_lever --integrate "$work/Tenka-x86_64.AppImage" --yes
    installed=$(installed_app)
    sh shared-ci/desktop/gui.sh appimage x11 "$installed"
    check_settings
    gear_lever --update "$installed" --yes
    updated=$(installed_app)
    printf '%s  %s\n' "$expected_digest" "$updated" | sha256sum --check
    sh shared-ci/desktop/gui.sh appimage wayland "$updated"
    check_settings
    gear_lever --remove "$updated" --yes
    echo "Verified update from $previous to $latest_tag"
else
    echo "First stable release, no earlier version to update"
fi

work_latest="$profile/latest"
mkdir -p "$work_latest"
gh release download "$latest_tag" --repo "$GITHUB_REPOSITORY" --dir "$work_latest" --pattern Tenka-x86_64.AppImage --pattern SHA256SUMS
(cd "$work_latest" && awk '$2 == "Tenka-x86_64.AppImage"' SHA256SUMS | sha256sum --check)
gear_lever --integrate "$work_latest/Tenka-x86_64.AppImage" --yes
installed_latest=$(installed_app)
printf '%s  %s\n' "$expected_digest" "$installed_latest" | sha256sum --check
pending=$(gear_lever --list-updates --json | jq -er '.updates | length')
gear_lever --remove "$installed_latest" --yes
test "$pending" = 0
