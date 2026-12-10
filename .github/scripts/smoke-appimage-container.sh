#!/usr/bin/env bash
set -euo pipefail

case "$1" in
    ubuntu)
        apt-get update
        apt-get install -y --no-install-recommends libegl1 libgl1 libgl1-mesa-dri libglx-mesa0 \
            libwayland-client0 libx11-6 libxcursor1 libxi6 libxrandr2 libfontconfig1 fonts-dejavu-core \
            weston xauth xdotool xvfb
        ;;
    fedora)
        dnf install -y diffutils mesa-dri-drivers libglvnd-egl libglvnd-glx libwayland-client libX11 libXcursor \
            libXi libXrandr fontconfig dejavu-sans-fonts weston xorg-x11-server-Xvfb xorg-x11-xauth xdotool
        ;;
    *) exit 2 ;;
esac

for session in x11 wayland; do
    xvfb-run -a bash .github/scripts/smoke-desktop.sh appimage /work/dist/Tenka-x86_64.AppImage "$session"
done
