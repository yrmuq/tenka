#!/bin/sh
set -eu

sh shared-ci/desktop/install.sh \
    libgl1 libegl1 libopengl0 libgl1-mesa-dri libegl-mesa0 libglx-mesa0 libvulkan1 \
    libfontconfig1 libwayland-client0 libx11-6 libxcb1 libxcursor1 libxi6 libxrandr2 \
    libfreetype6 zlib1g fonts-dejavu-core weston x11-utils

latest=${RELEASE_TAG:?Missing RELEASE_TAG}
latest_json=$(gh api "repos/$GITHUB_REPOSITORY/releases/latest")
latest_tag=$(printf '%s\n' "$latest_json" | jq -er .tag_name)
test "$latest_tag" = "$latest"
expected_digest=$(printf '%s\n' "$latest_json" | jq -er '.assets[] | select(.name == "Tenka-x86_64.AppImage") | .digest | sub("^sha256:"; "")')

previous=$(gh api --paginate "repos/$GITHUB_REPOSITORY/releases?per_page=100" --jq '
    .[] | select(.draft == false and .prerelease == false and any(.assets[]; .name == "Tenka-x86_64.AppImage" and .digest != null))
    | [.tag_name,.published_at] | @tsv
' | awk -v latest="$latest_tag" '$1 != latest' | sort -rk2 | sed -n '1{s/[^[:alnum:].-].*//;p;}')

gear_lever() {
    flatpak run --user it.mijorus.gearlever "$@"
}
installed_app() {
    gear_lever --list-installed --json | jq -er '
        .installed | if length == 1 then .[0].path else error("Expected one installed AppImage") end'
}

export XDG_DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
preferences="$XDG_DATA_HOME/io.github.yrmuq.tenka/app.ron"
mkdir -p "$(dirname "$preferences")"
printf '{"language":"ru","theme":"dark","output_format":"webp"}\n' > "$preferences"
cp "$preferences" "$RUNNER_TEMP/tenka-preferences.ron"

if [ -n "$previous" ]; then
    work="$RUNNER_TEMP/tenka-gear-lever"
    mkdir -p "$work"
    gh release download "$previous" --repo "$GITHUB_REPOSITORY" --dir "$work" --pattern Tenka-x86_64.AppImage --pattern SHA256SUMS
    (cd "$work" && awk '$2 == "Tenka-x86_64.AppImage"' SHA256SUMS | sha256sum --check)
    gear_lever --integrate "$work/Tenka-x86_64.AppImage" --yes
    installed=$(installed_app)
    sh shared-ci/desktop/gui.sh appimage x11 "$installed"
    gear_lever --update "$installed" --yes
    updated=$(installed_app)
    printf '%s  %s\n' "$expected_digest" "$updated" | sha256sum --check
    sh shared-ci/desktop/gui.sh appimage wayland "$updated"
    cmp "$preferences" "$RUNNER_TEMP/tenka-preferences.ron"
    gear_lever --remove "$updated" --yes
fi

work_latest="$RUNNER_TEMP/tenka-gear-latest"
mkdir -p "$work_latest"
gh release download "$latest_tag" --repo "$GITHUB_REPOSITORY" --dir "$work_latest" --pattern Tenka-x86_64.AppImage --pattern SHA256SUMS
(cd "$work_latest" && awk '$2 == "Tenka-x86_64.AppImage"' SHA256SUMS | sha256sum --check)
gear_lever --integrate "$work_latest/Tenka-x86_64.AppImage" --yes
installed_latest=$(installed_app)
pending=$(gear_lever --list-updates --json | jq -er '.updates | length')
gear_lever --remove "$installed_latest" --yes
test "$pending" = 0
