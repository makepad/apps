#!/bin/sh
# A window on the worker's existing private compositor, displaying the physical acquisition.
set -eu
: "${XDG_RUNTIME_DIR:=/run/user/1701}" "${WAYLAND_DISPLAY:=wayland-wm-0}"
export XDG_RUNTIME_DIR WAYLAND_DISPLAY MAKEPAD_HAL_BACKEND=gl MAKEPAD_APP_ID=dso
unset DISPLAY EGL_PLATFORM MAKEPAD_HIDE_WINDOWS MAKEPAD MAKEPAD_DSO_PANEL MAKEPAD_DSO_LEDS MAKEPAD_DSO_ADDR
cd /run/makepad-instrument
set -- --linux-backend=wayland --stream-socket "$PWD/stream.sock" --screen-socket "$PWD/screen.sock"
if [ -S "$PWD/viewer.sock" ]; then set -- "$@" --control-socket "$PWD/viewer.sock"; fi
exec ./dso-viewer "$@"
