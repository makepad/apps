#!/bin/sh
# Publish the active verified release and the two data endpoints inside the worker.
# The host's private preferences, tokens, and general control socket stay in its runtime.
set -eu
runtime=/tmp/makepad-runtime
worker=/mnt/makepad-node/rootfs
release=$runtime/opt/makepad-dso
sockets=$runtime/tmp/makepad-dso-0
dest=$worker/run/makepad-instrument
[ -f /oos/makepad-dso/node.enabled ] && [ -d "$worker/opt/makepad/resources/makepad_widgets" ]
mkdir -p "$dest/resources" "$worker/opt/makepad-dso"
# The ARM release embeds this absolute package root.
if [ ! -e "$worker/opt/makepad-dso/resources" ] && [ ! -L "$worker/opt/makepad-dso/resources" ]; then
    ln -s /run/makepad-instrument/resources "$worker/opt/makepad-dso/resources"
fi
launch=$(mktemp "$dest/launch.XXXXXX")
cat > "$launch"
chmod 755 "$launch"
mv "$launch" "$dest/launch"
chown 0:1701 "$dest"
chmod 750 "$dest"
# The root-owned helper alone opens matching external USB devices. The worker
# user's separate local compositor receives input while the HDMI sink is active.
broker="$worker/opt/makepad/bin/rigol-usb-seat.py"
if [ -f "$broker" ] && [ ! -L "$broker" ] && [ "$(stat -c '%u:%a' "$broker")" = 0:644 ] && [ -x "$worker/usr/bin/python3" ]; then
    chroot "$worker" /usr/bin/python3 -I /opt/makepad/bin/rigol-usb-seat.py </dev/null >/dev/null 2>&1 &
fi
if [ ! -e "$dest/resources/makepad_widgets" ] && [ ! -L "$dest/resources/makepad_widgets" ]; then
    ln -s /opt/makepad/resources/makepad_widgets "$dest/resources/makepad_widgets"
fi
publish() {
    src=$1
    dst=$2
    [ ! -L "$dst" ] || return 1
    if [ -e "$dst" ]; then
        [ "$(stat -Lc '%d:%i' "$src")" != "$(stat -Lc '%d:%i' "$dst")" ] || return 0
        if awk -v p="$dst" '$5==p { found=1 } END { exit !found }' /proc/self/mountinfo; then
            # A live viewer pins its old executable. Its mapping can outlive this
            # bind while new launches and reconnects use the new generation.
            umount -l "$dst"
        fi
    fi
    touch "$dst"
    mount -o bind "$src" "$dst"
    mount -o remount,bind,ro,nosuid,nodev "$dst"
}
publish "$release/makepad-dso" "$dest/makepad-dso"
# The instrument's boot supervisor uses pidof makepad-dso to detect an owner
# of the acquisition hardware. A separate bind gives the Wayland viewer its
# own executable name in /proc even on the original supervisor.
publish "$release/makepad-dso" "$dest/dso-viewer"
publish "$release/dsoctl" "$dest/dsoctl"
publish "$release/resources/instrument.splash" "$dest/resources/instrument.splash"
register() {
    chroot "$worker" /usr/bin/setpriv --reuid=1701 --regid=1701 --groups=1702 --no-new-privs --reset-env /bin/sh -c '
        dir="$HOME/.makepad/offscreen/wm"; mkdir -p "$dir"
        file="$dir/wayland_apps.txt"
        grep -Eq "^[[:space:]]*dso[[:space:]]*\|" "$file" 2>/dev/null || printf "\n%s\n" "dso | Makepad DSO | | /run/makepad-instrument/launch" >>"$file"
    '
}
register
# The UI recreates its UNIX sockets on restart. Check all four inodes in one
# system call per path and bind again only when a new generation is ready.
seen=
while [ -d "/proc/$DSO_NETWORK_PID" ]; do
    generation=$(stat -Lc '%d:%i' "$release/makepad-dso" "$sockets/stream.sock" "$sockets/screen.sock" "$sockets/viewer.sock" 2>/dev/null) || generation=
    if [ -n "$generation" ] && [ "$generation" != "$seen" ]; then
        publish "$release/makepad-dso" "$dest/makepad-dso"
        publish "$release/makepad-dso" "$dest/dso-viewer"
        publish "$release/dsoctl" "$dest/dsoctl"
        publish "$release/resources/instrument.splash" "$dest/resources/instrument.splash"
        for endpoint in stream screen viewer; do
            src=$sockets/$endpoint.sock
            chgrp 1701 "$src"
            chmod 660 "$src"
            publish "$src" "$dest/$endpoint.sock"
        done
        seen=$generation
    fi
    sleep 3
done
