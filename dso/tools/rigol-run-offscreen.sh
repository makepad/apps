#!/bin/sh
set -eu
export USER=rigol LOGNAME=rigol
export HOME="/home/$USER"
export PATH=/opt/makepad/bin:/opt/rust/bin:/usr/local/bin:/usr/bin:/bin
export XDG_RUNTIME_DIR=/run/user/1701
export MAKEPAD_HOME="$HOME/.makepad/offscreen"
export MAKEPAD_FLEET_DIR="$HOME/.makepad/fleet"
export MAKEPAD_WM_DESK_LINK_CONF="$MAKEPAD_HOME/wm/desk-link.conf"
export MAKEPAD_HAL_BACKEND=gl MAKEPAD_HIDE_WINDOWS=1 EGL_PLATFORM=surfaceless
export MAKEPAD_WM_DESK_LINK_FOREGROUND_ONLY=1
export MAKEPAD_WM_WAYLAND_LISTEN=1 MAKEPAD_WM_SIMPLE_COMPOSITOR=1
export MAKEPAD_WM_HDMI_INPUT=1
export MAKEPAD_WM_INSTRUMENT_FRAME=1
export MAKEPAD_WM_WAYLAND_APPS=terminal,files,calculator,notes,image,task
export MAKEPAD_MUTE=1 MAKEPAD_WM_NO_WARM=1 MAKEPAD_WM_PORTAL=0
export MAKEPAD_WM_SOCKET="$XDG_RUNTIME_DIR/wm-offscreen.sock"
unset DISPLAY WAYLAND_DISPLAY MAKEPAD_STUDIO_HTTP STUDIO_HOST MAKEPAD MAKEPAD_RIGOL_MPP_AUTO MAKEPAD_RIGOL_PANEL_LEASE
cd /opt/makepad
echo $$ >"$XDG_RUNTIME_DIR/wm-offscreen.pid"
exec /usr/bin/flock -F -s "$XDG_RUNTIME_DIR/gpu-job.lock" /usr/bin/nice -n 8 /opt/makepad/bin/makepad-app-wm --window "${MAKEPAD_WM_OFFSCREEN_SIZE:-1920x1080@1}" "$@"
