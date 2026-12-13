#!/usr/bin/env python3
"""Exercise the frozen RAW inspector in a private Mac process using calibrated DSO7 frames."""
import argparse
import csv
import select
import json
import math
import os
from pathlib import Path
import shutil
import socket
import statistics
import struct
import subprocess
import tempfile
import threading
import time


def packet(record, amplitude=1., raw=True, pulses=False, channels=(1,), trigger=None, narrow=False, family=None, display_wave=False, display_level=None, running=False, raw_level=None, provenance=None, stride=32, impulse=False):
    n = 32768
    dt = 2.5e-8
    origin = -0.0002
    if display_level is None:
        values = [amplitude * (0.75 * math.sin(2 * math.pi * i / 4320) +
                               0.18 * math.sin(2 * math.pi * i / 931)) for i in range(n)]
        values[-38] = -1.45 * amplitude
    else:
        values = [display_level] * n
        display_wave = True
    if pulses:
        # Eight complete positive pulses and two incomplete end pulses. Ramps cross
        # zero exactly eight samples after their start; the initial fall is abrupt.
        values = [-0.75] * n
        values[:120] = [0.75] * 120
        for i, span in enumerate((180, 800, 1900, 120, 600, 1200, 380, 900)):
            start = 1500 + i * 3900
            values[start:start+span] = [0.75] * span
            for j in range(16):
                values[start+j] = -0.75 + 1.5*j/16
                values[start+span+j] = 0.75 - 1.5*j/16
        values[-98:] = [0.75] * 98
    if narrow:
        values = [0.041325+amplitude*0.114625*math.cos(2*math.pi*(i-1000)/64) for i in range(n)]
    if impulse:
        values = [0.] * n
        values[n // 2] = 1.
    # The deliberately unrelated display envelope must never become the frozen waveform.
    display = values[::stride] if display_wave else [0.125, -0.125] * 32
    header = bytearray(168)
    struct.pack_into('<4sIQQQI4B', header, 0, b'DSO2', 168 + 4*len(display), record, record,
                     0, len(display), 1, 1, 0, 0)
    header[39] = 1 if running else 0
    struct.pack_into('<I', header, 40, int(running))
    struct.pack_into('<15d', header, 48, -0.1, 0.01, 0., 0., 0.125, -0.125, 0.125, 0.5,
                     0., 0.1, 0., 0., 0., 0., 1/dt)
    if display_wave:
        mean=statistics.mean(display)
        rms=math.sqrt(sum(v*v for v in display)/len(display))
        span=(n-1)*dt
        struct.pack_into('<7d',header,48,origin,dt*stride,mean,mean,rms,min(display),max(display))
        struct.pack_into('<2d',header,120,span/10,origin+span/2)
    if narrow:
        struct.pack_into('<2d',header,104,10.0,-0.5)
    if trigger is not None:
        sweep, slope, source, level = trigger
        header[44:48] = bytes((sweep, slope, source, 0))
        struct.pack_into('<d', header, 136, level)
    body = bytearray()
    for channel in channels:
        header[36] = channel
        header[37] = sum(1 << (ch-1) for ch in channels)
        body += header + struct.pack(f'<{len(display)}f', *display)
        body += struct.pack('<B3xIdd', (2 if display_wave else 1) if provenance is None else provenance, n if raw else 0, origin if raw else 0., dt if raw else 0.)
        if raw:
            samples = [raw_level]*n if raw_level is not None else (values if channel == 1 else [0.5*v for v in values])
            body += struct.pack(f'<{n}f', *samples)
    group = struct.pack('<4sI4xBB2x', b'DSO7', 16+len(body), channels[0], len(channels)) + body
    if family is not None:
        return struct.pack('<4sI4B4d', b'DSO8', 44, family, 0, 0, 0, *([math.nan]*4)) + group
    return group


def expected_bins(values, low, high):
    # Count the half-open bins independently of the renderer. The final bin
    # includes the upper gate boundary.
    boundaries = [low + (high - low) * index / 64 for index in range(65)]
    return [
        sum(left <= value < right or (index == 63 and value == high) for value in values)
        for index, (left, right) in enumerate(zip(boundaries, boundaries[1:]))
    ]


def rgb_bitmap(path):
    dest = path.with_suffix('.bmp')
    subprocess.run(['sips','-s','format','bmp',path,'--out',dest],check=True,stdout=subprocess.DEVNULL)
    data = dest.read_bytes()
    dest.unlink()
    offset = struct.unpack_from('<I',data,10)[0]
    pixels, height = struct.unpack_from('<ii',data,18)
    bpp = struct.unpack_from('<H',data,28)[0] // 8
    assert bpp in (3,4)
    stride = (pixels*bpp+3) & ~3
    def rgb(px, py):
        row = abs(height)-1-py if height>0 else py
        i = offset+row*stride+px*bpp
        b,g,r = data[i:i+3]
        return r,g,b
    return rgb


def bitmap(path):
    rgb=rgb_bitmap(path)
    def yellow(x,y):
        r,g,b=rgb(x,y)
        return r>145 and g>145 and b<0.77*g
    return yellow


def assert_trace_shift(before, after, x, width, top, bottom):
    a,b = bitmap(before),bitmap(after)
    dx = round(width*0.25*2)
    hits = total = 0
    for px in range(round((x+0.12*width)*2),round((x+0.68*width)*2),5):
        for py in range(round(top*2),round(bottom*2)):
            if a(px,py):
                total+=1
                hits+=any(b(px+dx,py+d) for d in (-2,-1,0,1,2))
    assert total>50 and hits/total>0.90,(hits,total)
    print(f'Metal trace shift: {dx} physical pixels right; {hits}/{total} matched',flush=True)


def review(args, tmp):
    app = tmp / 'Makepad DSO.app'
    subprocess.run(['ditto', args.bundle, app], check=True)
    exe = app / 'Contents/MacOS/makepad-dso'
    shutil.copy2(args.binary, exe)
    exe.chmod(0o755)
    subprocess.run(['codesign', '--force', '--sign', '-', app], check=True)
    env = {**os.environ, 'TMPDIR': str(tmp), 'MAKEPAD_NEW_INSTANCE': '1',
           'MAKEPAD_HIDE_WINDOWS': '1', 'MAKEPAD_HAL_BACKEND': 'metal', 'MAKEPAD_REMOTE': '1'}
    for key in ('MAKEPAD_DSO_PANEL', 'MAKEPAD_DSO_LEDS', 'MAKEPAD_DSO_ADDR'):
        env.pop(key, None)
    width = args.width
    height = 600 if width == 1024 else 480
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    control_listener = None
    control_args = []
    if args.batch in ('exchange','fit','appearance','persistence','screen','grade','dots'):
        control_path = str(tmp / 'fixture-trigger.sock')
        control_listener = socket.socket(socket.AF_UNIX)
        control_listener.bind(control_path)
        control_listener.listen(1)
        control_listener.settimeout(4)
        control_args = ['--control-socket', control_path]
    with (out / 'app.log').open('w') as log:
        p = subprocess.Popen([exe, '--stream-stdin', *control_args, '--remote', '--window',
                              f'{width//2}x{height//2}@2'], env=env, cwd=tmp,
                             stdin=subprocess.PIPE, stdout=log, stderr=subprocess.STDOUT)
    def eval_dso(expr):
        with socket.socket(socket.AF_UNIX) as sock:
            sock.settimeout(5)
            sock.connect(str(tmp / f'makepad-dso-{os.getuid()}/control.sock'))
            sock.sendall(('mod.dso.' + expr).encode())
            sock.shutdown(socket.SHUT_WR)
            response = sock.makefile('rb').read().decode()
            if not response.startswith('OK\n'):
                raise ValueError(response)
            return response[3:]
    def wait(predicate):
        end = time.monotonic() + 12
        state = {}
        while time.monotonic() < end:
            if p.poll() is not None:
                raise RuntimeError((out / 'app.log').read_text()[-1000:])
            try:
                state = json.loads(eval_dso('status()'))
                if predicate(state):
                    return state
            except (ConnectionRefusedError, FileNotFoundError):
                pass
            except ValueError as error:
                # Under load the local server can time out reading a request.
                # Only this read-only status poll is safe to repeat.
                if 'Expected UTF-8 Splash source, at most 256 KiB.' not in str(error):
                    raise
            time.sleep(0.04)
        raise AssertionError(state)
    def inspect(*words):
        return subprocess.check_output([args.makepad, 'inspect', str(p.pid), *words],
                                       env=env, cwd=tmp, timeout=12, text=True)
    def box(name):
        tree = json.loads(inspect('ui', 'find', 'q=path=' + name, 'json=1'))
        return next(node['bounds'] for branch in tree['trees'] for node in branch['nodes'])
    def tap(name):
        x, y, w, h = box(name)
        assert w >= 44 and h >= 44, (name, w, h)
        for phase in ('start','stop'):
            inspect('mouse', 'k=touch', 'phase='+phase, 'id=41', f'x={x+w/2}', f'y={y+h/2}', 'wait=1')
    def show(name,hint=1):
        for _ in range(14):
            try:
                x,y,w,h=box(name)
                _,tabs_y,_,tabs_h=box('system_tab')
                if w>=44 and h>=44 and y>=tabs_y+tabs_h+3 and y+h<=height-60:
                    return (x,y,w,h)
                direction=hint if h<=0 else (1 if y+h>height-60 else -1)
            except StopIteration:
                direction=hint
            inspect('mouse','k=scroll',f'x={width//2}',f'y={round(height*.62)}','dx=0',f'dy={direction*68}')
            time.sleep(.10)
        grab('control-unavailable')
        raise AssertionError(('control not visible',name,box(name),box('system_tab')))
    rates = {}
    def grab(name):
        time.sleep(0.2)
        inspect('grab', 'out=' + str(out / (name+'.png')))
        if name in ('first-frame','panned','mask-failure','reference','time-histogram','voltage-histogram','event-table','pulse-width','edge-copy','exported-marks','gate-before','gate-fitted','grid-full','trace-dim','appearance-controls','held-history','phosphor-controls','cursor-on','screen-controls','grade-3-1','grade-controls','sample-dots','wave-controls'):
            rates[name] = []
            for _ in range(5):
                time.sleep(0.52)
                state = json.loads(eval_dso('status()'))
                rates[name].append([state['display_fps'],state.get('waveforms_per_second'),state.get('hardware_fps')])
    lock = threading.Lock()
    stopped = threading.Event()
    current = None

    def send(n, **kwargs):
        nonlocal current
        with lock:
            current = packet(n, **kwargs)
            p.stdin.write(current)
            p.stdin.flush()
        wait(lambda s: s.get('hardware_frames') == n)
    def raw():
        return json.loads(eval_dso('status()'))['raw_inspector']
    def heartbeat():
        while not stopped.wait(0.4):
            with lock:
                if current:
                    p.stdin.write(current)
                    p.stdin.flush()

    sender = threading.Thread(target=heartbeat, daemon=True)
    sender.start()
    try:
        if args.batch == 'three-panes':
            send(1701, channels=(1,2,3), display_wave=True)
            eval_dso('channel_layout("grid")')
            for channel in (1,2,3):
                eval_dso(f'channel_render_mode({channel},"trace")')
            eval_dso('focus(true)')
            grab('three-channel-grid')
            for phase, x in [('start',.88), ('move',.78), ('move',.68), ('stop',.64)]:
                inspect('mouse','k=touch','phase='+phase,'id=35',f'x={width*x}',f'y={height*.77}','wait=1')
            st = wait(lambda s: s['channels']['ch3']['render_mode'] == 'phosphor')
            assert st['channel'] == 3
            assert all(st['channels'][key]['render_mode']=='trace' for key in ('ch1','ch2'))
            print('PASS',width,'bottom-right gesture addresses full-width third channel',flush=True)
            return
        if args.batch == 'scroll-time':
            send(1701, impulse=True, running=True)
            eval_dso('channel_render_mode(1,"spectrum_scroll")')
            eval_dso('overlays_visible(false)')
            eval_dso('focus(true)')
            def bands(name):
                grab(name)
                read = rgb_bitmap(out / (name+'.png'))
                w = 2*width
                y = height
                dark = read(4, y)
                return [x for x in range(w) if max(abs(a-b) for a,b in zip(read(x,y),dark)) > 28]
            first = bands('cold-spectrogram')
            assert first and min(first) > 1.72*width and len(first) <= 4, first
            t0 = time.monotonic()
            time.sleep(1.45)
            drift = bands('spectrogram-no-arrivals')
            dt = time.monotonic() - t0
            assert drift and len(drift) <= 4
            shift = max(first) - max(drift)
            assert abs(shift - 2*width*dt/30) < .035*width, (shift,dt)
            # One new observed sweep after a gap. The empty interval separates
            # the two one-column bands, both at the original time scale.
            send(1702, impulse=True, running=True)
            resumed = bands('spectrogram-gap')
            assert 2 <= len(resumed) <= 8 and max(resumed)-min(resumed) > .06*width, resumed
            send(1703, impulse=True, running=False)
            frozen = bands('spectrogram-stop')
            time.sleep(.8)
            assert bands('spectrogram-stop-held') == frozen
            print('PASS',width,'fixed 30-second FFT history; startup width',len(first),
                  'idle displacement',shift,'pixels; gap',max(resumed)-min(resumed),'pixels',flush=True)
            return
        if args.batch == 'fra':
            # Both RAW inputs carry the same 64-sample tone, CH2 at half amplitude.
            # The unrelated display envelope catches use of the wrong sample source.
            send(1701, narrow=True, amplitude=8., channels=(1, 2))
            eval_dso('focus(false)')
            time.sleep(.35)
            tap('system_tab')
            tap('fra_open')
            wait(lambda s: s['fra']['open'])
            tap('fra_capture')
            point = wait(lambda s: s['fra']['points'] == 1)['fra']['point']
            assert point['hardware_record'] == 1701
            assert point['excitation_source'] == point['response_source'] == 'timed_raw'
            assert abs(point['frequency_hz'] - 625000) < 1, point
            assert abs(point['gain_db'] - 20 * math.log10(.5)) < .001, point
            assert abs(point['phase_deg']) < .01, point
            grab('streamed-frequency-response')
            tap('fra_capture')
            duplicate = wait(lambda s: 'already' in s['fra']['message'])['fra']
            assert duplicate['points'] == 1
            # Swiping away from either instrument page must leave its data intact.
            for control in ('fra_clear', 'generator_output'):
                if control == 'generator_output':
                    eval_dso('generator_menu(true)')
                    wait(lambda s: s['generator']['open'])
                    time.sleep(.25)
                x, y, w, h = box(control)
                for phase, arc in [('start', 0), ('move', 40), ('move', 110), ('stop', 120)]:
                    inspect('mouse', 'k=touch', 'phase='+phase, 'id=52',
                            f'x={x + w*.2 + arc}', f'y={y + h*.5}', 'wait=1')
                state = wait(lambda s: s['trigger_menu'] and not s['fra']['open'] and not s['generator']['open'])
                assert state['fra']['points'] == 1
            print('PASS', width, 'two-channel streamed RAW frequency response', point, flush=True)
            return
        if args.batch == 'dots':
            send(1701,display_level=0.)
        elif args.batch == 'exchange':
            send(1701,pulses=True,channels=(1,2),trigger=(3,2,2,0.1875),family=1)
        else:
            send(1701,pulses=args.batch=='search',narrow=args.batch=='fit',display_wave=args.batch=='appearance')
        eval_dso('focus(false)')
        time.sleep(0.4)
        tap('raw_open')
        wait(lambda s:s.get('raw_inspector',{}).get('hardware_frames')==1701)
        if args.batch == 'dots':
            eval_dso('graticule("none")')
            eval_dso('raw_window(2048,.5)')
            r=raw()
            span=r['last_index']-r['first_index']
            assert span==16,r
            def row_runs(name,x0,x1,yy):
                yellow=bitmap(out/(name+'.png'))
                runs=[]
                for x in range(round(x0),round(x1)):
                    if any(yellow(x,y) for y in range(round(yy)-3,round(yy)+4)):
                        if runs and runs[-1][1]==x: runs[-1][1]+=1
                        else: runs.append([x,x+1])
                return [right-left for left,right in runs]
            x,tab_y,_,_=box('raw_zoom_tab')
            _,y,_,header=box('raw_latest')
            w=width-2*x
            left,right=2*(x+.03*w),2*(x+.97*w)
            grab('raw-vector')
            yellow=bitmap(out/'raw-vector.png')
            candidates=range(round(2*(y+header+12)),round(2*(tab_y-60)))
            yy=max(candidates,key=lambda row:sum(yellow(px,row) for px in range(round(left),round(right),4)))
            vector=row_runs('raw-vector',left,right,yy)
            eval_dso('trace_style("dots")')
            grab('raw-dots')
            dots=row_runs('raw-dots',left,right,yy)
            assert len(vector)==1 and len(dots)==15 and max(dots)<10,(vector,dots)
            assert r['hardware_frames']==raw()['hardware_frames']

            tap('raw_close')
            eval_dso('channel_render_mode(1,"trace")')
            eval_dso('focus(true)')
            def live(name,v):
                grab(name)
                return row_runs(name,.06*width,1.94*width,2*height*(.5-v/4))
            send(1702,display_level=.8,stride=2048,raw=False)
            eval_dso('trace_weight(1)')
            thin=live('sample-dots',.8)
            eval_dso('trace_weight(5)')
            thick=live('heavy-dots',.8)
            assert len(thin)==len(thick)==15 and min(thick)>max(thin)+2,(thin,thick)
            eval_dso('trace_style("vector")')
            connected=live('sample-vector',.8)
            assert len(connected)==1 and connected[0]>width*1.7,connected
            eval_dso('trace_style("dots")')
            send(1703,display_level=.8,provenance=1,raw=True,raw_level=-.8,stride=2048)
            assert sum(live('dots-raw-source',-.8))>width*1.7
            assert not row_runs('dots-raw-source',.06*width,1.94*width,height*.6)
            send(1704,display_level=.8,provenance=1,raw=False,stride=2048)
            assert not live('dots-waiting',.8)
            eval_dso('channel_render_mode(1,"phosphor")')
            eval_dso('persistence_time("min")')
            send(1705,display_level=-.8,raw=False,stride=2048)
            assert len(live('phosphor-dots',-.8))==15
            eval_dso('focus(false)')
            time.sleep(.35)
            tap('system_tab')
            tap('appearance_toggle')
            show('wave_open')
            tap('wave_open')
            show('style_vector')
            tap('style_vector')
            wait(lambda s:s['trace_style']=='vector')
            tap('style_dots')
            wait(lambda s:s['trace_style']=='dots')
            grab('wave-controls')
            assert not select.select([control_listener],[],[],0)[0]
            metrics=dict(raw_points=len(dots),visible_live_points=len(thin),
                         thin=statistics.median(thin),thick=statistics.median(thick),vector=connected[0])
            (out/'rates.json').write_text(json.dumps(rates,indent=2)+'\n')
            (out/'pixel-check.json').write_text(json.dumps(metrics,indent=2)+'\n')
            print('PASS',width,'native measured sample dots',metrics,flush=True)
            return
        if args.batch == 'grade':
            tap('raw_close')
            eval_dso('channel_render_mode(1,"trace")')
            eval_dso('focus(true)')
            eval_dso('graticule("none")')
            send(1702, display_level=.8, raw=False)
            eval_dso('color_grade(true)')
            def count(n):
                return wait(lambda s:s.get('graded_acquisitions',{}).get('ch1')==n)
            def capture(n,level,expected,**kwargs):
                send(n,display_level=level,**kwargs)
                try:
                    return count(expected)
                except AssertionError:
                    s=json.loads(eval_dso('status()'))
                    raise AssertionError((n,expected,s['graded_acquisitions'],s['hardware_frames'])) from None
            def band(name,level):
                rgb=rgb_bitmap(out/(name+'.png'))
                yy=round(2*height*(.5-level/4))
                values=[]
                for x in range(width*2//3,width*4//3,4):
                    u=max((rgb(xx,y) for xx in range(x,x+4) for y in range(yy-3,yy+4)),
                          key=lambda px: sum(px))
                    values.append(u)
                return [statistics.median(col) for col in zip(*values)]
            def close(actual,expected):
                assert all(abs(a-b)<=3 for a,b in zip(actual,expected)),(actual,expected)
            count(1)
            capture(1703,.8,2,raw=False)
            capture(1704,.8,3,raw=False)
            capture(1931,-.8,4,raw=False)
            grab('grade-3-1')
            high=band('grade-3-1',.8)
            low=band('grade-3-1',-.8)
            close(high,(154,176,102))
            close(low,(50,175,207))
            count(4)
            eval_dso('waveform_freeze(false)')
            grab('grade-last')
            assert max(band('grade-last',.8))<50
            close(band('grade-last',-.8),low)
            eval_dso('waveform_freeze(true)')
            # RAW has a known opposite voltage and 32 samples per display entry.
            # It receives one hit per pixel and record on its own calibrated axis.
            capture(1932,-.8,1,raw=True,raw_level=.8)
            grab('grade-raw')
            close(band('grade-raw',.8),(255,125,41))
            assert max(band('grade-raw',-.8))<50
            capture(1933,-.8,0,raw=False,provenance=1)
            grab('grade-envelope')
            assert max(band('grade-envelope',.8))<50
            capture(1934,.8,0,raw=False,provenance=0)
            capture(1935,-.8,1,raw=False)
            capture(1936,-.8,2,raw=False)
            eval_dso('clear_phosphor()')
            count(1)
            # Cross the first byte boundary in the packed GPU hit counter.
            for n in range(2,258):
                capture(1935+n,-.8,n,raw=False)
            grab('grade-257')
            close(band('grade-257',-.8),(255,125,41))

            eval_dso('focus(false)')
            time.sleep(.35)
            tap('system_tab')
            time.sleep(.3)
            a,g=box('appearance_toggle'),box('generator_open')
            assert a[1]==g[1] and a[3]>=44 and a[1]+a[3]<height-60,(a,g)
            tap('appearance_toggle')
            show('wave_open')
            tap('wave_open')
            show('grade_off')
            tap('grade_off')
            assert not wait(lambda s:not s['color_grade'])['color_grade']
            tap('grade_on')
            count(1)
            tap('grade_clear')
            count(1)
            grab('grade-controls')
            assert not select.select([control_listener],[],[],0)[0]
            (out/'rates.json').write_text(json.dumps(rates,indent=2)+'\n')
            metrics=dict(high=high,low=low,carry=band('grade-257',-.8),system_row=[a,g])
            (out/'pixel-check.json').write_text(json.dumps(metrics,indent=2)+'\n')
            print('PASS',width,'calibrated acquisition color grade',metrics,flush=True)
            return
        if args.batch == 'screen':
            tap('raw_close')
            eval_dso('channel_render_mode(1,"trace")')
            eval_dso('focus(true)')
            eval_dso('graticule("none")')
            send(1702, display_level=-.8, raw=False)
            eval_dso('default_panel("cursor",1)')
            state=wait(lambda s:s['focus'] and s['cursors']=='time')
            assert (state['cursor_brightness'],state['window_transparency'],state['show_scale'])==(80,50,True)
            metrics={}
            def cursor(name,percent):
                eval_dso(f'cursor_brightness({percent})')
                grab(name)
                rgb=rgb_bitmap(out/(name+'.png'))
                x=round(.3*2*width)
                # Bright dashed segments recur every 10 points. The record is
                # flat at -.8 V throughout this band and the graticule is off.
                return statistics.median(max(rgb(xx,y)[1] for xx in range(x-3,x+4))-rgb(x+9,y)[1]
                    for y in range(2*(height//4//10*10+2),height,20))
            metrics['cursor']=[cursor(n,v) for n,v in [('cursor-on',100),('cursor-dim',20),('cursor-zero',0)]]
            full,dim,zero=metrics['cursor']
            assert full>130 and 10<dim<full*.5 and zero==0,metrics
            eval_dso('show_scale(false)')
            grab('scales-hidden')
            on=rgb_bitmap(out/'cursor-zero.png')
            off=rgb_bitmap(out/'scales-hidden.png')
            metrics['label_pixels']=sum(on(x,y)!=off(x,y) for y in range(height*2-40,height*2)
                                       for x in range(8,width*2-8))
            assert metrics['label_pixels']>200,metrics
            # Keep the acquisition header and the A/B timing readout identical.
            assert all(on(x,y)==off(x,y) for y in range(15,170) for x in range(160,width*2-240))
            eval_dso('focus(false)')
            time.sleep(.35)
            tap('system_tab')
            appearance = box('appearance_toggle')
            generator = box('generator_open')
            _, tab_y, _, tab_h = box('system_tab')
            for x, y, w, h in (appearance, generator):
                assert w >= 44 and h >= 44 and 0 <= x <= width - w, (x, y, w, h)
                assert tab_y + tab_h <= y <= height - 60 - h, (y, h)
            assert appearance[1] == generator[1], (appearance, generator)
            grab('system-first-row')
            tap('appearance_toggle')
            show('screen_open')
            tap('screen_open')
            show('window_transparency')
            _,y1,_,h=box('cursor_brightness')
            _,y2,_,_=box('window_transparency')
            line=(y1+h+y2)/2
            assert y2-(y1+h)>=6, (y1,h,y2)
            level=4*(.5-line/height)
            send(1703, display_level=level, raw=False)
            metrics['glass']=[]
            for percent in [0,50,100]:
                eval_dso(f'window_transparency({percent})')
                name='glass-'+str(percent)
                grab(name)
                rgb=rgb_bitmap(out/(name+'.png'))
                yy=round(line*2)
                contrasts=[]
                for x in range(round(.4*width)*2,round(.6*width)*2,3):
                    contrasts.append(max(rgb(x,y)[1] for y in range(yy-3,yy+4))-rgb(x,yy-6)[1])
                metrics['glass'].append(statistics.median(contrasts))
            opaque,mid,clear=metrics['glass']
            assert opaque<=3 and 3<mid<clear-30 and clear>120,metrics
            for name,positions in [('window_transparency',[.75,.5,.32]),('cursor_brightness',[.15,.45,.68])]:
                x,y,w,h=show(name)
                old=wait(lambda s:True)[name]
                for phase,f in zip(('start','move','stop'),positions):
                    inspect('mouse','k=touch','phase='+phase,'id=29',f'x={x+f*w}',f'y={y+h*.6}','wait=1')
                wait(lambda s:s[name]!=old and not s['focus'])
            show('scale_on',-1)
            tap('scale_on')
            wait(lambda s:s['show_scale'])
            grab('screen-controls')
            tap('screen_back')
            assert not select.select([control_listener],[],[],0)[0]
            (out/'rates.json').write_text(json.dumps(rates,indent=2)+'\n')
            (out/'pixel-check.json').write_text(json.dumps(metrics,indent=2)+'\n')
            print('PASS',width,'native screen display',metrics,flush=True)
            return
        if args.batch == 'persistence':
            tap('raw_close')
            eval_dso('focus(true)')
            eval_dso('channel_render_mode(1,"phosphor")')
            eval_dso('graticule("none")')
            assert wait(lambda s:s['focus'] and s['persistence'])['persistence_time']=='auto'
            metrics = {}
            def measure(name):
                grab(name)
                rgb=rgb_bitmap(out/(name+'.png'))
                # +/- 0.8 V on a 500 mV/div eight-division plot. Look across its
                # middle third, comparing the trace to an adjacent blank scanline.
                def contrast(v):
                    y=round(2*height*(.5-v/4))
                    return statistics.median(max(rgb(x,yy)[1] for yy in range(y-5,y+6))-rgb(x,y+14)[1]
                                             for x in range(width*2//3,width*4//3,3))
                metrics[name]=[contrast(.8),contrast(-.8)]
                return metrics[name]
            def level(n,v,running=True):
                send(n,display_level=v,running=running,raw=False)
                time.sleep(.12)
            def setting(value):
                eval_dso('persistence_time("'+value+'")')
                wait(lambda s:s['persistence_time']==value)
            setting('infinite')
            level(1702,.8)
            level(1703,-.8)
            time.sleep(.65)
            a,b=measure('infinite-running')
            assert 20<a<b and b>125,metrics
            eval_dso('channel_render_mode(1,"trace")')
            time.sleep(.18)
            eval_dso('channel_render_mode(1,"phosphor")')
            a,b=measure('infinite-return')
            assert a>20 and b>125,metrics
            level(1704,-.8,False)
            a,b=measure('held-history')
            assert a>20 and b>125,metrics
            eval_dso('waveform_freeze(false)')
            a,b=measure('last-only')
            assert a<3 and b>125,metrics
            eval_dso('waveform_freeze(true)')
            a,b=measure('held-again')
            assert a>20 and b>125,metrics
            eval_dso('clear_phosphor()')
            a,b=measure('cleared-phosphor')
            assert a<3 and b>125,metrics

            setting('10s')
            level(1705,.8)
            level(1706,-.8)
            a,_=measure('finite-early')
            assert a>20,metrics
            time.sleep(.8)
            later,_=measure('finite-later')
            assert 5<later<a-8,metrics
            level(1707,-.8,False)
            early,b=measure('finite-stopped')
            time.sleep(1.2)
            held,b=measure('finite-still-stopped')
            assert abs(early-held)<=1 and held>3 and b>125,metrics
            setting('100ms')
            level(1708,.8)
            level(1709,-.8,False)
            a,b=measure('short-expired')
            assert a<3 and b>125,metrics
            setting('min')
            level(1710,.8)
            level(1711,-.8)
            a,b=measure('minimum')
            assert a<3 and b>125,metrics

            # Both enabled inputs share a pane. The overlay must apply the
            # lifetime to every front stroke, including the topmost channel.
            def pair():
                assert not select.select([control_listener],[],[],0)[0]
                eval_dso('default_panel("channel_pair",12)')
                with control_listener.accept()[0] as remote:
                    assert remote.makefile('rb').read() == b'mod.dso.focus_channel(1)'
                    remote.sendall(b'OK\ntrue')
            send(1712, display_level=-.8, running=True, channels=(1,2), raw=False)
            pair()
            wait(lambda s:s['channels']['ch1']['view_group']==s['channels']['ch2']['view_group'])
            setting('100ms')
            send(1713, display_level=-.8, running=True, channels=(1,2), raw=False)
            a,b=measure('overlay-expired')
            assert max(a,b)<3,metrics
            send(1714, display_level=-.8, running=False, channels=(1,2), raw=False)
            a,b=measure('overlay-stopped')
            assert a<3 and b>125,metrics
            pair()
            level(1715,-.8,False)

            eval_dso('focus(false)')
            time.sleep(.35)
            tap('system_tab')
            show('appearance_toggle')
            tap('appearance_toggle')
            show('persistence_open')
            tap('persistence_open')
            for name,value in [('persist_infinite','infinite'),('persist_100','100ms'),('persist_min','min')]:
                show(name,-1)
                tap(name)
                wait(lambda s:s['persistence_time']==value)
            for name,hold in [('persist_last',False),('persist_freeze',True)]:
                show(name)
                tap(name)
                wait(lambda s:s['waveform_freeze']==hold)
            show('persist_clear',-1)
            tap('persist_clear')
            grab('phosphor-controls')
            tap('persistence_back')
            assert not select.select([control_listener],[],[],0)[0]
            (out/'rates.json').write_text(json.dumps(rates,indent=2)+'\n')
            (out/'pixel-check.json').write_text(json.dumps(metrics,indent=2)+'\n')
            print('PASS',width,'native phosphor persistence',metrics,flush=True)
            return
        if args.batch=='appearance':
            status=lambda:json.loads(eval_dso('status()'))
            sample=eval_dso('raw_point(1000)')
            assert status()['grid_brightness']==50 and status()['trace_intensity']==50
            grab('grid-full')
            eval_dso('graticule("half")')
            grab('grid-half')
            eval_dso('graticule("none")')
            grab('grid-none')
            eval_dso('grid_brightness(0)')
            eval_dso('graticule("full")')
            grab('grid-zero')
            eval_dso('grid_brightness(100)')
            grab('grid-bright')
            eval_dso('trace_intensity(10)')
            grab('trace-dim')
            assert eval_dso('raw_point(1000)')==sample and status()['trace_weight']==2.5
            images={name:rgb_bitmap(out/(name+'.png')) for name in
                    ('grid-full','grid-half','grid-none','grid-zero','grid-bright','trace-dim')}
            left,_,_,_=box('raw_zoom_tab')
            _,header,_,height_key=box('raw_latest')
            y1=round(2*(header+height_key+25))
            _,tab_y,_,_=box('raw_zoom_tab')
            y2=round(2*(tab_y-96))
            def grid_delta(name,pos):
                x=round(2*(left+(width-2*left)*pos))
                # Subpixel coordinates and clipping differ across DPI. Inspect the
                # strongest column in a five-pixel neighborhood at the known tick.
                return max(statistics.median(images[name](px,py)[1]-images['grid-none'](px,py)[1]
                        for py in range(y1,y2,4)) for px in range(x-2,x+3))
            off={n:grid_delta(n,.2) for n in images if n!='trace-dim'}
            center={n:grid_delta(n,.5) for n in images if n!='trace-dim'}
            assert off['grid-full']>5 and off['grid-half']==off['grid-zero']==0,off
            assert center['grid-full']==center['grid-half'] and center['grid-full']>5 and center['grid-zero']==0,center
            assert off['grid-bright']>off['grid-full'] and center['grid-bright']>center['grid-full']
            samples=[]
            for px in range(round(width*.25),round(width*1.75),5):
                for py in range(y1,y2):
                    r,g,b=images['grid-bright'](px,py)
                    if r>180 and g>180 and b<0.77*g:
                        samples.append((g,images['trace-dim'](px,py)[1]))
            assert len(samples)>100 and statistics.median(b for a,b in samples)<100
            tap('raw_close')
            eval_dso('focus(false)')
            time.sleep(.35)
            tap('system_tab')
            show('appearance_toggle')
            tap('appearance_toggle')
            show('trace_intensity')
            grab('appearance-controls')
            # Both horizontal drags are local slider gestures inside the otherwise swipeable sheet.
            for key in ['trace_intensity','grid_brightness']:
                x,y,w,h=show(key)
                assert h>=44 and w>=44
                old=status()[key]
                positions=(.18,.50,.72) if key=='trace_intensity' else (.70,.39,.31)
                for phase,f in zip(('start','move','stop'),positions):
                    inspect('mouse','k=touch','phase='+phase,'id=27',f'x={x+f*w}',f'y={y+h*.60}','wait=1')
                assert status()[key]!=old and status()['focus'] is False,(key,old,status()[key])
            show('graticule_half',-1)
            tap('graticule_half')
            assert status()['graticule']=='half'
            tap('appearance_done')
            tap('settings_close')
            eval_dso('channel_render_mode(1,"trace")')
            wait(lambda s:s['render_mode']=='trace' and s['focus'])
            grab('acquisition-half')
            assert not select.select([control_listener],[],[],0)[0]
            (out/'rates.json').write_text(json.dumps(rates,indent=2)+'\n')
            metrics=dict(off_axis=off,center=center,trace_pixels=len(samples),
                         brightness=[statistics.median(a for a,b in samples),statistics.median(b for a,b in samples)])
            (out/'pixel-check.json').write_text(json.dumps(metrics,indent=2)+'\n')
            print('PASS',width,'native graticule and intensity',metrics,flush=True)
            return
        if args.batch == 'fit':
            t0,dt=-0.0002,2.5e-8
            lo,hi=-0.075,0.157
            tap('raw_hist_tab')
            eval_dso(f'histogram_gate("voltage",{t0+999.5*dt},{t0+1143.5*dt},{lo},{hi})')
            tap('hist_stats')
            pre=raw()
            before=pre['histogram']
            assert before['hits']==144 and before['display_volts_per_div']==10 and not before['fitted']
            grab('gate-before')
            tap('hist_fit')
            post=raw()
            after=post['histogram']
            assert after['fitted'] and post['last_index']-post['first_index']<165
            assert abs(after['display_volts_per_div']-(hi-lo)*1.10/8)<1e-14
            for key in before:
                if key not in ('fitted','display_volts_per_div','display_center_volts'):
                    assert before[key]==after[key],key
            grab('gate-fitted')
            # Count the real Metal trace height, excluding captions and overview.
            left,tab_y,_,_=box('raw_zoom_tab')
            _,top,_,header_height=box('raw_latest')
            x,y=left,top+header_height+4
            w,h=width-2*left,tab_y-y-32
            def trace_height(name):
                yellow=bitmap(out/(name+'.png'))
                rows=[py for py in range(round(2*(y+1)),round(2*(y+h-59)))
                      if any(yellow(px,py) for px in range(round(2*(x+w*.1)),round(2*(x+w*.9)),4))]
                assert rows
                return max(rows)-min(rows)+1
            heights=[trace_height(name) for name in ('gate-before','gate-fitted')]
            assert heights[0]<=12 and heights[1]>=100,heights
            tap('hist_fit')
            restored=raw()
            assert restored['histogram']==before and restored['first_index']==pre['first_index'] and restored['last_index']==pre['last_index']
            tap('hist_stats')
            tap('hist_view')
            tap('hist_signal')
            d=raw()['histogram']
            assert d['hits']==32768 and d['fitted'] and abs((d['high_volts']-d['low_volts'])-0.22925)<1e-6
            tap('hist_draw')
            _,tab_y,_,_=box('raw_zoom_tab')
            h=tab_y-y-32
            for phase,fx,fy in [('start',.2,.19),('move',.6,.51),('stop',.8,.72)]:
                inspect('mouse','k=touch','phase='+phase,'id=20',f'x={x+fx*w}',f'y={y+fy*(h-58)}','wait=1')
            d=raw()['histogram']
            assert 0.11<d['high_volts']-d['low_volts']<0.15 and d['fitted'],d
            tap('raw_zoom_tab')
            assert raw()['histogram']['fitted'] is False
            assert raw()['first_index']==pre['first_index'] and raw()['last_index']==pre['last_index']
            assert not select.select([control_listener],[],[],0)[0]
            tap('raw_close')
            (out/'rates.json').write_text(json.dumps(rates,indent=2)+'\n')
            (out/'height.json').write_text(json.dumps(heights)+'\n')
            print('PASS',width,'histogram fit and restore, 144 calibrated counts, trace pixels',heights,'zero instrument writes',flush=True)
            return
        if args.batch == 'exchange':
            tap('raw_find')
            tap('search_edit')
            tap('search_get_trigger')
            q = raw()
            assert q['channel'] == 2 and q['hardware_frames'] == 1701
            assert q['search']['kind'] == 'falling' and q['search']['threshold_volts'] == 0.1875
            assert json.loads(eval_dso('raw_point(15)'))['volts'] == 0.375
            assert not select.select([control_listener],[],[],0)[0]
            eval_dso('inspect_raw(1)')
            eval_dso('raw_search("rising",-0.0625)')
            tap('search_set_trigger')
            with control_listener.accept()[0] as remote:
                forwarded=remote.makefile('rb').read().decode()
                assert forwarded == 'mod.dso.edge_criteria(1, "rising", -6.25e-2)',forwarded
                remote.sendall(b'OK\ntrue')
            assert raw()['search']['applying_trigger']
            send(1702,pulses=True,channels=(1,2),trigger=(3,1,1,-0.0625),family=1)
            wait(lambda s: not s['raw_inspector']['search']['applying_trigger'])
            assert 'confirmed' in raw()['message'] and raw()['hardware_frames'] == 1701
            grab('edge-copy')
            eval_dso('raw_search("high_short",0,0.0000125)')
            tap('search_set_trigger')
            assert not select.select([control_listener],[],[],0)[0]
            tap('search_list')
            tap('search_export')
            state=wait(lambda s:s['raw_inspector']['search'].get('csv_path'))
            saved=Path(state['raw_inspector']['search']['csv_path'])
            assert saved.name.startswith(f'events-CH1-1701-{p.pid}-')
            try:
                with saved.open() as data:
                    marks=list(csv.DictReader(data))
                assert len(marks)==3 and [r['event'] for r in marks]==['1','2','3']
                for row,i,span in zip(marks,[0,3,6],[180,120,380]):
                    assert row['channel']=='CH1' and row['hardware_record']=='1701'
                    assert row['kind']=='high_short' and float(row['threshold_volts'])==0
                    assert abs(float(row['limit_seconds'])-12.5e-6)<1e-15
                    assert abs(float(row['start_seconds'])-(-0.0002+(1508+i*3900)*2.5e-8))<1e-15
                    assert abs(float(row['width_seconds'])-span*2.5e-8)<1e-15
                assert not saved.with_suffix('.part').exists()
                grab('exported-marks')
                shutil.copy2(saved,out/'verified-marks.csv')
            finally:
                saved.unlink(missing_ok=True)
            send(1703,pulses=True,channels=(1,2),trigger=(3,2,2,0.1875),family=1)
            tap('search_edit')
            tap('search_get_trigger')
            assert 'unavailable' in raw()['message'] and raw()['channel']==1
            assert raw()['hardware_frames']==1701
            assert not select.select([control_listener],[],[],0)[0]
            for j,(token,label) in enumerate([(9,'Window'),(2,'Pulse'),(6,'Video'),(0,'unknown')]):
                send(1704+j,pulses=True,channels=(1,2),trigger=(3,2,1,0.125),family=token)
                eval_dso('raw_search("rising",0)')
                tap('search_get_trigger')
                tap('search_set_trigger')
                q=raw()['search']
                assert q['kind']=='rising' and not q['applying_trigger'] and not q['can_read_edge'] and not q['can_apply_edge']
                assert not select.select([control_listener],[],[],0)[0]
                for call in ['search_trigger("read")','search_trigger("apply")','edge_criteria(1,"either",0)']:
                    try:
                        eval_dso(call)
                    except ValueError as e:
                        assert label.lower() in str(e).lower(),(call,str(e))
                    else:
                        raise AssertionError((call,label))
                if token==9:
                    grab('inactive-edge')
            send(1708,pulses=True,channels=(1,2),trigger=(3,1,1,-0.0625),family=1)
            eval_dso('raw_search("falling",0.125)')
            tap('search_set_trigger')
            with control_listener.accept()[0] as remote:
                forwarded=remote.makefile('rb').read().decode()
                assert 'edge_criteria(1, "falling", 1.25e-1)' in forwarded,forwarded
                remote.sendall(b'OK\ntrue')
            assert raw()['search']['applying_trigger']
            # Legacy EDGE fields match the requested values after the active
            # detector has changed to Window. This must cancel confirmation.
            send(1709,pulses=True,channels=(1,2),trigger=(3,2,1,0.125),family=9)
            changed=wait(lambda s:not s['raw_inspector']['search']['applying_trigger'])
            notice=changed['raw_inspector']['message']
            assert 'Window' in notice and 'confirmed' not in notice,notice
            assert not select.select([control_listener],[],[],0)[0]
            tap('raw_close')
            (out/'rates.json').write_text(json.dumps(rates,indent=2)+'\n')
            print('PASS',width,'edge source/slope/level read and acknowledged apply, pulse guard, calibrated CSV marks',flush=True)
            return
        if args.batch=='search':
            t0,dt=-0.0002,2.5e-8
            tap('raw_find')
            q=raw()['search']
            assert q['count']==9 and q['selected']==1, q
            assert abs(q['seconds']-(t0+1508*dt))<1e-14
            grab('first-search')
            tap('search_last')
            q=raw()['search']
            assert q['selected']==9 and abs(q['seconds']-(t0+(32768-98-0.5)*dt))<1e-14
            tap('search_first')
            tap('search_next')
            tap('search_prev')
            assert raw()['search']['selected']==1
            tap('search_list')
            tap('search_next')
            assert [r['number'] for r in raw()['search']['rows']]==[4,5,6]
            grab('event-table')
            tap('search_row_b')
            q=raw()['search']
            assert q['selected']==5 and abs(q['seconds']-(t0+(1508+4*3900)*dt))<1e-14
            assert raw()['from_seconds']<=q['seconds']<=raw()['to_seconds']
            tap('search_edit')
            tap('search_kind')
            q=raw()['search']
            assert q['kind']=='falling' and q['count']==9
            tap('search_raise')
            assert abs(raw()['search']['threshold_volts']-0.05)<1e-12
            tap('search_lower')
            tap('search_edit')
            eval_dso(f'raw_search("high_short",0,{500*dt})')
            q=raw()['search']
            assert q['count']==3 and abs(q['pulse_seconds']-180*dt)<1e-15,q
            tap('search_next')
            tap('search_last')
            q=raw()['search']
            assert q['selected']==3 and abs(q['seconds']-(t0+(1508+6*3900)*dt))<1e-14
            assert abs(q['pulse_seconds']-380*dt)<1e-15
            grab('pulse-width')
            tap('search_edit')
            tap('search_longer')
            assert raw()['search']['count']==6
            tap('search_shorter')
            assert raw()['search']['count']==3
            eval_dso(f'raw_search("high_long",0,{500*dt})')
            assert raw()['search']['count']==5
            eval_dso(f'raw_search("low_long",0,{1000*dt})')
            assert raw()['search']['count']==9
            eval_dso('raw_search("either",2.0)')
            assert raw()['search']['count']==0
            eval_dso('raw_search("either",0)')
            assert raw()['search']['count']==18
            send(1702,raw=False)
            tap('raw_latest')
            assert raw().get('points') is None and raw()['search']['count']==0
            tap('raw_zoom_tab')
            tap('raw_close')
            (out/'rates.json').write_text(json.dumps(rates,indent=2)+'\n')
            print('PASS',width,'edge and pulse calibration, first/last/adjacent navigation, table and empty source',flush=True)
            return
        if args.batch=='histogram':
            tap('raw_hist_tab')
            wait(lambda s:s['raw_inspector'].get('histogram',{}).get('hits')==32768)
            tap('hist_stats')
            grab('voltage-histogram')
            tap('hist_stats')
            t0,dt=-0.0002,2.5e-8
            first,last=1000,1143
            t1,t2=t0+first*dt,t0+last*dt
            eval_dso(f'histogram_gate("time",{t1},{t2},-2.0,2.0)')
            dist=raw()['histogram']
            assert dist['hits']==144 and sum(dist['bins'])==144,dist
            times=[t0+i*dt for i in range(first,last+1)]
            assert dist['bins'] == expected_bins(times, t1, t2)
            assert abs(dist['mean']-statistics.mean(times))<1e-14
            assert abs(dist['standard_deviation']-statistics.pstdev(times))<1e-14
            tap('hist_axis')
            values=[struct.unpack('<f',struct.pack('<f',0.75*math.sin(2*math.pi*i/4320)+
                    0.18*math.sin(2*math.pi*i/931)))[0] for i in range(first,last+1)]
            dist=raw()['histogram']
            assert dist['axis']=='voltage' and dist['hits']==144
            assert abs(dist['mean']-statistics.mean(values))<1e-10 and dist['minimum']==min(values)
            assert dist['bins'] == expected_bins(values, -2., 2.)
            assert abs(dist['median']-statistics.median(values))<1e-10
            assert abs(dist['median_bin']-statistics.median(values))<=dist['bin_width']/2+1e-10
            tap('hist_run')
            send(1702,amplitude=0.5)
            assert raw()['histogram']['hits']==288
            tap('hist_zero')
            assert raw()['histogram']['hits']==0
            send(1703)
            assert raw()['histogram']['hits']==144
            tap('hist_run')
            tap('hist_view')
            tap('hist_axis')
            tap('hist_size')
            assert raw()['histogram']['size_fraction']==0.45
            tap('hist_draw')
            l,tab_y,w,_=box('raw_zoom_tab')
            _,ty,_,th=box('raw_latest')
            y=ty+th+4
            h=tab_y-y-86
            for phase,fx,fy in [('start',0.14,0.32),('move',0.77,0.47),('stop',0.83,0.58)]:
                inspect('mouse','k=touch','phase='+phase,'id=57',f'x={l+(width-2*l)*fx}',f'y={y+h*fy}','wait=1')
            dist=raw()['histogram']
            assert dist['axis']=='time' and 0<dist['hits']<32768,dist
            tap('hist_stats')
            grab('time-histogram')
            tap('raw_zoom_tab')
            tap('raw_close')
            (out/'rates.json').write_text(json.dumps(rates,indent=2)+'\n')
            print('PASS',width,'gated histograms, count, moments, median bin, accumulation, reset and touch gate',flush=True)
            return
        grab('first-frame')
        tap('raw_in')
        tap('raw_in')
        send(1702, amplitude=0.5)
        assert raw()['hardware_frames']==1701 and raw()['last_index']-raw()['first_index']==8192
        x, controls_y, _, _ = box('raw_zoom_tab')
        w = width - 2*x
        strip_y = controls_y - 46
        for phase, fraction in [('start',0.5),('move',0.98),('stop',1.)]:
            inspect('mouse','k=touch','phase='+phase,'id=41',f'x={x+w*fraction-1}',f'y={strip_y}','wait=1')
        assert raw()['last_index']==32767, raw()
        grab('panned')
        eval_dso('raw_window(1,0.5)')
        original = raw()
        _, top, _, button_h = box('raw_latest')
        graph_y = top + button_h + 70
        def contact(phase, fx):
            inspect('mouse','k=touch','phase='+phase,'id=42',f'x={x+w*fx}',f'y={graph_y}','wait=1')
        grab('plot-pan-before')
        contact('start',0.35)
        contact('move',0.60)
        contact('stop',0.60)
        shifted = raw()
        assert abs((original['first_index']-shifted['first_index'])-2048)<=2, (original,shifted)
        assert shifted['last_index']-shifted['first_index']==8192
        grab('plot-pan-right')
        # Check the trace on the Metal target. Dragging right by a quarter of
        # the width must displace the same yellow waveform to the right.
        assert_trace_shift(out/'plot-pan-before.png',out/'plot-pan-right.png',x,w,
                           top+button_h+24,strip_y-36)
        contact('start',0.60)
        contact('move',0.22)
        assert raw()['first_index']>shifted['first_index']
        contact('cancel',0.22)
        assert raw()['first_index']==shifted['first_index'],raw()
        eval_dso('raw_window(1,0)')
        contact('start',0.14)
        contact('stop',0.86)
        assert raw()['first_index']==0
        eval_dso('raw_window(1,1)')
        contact('start',0.86)
        contact('stop',0.14)
        assert raw()['last_index']==32767
        tap('raw_fit')
        assert (raw()['first_index'],raw()['last_index'])==(0,32767)
        tap('raw_ref_tab')
        tap('raw_store')
        assert raw()['ref_record']==1701
        tap('raw_latest')
        assert raw()['hardware_frames']==1702 and raw()['ref_record']==1701
        grab('reference')
        tap('raw_ref_edit')
        tap('raw_gain')
        tap('raw_shift_up')
        tap('raw_color')
        assert raw()['ref_gain']==2 and raw()['ref_offset']==0.125 and raw()['ref_color']=='Rose'
        eval_dso('reference_label("Golden")')
        assert raw()['ref_label']=='Golden'
        grab('reference-adjusted')
        tap('raw_restore')
        assert raw()['ref_gain']==1 and raw()['ref_offset']==0
        tap('raw_ref_edit')
        tap('raw_difference')
        assert raw()['difference'] and raw()['difference_points']==32768
        point=json.loads(eval_dso('raw_point(32730)'))
        assert abs(point['difference_volts']-0.725)<1e-6,point
        grab('difference')
        tap('raw_difference')
        assert not raw()['difference']
        tap('raw_ref_show')
        assert not raw()['ref_visible']
        tap('raw_slot')
        assert raw()['ref_slot']==2 and 'ref_record' not in raw()
        eval_dso('raw_reference(1,"show")')
        tap('raw_recall')
        assert raw()['hardware_frames']==1701
        tap('raw_latest')
        assert raw()['hardware_frames']==1702
        eval_dso('raw_reference(1,"clear")')
        assert 'ref_record' not in raw()
        tap('raw_test_tab')
        tap('raw_mask')
        tap('raw_start')
        assert raw()['passed']==1 and raw()['failed']==0, raw()
        send(1703, amplitude=1.25)
        wait(lambda s:s['raw_inspector']['failed']==1)
        tap('raw_failure')
        assert raw()['hardware_frames']==1703 and isinstance(raw()['violation_seconds'],float)
        grab('mask-failure')
        tap('raw_start')
        send(1704)
        assert raw()['failed']==1
        tap('raw_reset')
        assert raw()['failed']==0 and raw()['rule']=='mask'
        previous_range = (raw()['first_index'],raw()['last_index'])
        tap('raw_zone')
        # Sweep a forbidden rectangle crossing the calibrated trace.
        tab_x, tab_y, _, _ = box('raw_test_tab')
        _,ty,_,th = box('raw_latest')
        y = ty+th+4
        h = tab_y - y - 86
        for phase,fx,fy in [('start',0.20,0.3),('move',0.60,0.6),('stop',0.68,0.7)]:
            inspect('mouse','k='+{'start':'down','move':'move','stop':'up'}[phase],'b=0',
                    f'x={x+w*fx}', f'y={y+h*fy}', 'wait=1')
        assert raw()['rule']=='exclude',raw()
        assert (raw()['first_index'],raw()['last_index'])==previous_range
        tap('raw_start')
        send(1705)
        wait(lambda s:s['raw_inspector']['failed']>=1)
        grab('zone')
        eval_dso('raw_test_run(false)')
        eval_dso('raw_tool("zoom")')
        send(1706,raw=False)
        tap('raw_latest')
        assert 'points' not in raw()
        grab('unavailable')
        tap('raw_close')
        assert 'raw_inspector' not in json.loads(eval_dso('status()'))
        (out/'rates.json').write_text(json.dumps(rates, indent=2)+'\n')
        print('PASS',width,'pts; pinned record, touch pan, both endpoints',flush=True)
    finally:
        stopped.set()
        sender.join(2)
        if control_listener is not None:
            control_listener.close()
        p.terminate()
        try:
            p.wait(3)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', required=True, type=Path)
    parser.add_argument('--bundle', required=True, type=Path)
    parser.add_argument('--makepad', required=True, type=Path)
    parser.add_argument('--batch', choices=('records','histogram','search','exchange','fit','appearance','persistence','screen','grade','dots','fra','scroll-time','three-panes'), default='records')
    parser.add_argument('--width', choices=(620,1024), type=int, required=True)
    parser.add_argument('--out', required=True, type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='raw-review-', dir='/tmp') as private:
        review(args, Path(private))
