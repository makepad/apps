#!/usr/bin/env python3
"""Give the presenting HDMI compositor an exclusive local seat for external USB HID."""
import collections
import fcntl
import os
from pathlib import Path
import select
import socket
import stat
import struct
import sys
import time

UID = 1701
SOCKET = "/run/makepad-instrument/usb-seat.sock"
WM = "/opt/makepad/bin/makepad-app-wm"
CONNECTOR = Path("/sys/class/drm/card0-HDMI-A-1")
MARKER = Path("/run/user/1701/wm-hdmi-active")
# Native input_event carries two native longs (timeval). The WM wire is endian stable.
EVENT = struct.Struct("@llHHi")
WIRE = struct.Struct("<HHi")
EVIOCGRAB = 0x40044590
KEY, REL = 1, 2


def presenting():
    try:
        if (CONNECTOR / "status").read_text().strip() != "connected" or (CONNECTOR / "enabled").read_text().strip() != "enabled":
            return False
        fd = os.open(MARKER, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        try:
            if not stat.S_ISREG(os.fstat(fd).st_mode):
                return False
            try:
                fcntl.flock(fd, fcntl.LOCK_SH | fcntl.LOCK_NB)
            except BlockingIOError:
                return True
        finally:
            os.close(fd)
    except OSError:
        pass
    return False


def bits(fd, kind, size):
    data = bytearray(size)
    # EVIOCGBIT(kind, size), from linux/input.h for the Rigol's ARM64 Linux ABI.
    fcntl.ioctl(fd, 0x80004520 | kind | (size << 16), data, True)
    return int.from_bytes(data, sys.byteorder)


def classify(keys, rel):
    def has(bitmap, codes):
        return all(bitmap & (1 << code) for code in codes)
    keyboard = has(keys, (16, 28, 30, 42, 44, 57))  # Q, Enter, A, Shift, Z, space
    mouse = has(keys, (0x110,)) and has(rel, (0, 1))
    return keyboard, mouse


def external_usb(device):
    # BUS_USB alone also describes uinput devices. A physical USB ancestor is
    # required, so the panel, CEC, virtual injectors and platform devices never open.
    return any((parent / "subsystem").is_symlink() and
               (parent / "subsystem").resolve().name == "usb" for parent in device.resolve().parents)


class Device:
    def __init__(self, fd, keyboard, mouse):
        self.fd, self.keyboard, self.mouse = fd, keyboard, mouse
        self.held = set()
        self.dropped = False

    @classmethod
    def open(cls, path, grab):
        if not external_usb(path / "device"):
            return None
        fd = os.open("/dev/input/" + path.name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        keep = False
        try:
            st = os.fstat(fd)
            if not stat.S_ISCHR(st.st_mode) or (path / "dev").read_text().strip() != f"{os.major(st.st_rdev)}:{os.minor(st.st_rdev)}":
                return None
            ident = bytearray(8)
            fcntl.ioctl(fd, 0x80084502, ident, True)  # EVIOCGID
            if struct.unpack_from("@H", ident)[0] != 0x03:
                return None
            kinds = bits(fd, 0, 8)
            keyboard, mouse = classify(bits(fd, KEY, 96) if kinds & (1 << KEY) else 0,
                                       bits(fd, REL, 8) if kinds & (1 << REL) else 0)
            if not keyboard and not mouse:
                return None
            if grab:
                fcntl.ioctl(fd, EVIOCGRAB, 1)
            keep = True
            return cls(fd, keyboard, mouse)
        finally:
            if not keep:
                os.close(fd)

    def allow_key(self, code):
        return (self.keyboard and 1 <= code <= 126) or (self.mouse and 0x110 <= code <= 0x114)

    def release(self, counts):
        report = bytearray()
        for code in self.held:
            counts[code] -= 1
            if not counts[code]:
                del counts[code]
                report += WIRE.pack(KEY, code, 0)
        self.held.clear()
        return report

    def filter(self, data, counts):
        report = bytearray()
        for _, _, kind, code, value in EVENT.iter_unpack(data):
            if (kind, code) == (0, 3):  # SYN_DROPPED: discard stale held state
                report += self.release(counts)
                self.dropped = True
            elif (kind, code) == (0, 0):
                self.dropped = False
                report += WIRE.pack(0, 0, 0)
            elif self.dropped:
                continue
            elif kind == KEY and self.allow_key(code):
                if value == 1 and code not in self.held:
                    self.held.add(code)
                    counts[code] += 1
                    if counts[code] == 1:
                        report += WIRE.pack(KEY, code, 1)
                elif value == 0 and code in self.held:
                    self.held.remove(code)
                    counts[code] -= 1
                    if not counts[code]:
                        del counts[code]
                        report += WIRE.pack(KEY, code, 0)
                elif value == 2 and code in self.held and self.keyboard and code < 127:
                    report += WIRE.pack(KEY, code, 2)
            elif kind == REL and self.mouse and code in (0, 1, 6, 8, 11, 12):
                report += WIRE.pack(kind, code, value)
        return report


def discover(devices, grab):
    for path in Path("/sys/class/input").glob("event[0-9]*"):
        if path.name in devices:
            continue
        try:
            device = Device.open(path, grab)
            if device is not None:
                devices[path.name] = device
        except OSError:
            continue  # Hotplug or a legitimate grab by another seat.


def authorized(conn):
    pid, uid, _ = struct.unpack("3i", conn.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
    try:
        return (uid == UID and os.path.samefile(f"/proc/{pid}/exe", WM)
                and Path("/run/user/1701/wm-offscreen.pid").read_text().strip() == str(pid))
    except OSError:
        return False


def serve(conn):
    if not authorized(conn):
        return
    conn.setblocking(False)
    devices, counts = {}, collections.Counter()
    next_scan = next_check = 0
    active = False
    try:
        while True:
            now = time.monotonic()
            if now >= next_check:
                new_active = presenting()
                if active and not new_active:
                    return
                active = new_active
                next_check = now + (0.15 if active else 1.0)
            if active and now >= next_scan:
                discover(devices, True)
                next_scan = now + 1
            by_fd = {device.fd: name for name, device in devices.items()}
            ready, _, _ = select.select([conn.fileno(), *by_fd], [], [], max(0, next_check - time.monotonic()))
            # The local stream is receive-only for the WM. EOF, unexpected writes,
            # or backpressure all end this seat before reopening any devices.
            if conn.fileno() in ready:
                return
            for fd in ready:
                name = by_fd[fd]
                device = devices[name]
                try:
                    data = os.read(fd, EVENT.size * 128)
                except BlockingIOError:
                    continue
                except OSError:
                    data = b""
                if data:
                    report = device.filter(data, counts)
                else:
                    os.close(fd)
                    del devices[name]
                    report = device.release(counts)
                if report:
                    conn.sendall(report)
    finally:
        for device in devices.values():
            os.close(device.fd)  # Also releases the kernel's exclusive grab.


def main():
    if sys.argv[1:] == ["--check"]:
        devices = {}
        discover(devices, False)
        print(f"HDMI presenting: {presenting()}. Eligible physical USB interfaces: {len(devices)}.")
        for name, device in devices.items():
            print(f"{name}: keyboard={device.keyboard} mouse={device.mouse}")
            os.close(device.fd)
        return
    if os.getuid() != 0:
        sys.exit("USB seat broker requires root.")
    os.umask(0o117)
    with open("/run/makepad-instrument/usb-seat.lock", "a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as listener:
            Path(SOCKET).unlink(missing_ok=True)
            listener.bind(SOCKET)
            os.chown(SOCKET, 0, UID)
            os.chmod(SOCKET, 0o660)
            listener.listen(4)
            while True:
                conn, _ = listener.accept()
                with conn:
                    try:
                        serve(conn)
                    except (OSError, ValueError):
                        pass  # No input contents are recorded, even on error.


if __name__ == "__main__":
    main()
