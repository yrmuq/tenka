#!/bin/sh
set -eu

stable_id=io.github.yrmuq.tenka
if [ "$0" = packaging/channel.sh ]; then CHANNEL=${1:?channel required}; fi
case "$CHANNEL" in
    stable) id=$stable_id; name=Tenka; channel_features='--features stable-channel' ;;
    test) id=$stable_id.Dev; name='Tenka dev'; channel_features='' ;;
    *) exit 1 ;;
esac

install_launcher() {
    mkdir -p "$1" "$2"
    sed -e "s/$stable_id/$id/g" -e "s/^Name=Tenka$/Name=$name/" \
        "packaging/$stable_id.desktop" > "$1/$id.desktop"
    install -m644 "assets/$stable_id.png" "$2/$id.png"
}

if [ "$0" = packaging/channel.sh ]; then
    cargo build --release --offline --locked -p tenka $channel_features
    install -Dm755 target/release/tenka /app/bin/tenka
    install_launcher /app/share/applications /app/share/icons/hicolor/256x256/apps
    mkdir -p /app/share/metainfo
    sed -e "s/$stable_id/$id/g" -e "s|<name>Tenka</name>|<name>$name</name>|" \
        ".github/flatpak/$stable_id.metainfo.xml" > "/app/share/metainfo/$id.metainfo.xml"
fi
