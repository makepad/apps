#!/bin/sh
# OOS BusyBox: attach the existing USB SDK and provide the kernel filesystems for chroot.
set -eu
image=/mnt/usb/makepad-rigol-sdk/sdk.ext2
root=/tmp/makepad-rigol-sdk
mounts=/proc/self/mountinfo

fail() { echo "mount-sdk: $*" >&2; exit 1; }
entry() {
    # mountinfo: device major:minor, filesystem root, filesystem type.
    awk -v dir="$1" '$5 == dir {for (i=7; i<=NF; i++) if ($i=="-") {print $3, $4, $(i+1); break}}' "$mounts"
}
clear_below() {
    # A mount here would hide a filesystem already mounted on a child directory.
    awk -v path="$1/" 'index($5,path)==1 {found=1} END {exit found}' "$mounts" ||
        fail "existing nested mount below $1"
}
ensure_directory() {
    [ ! -L "$1" ] || fail "refusing symlink $1"
    if [ ! -d "$1" ]; then mkdir "$1" || fail "cannot create $1"; fi
}
same_file() {
    first=$(stat -Lc '%d:%i' "$1") || return 1
    second=$(stat -Lc '%d:%i' "$2") || return 1
    [ "$first" = "$second" ]
}

[ "$(id -u)" = 0 ] || fail "run as root on OOS"
[ -r "$mounts" ] || fail "cannot inspect active mounts"
[ -f "$image" ] || fail "missing USB SDK image $image"
# A directory created atomically also works on BusyBox builds without flock.
lock=/tmp/makepad-rigol-sdk.mounting
(umask 077 && mkdir "$lock") || fail "another mount is running or left $lock"
trap 'rmdir "$lock"' EXIT
trap 'exit 1' HUP INT TERM
ensure_directory "$root"
existing=$(entry "$root")
if [ -n "$existing" ]; then
    set -- $existing
    [ "$#" = 3 ] && [ "$2" = / ] || fail "unexpected mount at $root"
    case "$3" in ext2|ext4) ;; *) fail "unexpected filesystem at $root: $3";; esac
    info=/sys/dev/block/$1/loop
    [ -r "$info/backing_file" ] || fail "$root is not a loop-mounted SDK image"
    backing=$(cat "$info/backing_file")
    [ -f "$backing" ] && same_file "$image" "$backing" &&
        [ "$(cat "$info/offset")" = 0 ] && [ "$(cat "$info/sizelimit")" = 0 ] ||
        fail "a different image or loop range is mounted at $root"
else
    clear_below "$root"
    [ -z "$(ls -A "$root")" ] || fail "unmounted directory $root is not empty"
    for info in /sys/block/loop*/loop/backing_file; do
        [ -r "$info" ] || continue
        backing=$(cat "$info")
        if [ -f "$backing" ] && same_file "$image" "$backing"; then
            fail "$image is already attached at $info; inspect that loop before mounting"
        fi
    done
    loop=$(losetup -f) || fail "no available loop device"
    losetup "$loop" "$image" || fail "could not attach $image to $loop"
    if ! mount -t ext2 "$loop" "$root"; then
        losetup -d "$loop"
        fail "could not mount $image"
    fi
fi

for name in dev sys proc; do
    dst=$root/$name
    ensure_directory "$dst"
    existing=$(entry "$dst")
    if [ -n "$existing" ]; then
        set -- $existing
        [ "$#" = 3 ] && [ "$2" = / ] || fail "a different mount occupies $dst"
        if [ "$name" = proc ]; then
            [ "$3" = proc ] || fail "a different filesystem occupies $dst"
        else
            same_file "/$name" "$dst" || fail "a different mount occupies $dst"
        fi
        continue
    fi
    clear_below "$dst"
    mount -o bind "/$name" "$dst"
done
echo "SDK ready at $root"
