#!/bin/sh
# Run on OOS after mounting the internal data volume. Publishes a verified runtime
# and an immutable release; leaves session selection and all mounts to the caller.
set -eu
umask 022
export LC_ALL=C
sdk=/tmp/makepad-rigol-sdk
mount=/mnt/makepad-data
base=$mount/makepad-dso
from=$sdk/opt/makepad-dso
triplet=usr/lib/aarch64-linux-gnu
loader=/lib/ld-linux-aarch64.so.1
assets=$sdk/src/makepad/widgets/resources
die() { printf '%s\n' "$*" >&2; exit 1; }
real_dir() { [ -d "$1" ] && [ ! -L "$1" ]; }
present() { [ -e "$1" ] || [ -L "$1" ]; }

[ "$#" -le 1 ] || die 'Usage: stage-rigol-runtime.sh [release-name]'
awk -v p="$mount" '$2==p && $3=="ext4" && $4 ~ /(^|,)rw(,|$)/ && $4 !~ /(^|,)noexec(,|$)/ {ok=1} END {exit !ok}' /proc/mounts ||
    die "Mount the internal ext4 data filesystem read-write and executable on $mount first"
real_dir "$mount" || die "Unexpected mount path: $mount"
for tool in makepad-dso dsoctl dso-stream; do
    [ -f "$from/$tool" ] && [ -x "$from/$tool" ] || die "Missing $from/$tool"
done
[ -r "$from/resources/instrument.splash" ] && [ -r "$assets/IBMPlexSans-Text.ttf" ] &&
    [ -d "$assets/icons" ] || die 'Missing Makepad resources in SDK'
digest=$(sha256sum "$from/makepad-dso") || exit 1
digest=${digest%% *}
name=${1:-dso-$(printf '%.12s' "$digest")}
case "$name" in ''|.*|*[!A-Za-z0-9._-]*) die 'Invalid release name';; esac
printf 'Release %s (%s)\n' "$name" "$digest"
for d in "$base" "$base/releases"; do
    if ! present "$d"; then mkdir -p "$d"; fi
    real_dir "$d" || die "Expected a real directory: $d"
done
work=$(mktemp -d "$base/.stage-XXXXXXXX")
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM
runtime=$base/runtime
release=$base/releases/$name

copy_to_runtime() {
    mkdir -p "$work/runtime/${1%/*}"
    cp -a "$sdk/$1" "$work/runtime/$1"
}
stage_runtime() {
    r=$work/runtime
    mkdir -p "$r/dev" "$r/proc" "$r/sys" "$r/tmp" "$r/run" "$r/opt/makepad-dso" \
        "$r/opt/oos-free-run" "$r/src/makepad" "$r/var/cache/fontconfig"
    chmod 1777 "$r/tmp"
    # Debian's architecture library directory contains both linked dependencies and
    # runtime-discovered Mesa, GBM, EGL, LLVM, PulseAudio, and OpenSSL providers.
    # Keep its soname chains and loader layout exactly as in the running SDK.
    ln -s usr/lib "$r/lib"
    ln -s usr/bin "$r/bin"
    for p in "$triplet" usr/lib/ld-linux-aarch64.so.1 usr/lib/os-release \
             usr/bin/env usr/bin/sh usr/bin/dash etc/ld.so.cache etc/ld.so.conf \
             etc/ld.so.conf.d etc/fonts usr/share/fonts usr/share/fontconfig \
             usr/share/glvnd usr/share/drirc.d usr/share/libdrm usr/share/libinput \
             usr/share/libwacom usr/share/X11 usr/share/common-licenses src/makepad/widgets/resources \
             opt/oos-free-run/oos-ui opt/oos-free-run/source.tar.gz; do
        copy_to_runtime "$p"
    done
    for p in etc/glvnd etc/ssl etc/ca-certificates.conf usr/share/ca-certificates \
             usr/local/share/ca-certificates usr/lib/ssl etc/gai.conf etc/host.conf \
             etc/hosts etc/resolv.conf etc/nsswitch.conf etc/passwd etc/group \
             etc/os-release etc/localtime usr/share/zoneinfo/Etc/UTC etc/pulse \
             usr/share/alsa usr/lib/udev usr/lib/locale usr/share/doc; do
        if present "$sdk/$p"; then copy_to_runtime "$p"; fi
    done
    chroot "$r" /usr/bin/env /bin/sh -c 'test -d /proc && test -d /tmp'
    for lib in libEGL.so.1 libGLESv2.so.2 libEGL_mesa.so.0 libgbm.so.1 \
               gbm/dri_gbm.so dri/panfrost_dri.so libssl.so.3 libinput.so.10; do
        chroot "$r" "$loader" --list "/$triplet/$lib" >/dev/null
    done
    # This companion's dry path exits before board discovery or acquisition, and
    # the newly staged root has zero device nodes. This also checks its static ABI.
    chroot "$r" /opt/oos-free-run/oos-ui --fpga-dry >/dev/null
    (
        cd "$r"
        find src/makepad/widgets/resources -type f > "$work/widgets.unsorted"
        sort "$work/widgets.unsorted" > "$work/widgets"
        if [ -n "$(find src/makepad/widgets/resources -type l -print)" ]; then
            die 'Expected self-contained widget resources'
        fi
        {
            sha256sum opt/oos-free-run/oos-ui opt/oos-free-run/source.tar.gz
            while IFS= read -r path; do sha256sum "$path"; done < "$work/widgets"
        } > .makepad-runtime-v1
        sha256sum -cs .makepad-runtime-v1
        (cd "$sdk" && sha256sum -cs "$r/.makepad-runtime-v1")
    )
}

if present "$runtime"; then
    real_dir "$runtime" && [ -f "$runtime/.makepad-runtime-v1" ] ||
        die "Existing runtime was not staged by this installer: $runtime"
    (cd "$runtime" && sha256sum -cs .makepad-runtime-v1)
    checking=$runtime
else
    printf 'Staging Debian runtime and acquisition companion\n'
    stage_runtime
    checking=$work/runtime
fi

candidate=$work/release
mkdir -p "$candidate/resources"
for tool in makepad-dso dsoctl dso-stream; do
    cp -p "$from/$tool" "$candidate/$tool"
done
cp -p "$from/resources/instrument.splash" "$candidate/resources/"
# Match the SDK's package-root mapping inside the chroot. Fonts and icons are
# shared by every release and checked by the runtime asset manifest.
ln -s /src/makepad/widgets "$candidate/resources/makepad_widgets"
[ -r "$checking/src/makepad/widgets/resources/IBMPlexSans-Text.ttf" ] ||
    die 'Missing shared widget resources'

(
    cd "$candidate"
    find makepad-dso dsoctl dso-stream resources -type f > "$work/files.unsorted"
    sort "$work/files.unsorted" > "$work/files"
    while IFS= read -r path; do sha256sum "$path"; done < "$work/files" > SHA256SUMS
    sha256sum -cs SHA256SUMS
    (cd "$from" && sha256sum -cs "$candidate/SHA256SUMS")
    printf '%s  makepad-dso\n' "$digest" > "$work/renderer.sha256"
    sha256sum -cs "$work/renderer.sha256"
)

# Verify all three ELF executables against the chosen Debian libraries before
# publication. Both the release and runtime are addressed inside one chroot;
# this works even if /opt/makepad-dso is empty or in use by a running release.
prefix=${checking#"$base"}
libs=$prefix/$triplet
for tool in makepad-dso dsoctl dso-stream; do
    chroot "$base" "$prefix$loader" --inhibit-cache --library-path "$libs:$libs/pulseaudio" \
        --list "${candidate#"$base"}/$tool" >/dev/null
done

if [ "$checking" != "$runtime" ]; then
    sync -f "$checking"
    mv -nT "$checking" "$runtime"
    [ ! -e "$checking" ] || die 'Another installer published the runtime; retry'
fi
if present "$release"; then
    real_dir "$release" && [ "$(readlink "$release/resources/makepad_widgets")" = /src/makepad/widgets ] &&
        [ -f "$release/SHA256SUMS" ] && cmp -s "$candidate/SHA256SUMS" "$release/SHA256SUMS" ||
        die "A different release already uses $name"
    (cd "$release" && sha256sum -cs SHA256SUMS)
else
    sync -f "$candidate"
    mv -nT "$candidate" "$release"
    [ ! -e "$candidate" ] || die 'Another installer published this release; retry'
fi
sync -f "$base"
printf 'Verified %s/runtime and %s\n' "$base" "$release"
