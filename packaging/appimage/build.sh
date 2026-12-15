#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname "$0")/../.." && pwd)
cd "$root"

arch=${ARCH:-$(uname -m)}
case "$arch" in
    x86_64) ;;
    *) printf 'Unsupported architecture: %s\n' "$arch" >&2; exit 1 ;;
esac

if ! command -v cmake >/dev/null 2>&1 || ! command -v g++ >/dev/null 2>&1 || ! command -v patchelf >/dev/null 2>&1; then
    sh shared-ci/desktop/install.sh cmake g++ patchelf
fi

cargo build --release --locked -p tenka

appdir=$(mktemp -d "$root/dist/.appimage.XXXXXX")
trap 'rm -rf "$appdir"' EXIT
app_root="$appdir/Tenka.AppDir"
binary="$app_root/usr/bin/tenka"
notices="$app_root/usr/share/doc/tenka"

mkdir -p "$root/dist"
install -D target/release/tenka "$binary"
for catalog in English Russian; do
    install -D -m 644 "languages/$catalog.ini" "$app_root/usr/share/tenka/languages/$catalog.ini"
done
install -D -m 644 LICENSE "$notices/LICENSE"
cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-unknown-linux-gnu |
    python3 packaging/collect-notices.py > "$notices/THIRD_PARTY_NOTICES"

xkb="$app_root/usr/lib/libxkbcommon-x11.so.0"
install -D -m 644 /usr/lib/x86_64-linux-gnu/libxkbcommon-x11.so.0 "$xkb"
for library in libxkbcommon.so.0 libxcb-xkb.so.1; do
    install -D -m 644 "/usr/lib/x86_64-linux-gnu/$library" "$app_root/usr/lib/xkb/$library"
done
install -m 644 /usr/share/doc/libxkbcommon-x11-0/copyright "$notices/libxkbcommon-COPYRIGHT"
install -m 644 /usr/share/doc/libxcb-xkb1/copyright "$notices/libxcb-COPYRIGHT"
# Keep the private XKB dependencies discoverable through the X11 module.
patchelf --set-rpath '$ORIGIN/../lib' "$binary"
patchelf --set-rpath '$ORIGIN/xkb' "$xkb"

install -m 644 packaging/io.github.yrmuq.tenka.desktop assets/io.github.yrmuq.tenka.png "$app_root/"
ln -s usr/bin/tenka "$app_root/AppRun"

export APP_NAME=${APP_NAME:-Tenka}
export CHANNEL=${CHANNEL:-test}
sh shared-ci/desktop/appimage.sh "$app_root"
