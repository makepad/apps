#!/usr/bin/env python3
"""Verify the generator in a native Mac viewer over private stream and control sockets."""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import select
import shutil
import socket
import struct
import subprocess
import tempfile
import threading
import time


def review(args, tmp):
    spec = importlib.util.spec_from_file_location('bus_fixture', Path(__file__).with_name('review-bus.py'))
    bus = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(bus)
    frames = bus.packets(bus.i2c(0x35), 3401)
    stream_path, control_path = tmp / 'stream', tmp / 'control'
    stop = threading.Event()
    tokens, writes, errors = [], [], []
    settings = [b'0;SIN;1000;1;0;50;50']

    def listener(path):
        sock = socket.socket(socket.AF_UNIX)
        sock.bind(str(path))
        sock.listen(1)
        sock.settimeout(0.2)
        return sock

    def serve_stream(server):
        while not stop.is_set():
            try:
                conn, _ = server.accept()
            except socket.timeout:
                continue
            with conn:
                requested = False
                pending = bytearray()
                try:
                    while not stop.is_set():
                        if select.select([conn], [], [], 0.06)[0]:
                            data = conn.recv(128)
                            if not data:
                                break
                            pending.extend(data)
                            while b'\n' in pending:
                                token, _, pending = pending.partition(b'\n')
                                tokens.append(bytes(token))
                                if token == b'DSO8':
                                    conn.sendall(struct.pack('<4sI4B4d', b'DSO8', 44, 1, 0, 0, 0, *([float('NaN')] * 4)))
                                if token in (b'DSOB', b'NOGN'):
                                    requested = token == b'DSOB'
                        packet = settings[0]
                        if requested:
                            conn.sendall(struct.pack('<4sI', b'DSOB', 8 + len(packet)) + packet)
                        conn.sendall(frames)
                except (ConnectionResetError, BrokenPipeError):
                    pass

    def serve_control(server):
        while not stop.is_set():
            try:
                conn, _ = server.accept()
            except socket.timeout:
                continue
            with conn:
                script = conn.makefile('rb').read().decode()
                writes.append(script)
                if script == 'mod.dso.generator_set("output","1",false)':
                    settings[0] = b'1;SIN;1000;1;0;50;50'
                elif script == 'mod.dso.generator_set("offset","-0.25",true)':
                    settings[0] = b'1;SIN;1000;1;-0.25;50;50'
                else:
                    errors.append(script)
                conn.sendall(b'OK\ntrue')

    with listener(stream_path) as streams, listener(control_path) as controls:
        for fn, sock in ((serve_stream, streams), (serve_control, controls)):
            threading.Thread(target=fn, args=(sock,), daemon=True).start()
        app = tmp / 'Makepad DSO.app'
        subprocess.run(['ditto', args.bundle, app], check=True)
        exe = app / 'Contents/MacOS/makepad-dso'
        shutil.copy2(args.binary, exe)
        exe.chmod(0o755)
        subprocess.run(['codesign', '--force', '--sign', '-', app], check=True)
        env = dict(os.environ, HOME=str(tmp), TMPDIR=str(tmp), MAKEPAD_NEW_INSTANCE='1',
                   MAKEPAD_HIDE_WINDOWS='1', MAKEPAD_HAL_BACKEND='metal')
        for key in ('MAKEPAD_DSO_PANEL', 'MAKEPAD_DSO_LEDS', 'MAKEPAD_DSO_ADDR'):
            env.pop(key, None)
        args.out.mkdir(parents=True, exist_ok=True)
        with (args.out / 'generator-viewer.log').open('w') as log:
            process = subprocess.Popen([exe, '--stream-socket', stream_path, '--control-socket', control_path,
                                        '--remote', '--window', '310x240@2'], cwd=tmp, env=env,
                                       stdout=log, stderr=subprocess.STDOUT)
        local = tmp / f'makepad-dso-{os.getuid()}' / 'control.sock'

        def call(expr):
            with socket.socket(socket.AF_UNIX) as conn:
                conn.settimeout(3)
                conn.connect(str(local))
                conn.sendall(('mod.dso.' + expr).encode())
                conn.shutdown(socket.SHUT_WR)
                reply = conn.makefile('rb').read().decode()
                assert reply.startswith('OK\n'), reply
                return reply[3:]

        def wait(check):
            end = time.monotonic() + 12
            while time.monotonic() < end:
                assert process.poll() is None, 'viewer exited'
                try:
                    if check(json.loads(call('status()'))):
                        return
                except (FileNotFoundError, ConnectionRefusedError):
                    pass
                time.sleep(0.08)
            raise AssertionError((tokens, writes, errors))

        try:
            wait(lambda s: s.get('hardware_frames') == 3401)
            assert b'DSOB' not in tokens
            call('generator_menu(true)')
            wait(lambda s: s['generator'].get('output') is False)
            assert not writes
            call('generator_set("output",true)')
            wait(lambda s: s['generator'].get('output') is True)
            call('generator_set("offset",-0.25)')
            wait(lambda s: s['generator'].get('offset_volts') == -0.25)
            settings[0] = b''
            wait(lambda s: s['generator'].get('output') is None)
            call('generator_menu(false)')
            wait(lambda s: b'NOGN' in tokens)
            assert len(writes) == 2 and not errors, (writes, errors)
            print('PASS native viewer negotiated generator readback, forwarded two guarded writes and cleared unavailable settings')
        finally:
            stop.set()
            process.terminate()
            process.wait(timeout=10)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bundle', type=Path, required=True)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    with tempfile.TemporaryDirectory(prefix='dso-gen-', dir='/tmp') as directory:
        review(parser.parse_args(), Path(directory))
