#!/usr/bin/env python3
"""Pixel and motion checks for the actual Windows Sophy app from WSL.

Run under tools/guard.sh with --bin <Windows binaries> --out <new directory>.
--project points to a separate source checkout when this test lives in an
isolated worktree. --replay rechecks existing captures without opening an app.

Only the temporary WebView2 target is recorded. Each MP4 uses the original
wall-clock intervals between compositor frames. No synthetic input series,
injected UI, system-wide screen recording or video interpolation is involved.
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile

import numpy as np
from PIL import Image

HERE = Path(__file__).resolve().parent
MODES = ('on', 'off', 'system')
CONTROLS = ('logcombiner', 'tracer', 'quick-logcombiner','quick-tracer','trace', 'estimates', 'detail',
            'quick-detail', 'quick-trace', 'quick-estimates', 'picker','picker-close')


def sha(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()


def save(path, data):
    with path.open('x') as out:
        json.dump(data, out, indent=2, allow_nan=False)
        out.write('\n')


def capture(project, binary, out):
    """Reuse the native acceptance runner unchanged in a throwaway directory."""
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(project/'.local/python'))
    sys.path.insert(0, str(project/'tools'))
    from ui_performance import prepare

    scratch = HERE.parent/'scratch'
    scratch.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='window-motion-', dir=scratch) as folder:
        base = Path(folder)
        (base/'tools').mkdir()
        for script in ('windows_desktop.cjs', 'windows-test.sh'):
            shutil.copyfile(project/'tools'/script, base/'tools'/script)
        # The original runner calls windows_review.cjs for --real. Only the
        # test callback changes in this copy. The executable is unmodified.
        shutil.copyfile(HERE/'windows_motion.cjs', base/'tools/windows_review.cjs')
        for subdir in ('docs/examples', 'tests/fixtures/inputs'):
            shutil.copytree(project/subdir, base/subdir)
        # Do not rely on Windows following absolute WSL symbolic links.
        module = Path('apps/desktop/node_modules/playwright-core')
        loader = base/module
        loader.mkdir(parents=True)
        relative = os.path.relpath(project/module, loader)
        (loader/'index.js').write_text('module.exports = require('+json.dumps(relative)+')\n')
        data = base/'inputs'
        data.mkdir()
        files, _, evidence = prepare(data, 'raw', 740)
        assert evidence['files'] == 7 and evidence['retained'] == 8827
        save(out/'inputs.json', evidence)
        result = base/'capture'
        proc = sp.run(['bash','tools/windows-test.sh',os.path.relpath(binary,base),
                       'capture','--real','inputs'],cwd=base)
        # Deliberately omit the dashboard, filesystem paths and CLI files.
        # The captured sessions begin after the seven log files were loaded.
        for mode in MODES:
            if (result/mode).is_dir():
                (result/mode).rename(out/mode)
        assert [sha(f) for f in files] == evidence['measured_sha256']
        summary = json.loads((result/'summary.json').read_bytes())
        save(out/'session.json', {key:summary[key] for key in (
            'status','engine','arch','platform','release','desktop_sha256',
            'cli_sha256','checks','exit','forced_close','cleanup') if key in summary})
        proc.check_returncode()


def timeline(folder, frames, destination):
    """Encode native frame timestamps with a 1 ms timebase and check each PTS."""
    # A single time slot cannot present two frames. Keep the last observed
    # frame in each millisecond, and retain the full raw manifest for review.
    start = min(frame['at'] for frame in frames)
    bins = {round(f['at']-start):f for f in sorted(frames,key=lambda f:f['at'])}
    times = list(bins)
    assert 2000 < times[-1] < 120000
    with tempfile.TemporaryDirectory(dir=destination.parent) as tmp:
        manifest = Path(tmp)/'capture.ffconcat'
        with manifest.open('x') as out:
            out.write('ffconcat version 1.0\n')
            for i, ms in enumerate(times):
                raw = folder/bins[ms]['file']
                name = os.path.relpath(raw, manifest.parent).replace("'", "'\\''")
                out.write(f"file '{name}'\noption framerate 1000\n")
                if i+1 < len(times):
                    out.write(f'duration {(times[i+1]-ms)/1000:.3f}\n')
        sp.run(['ffmpeg','-nostdin','-n','-v','error','-threads','1','-f','concat',
                '-safe','0','-i',manifest,'-an','-vf','pad=ceil(iw/2)*2:ceil(ih/2)*2',
                '-filter_threads','1','-c:v','libx264','-threads','2','-preset','veryfast',
                '-crf','14','-pix_fmt','yuv420p','-fps_mode','vfr','-enc_time_base','1:1000',
                '-video_track_timescale','1000','-movflags','+faststart',destination],check=True)
    info = sp.check_output(['ffprobe','-v','error','-threads','1','-select_streams','v:0',
                           '-show_entries','frame=best_effort_timestamp_time','-of','json',destination])
    encoded = [round(float(f['best_effort_timestamp_time'])*1000) for f in json.loads(info)['frames']]
    assert encoded == times, 'encoded video changed capture timing'
    return dict(file=destination.name,sha256=sha(destination),frames=len(encoded),
                elapsed_ms=times[-1],start=start,pts_identical=True)


def png(folder, frame, region=None):
    file = folder/frame['file']
    assert file.parent == folder and file.name.endswith('.png') and not file.is_symlink()
    assert sha(file) == frame['sha256'], 'changed capture'
    with Image.open(file) as im:
        assert im.format == 'PNG'
        if region:
            im = im.crop(region)
        return np.asarray(im.convert('RGB'),dtype=np.int16)


def bounds(rect, viewport, shape):
    sx, sy = shape[1]/viewport['width'], shape[0]/viewport['height']
    x,y,w,h = (rect[key] for key in ('x','y','width','height'))
    region = (max(0,math.floor(x*sx)),max(0,math.floor(y*sy)),
              min(shape[1],math.ceil((x+w)*sx)),min(shape[0],math.ceil((y+h)*sy)))
    assert region[2]-region[0] > 8 and region[3]-region[1] > 8
    return region


def different(a,b):
    # Ignore subpixel edge noise and count pixels with a readily measurable
    # change in at least one RGB channel. All comparisons use the lossless PNGs.
    return int((np.max(np.abs(a-b),axis=2)>=12).sum())


def inspect(folder, record, action, region, origin):
    frames = record['frames']
    by_name = {f['file']:i for i,f in enumerate(frames)}
    before, stable, end = [by_name[action[k]] for k in ('before','stable','end')]
    if action['name']=='picker-close':
        down,up=action['keyboard']['sent'],action['keyboard']['ack']
    else:
        down, up = [next(e['at'] for e in action['events'] if e['type']==kind and e['trusted'])
                    for kind in ('pointerdown','pointerup')]
    assert frames[before]['at'] < down < up < frames[stable]['at'] < frames[end]['at']
    base, final, check = (png(folder,frames[i],region) for i in (before,stable,end))
    threshold = max(12,math.ceil(base.shape[0]*base.shape[1]*.005))
    # Probe the real compositor frames between the two independent stills,
    # not just animation events or changes in the DOM.
    samples = []
    last_press = base
    for f in frames[before+1:stable]:
        if f['kind'] != 'surface' or f['at']<down:
            continue
        image = png(folder,f,region)
        row = dict(file=f['file'],down_ms=round(f['at']-down,3),up_ms=round(f['at']-up,3),
                   from_before=different(image,base),from_final=different(image,final),
                   from_press=different(image,last_press))
        if f['at'] < up:
            last_press = image
        samples.append(row)
    changed = [s for s in samples if s['from_before']>=threshold]
    press = [s for s in changed if s['up_ms']<0]
    middle = [s for s in changed if s['up_ms']>=0 and
              min(s['from_final'],s['from_press'])>=threshold]
    # A down/up pair in a single refresh can expose the discrete pressed
    # state just after release. Report that frame but check for continued
    # movement separately, with a second independent animation-duration gate.
    transition = [s for s in middle if s['up_ms']>=24]
    events = [e for e in action['events'] if e['type'] in ('transitionrun','animationstart','after-click')]
    durations = [d for e in events for d in e['durations'] if isinstance(d,(int,float))]
    return dict(region=region,min_changed_pixels=threshold,frames=samples,
                before=frames[before]['file'],stable=frames[stable]['file'],end=frames[end]['file'],
                down_ms=round(down-origin,3),up_ms=round(up-origin,3),
                held_ms=round(up-down,3),press_frames=len(press),middle_frames=len(middle),
                after_24_ms=len(transition),max_animation_ms=max(durations,default=0),
                peak_mid_pixels=max((s['from_final'] for s in middle),default=0),
                last_mid_ms=middle[-1]['up_ms'] if middle else None,
                first_changed_ms=changed[0]['down_ms'] if changed else None,
                intermediate=middle[len(middle)//2]['file'] if middle else None,
                pressed=press[-1]['file'] if press else None,
                peak_change=max((f['from_before'] for f in samples),default=0),
                stable_delta=different(check,final),selected_delta=different(base,final))


def assess(source,out):
    session = json.loads((source/'session.json').read_bytes())
    assert session['platform']=='win32' and session['status']=='PASS' and session['exit']==0
    assert not session.get('forced_close') and not session.get('cleanup')
    assert session['checks']['retained']==8827
    result = dict(status='FAIL',session=session,modes={},failures=[],
                  inputs_sha256=sha(source/'inputs.json'),
                  tools_sha256={name:sha(HERE/name) for name in ('windows_motion.cjs','windows_motion.py')})
    failures = result['failures']
    selected=out/'selected'
    selected.mkdir()
    try:
        for mode in MODES:
            folder = source/mode
            run = json.loads((folder/'capture.json').read_bytes())
            assert run['mode']==mode and [s['name'] for s in run['actions']]==list(CONTROLS)
            frames=run['frames']
            assert len(frames)==session['checks'][mode]['frames']
            for i,frame in enumerate(frames):
                assert frame['file']==f'{i:04d}.png' and sha(folder/frame['file'])==frame['sha256']
            shape = png(folder,frames[0]).shape
            viewport = run['viewport']
            assert viewport['setting']==('off' if mode=='off' else 'on')
            assert viewport['reduce']==(mode=='system')
            evidence=dict(viewport=viewport,width=shape[1],height=shape[0],controls={},
                          manifest_sha256=sha(folder/'capture.json'))
            result['modes'][mode]=evidence
            evidence['video']=timeline(folder,frames,out/(mode+'.mp4'))
            targets = [(action['name'],action) for action in run['actions']]
            targets.append(('picker-trigger',run['actions'][-2]))
            for name,action in targets:
                target = action['menu'] if name in ('picker','picker-close') else action['box']
                area = bounds(target,viewport,shape)
                check = inspect(folder,run,action,area,evidence['video']['start'])
                evidence['controls'][name]=check
                prefix=mode+'/'+name+' '
                print(prefix,'press',check['press_frames'],'middle',check['middle_frames'],
                      'first',check['first_changed_ms'],'ms','stable Δ',check['stable_delta'],flush=True)
                if check['stable_delta']>=check['min_changed_pixels']:
                    failures.append(prefix+'did not settle')
                if mode=='on':
                    check['keyframes']={}
                    for phase in ('before','pressed','intermediate','stable'):
                        if check[phase]:
                            dest=selected/f'{name}-{phase}.png'
                            shutil.copyfile(folder/check[phase],dest)
                            check['keyframes'][phase]=dict(file=dest.name,sha256=sha(dest))
                    if name!='picker-close' and not name.startswith('quick-') and not check['press_frames']:
                        failures.append(prefix+'no visible frame while held')
                    if not check['middle_frames']:
                        failures.append(prefix+'no visible release transition')
                elif check['after_24_ms'] or check['max_animation_ms']>1:
                    failures.append(prefix+'unexpected motion')
        if failures:
            raise AssertionError('; '.join(failures))
        result['status']='PASS'
    finally:
        save(out/'motion.json',result)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--project',type=Path,default=HERE.parent)
    p.add_argument('--out',type=Path,required=True)
    p.add_argument('--raw',type=Path,help='new private directory for full compositor frame sequences')
    source=p.add_mutually_exclusive_group(required=True)
    source.add_argument('--bin',type=Path)
    source.add_argument('--replay',type=Path)
    args=p.parse_args()
    assert __debug__ and not args.out.exists()
    out=args.out.resolve()
    out.mkdir(mode=0o700,parents=True)
    if args.replay and args.raw:
        p.error('--raw applies to a new capture only')
    if args.bin:
        raw = out
        if args.raw:
            raw = args.raw.resolve()
            raw.mkdir(mode=0o700,parents=True)
        capture(args.project.resolve(),args.bin.resolve(),raw)
    else:
        raw = args.replay.resolve()
    if raw != out:
        for name in ('inputs.json','session.json'):
            shutil.copyfile(raw/name, out/name)
    for mode in MODES:
        shutil.copyfile(raw/mode/'capture.json',out/(mode+'.json'))
    assess(raw,out)
    print('Windows WebView2 motion, reduced-motion and exact-timing videos PASS')


if __name__=='__main__':
    main()
