#!/usr/bin/env python3
"""Package native Rigol desktop apps, their shared fonts and per-executable resource maps."""
import argparse
import io
from pathlib import Path
import tarfile


APPS = ('terminal', 'files', 'calculator', 'notes', 'image', 'task')


def root_owned(info):
    info.uid = info.gid = 0
    info.uname = info.gname = 'root'
    return info


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binaries', type=Path, help='directory of ARM64 release executables')
    parser.add_argument('output', type=Path, help='archive to extract under /opt/makepad in the worker')
    parser.add_argument('--apps', nargs='+', choices=APPS, default=APPS)
    options = parser.parse_args()
    repo = Path(__file__).resolve().parents[4]
    apps = list(dict.fromkeys(options.apps))
    for app in apps:
        with (options.binaries / f'makepad-app-{app}').open('rb') as f:
            header = f.read(20)
        if header[:6] != b'\x7fELF\x02\x01' or header[18:20] != b'\xb7\x00':
            parser.error(f'{app} is not a little-endian ARM64 executable')

    shared = {'makepad_widgets': repo / 'widgets', 'makepad_shell_kit': repo / 'libs/shell_kit'}
    crates = {**shared, **{f'makepad_app_{app}': repo / 'apps' / app for app in apps}}
    with tarfile.open(options.output, 'w:gz', compresslevel=2) as tar:
        broker = Path(__file__).with_name('rigol-usb-seat.py')
        info = root_owned(tar.gettarinfo(str(broker), arcname='bin/rigol-usb-seat.py'))
        info.mode = 0o644
        with broker.open('rb') as source:
            tar.addfile(info, source)
        for crate, directory in crates.items():
            tar.add(directory / 'resources', arcname=f'resources/{crate}/resources', filter=root_owned)
        link = tarfile.TarInfo('bin/resources')
        link.type = tarfile.SYMTYPE
        link.linkname = '../resources'
        tar.addfile(link)
        for app in apps:
            name = f'makepad-app-{app}'
            binary = options.binaries / name
            info = tar.gettarinfo(str(binary), arcname=f'bin/{name}')
            info.mode = 0o755
            with binary.open('rb') as f:
                tar.addfile(root_owned(info), f)
            # File pickers can start a viewer from an arbitrary working directory.
            # Package-map paths are resolved relative to the owning executable.
            mapping = ''.join(f'{crate}\tresources/{crate}\n' for crate in (f'makepad_app_{app}', *shared)).encode()
            info = tarfile.TarInfo(f'bin/{name}.makepad-package-paths')
            info.size = len(mapping)
            tar.addfile(info, io.BytesIO(mapping))


if __name__ == '__main__':
    main()
