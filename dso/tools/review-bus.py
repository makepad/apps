#!/usr/bin/env python3
"""Review the bus inspector on Metal with a private, time-aligned DSO4/DSO7 stream."""
import argparse
import csv
import json
import os
from pathlib import Path
import shutil
import socket
import struct
import subprocess
import tempfile
import threading
import time

POINTS = 1024
DT = 1 / 512000
ORIGIN = -(POINTS - 1) * DT / 2


def sampled(steps, width=4):
    values = [v for v in steps for _ in range(width)]
    return (values + [values[-1]] * POINTS)[:POINTS]


def i2c(payload):
    steps = [3] * 4 + [2]
    for byte, ack in [(0xA0, 0), (payload, 1)]:
        for bit in [(byte >> n) & 1 for n in reversed(range(8))] + [ack]:
            steps.extend([bit, 2 | bit, bit])
    return sampled(steps + [0, 2, 3])


def spi():
    steps = [4] * 4 + [0]
    for value in [0x96, 0xE7]:
        for n in reversed(range(8)):
            bit = (value >> n) & 1
            steps.extend([bit, 2 | bit, bit])
    return sampled(steps + [4])


def uart():
    steps = [1] * 3
    for value, parity, stop in [(0xA5, 0, 1), (0x37, 0, 0)]:
        steps.extend([0] + [(value >> n) & 1 for n in range(8)] + [parity, stop, 1])
    return sampled(steps, width=16)


def packets(samples, record, probe=True):
    body = bytearray()
    for channel in (1, 2, 3):
        data = [float(bool(v & (1 << (channel - 1)))) for v in samples]
        header = bytearray(168)
        struct.pack_into('<4sIQQQI4B', header, 0, b'DSO2', 168 + 4 * POINTS,
                         record, record, 0, POINTS, channel, 7, 0, 0)
        mean = sum(data) / POINTS
        struct.pack_into('<15d', header, 48, ORIGIN, DT, mean, mean, mean ** 0.5,
                         min(data), max(data), 0.5, 0., (POINTS-1)*DT/10, 0., 0., 0., 0., 1/DT)
        body.extend(header + struct.pack(f'<{POINTS}f', *data) + struct.pack('<B23x', 2))
    analog = struct.pack('<4sI4xBB2x', b'DSO7', 16 + len(body), 1, 3) + body
    words = [((v & 1) << 15) | ((v & 2) << 7) | ((v & 4) << 7) for v in samples] if probe else []
    msg = b'Digital acquisition' if probe else b'No logic probe connected'
    header = bytearray(64)
    struct.pack_into('<4sIQIHBB4dHB', header, 0, b'DSO4', 64 + len(msg) + 2 * len(words),
                     record if probe else 0, len(words), 0x8300, 2, 2 if probe else 1,
                     DT if probe else 0., ORIGIN if probe else 0., 1.4, 1.4, len(msg), 1)
    return analog + header + msg + struct.pack(f'<{len(words)}H', *words)


def review(args, tmp):
    w = args.width
    h = 600 if w == 1024 else 480
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    app = tmp / 'Makepad DSO.app'
    subprocess.run(['ditto', args.bundle, app], check=True)
    exe = app / 'Contents/MacOS/makepad-dso'
    shutil.copy2(args.binary, exe)
    exe.chmod(0o755)
    subprocess.run(['codesign', '--force', '--sign', '-', app], check=True)
    env = dict(os.environ, HOME=str(tmp), TMPDIR=str(tmp), MAKEPAD_NEW_INSTANCE='1',
               MAKEPAD_HIDE_WINDOWS='1', MAKEPAD_HAL_BACKEND='metal', MAKEPAD_REMOTE='1')
    for name in ('MAKEPAD_DSO_PANEL', 'MAKEPAD_DSO_LEDS', 'MAKEPAD_DSO_ADDR'):
        env.pop(name, None)
    with (out / 'viewer.log').open('w') as log:
        process = subprocess.Popen([exe, '--stream-stdin', '--remote', '--window',
                                    f'{w//2}x{h//2}@2'], cwd=tmp, env=env, stdin=subprocess.PIPE,
                                   stdout=log, stderr=subprocess.STDOUT)

    def evaluate(expr):
        with socket.socket(socket.AF_UNIX) as conn:
            conn.settimeout(4)
            conn.connect(str(tmp / f'makepad-dso-{os.getuid()}' / 'control.sock'))
            conn.sendall(('mod.dso.' + expr).encode())
            conn.shutdown(socket.SHUT_WR)
            reply = conn.makefile('rb').read().decode()
            assert reply.startswith('OK\n'), reply
            return reply[3:]

    def wait(check):
        limit = time.monotonic() + 10
        last = {}
        while time.monotonic() < limit:
            try:
                last = json.loads(evaluate('status()'))
                if check(last):
                    return last
            except (FileNotFoundError, ConnectionRefusedError):
                pass
            assert process.poll() is None, (out / 'viewer.log').read_text()
            time.sleep(0.04)
        raise AssertionError(last)

    def inspect(*argv):
        return subprocess.check_output([args.makepad, 'inspect', str(process.pid), *argv],
                                       env=env, cwd=tmp, text=True, timeout=15)

    def tap(name):
        tree = json.loads(inspect('ui', 'find', 'q=path='+name, 'json=1'))
        x, y, a, b = next(n['bounds'] for t in tree['trees'] for n in t['nodes'])
        assert a >= 44 and b >= 44 and 0 <= x <= w-a+1 and 0 <= y <= h-b+1, (name,x,y,a,b)
        phases = [('k=touch','phase=start','id=63'), ('k=touch','phase=stop','id=63')] if w == 1024 else [('k=click',)]
        for phase in phases:
            seq = json.loads(inspect('activity'))['user_seq']
            inspect('mouse', *phase, f'x={round(x+a/2)}', f'y={round(y+b/2)}',
                    f'if_user_seq={seq}', 'wait=1')
        time.sleep(0.18)

    stopped = threading.Event()
    lock = threading.Lock()
    current = None

    def heartbeat():
        while not stopped.wait(0.3):
            with lock:
                if current:
                    process.stdin.write(current)
                    process.stdin.flush()

    def send(samples, record, probe=True):
        nonlocal current
        with lock:
            current = packets(samples, record, probe)
            process.stdin.write(current)
            process.stdin.flush()
        wait(lambda s: s.get('hardware_frames') == record and s['logic']['probe'] == probe)

    def ready(check):
        return wait(lambda s: not s['bus']['busy'] and check(s['bus']))['bus']

    def save(name):
        time.sleep(0.2)
        inspect('grab', 'out=' + str(out / (name+'.png')))

    def exported(touch=False):
        if touch:
            tap('bus_export')
        else:
            evaluate('bus_export()')
        msg = ready(lambda b: b['message'].startswith('Saved '))['message']
        with Path(msg[6:]).open() as f:
            return list(csv.DictReader(f))

    sender=threading.Thread(target=heartbeat,daemon=True)
    sender.start()
    try:
        send(i2c(0x35), 73001)
        save('acquisition')
        evaluate('focus(false)')
        time.sleep(0.4)
        tap('tab_logic')
        tap('bus_open')
        save('setup')
        evaluate('bus_inputs("digital",15,8)')
        tap('bus_capture')
        ready(lambda b: b['events'] == 4)
        save('table')
        tap('bus_keyboard')
        tap('bus_hex_a')
        tap('bus_hex_0')
        save('keypad')
        tap('bus_k_find')
        ready(lambda b: b['detail'] and b['selected'] == 2)
        tap('bus_events')
        if w == 620:
            tap('bus_next')
        tap('bus_row0' if w == 620 else 'bus_row2')
        ready(lambda b: b['detail'] and b['selected'] == 3)
        save('timing')
        nack = json.loads(evaluate('bus_event(3)'))
        send(i2c(0xA9), 73002)
        assert json.loads(evaluate('bus_event(3)')) == nack
        row = exported(touch=True)[2]
        assert (row['record'], row['byte_hex'], row['ack'], row['error']) == ('73001','35','NACK','not acknowledged')
        assert float(row['start_seconds']) == nack['start_seconds']
        evaluate('bus_protocol("SPI")')
        evaluate('bus_inputs("analog",1,2,3)')
        evaluate('bus_threshold(0.5)')
        send(spi(), 73003)
        evaluate('bus_capture()')
        ready(lambda b: b['events'] == 2)
        evaluate('bus_select(2)')
        save('spi')
        assert [r['byte_hex'] for r in exported()] == ['96','E7']
        evaluate('bus_protocol("UART")')
        evaluate('bus_inputs("analog",1)')
        evaluate('bus_uart(32000,8,"even",1,false)')
        send(uart(), 73004)
        evaluate('bus_capture()')
        ready(lambda b: b['events'] == 2)
        evaluate('bus_find("error")')
        ready(lambda b: b['selected'] == 2 and b['detail'])
        save('uart-error')
        assert [(r['byte_hex'],r['error']) for r in exported()] == [('A5',''),('37','parity + framing')]
        evaluate('bus_inputs("digital",15)')
        send(uart(), 73005, probe=False)
        evaluate('bus_capture()')
        ready(lambda b: b['events'] == 0 and 'probe' in b['message'].lower())
        save('unavailable')
        print(f'{w} × {h} passed I²C, SPI, UART, keypad, search, record pinning, CSV and missing pod')
    finally:
        stopped.set()
        sender.join(timeout=2)
        if process.poll() is None:
            try:
                inspect('gq')
            finally:
                process.stdin.close()
                process.wait(timeout=10)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', required=True, type=Path)
    parser.add_argument('--bundle', required=True, type=Path)
    parser.add_argument('--makepad', required=True, type=Path)
    parser.add_argument('--out', required=True, type=Path)
    parser.add_argument('--width', required=True, choices=(620,1024), type=int)
    with tempfile.TemporaryDirectory(prefix='dso-bus-',dir='/tmp') as tmp:
        review(parser.parse_args(), Path(tmp))
