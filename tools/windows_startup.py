#!/usr/bin/env python3
"""Observe visible client frames from a cold Windows launch, using WSL.

bash tools/guard.sh 1200 python3 -B tools/windows_startup.py --bin bin --out reports/launch
Use --replay RAW for a prior events.txt + frames.bgra pair. The executable
association on replays is supplied by the caller. --baseline preserves a
known blank launch as a reference, without counting it as a passing test.
"""
import argparse
import os
from pathlib import Path
import shutil
import subprocess as sp
import tempfile

import numpy as np
from windows_motion import save, sha, timeline

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
WIDTH, HEIGHT, LIMIT = 432, 270, 192


class CheckFailed(Exception):
    """A path-free description safe for the local evidence record."""


def check(ok, message):
    if not ok:
        raise CheckFailed(message)


def winpath(path):
    return sp.check_output(['wslpath', '-w', path.resolve()], text=True).strip()


def capture(exe, tmp):
    env = os.environ.copy()
    env['PATH'] = str(ROOT/'.local/mingw/usr/bin') + os.pathsep + env['PATH']
    probe = tmp/'observe.exe'
    sp.run(['x86_64-w64-mingw32-gcc', '-municode', '-O2', '-Wall', '-Wextra',
            '-Werror', '-Wl,--no-insert-timestamp', '-o', probe,
            HERE/'windows_startup.c', '-lgdi32', '-luser32'], check=True, env=env)
    node = shutil.which('node.exe')
    if not node:
        ps = '/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe'
        path = sp.check_output([ps, '-NoProfile', '-NonInteractive', '-Command',
                                '(Get-Command node.exe).Source'], text=True).strip()
        node = sp.check_output(['wslpath', '-u', path], text=True).strip()
    return sp.run([node, winpath(HERE/'windows_startup.cjs'), winpath(probe),
                   winpath(exe), winpath(tmp)], timeout=35).returncode


def classify(frame):
    # Exclude rounded borders and undefined DIB alpha. A uniform background
    # or a single compositor seam must not be mistaken for a loading mark.
    rgb = frame[4:-4, 4:-4, :3]
    if (rgb >= 250).all(axis=2).mean() >= .95:
        return 'white'
    luminance = rgb.mean(axis=2, dtype=np.float32)
    edges = np.maximum(abs(np.diff(luminance, axis=0)[:, 1:]),
                       abs(np.diff(luminance, axis=1)[1:, :])) > 18
    h, w = edges.shape
    tiled = edges[:h//8*8, :w//12*12].reshape(8, h//8, 12, w//12)
    occupied = tiled.sum(axis=(1, 3)) >= 4
    # A completed home view has detail in both outer quarters, unlike the
    # centered launch mark. This is a pixel check, not a test of controls.
    if occupied.sum() >= 20 and occupied[:, :3].any() and occupied[:, -3:].any():
        return 'dashboard'
    if edges.sum() >= 32 and occupied.any(axis=0).sum() >= 2:
        return 'content'
    return 'blank'


def analyse(raw, tmp, out, result):
    events = raw/'events.txt'
    pixels = raw/'frames.bgra'
    check(events.stat().st_size < 65536, 'oversized timing file')
    lines = events.read_text(encoding='ascii').splitlines()
    check(lines and lines[-1].startswith('window '), 'missing window record')
    _, formed, visible, count, code = lines.pop().split()
    count = int(count)
    formed, visible = float(formed), float(visible)
    result.update(created_ms=formed, visible_ms=visible, total_frames=count, exit=int(code))
    check(0 < count <= LIMIT and count == len(lines), 'missing or excess frames')
    check(0 <= formed <= visible <= 12000, 'invalid visibility timing')
    check(pixels.stat().st_size == count*HEIGHT*WIDTH*4, 'truncated or excess raw pixels')
    result['events_sha256'] = sha(events)
    result['pixels_sha256'] = sha(pixels)
    frames = np.memmap(pixels, mode='r', dtype=np.uint8, shape=(count, HEIGHT, WIDTH, 4))
    times = []
    previous = visible
    for i, line in enumerate(lines):
        index, start, end, width, height = line.split()
        start, end = float(start), float(end)
        check(int(index) == i and previous <= start <= end < 30000, 'invalid frame timing')
        times.append(dict(at=start, end=end, width=int(width), height=int(height),
                          kind=classify(frames[i]), file=f'{i:04d}.png'))
        previous = end
    check(len(times) >= 20 and times[-1]['at'] - times[0]['at'] > 2000,
          'insufficient startup samples')
    kinds = [f['kind'] for f in times]
    first = next((f['at'] for f in times if f['kind'] in ('dashboard', 'content')), None)
    home = next((f['at'] for f in times if f['kind'] == 'dashboard'), None)
    result.update(first_content_ms=first, first_dashboard_ms=home,
                  white_frames=kinds.count('white'), blank_frames=kinds.count('blank'),
                  dashboard_frames=kinds.count('dashboard'),
                  frames=[{k:v for k,v in t.items() if k != 'file'} for t in times])
    # Preserve actual capture start times. RGB24 discards unused GDI alpha.
    sp.run(['ffmpeg', '-nostdin', '-n', '-v', 'error', '-threads', '1',
            '-f', 'rawvideo', '-pix_fmt', 'bgra', '-video_size', f'{WIDTH}x{HEIGHT}',
            '-i', pixels, '-fps_mode', 'passthrough', '-filter_threads', '1',
            '-pix_fmt', 'rgb24', '-c:v', 'png', '-threads', '1', '-start_number', '0',
            tmp/'%04d.png'], check=True)
    for name, frame in [('start', times[0]), ('dashboard', times[-1])]:
        image = out/(name+'.png')
        shutil.copyfile(tmp/frame['file'], image)
        result[name+'_sha256'] = sha(image)
    result['recording'] = timeline(tmp, times, out/'startup.mp4')
    check(result['observer_exit'] in (None, 0) and int(code) == 0, 'observer or application failed to close')
    check(times[0]['at'] - visible <= 100, 'missing first visible frames')
    check(all(b['at'] - a['at'] <= 250 for a, b in zip(times, times[1:])),
          'sampling gap longer than 250 ms')
    check(all(k == 'dashboard' for k in kinds[-3:]), 'no stable dashboard detected')
    if not result['baseline']:
        check('white' not in kinds, 'white frame detected')
        check('blank' not in kinds, 'blank frame detected')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bin', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--replay', type=Path)
    parser.add_argument('--baseline', action='store_true')
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    result = dict(status='FAIL', baseline=args.baseline, replay=bool(args.replay),
                  observer_exit=None, clock='QPC milliseconds from process launch')
    try:
        check(__debug__, 'use Python without -O for video timing validation')
        exe = args.bin/'sophy-desktop.exe'
        if not exe.exists():
            exe = args.bin/'Sophy-GUI.exe'
        result['desktop_sha256'] = sha(exe)
        with tempfile.TemporaryDirectory(prefix='first-frame-', dir=args.out) as folder:
            tmp = Path(folder)
            if not args.replay:
                result['observer_exit'] = capture(exe, tmp)
            analyse(args.replay or tmp, tmp, args.out, result)
        check(sha(exe) == result['desktop_sha256'], 'binary changed during observation')
        result['status'] = 'BASELINE' if args.baseline else 'PASS'
    except CheckFailed as err:
        result['error'] = str(err)
    except (OSError, ValueError, sp.SubprocessError, AssertionError) as err:
        # Exceptions from system utilities may include private file names.
        result['error'] = type(err).__name__
    save(args.out/'summary.json', result)
    print(result['status'], result.get('error', ''), result.get('total_frames'), 'frames,',
          result.get('white_frames'), 'white,', result.get('blank_frames'), 'blank')
    return int(result['status'] == 'FAIL')


if __name__ == '__main__':
    raise SystemExit(main())
