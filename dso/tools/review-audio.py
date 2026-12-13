#!/usr/bin/env python3
"""Exercise the native Stereo Audio workspace with calibrated stereo DSO7 records."""
import argparse
import array
import contextlib
import json
import math
import os
from pathlib import Path
import shutil
import socket
import struct
import subprocess
import tempfile
import threading
import time


def record(number, seconds, rate=48000, right=0.5, envelope=False, missing=False):
    n = round(seconds * rate)
    values = array.array('f', (
        math.sin(2 * math.pi * 1000 * i / rate)
        * (10 ** ((-18 + 12 * math.sin(0.43 * i / rate) + 5 * math.cos(0.91 * i / rate)) / 20) if envelope else 1)
        for i in range(n)))
    mask = 1 if missing else 3
    body = bytearray()
    for ch, gain in [(1, 1)] if missing else [(1, 1), (2, right)]:
        sig = values if gain == 1 else array.array('f', (v * gain for v in values))
        head = bytearray(168)
        struct.pack_into('<4sIQQQIBBBBI', head, 0, b'DSO2', 168+4*n, number, number,
                         number*20_000_000, n, ch, mask, 0, 3, 1)
        struct.pack_into('<15d', head, 48, 0., 1/rate, 0., 0.,
                         math.sqrt(sum(v*v for v in sig)/n), min(sig), max(sig),
                         0.5, 0., seconds/10, 0., 0., 10., 10., rate)
        body.extend(head)
        body.extend(sig.tobytes())
        body.extend(struct.pack('<B3xIdd', 2, 0, 0., 0.))
    return struct.pack('<4sI4sBB2x', b'DSO7', 16+len(body), bytes(4), 1, 1 if missing else 2) + body


@contextlib.contextmanager
def viewer(args, size, out):
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='dso-audio-') as tmp:
        folder = Path(tmp)
        bundle = folder / 'Makepad DSO.app'
        subprocess.run(['ditto', args.bundle, bundle], check=True)
        exe = bundle / 'Contents/MacOS/makepad-dso'
        shutil.copy2(args.binary, exe)
        exe.chmod(0o755)
        subprocess.run(['codesign', '--force', '--sign', '-', bundle], check=True)
        env = dict(os.environ, HOME=tmp, TMPDIR=tmp, MAKEPAD_HIDE_WINDOWS='1',
                   MAKEPAD_REMOTE='1', MAKEPAD_NEW_INSTANCE='1', MAKEPAD_HAL_BACKEND='metal',
                   MAKEPAD_DSO_THEME_FILE=str(folder/'theme'))
        for k in ['MAKEPAD_DSO_PANEL','MAKEPAD_DSO_LEDS','MAKEPAD_DSO_ADDR']:
            env.pop(k, None)
        control = folder/'hardware-control.sock'
        with socket.socket(socket.AF_UNIX) as listener, (out/'viewer.log').open('w') as log:
            listener.bind(str(control))
            listener.listen()
            listener.setblocking(False)
            p = subprocess.Popen([exe, '--stream-stdin', '--control-socket', str(control), '--remote',
                                  '--window', size], stdin=subprocess.PIPE, stdout=log,
                                 stderr=subprocess.STDOUT, cwd=folder, env=env)
            done = threading.Event()
            current = [None]
            lock = threading.Lock()
            def feed():
                while not done.wait(0.3):
                    with lock:
                        if current[0] is not None:
                            p.stdin.write(current[0])
                            p.stdin.flush()
            writer = threading.Thread(target=feed, daemon=True)
            writer.start()
            def send(frame):
                with lock:
                    current[0] = frame
            def ev(expr):
                with socket.socket(socket.AF_UNIX) as sock:
                    sock.settimeout(8)
                    sock.connect(str(folder/f'makepad-dso-{os.getuid()}/control.sock'))
                    sock.sendall(('mod.dso.'+expr).encode())
                    sock.shutdown(socket.SHUT_WR)
                    reply = sock.makefile('rb').read().decode()
                if not reply.startswith('OK\n'):
                    raise RuntimeError(reply)
                return reply[3:]
            def wait(check, why):
                until = time.monotonic()+15
                status = {}
                while time.monotonic() < until:
                    if p.poll() is not None:
                        raise RuntimeError((out/'viewer.log').read_text()[-3000:])
                    try:
                        status = json.loads(ev('status()'))
                        if check(status):
                            return status
                    except (FileNotFoundError, ConnectionRefusedError):
                        pass
                    time.sleep(0.06)
                raise AssertionError((why, status.get('audio'), status.get('settings_page'), status.get('points')))
            def inspect(*words):
                return subprocess.check_output([args.inspect,'inspect',str(p.pid),*words],
                                               timeout=15, text=True, stderr=subprocess.STDOUT, env=env)
            try:
                yield send, ev, wait, inspect
                try:
                    connection, _ = listener.accept()
                except BlockingIOError:
                    pass
                else:
                    connection.close()
                    raise AssertionError('A hardware command connection was opened')
            finally:
                done.set()
                p.terminate()
                try:
                    p.wait(3)
                except subprocess.TimeoutExpired:
                    p.kill()
                    p.wait()
                writer.join(2)


def exercise(args, width, height):
    out = args.out / str(width)
    out.mkdir(parents=True, exist_ok=True)
    with viewer(args, f'{width//2}x{height//2}@2', out) as (send, ev, wait, inspect):
        def audio(check, why):
            return wait(lambda s: check(s['audio']), why)['audio']
        def box(name):
            trees = json.loads(inspect('ui','find','q=path='+name,'json=1'))['trees']
            return next(n['bounds'] for t in trees for n in t['nodes'] if n.get('bounds'))
        def tap(name):
            x,y,w,h = box(name)
            assert min(w,h) >= 44, (name,w,h)
            assert 0 <= x+w/2 <= width and 0 <= y+h/2 <= height, (name,x,y,w,h)
            for phase in ['start','stop']:
                inspect('mouse','k=touch',f'x={x+w/2}',f'y={y+h/2}','id=51','phase='+phase,'wait=1')
            time.sleep(.1)
        def grab(name):
            inspect('grab','out='+str(out/(name+'.png')))
        send(record(100, .1))
        wait(lambda s:s.get('points',0)>0, 'timed acquisition')
        deadline=time.monotonic()+5
        while json.loads(inspect('status'))['w'][0]['sz'] != [width,height] and time.monotonic()<deadline:
            grab('window-ready')
            time.sleep(.05)
        actual=json.loads(inspect('status'))['w'][0]['sz']
        assert actual == [width,height],actual
        ev('focus(false)')
        time.sleep(.4)
        tap('system_tab')
        tap('audio_open')
        a = audio(lambda a:a.get('record')==100,'short aperture')
        assert not any(k in a for k in ['momentary_lufs','short_term_lufs','integrated_lufs'])
        for key, target in [('left_rms_dbfs',-3.0103),('right_rms_dbfs',-9.0309),
                            ('left_peak_dbfs',0.),('right_peak_dbfs',-6.0206),
                            ('correlation',1.),('mono_delta_db',10*math.log10(.5625/.625))]:
            assert abs(a[key]-target)<.002, (key,a[key],target)
        print(width,'short',a,flush=True)
        grab('short-rms')
        # One real long record supplies the entire receipt-relative trail in a single observation.
        send(record(101, 52., 8000, envelope=True))
        loud = audio(lambda a:a.get('record')==101 and 'short_term_lufs' in a,'52 s aperture')
        assert loud['history_points']>=500 and 'integrated_lufs' in loud
        grab('radar')
        tap('audio_rta')
        audio(lambda a:a['view']=='rta','RTA tab')
        grab('rta')
        tap('audio_phase')
        send(record(102, .5, right=-1))
        a = audio(lambda a:a.get('record')==102,'opposite phase')
        assert a['view']=='stereo' and a['correlation']<-.999 and a['phase_points']>0
        assert 'momentary_lufs' in a and 'short_term_lufs' not in a
        grab('phase')
        tap('audio_settings')
        audio(lambda a:a['calibration'],'calibration sheet')
        grab('calibration')
        for name in ['audio_reference','audio_apply']:
            dims=box(name); print('editor target',name,dims,flush=True)
            assert min(dims[2:])>=44, (name,dims)
        # The UI Apply button commits the actual TextInput value.
        inspect('ui','type','q=path=audio_reference','from=0','to=1','t=2','wait=1')
        tap('audio_apply')
        a=audio(lambda a:not a['calibration'] and a.get('left_rms_dbfs',0)<-9.,'calibrated levels')
        assert abs(a['left_rms_dbfs']+9.0309)<.002 and a['full_scale_vpk']==2., a
        send(record(103,.05,missing=True))
        a=audio(lambda a:'record' not in a and 'waiting' in a['status'].lower(),'missing right')
        grab('missing-channel')
        tap('audio_back')
        a=audio(lambda a:not a['open'],'System return')
        assert a['history_points']==0 and 'record' not in a
        send(record(104,.1))
        time.sleep(.6)
        assert json.loads(ev('status()'))['audio']['history_points']==0
        print(width,'long',loud,'return',a,flush=True)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bundle',type=Path,required=True)
    parser.add_argument('--binary',type=Path,required=True)
    parser.add_argument('--inspect',type=Path,required=True)
    parser.add_argument('--out',type=Path,required=True)
    args=parser.parse_args()
    for w,h in [(620,480),(1024,600)]:
        exercise(args,w,h)
