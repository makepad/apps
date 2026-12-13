#!/usr/bin/env python3
"""Build the static early userspace KMS logo for Linux/AArch64.

Requires a C compiler with static libc and Linux 6.8+ DRM UAPI headers in its
sysroot. For example: CC=aarch64-linux-gnu-gcc ./build-rigol-splash.py dso-splash
"""
import argparse
from itertools import groupby
import os
from pathlib import Path
import shlex
import struct
import subprocess
import tempfile
import zlib

HERE = Path(__file__).resolve().parent
BRAND = HERE.parents[3] / 'examples/uizoo/resources/logo_makepad.png'
BAR_WIDTH, BAR_HEIGHT, BAR_GAP = 248, 4, 36


def logo_pixels(path):
    """Read the canonical indexed PNG and composite a 2×2 area average on black."""
    png = path.read_bytes()
    if not png.startswith(b'\x89PNG\r\n\x1a\n'):
        raise ValueError('Expected a PNG')
    offset, data = 8, bytearray()
    palette, alpha = [], b''
    while offset < len(png):
        size, kind = struct.unpack_from('>I4s', png, offset)
        chunk = png[offset + 8:offset + 8 + size]
        if zlib.crc32(kind + chunk) != struct.unpack_from('>I', png, offset + 8 + size)[0]:
            raise ValueError('Invalid PNG checksum')
        offset += size + 12
        if kind == b'IHDR':
            if struct.unpack('>IIBBBBB', chunk) != (1000, 146, 8, 3, 0, 0, 0):
                raise ValueError('Expected the original 1000×146 indexed Makepad asset')
        elif kind == b'PLTE':
            palette = list(struct.iter_unpack('BBB', chunk))
        elif kind == b'tRNS':
            alpha = chunk
        elif kind == b'IDAT':
            data.extend(chunk)
        elif kind == b'IEND':
            break
    colors = [tuple(c * (alpha[i] if i < len(alpha) else 255) for c in rgb) for i, rgb in enumerate(palette)]
    raw = zlib.decompress(data)
    if len(raw) != 146 * 1001:
        raise ValueError('Invalid PNG data size')
    rows = []
    prev = [0] * 1000
    for i in range(0, len(raw), 1001):
        filt = raw[i]
        row = []
        for x, byte in enumerate(raw[i + 1:i + 1001]):
            left = row[-1] if x else 0
            up = prev[x]
            corner = prev[x - 1] if x else 0
            if filt == 4:
                p = left + up - corner
                predictor = min((left, up, corner), key=lambda n: abs(p - n))
            elif filt in (0, 1, 2, 3):
                predictor = (0, left, up, (left + up) // 2)[filt]
            else:
                raise ValueError('Invalid PNG row filter')
            row.append((byte + predictor) & 255)
        rows.append(row)
        prev = row
    return [[tuple((sum(colors[rows[y + j][x + k]][c] for j in (0, 1) for k in (0, 1)) + 510) // 1020
                   for c in range(3)) for x in range(0, 1000, 2)] for y in range(0, 146, 2)]


def header(pixels):
    runs = []
    for row in pixels:
        for (r, g, b), group in groupby(row):
            n = sum(1 for _ in group)
            while n:
                width = min(n, 255)
                runs.append(f'{{{width},{r},{g},{b}}}')
                n -= width
    return (f'#define BAR_WIDTH {BAR_WIDTH}\n#define BAR_HEIGHT {BAR_HEIGHT}\n#define BAR_GAP {BAR_GAP}\n'
            '#define LOGO_W 500\n#define LOGO_H 73\n'
            'static const struct logo_run {unsigned char count, r, g, b;} logo_runs[] = {\n'
            + ',\n'.join(runs) + '\n};\n')


def save_preview(pixels, path):
    width, height = 1024, 600
    data = bytearray()
    for y in range(height):
        row = bytearray(width * 3)
        logo_y = y - (height - len(pixels)) // 2
        if 0 <= logo_y < len(pixels):
            x = (width - len(pixels[logo_y])) // 2 * 3
            rgb = bytes(value for pixel in pixels[logo_y] for value in pixel)
            row[x:x + len(rgb)] = rgb
        bar_y = y - (height + len(pixels)) // 2 - BAR_GAP
        if 0 <= bar_y < BAR_HEIGHT:
            x = (width - BAR_WIDTH) // 2 * 3
            track = bytearray([49]) * (BAR_WIDTH * 3)
            if bar_y in (0, BAR_HEIGHT - 1):
                track[:3] = track[-3:] = bytes([49 // 3]) * 3
            row[x:x + len(track)] = track
        data.extend(b'\0' + row)

    def chunk(name, contents):
        return struct.pack('>I', len(contents)) + name + contents + struct.pack('>I', zlib.crc32(name + contents))

    ihdr = struct.pack('>IIBBBBB', width, height, 8, 2, 0, 0, 0)
    path.write_bytes(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', ihdr) +
                     chunk(b'IDAT', zlib.compress(data, 9)) + chunk(b'IEND', b''))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('output', type=Path)
    parser.add_argument('--logo', type=Path, default=BRAND)
    parser.add_argument('--preview', type=Path)
    args = parser.parse_args()
    pixels = logo_pixels(args.logo)
    if args.preview:
        save_preview(pixels, args.preview)
    with tempfile.TemporaryDirectory() as temp:
        Path(temp, 'dso-logo.h').write_text(header(pixels))
        command = shlex.split(os.environ.get('CC', 'cc')) + shlex.split(os.environ.get('CFLAGS', ''))
        subprocess.run(command + ['-std=c11', '-Os', '-Wall', '-Wextra', '-Werror', '-I', temp,
                       str(HERE / 'dso-splash.c'), '-static', '-s', '-o', str(args.output)], check=True)


if __name__ == '__main__':
    main()
