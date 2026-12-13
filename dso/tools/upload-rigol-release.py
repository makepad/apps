#!/usr/bin/env python3
"""Upload ARM64 DSO binaries over SSH and queue a trial for the next startup."""

import argparse
import hashlib
import io
import shlex
import subprocess
import tarfile
import tempfile
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", help="SSH destination, e.g. root@scope-host")
    parser.add_argument("binaries", type=Path, help="directory with the three ARM64 release binaries")
    parser.add_argument("--splash", type=Path, default=Path(__file__).resolve().parents[1] / "src/instrument.splash")
    args = parser.parse_args()
    files = {name: args.binaries / name for name in ("makepad-dso", "dsoctl", "dso-stream")}
    for name, path in files.items():
        with path.open("rb") as binary:
            header = binary.read(20)
        if header[:6] != b"\x7fELF\x02\x01" or header[18:20] != b"\xb7\x00":
            parser.error(f"{name} must be a 64-bit little-endian AArch64 ELF")
    files["resources/instrument.splash"] = args.splash
    with tempfile.TemporaryFile() as payload:
        with tarfile.open(fileobj=payload, mode="w:gz", compresslevel=1) as archive:
            checksums = []
            for name, path in files.items():
                data = path.read_bytes()
                entry = tarfile.TarInfo(name)
                entry.size = len(data)
                entry.mode = 0o644 if name.startswith("resources/") else 0o755
                archive.addfile(entry, io.BytesIO(data))
                checksums.append(f"{hashlib.sha256(data).hexdigest()}  {name}\n")
            manifest = "".join(checksums).encode()
            entry = tarfile.TarInfo("SHA256SUMS")
            entry.size, entry.mode = len(manifest), 0o644
            archive.addfile(entry, io.BytesIO(manifest))
        payload.seek(0)
        name = "dso-" + hashlib.sha256(manifest).hexdigest()[:16]
        script = """
set -eu
name=$1
umask 022
lock=/tmp/makepad-dso-upload.lock
mkdir "$lock" || { echo 'Another DSO upload is in progress' >&2; exit 1; }
stage=
cleanup() {
    if [ -n "$stage" ]; then rm -rf "$stage"; fi
    /bin/dso-storage readonly || :
    rmdir "$lock"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
/bin/dso-storage writable
base=/mnt/makepad-data/makepad-dso/releases
test -d "$base"
stage=$(mktemp -d "$base/.incoming.XXXXXX")
(cd "$stage" && tar xzf - && sha256sum -c SHA256SUMS)
ln -s /src/makepad/widgets "$stage/resources/makepad_widgets"
chmod 755 "$stage"
if [ -d "$base/$name" ]; then
    cmp "$base/$name/SHA256SUMS" "$stage/SHA256SUMS"
    (cd "$base/$name" && sha256sum -c SHA256SUMS)
else
    mv "$stage" "$base/$name"
    stage=
fi
sync
/bin/dso-boot try "$name"
"""
        subprocess.run(["ssh", "-T", "--", args.host, shlex.join(["sh", "-c", script, "upload", name])],
                       stdin=payload, check=True)
    print(f"Uploaded {name}. The Rigol will try it on its next startup.")


if __name__ == "__main__":
    main()
