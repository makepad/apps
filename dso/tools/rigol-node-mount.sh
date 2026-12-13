#!/bin/sh
# Expose only the worker's directory writable while DSO's release mount stays read-only.
set -eu
backing=/mnt/makepad-data
node=/mnt/makepad-node
/bin/dso-storage mount
if awk -v mount="$node" '$2==mount { found=1 } END { exit !found }' /proc/mounts; then
    [ "$(stat -c '%d:%i' "$node")" = "$(stat -c '%d:%i' "$backing/makepad-node")" ] || exit 1
    exit 0
fi
[ ! -L "$backing/makepad-node" ] && [ ! -L "$node" ]
mkdir -p "$node"
[ -z "$(ls -A "$node")" ]
/bin/dso-storage writable
trap 'mount -o remount,bind,ro,nosuid,nodev,noatime "$backing"' EXIT
mkdir -p "$backing/makepad-node"
mount -o bind "$backing/makepad-node" "$node"
