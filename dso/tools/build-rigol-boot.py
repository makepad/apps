#!/usr/bin/env python3
"""Rebuild the installed DHO924S OOS image with the Makepad DSO startup manager.

Provide the v0.1.14 OOS source checkout and its host-built oos-update executable.
--image-only emits a verified boot image for signing with oos-update elsewhere.
A fixed --stamp makes identical inputs reproducible. No device is opened.
"""
import argparse
import datetime
import gzip
import hashlib
from pathlib import Path
import re
import runpy
import stat
import struct
import subprocess
import sys
import tempfile

BASE_SHA256 = "c836ae229ae8e524c775adfa45c5f87a4617627eecff40b99acc189c9ed65150"
BASE_SIZE = 47085568
BUILD = "etc/oos-build"
RCS = "etc/rcS"
INIT = "init"
TRAILER = "TRAILER!!!"
STOCK = b"""[ -x /bin/oos-ui ] && (setsid sh -c 'while [ ! -e /tmp/oos-ui.off ]; do /bin/oos-ui $(cat /tmp/oos-ui.args) >> /tmp/oos-ui.log 2>&1; sleep 2; done' < /dev/null > /dev/null 2>&1 &)"""
# Match the first oos.kexec word as the installed updater does, including comma-separated flags.
KEXEC = b'''dso_kexec=0
for arg in $(cat /proc/cmdline); do
    case "$arg" in
        oos.kexec=*)
            case ",${arg#oos.kexec=}," in *,install,*) dso_kexec=1;; esac
            break;;
    esac
done'''
SPLASH = KEXEC + b'''
if [ "$dso_kexec" = 0 ]; then
    /bin/dso-splash < /dev/null > /tmp/dso-splash.log 2>&1 &
    echo "$!" > /tmp/dso-splash.pid
fi'''
EARLY_ONESHOT = KEXEC + b'''
if [ "$dso_kexec" = 1 ]; then
    /bin/oos-oneshot
fi'''
MOUNT_DATA = b"/bin/oos-mount-data > /tmp/oos-data.log 2>&1"
# The vendor's original, pre-mount oneshot waited for the card. On ordinary
# boots our policy needs the settings partition mounted *before* that decision.
# Wait for enumeration only. The original mount helper alone checks geometry
# and filesystem and makes its single mount attempt.
WAIT_DATA = b'''if [ "$dso_kexec" = 0 ]; then
    dso_wait=0
    while [ ! -b /dev/mmcblk0p1 ] || [ ! -r /sys/class/block/mmcblk0p1/start ] || [ ! -r /sys/class/block/mmcblk0p1/size ]; do
        if [ "$dso_wait" -eq 50 ]; then
            echo "makepad: OOS data partition unavailable after 10 seconds" > /dev/kmsg
            break
        fi
        sleep 0.2
        dso_wait=$((dso_wait + 1))
    done
fi'''
COLD_POLICY = WAIT_DATA + b"\n" + MOUNT_DATA + b'''
dso_recovery=0
if [ "$dso_kexec" = 0 ]; then
    # A repeated trial can restore recovery immediately in 'oos-update boot'.
    if grep -Eq '^trial [1-9][0-9]*$' /oos/update/state 2>/dev/null; then
        dso_recovery=1
        pid=$(cat /tmp/dso-splash.pid 2>/dev/null)
        case "$pid" in
            ''|*[!0-9]*) ;;
            *)
                if [ "$(cat /proc/$pid/comm 2>/dev/null)" = dso-splash ]; then
                    kill "$pid" 2>/dev/null
                    for n in 1 2 3 4 5 6 7 8 9 10; do
                        [ "$(cat /proc/$pid/comm 2>/dev/null)" = dso-splash ] || break
                        sleep 0.1
                    done
                fi;;
        esac
    fi
    /bin/dso-boot-retries begin >> /tmp/dso-boot-retries.log 2>&1 || /bin/oos-oneshot
fi'''
BANNER = b"/bin/oos-info | tee /dev/tty1 > /dev/kmsg"
PANEL_OUTPUT = b'''if [ "$dso_kexec" = 1 ] || [ "$dso_recovery" = 1 ] || [ -s /tmp/oos-update.notice ]; then
    ''' + BANNER + b'''
else
    /bin/oos-info > /dev/kmsg
fi'''
START = b'''if [ "$dso_kexec" = 1 ] || [ "$dso_recovery" = 1 ] || [ -s /tmp/oos-update.notice ]; then
    ''' + STOCK + b'''
else
    (setsid /bin/dso-boot run < /dev/null >> /tmp/dso-boot.log 2>&1 &)
fi'''
WATCH = b"""[ -x /bin/oos-update ] && (setsid sh -c '/bin/oos-update watch --status /tmp/oos-boot.status >> /tmp/oos-update.log 2>&1' < /dev/null > /dev/null 2>&1 &)"""
WATCH_POLICY = b'''if [ "$dso_kexec" = 1 ]; then
    ''' + WATCH + b'''
else
    ''' + WATCH.replace(b"/bin/oos-update watch", b"/bin/dso-boot-retries watch") + b'''
fi'''


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def entries(raw):
    """Read a single newc archive without extracting files, symlinks or device nodes."""
    offset = 0
    members = {}
    while True:
        header = raw[offset:offset + 110]
        require(len(header) == 110 and header[:6] == b"070701", "expected a newc CPIO header")
        fields = tuple(int(header[n:n + 8], 16) for n in range(6, 110, 8))
        name_end = offset + 110 + fields[11]
        name_bytes = raw[offset + 110:name_end]
        require(name_bytes.endswith(b"\0") and b"\0" not in name_bytes[:-1], "invalid CPIO name")
        name = name_bytes[:-1].decode("utf-8")
        data_start = (name_end + 3) & ~3
        data_end = data_start + fields[6]
        end = (data_end + 3) & ~3
        require(end <= len(raw) and name not in members, f"truncated or duplicate member: {name!r}")
        members[name] = (fields, raw[data_start:data_end], raw[offset:end])
        if name == TRAILER:
            require(not any(raw[end:]), "unexpected data after original CPIO trailer")
            return members
        offset = end


def put_member(name, fields, data):
    name_bytes = name.encode() + b"\0"
    f = list(fields)
    f[6], f[11] = len(data), len(name_bytes)
    prefix = b"070701" + b"".join(f"{n:08x}".encode() for n in f) + name_bytes
    return prefix + bytes(-len(prefix) % 4) + data + bytes(-len(data) % 4)


def replace_line(script, line, replacement):
    original = line + b"\n"
    lines = script.splitlines(keepends=True)
    require(lines.count(original) == 1, f"missing or ambiguous line: {line!r}")
    lines[lines.index(original)] = replacement + b"\n"
    return b"".join(lines)


def serial_console(tree, cmdline, read_bootargs):
    """Blank only console=tty0 in /chosen/bootargs and the matching header.

    Equal-length whitespace keeps every FDT/RSCE offset and all other bytes.
    tty1 remains available for explicit updater notices and the rescue shell.
    """
    words = cmdline.split()
    require([word for word in words if word.startswith("console=")] ==
            ["console=tty0", "console=ttyS2,115200n8"], "unexpected kernel console configuration")
    value = cmdline.encode("ascii") + b"\0"
    quiet = re.sub(rb"(?<!\S)console=tty0(?=\s)", b" " * len(b"console=tty0"), value)
    require(quiet != value and len(quiet) == len(value), "no exact panel console token")
    require(read_bootargs(tree) == cmdline and tree.count(value) == 1,
            "expected unique header command line in DT /chosen/bootargs")
    updated = tree.replace(value, quiet)
    cmdline = quiet[:-1].decode("ascii")
    require(read_bootargs(updated) == cmdline, "modified DT bootargs failed upstream readback")
    return updated, cmdline


def verify_splash(elf):
    """The early DRM client has to run before external libraries or storage exist."""
    require(len(elf) >= 64 and elf[:7] == b"\x7fELF\x02\x01\x01" and
            struct.unpack_from("<HH", elf, 16) in ((2, 183), (3, 183)), "expected a 64-bit AArch64 Linux ELF splash")
    phoff, = struct.unpack_from("<Q", elf, 32)
    entsize, count = struct.unpack_from("<HH", elf, 54)
    require(entsize == 56 and count and phoff + entsize * count <= len(elf), "invalid ELF program headers")
    executable = False
    for pos in range(phoff, phoff + entsize * count, entsize):
        tag, flags, off, _, _, size, _, _ = struct.unpack_from("<IIQQQQQQ", elf, pos)
        require(off + size <= len(elf) and tag != 3, "invalid or dynamically linked splash ELF")
        if tag == 1 and flags & 1:
            executable = True
        if tag == 2:
            require(size % 16 == 0, "invalid dynamic segment in splash ELF")
            for dynamic_tag, _ in struct.iter_unpack("<qQ", elf[off:off + size]):
                if dynamic_tag == 0:
                    break
                require(dynamic_tag != 1, "splash has shared-library dependencies")
    require(executable, "splash ELF has no executable load segment")


def file_mode(path):
    return 0o644 if path in ("root/AGENTS.md", "etc/motd") else 0o755


def rebuild_ramdisk(compressed, additions, stamp):
    old = entries(gzip.decompress(compressed))
    for path in (INIT, RCS, BUILD):
        fields = old[path][0]
        require(stat.S_ISREG(fields[1]) and fields[4] == 1, f"{path} must be a regular, singly-linked file")
    require(not old.keys() & additions.keys(), "Makepad boot files are already in the base image")
    base_id, kernel = old[BUILD][1].decode().strip().split(" kernel ", 1)
    require(stamp > base_id and re.fullmatch(r"[A-Za-z0-9._+\-]+", kernel), "invalid kernel or older build timestamp")
    build_id = f"{stamp} Makepad-DSO kernel {kernel}"
    mount_tmp = b"mount -t tmpfs tmp /tmp"
    init = replace_line(old[INIT][1], mount_tmp, mount_tmp + b"\n" + SPLASH)
    rcs = old[RCS][1]
    for line, replacement in [(b"/bin/oos-oneshot", EARLY_ONESHOT), (MOUNT_DATA, COLD_POLICY),
                              (BANNER, PANEL_OUTPUT), (STOCK, START), (WATCH, WATCH_POLICY)]:
        rcs = replace_line(rcs, line, replacement)
    # Enforce cold/kexec dispatch around the single vendor mount before packaging.
    position = 0
    for step in (EARLY_ONESHOT, WAIT_DATA, MOUNT_DATA, b"/bin/dso-boot-retries begin",
                 b"/bin/oos-update boot >>", b"/bin/oos-board early $ST"):
        require(rcs.count(step) == 1 and rcs.find(step, position) >= 0,
                f"missing, duplicated or out-of-order boot step: {step!r}")
        position = rcs.index(step, position) + len(step)
    replacements = {INIT: init, RCS: rcs, BUILD: (build_id + "\n").encode()}
    for path, contents in {INIT: init, RCS: rcs, **additions}.items():
        if path == "bin/dso-splash":
            verify_splash(contents)
        elif file_mode(path) == 0o644:
            require(contents.strip() and b"\x00" not in contents, f"expected text for {path}")
        else:
            require(contents.split(b"\n", 1)[0] in (b"#!/bin/sh", b"#!/bin/busybox sh") and b"\x00" not in contents,
                    f"expected a shell script for {path}")
            subprocess.run(["/bin/sh", "-n"], input=contents, check=True)

    records = bytearray()
    for name, (fields, _, original) in old.items():
        if name == TRAILER:
            break
        records.extend(put_member(name, fields, replacements[name]) if name in replacements else original)
    inode = max(fields[0] for fields, _, _ in old.values())
    for name, contents in additions.items():
        inode += 1
        fields = list(old[RCS][0])
        fields[0], fields[1] = inode, stat.S_IFREG | file_mode(name)
        records.extend(put_member(name, fields, contents))
    records.extend(old[TRAILER][2])
    records.extend(bytes(-len(records) % 512))
    result = gzip.compress(bytes(records), compresslevel=9, mtime=0)
    return result, old, replacements, build_id, kernel


def verify_contents(old, replacements, additions, compressed):
    actual = entries(gzip.decompress(compressed))
    require(actual.keys() == old.keys() | additions.keys(), "CPIO membership changed unexpectedly")
    require(list(actual) == [*list(old)[:-1], *additions, TRAILER], "CPIO order changed unexpectedly")
    for name, (fields, _, record) in old.items():
        if name in replacements:
            require(actual[name][2] == put_member(name, fields, replacements[name]), f"{name}: replacement mismatch")
        else:
            require(actual[name][2] == record, f"{name}: existing CPIO record changed")
    for name, contents in additions.items():
        fields, got, _ = actual[name]
        require(got == contents and fields[1:5] == (stat.S_IFREG | file_mode(name), 0, 0, 1),
                f"{name}: contents, mode or ownership mismatch")


def assemble(args):
    source = args.oos_source.resolve()
    original = args.original.read_bytes()
    require(len(original) == BASE_SIZE and sha(original) == BASE_SHA256,
            f"expected the {BASE_SIZE}-byte installed OOS backup, SHA-256 {BASE_SHA256}")
    # Reuse upstream's loader checks, Rockchip SHA-1 and boot image writer.
    sys.dont_write_bytecode = True
    boot = runpy.run_path(str(source / "boot/oos-bootimg.py"))
    _, kernel, ramdisk, second = boot["parts"](original)
    page, id_offset = boot["PAGE"], boot["ID_OFFSET"]
    require(original[id_offset:id_offset + 32] == boot["image_id"](original[:page], kernel, ramdisk, second),
            "invalid loader ID on base image")
    devices = boot["rsce_entries"](second)
    require(len(devices) == 1 and devices[0][0] == "rk-kernel.dtb", "unexpected RSCE container")
    name = original[48:64].split(b"\0")[0].decode()
    cmdline = original[64:576].split(b"\0")[0].decode()
    tree = devices[0][1]
    if not args.keep_panel_console:
        tree, cmdline = serial_console(tree, cmdline, boot["dtb_bootargs"])
    require(second.count(devices[0][1]) == 1, "unexpected DT placement in RSCE")
    expected_second = second.replace(devices[0][1], tree)
    kit = Path(__file__).resolve().parent
    sources = {"bin/dso": kit / "dso", "root/AGENTS.md": kit / "rigol-agent-guide.md", "etc/motd": kit / "rigol-motd",
               "bin/dso-boot": args.dso_boot, "bin/dso-storage": args.dso_storage,
               "bin/dso-boot-retries": args.dso_boot_retries, "bin/dso-splash": args.dso_splash}
    additions = {path: source.read_bytes() for path, source in sources.items()}
    ramdisk, old, replacements, build_id, release = rebuild_ramdisk(ramdisk, additions, args.stamp)
    image = boot["build"](kernel, tree, ramdisk, name=name, cmdline=cmdline)
    _, checked_kernel, checked_ramdisk, checked_second = boot["parts"](image)
    require(checked_kernel == kernel and checked_second == expected_second, "unexpected kernel or RSCE change")
    expected_header = bytearray(original[:page])
    expected_header[64:576] = cmdline.encode("ascii").ljust(512, b"\0")
    struct.pack_into("<I", expected_header, 16, len(checked_ramdisk))
    expected_header[id_offset:id_offset + 32] = boot["image_id"](expected_header, kernel, checked_ramdisk, checked_second)
    require(image[:page] == expected_header, "unexpected boot header or Rockchip loader ID")
    verify_contents(old, replacements, additions, checked_ramdisk)

    dest = args.output_dir.resolve()
    outputs = {(dest / "makepad-dso.img").resolve(), (dest / "makepad-dso.oosupd").resolve()}
    inputs = {p.resolve() for p in (args.original, *sources.values())}
    require(inputs.isdisjoint(outputs), "output paths must be separate from the supplied image and scripts")
    dest.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest) as tmp:
        img = Path(tmp) / "makepad-dso.img"
        pkg = Path(tmp) / "makepad-dso.oosupd"
        img.write_bytes(image)
        if not args.image_only:
            key = args.key or source / "keys/community-signing.key"
            subprocess.run([args.oos_update, "pack", "--image", img, "--build", build_id, "--kernel", release,
                            "--key", key, "--out", pkg], check=True)
            subprocess.run([args.oos_update, "verify", pkg], check=True)
        img.replace(dest / img.name)
        if not args.image_only:
            pkg.replace(dest / pkg.name)
    print(f"build: {build_id}\nimage: {sha(image)}  {dest / img.name} ({len(image)} bytes)")
    print(f"kernel: {sha(kernel)}\nRSCE: {sha(checked_second)}\nbootargs: {' '.join(cmdline.split())}")
    print(f"ramdisk: verified {len(old) - len(replacements) - 1} unchanged archive records, "
          f"{len(replacements)} replacements and {len(additions)} Makepad additions")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--oos-source", type=Path, required=True, help="v0.1.14 OOS checkout")
    ap.add_argument("--original", type=Path, required=True, help="installed OOS recovery image (logical image length)")
    ap.add_argument("--dso-boot", type=Path, required=True)
    ap.add_argument("--dso-storage", type=Path, required=True)
    ap.add_argument("--dso-boot-retries", type=Path, required=True, help="cold boot retry policy script")
    ap.add_argument("--dso-splash", type=Path, required=True, help="static AArch64 Makepad DRM splash executable")
    ap.add_argument("--output-dir", type=Path, required=True)
    ap.add_argument("--stamp", default=datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%d-%H%M%S"),
                    help="UTC build timestamp YYYYMMDD-HHMMSS; defaults to now")
    ap.add_argument("--oos-update", default="oos-update", help="host executable for official package signing and verification")
    ap.add_argument("--key", type=Path, help="OOS signing key; defaults to the OOS community signing key")
    ap.add_argument("--image-only", action="store_true", help="emit only the image; package separately with oos-update")
    ap.add_argument("--keep-panel-console", action="store_true",
                    help="keep original kernel messages on the panel as well as serial (default: serial only)")
    args = ap.parse_args()
    try:
        require(re.fullmatch(r"\d{8}-\d{6}", args.stamp), "invalid build timestamp")
        datetime.datetime.strptime(args.stamp, "%Y%m%d-%H%M%S")
        assemble(args)
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as exc:
        ap.exit(1, f"{ap.prog}: {exc}\n")


if __name__ == "__main__":
    main()
