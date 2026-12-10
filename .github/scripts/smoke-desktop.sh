#!/usr/bin/env bash
set -euo pipefail

package=$1
asset=$2
session=$3
work=$(mktemp -d)
app=
compositor=
cleanup() {
    if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; fi
    if [[ -n "$compositor" ]]; then kill "$compositor" 2>/dev/null || true; fi
    rm -rf "$work"
}
trap cleanup EXIT

export LIBGL_ALWAYS_SOFTWARE=1
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-$work}"
if [[ "$package" == appimage ]]; then
    export XDG_DATA_HOME="${XDG_DATA_HOME:-$work/data}"
fi
unset WAYLAND_DISPLAY WAYLAND_SOCKET
run_tenka() {
    if [[ "$package" == appimage ]]; then
        exec "$asset" --appimage-extract-and-run "$@"
    else
        local socket_opt=--nosocket=wayland
        if [[ "$session" == wayland ]]; then socket_opt=--nosocket=x11; fi
        exec flatpak run --user "$socket_opt" --env=LIBGL_ALWAYS_SOFTWARE=1 \
            --env=WAYLAND_DEBUG="${WAYLAND_DEBUG:-}" "$asset" "$@"
    fi
}

wait_for() {
    local pattern=$1 log=$2
    for _ in {1..100}; do
        if grep -qE "$pattern" "$log" && kill -0 "$app"; then return; fi
        if ! kill -0 "$app" 2>/dev/null; then break; fi
        sleep 0.1
    done
    cat "$log" >&2
    return 1
}

case "$session" in
    x11)
        run_tenka >"$work/x11.log" 2>&1 &
        app=$!
        if ! timeout 30 xdotool search --sync --onlyvisible --name '^Tenka$' || ! kill -0 "$app"; then
            cat "$work/x11.log" >&2
            exit 1
        fi
        ;;
    wayland)
        # Weston uses the virtual X server, while the app only receives the Wayland socket.
        export WAYLAND_DISPLAY=wayland-tenka
        weston --backend=x11 --socket="$WAYLAND_DISPLAY" --no-config --idle-time=0 \
            --width=1024 --height=768 --log="$work/weston.log" &
        compositor=$!
        for _ in {1..100}; do
            if [[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]]; then break; fi
            sleep 0.1
        done
        if [[ ! -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]]; then cat "$work/weston.log"; exit 1; fi
        unset DISPLAY
        export WAYLAND_DEBUG=client
        for window in convert compare; do
            args=()
            if [[ "$window" == compare ]]; then args=(--compare en light); fi
            run_tenka "${args[@]}" >"$work/$window.log" 2>&1 &
            app=$!
            wait_for 'xdg_surface[@#][0-9]+\.ack_configure' "$work/$window.log"
            grep -qE 'xdg_toplevel[@#][0-9]+\.set_app_id\("io\.github\.yrmuq\.tenka"\)' "$work/$window.log"
            kill "$app"
            wait "$app" || true
            app=
        done
        if [[ "$package" == appimage ]]; then
            icon="$XDG_DATA_HOME/io.github.yrmuq.tenka/window-icon.png"
            grep -Fx "Icon=$icon" "$XDG_DATA_HOME/applications/io.github.yrmuq.tenka.desktop"
            cmp "$icon" assets/io.github.yrmuq.tenka.png
        fi
        ;;
    *) exit 2 ;;
esac
