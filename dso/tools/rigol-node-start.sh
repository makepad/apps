#!/bin/sh
# Host bootstrap for the operator-provisioned worker. The supervisor and jobs
# run as the dedicated worker user, with access to the render node and encoder.
set -eu
[ -f /oos/makepad-dso/node.enabled ] || exit 0
root=/mnt/makepad-node/rootfs
[ -x "$root/usr/bin/setpriv" ] && [ -x "$root/opt/makepad/bin/node-services" ]
# Older boot images remount the entire backing superblock. Use the shipped
# helper for this boot only when the original matches the known older version.
if [ "$(sha256sum /bin/dso-storage | cut -d' ' -f1)" = ea13bb349ce2ff20029eb0203e5b6d13916cec3f33ff2d415c28a7ebc047d4c8 ]; then
    copy=/mnt/makepad-node/setup/dso-storage
    [ "$(sha256sum "$copy" | cut -d' ' -f1)" = beadf82896e66824ddff98529a7303ea9b03bdd862d1c417adea9c149b82f9a1 ] || exit 1
    mount -o bind "$copy" /bin/dso-storage
    mount -o remount,bind,ro /bin/dso-storage
fi
for fs in dev proc sys; do
    if ! awk -v p="$root/$fs" '$2==p { mounted=1 } END { exit !mounted }' /proc/mounts; then
        mount -o bind "/$fs" "$root/$fs"
    fi
done
# Give Terminal its own PTYs in the worker, including a private ptmx. This
# mount lives below its /dev bind and never changes the host session's tty.
if ! awk -v p="$root/dev/pts" '$2==p { mounted=1 } END { exit !mounted }' /proc/mounts; then
    mount -t devpts -o newinstance,nosuid,noexec,ptmxmode=0666,mode=0620,gid=5 devpts "$root/dev/pts"
fi
if [ ! -L "$root/dev/ptmx" ] && ! awk -v p="$root/dev/ptmx" '$2==p { mounted=1 } END { exit !mounted }' /proc/mounts; then
    mount -o bind "$root/dev/pts/ptmx" "$root/dev/ptmx"
fi
for sysdev in /sys/class/drm/renderD* /sys/class/video4linux/video*; do
    dev=
    case "$sysdev" in
        */renderD*) [ "$(basename "$(readlink -f "$sysdev/device/driver")")" != panfrost ] || dev="/dev/dri/${sysdev##*/}";;
        */video*) [ "$(cat "$sysdev/name" 2>/dev/null)" != rockchip,rk3399-vpu-enc ] || dev="/dev/${sysdev##*/}";;
    esac
    [ -z "$dev" ] || { chgrp 1702 "$dev" && chmod 660 "$dev"; }
done
cd /
exec chroot "$root" /usr/bin/setpriv --reuid=1701 --regid=1701 --groups=1702 --no-new-privs --reset-env \
    /usr/bin/env PATH=/opt/makepad/bin:/opt/rust/bin:/usr/local/bin:/usr/bin:/bin \
    XDG_RUNTIME_DIR=/run/user/1701 MAKEPAD_LAN=1 MAKEPAD_HAL_BACKEND=gl EGL_PLATFORM=surfaceless \
    /opt/makepad/bin/node-services
