#!/bin/sh
# Current (late-profile) firmware only. Run after installing the new release,
# before 'dso-boot try NAME'. This does not select or start any release.
# restore returns the late settings files to regular files for the old supervisor.
set -eu
umask 077
cfg=/oos/makepad-dso
base=/mnt/makepad-data/makepad-dso
view=/tmp/makepad-runtime/opt/makepad-dso
saved=$cfg/power-on
runtime=$base/runtime/etc/makepad-dso
fail() { echo "migrate-rigol-startup: $*" >&2; exit 1; }
[ -d "$base/releases" ] && [ -d "$base/runtime/etc" ] && [ -d "$cfg" ] || fail "mount the DSO data and OOS partitions first"
name=${2-}
case "${1-}" in
  install)
    case "$name" in ''|[-.]*|*[!a-zA-Z0-9._-]*) fail "expected the verified new release name";; esac
    [ -r "$base/releases/$name/SHA256SUMS" ] && [ -x "$base/releases/$name/makepad-dso" ] || fail "new release unavailable"
    (cd "$base/releases/$name" && sha256sum -c SHA256SUMS >/dev/null) || fail "invalid new release checksum manifest"
    ;;
  restore) [ -d "$saved" ] || fail "no original profile backup";;
  *) fail "use install NEW_RELEASE or restore";;
esac
lock=/tmp/makepad-dso.power-on-migration-lock
mkdir "$lock" || fail "another migration owns $lock"
trap 'rmdir "$lock"' EXIT
trap 'exit 1' HUP INT TERM
copy_atomic() {
    tmp="$2.new.$$"
    [ ! -e "$tmp" ] && [ ! -L "$tmp" ] || fail "temporary file exists: $tmp"
    cp "$1" "$tmp" && cmp -s "$1" "$tmp" && mv -f "$tmp" "$2"
}
check_link() {
    [ -L "$1" ] && [ "$(readlink "$1")" = "$2" ]
}
link_atomic() {
    check_link "$2" "$1" && return 0
    ln -s "$1" "$2.new.$$" && mv -f "$2.new.$$" "$2"
}
if [ "$1" = restore ]; then
    for kind in scpi splash; do
        file=startup.$kind
        [ ! -e "$runtime/$file" ] || cmp -s "$runtime/$file" "$saved/$file" || fail "runtime $file was edited"
        if [ -e "$cfg/$file" ] || [ -L "$cfg/$file" ]; then
            check_link "$cfg/$file" "$view/.makepad-late-$file" || cmp -s "$cfg/$file" "$saved/$file" || fail "$cfg/$file was edited"
        fi
    done
    for kind in scpi splash; do
        file=startup.$kind
        [ ! -f "$saved/$file" ] || copy_atomic "$saved/$file" "$cfg/$file"
        rm -f "$runtime/$file"
    done
    sync
    echo "Restored original late profiles; backups remain in $saved"
    exit 0
fi
if [ ! -d "$saved" ]; then
    stage=$(mktemp -d "$cfg/.power-on-XXXXXXXX")
    for kind in scpi splash; do
        file=startup.$kind
        [ ! -L "$cfg/$file" ] || fail "unexpected preexisting profile link"
        [ ! -e "$cfg/$file" ] || { [ -f "$cfg/$file" ] && copy_atomic "$cfg/$file" "$stage/$file"; }
    done
    mv "$stage" "$saved"
fi
mkdir -p "$saved/early-releases" "$runtime"
: > "$saved/early-releases/$name"
for kind in scpi splash; do
    file=startup.$kind
    [ -f "$saved/$file" ] || continue
    if ! check_link "$cfg/$file" "$view/.makepad-late-$file"; then
        cmp -s "$cfg/$file" "$saved/$file" || fail "profile $file changed since the backup; reconcile before migrating"
    fi
    for release in "$base"/releases/*; do
        [ -r "$release/SHA256SUMS" ] || continue
        alias="$release/.makepad-late-$file"
        if [ -e "$saved/early-releases/${release##*/}" ]; then
            if [ -L "$alias" ]; then check_link "$alias" "$saved/$file" || fail "unexpected $alias"; rm "$alias"; fi
            [ ! -e "$alias" ] || fail "unexpected $alias"
        else
            if [ -e "$alias" ] || [ -L "$alias" ]; then check_link "$alias" "$saved/$file" || fail "unexpected $alias"
            else ln -s "$saved/$file" "$alias"; fi
        fi
    done
    copy_atomic "$saved/$file" "$runtime/$file"
    sync
    link_atomic "$view/.makepad-late-$file" "$cfg/$file"
done
sync
echo "Prepared early startup for $name; original presets in $saved"
