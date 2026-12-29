#!/usr/bin/env python3
"""Review the recorded X11 control pixels, motion settings and Web Animations API events."""
from argparse import ArgumentParser
import json
from pathlib import Path
import struct
import zlib

from ui_performance_compare import sha
from ui_performance_report import summarise


LABELS = {
    'home': 'Sophy home', 'navigation': 'Tracer navigation', 'trace': 'Trace tab',
    'estimates': 'Estimates tab', 'parameter': 'Parameter selection', 'settings': 'View settings',
    'layout': 'Reset layout', 'keyboard': 'Reset layout with Space', 'reduced': 'Trace with Reduce motion',
    'theme': 'Appearance with End', 'dark': 'Estimates in dark mode',
    'picker': 'Appearance with mouse and Home',
}
SAMPLES = ('before', '25', '55', '85', '120', '160', '205', '250', '315', '410', '515', '660')


def read_png(path, width, height):
    """Read back only the unfiltered, lossless RGB files written by this test."""
    raw = path.read_bytes()
    assert raw[:8] == b'\x89PNG\r\n\x1a\n'
    offset, blocks = 8, []
    for expected in (b'IHDR', b'IDAT', b'IEND'):
        size, tag = struct.unpack_from('>I4s', raw, offset)
        assert tag == expected
        start = offset + 8
        payload = raw[start:start+size]
        assert zlib.crc32(tag + payload) == struct.unpack_from('>I', raw, start+size)[0]
        blocks.append(payload)
        offset = start + size + 4
    assert offset == len(raw) and not blocks[-1]
    assert struct.unpack('>IIBBBBB', blocks[0]) == (width, height, 8, 2, 0, 0, 0)
    stride = width*3+1
    rgb = zlib.decompress(blocks[1])
    assert len(rgb) == stride*height and not any(rgb[::stride])
    return b''.join(rgb[i+1:i+stride] for i in range(0, len(rgb), stride))


def different(a, b):
    assert len(a) == len(b) and len(a) % 3 == 0
    return sum(abs(a[i]-b[i]) >= 8 or abs(a[i+1]-b[i+1]) >= 8 or abs(a[i+2]-b[i+2]) >= 8
               for i in range(0, len(a), 3))


def screenshots(folder, item):
    name = item['name']
    rows = item['frames']
    if name == 'parameter':
        assert not rows
        return {}
    labels = list(SAMPLES)
    if item['gesture'] == 'hold':
        labels.insert(1, 'held')
    if item['gesture'] == 'picker':
        labels.insert(1, 'opened')
    assert [frame['label'] for frame in rows] == labels
    x, y, width, height = item['rect']
    assert 0 <= x < x+width <= 1600 and 0 <= y < y+height <= 1000
    assert width < 350 and height < 105
    pixels, previous = {}, -1
    for frame in rows:
        label = frame['label']
        assert frame['file'] == f'{name}-{label}.png'
        path = folder / frame['file']
        assert sha(path) == frame['sha256']
        pixels[label] = read_png(path, width, height)
        if label.isnumeric():
            assert frame['elapsed_ms'] >= int(label) - .5
            assert previous < frame['elapsed_ms']
            previous = frame['elapsed_ms']
    changes = {key: different(value, pixels['660']) for key, value in pixels.items()}
    threshold = max(8, width*height*.005)
    early = [k for k in labels if k.isnumeric() and 25 <= int(k) <= 250 and changes[k] >= threshold]
    if name != 'reduced':
        assert len({pixels[k] for k in early}) >= 2, name + ' has no visible intermediate frames'
    report = dict(images=len(pixels), changes=changes, distinct_transient=len({pixels[k] for k in early}))
    if 'held' in pixels:
        report['pressed_pixels'] = different(pixels['before'], pixels['held'])
        assert report['pressed_pixels'] >= threshold, name + ' not visible while pressed'
    return report


def menu_pixels(folder, item):
    """Count changes outside the button while its own label stays unchanged."""
    crop = item['menu']
    labels = ['before', '25', '55', '85', '120', '160', '230', 'after']
    assert [frame['label'] for frame in crop['frames']] == labels
    x, y, width, height = crop['rect']
    assert 0 <= x < x+width <= 1600 and 0 <= y < y+height <= 1000
    assert 0 < width < 350 and 0 < height < 215
    _, top, _, tall = item['rect']
    first = max(0, top-y-8) * width * 3
    last = min(height, top+tall-y+8) * width * 3
    rows = {}
    for frame in crop['frames']:
        label = frame['label']
        path = folder / f'menu-{label}.png'
        assert frame['file'] == path.name and sha(path) == frame['sha256']
        pixels = read_png(path, width, height)
        rows[label] = pixels[:first] + pixels[last:]
    distinct = {k: different(rows[k], rows['before']) for k in labels if k.isnumeric()}
    assert distinct['230'] > 32, 'No visible menu outside trigger'
    return dict(images=len(rows), supports=item['supports'], changed_outside_button=distinct,
                difference_from_open={k: different(rows[k], rows['230']) for k in distinct})


def control(folder, item):
    name = item['name']
    gesture = item['gesture']
    expected = {'estimates': 'hold', 'settings': 'hold', 'theme': 'choose',
                'keyboard': 'key', 'picker': 'picker'}
    assert gesture == expected.get(name, 'tap')
    trusted = {event['kind'] for event in item['events'] if event['trusted']}
    if gesture in ('key', 'choose'):
        assert 'keydown' in trusted, name
    else:
        assert 'pointerdown' in trusted, name
    if name != 'parameter':
        assert ('change' if gesture in ('choose', 'picker') else 'click') in trusted, name
    assert item['connected'] and item['clean'], name + ' lost target or stale pulse'
    check = dict(gesture=gesture, trusted=sorted(trusted), pulse=item['pulse'], wave=item['wave'])
    samples = item['samples']
    assert len(samples) > 1 and all(a['ms'] <= b['ms'] for a, b in zip(samples, samples[1:]))
    if name in ('parameter', 'reduced'):
        assert not (item['pulse'] or item['wave'] or item['effects']), name + ' unexpectedly animated'
    else:
        assert item['pulse'] and item['wave'], name + ' missing foreground feedback'
        assert any(s['pulse'] for s in samples)
        completed = [e for e in item['effects'] if e.get('outcome') == 'finish']
        assert completed, name + ' did not finish its Web Animation'
        effect = completed[-1]
        frames = effect['keyframes']
        assert effect['duration'] > 0 and effect['ended'] > effect['start']
        assert len(frames) >= 3 and float(frames[0][1]) < float(frames[-1][1])
        scales = [float(str(k[2]).split()[0]) for k in frames]
        assert 0 < scales[0] < scales[-1] == 1 and max(scales) > 1, name
        check.update(duration_ms=effect['duration'], keyframes=frames)
        if name in ('trace', 'estimates', 'dark'):
            check['underline_samples'] = sum(0 < s['indicator'] < 1 for s in samples)
            check['transitions'] = sorted({e['property'] for e in item['events'] if e['kind']=='transitionrun'})
            assert check['underline_samples'] > 0 or check['transitions'], name + ' missing tab cue'
        if gesture == 'hold':
            active = [s['opacity'] for s in samples if s['active']]
            assert active and min(active) < .9, name + ' :active not observed'
            check['pressed_opacity'] = min(active)
    report = dict(check, **screenshots(folder, item))
    if name == 'picker':
        report['menu'] = menu_pixels(folder, item)
        report['images'] += report['menu']['images']
    return report


def render(records):
    columns = ('before', 'held', '55', '120', '205', '315', '660')
    names = ('Before', 'Held or open', 'Early', 'Middle', 'Late', 'Released', 'Settled')
    parts = ["""<!doctype html>
<html lang="en"><meta charset="utf-8"><title>Sophy control feedback</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<style>
body{color:#183c45;background:#f5f9fa;font:15px/1.45 system-ui;margin:24px}
h1{font-size:22px;margin:0 0 8px}p{max-width:89ch;margin:0 0 20px}
table{border-collapse:collapse;background:white}th,td{border:1px solid #c8dce1;padding:8px;text-align:center}
th{font-weight:600;color:#164754;background:#e5eff1}tbody th{text-align:left;min-width:135px}
td small{display:block;font-variant-numeric:tabular-nums;color:#486870}
img{display:block;margin:0 auto}a:focus{outline:2px solid #21768c}
</style>
<h1>Sophy control feedback</h1>
<p>Native Linux window captured in Xvfb. Choose an image to inspect the original control pixels.
Times start at release or keyboard input. The parameter list is excluded from screenshots.</p>
<table><thead><tr><th>Control</th>"""]
    parts.extend(f'<th>{name}</th>' for name in names)
    parts.append('</tr></thead><tbody>')
    for item in records:
        label = LABELS[item['name']]
        snaps = {f['label']: f for f in item['frames']}
        if not snaps:
            continue
        parts.append('<tr><th>' + label + '</th>')
        for key, phase in zip(columns, names):
            if key == 'held' and item['gesture'] == 'picker':
                key = 'opened'
                phase = 'Picker open'
            frame = snaps.get(key)
            if frame:
                path = item['name'] + '-' + key + '.png'
                delta = '' if frame['elapsed_ms'] is None else f"<small>{frame['elapsed_ms']:.0f} ms</small>"
                parts.append(f'<td><a href="{path}"><img src="{path}" alt="{label}, {phase}"></a>{delta}</td>')
            else:
                parts.append('<td>—</td>')
        parts.append('</tr>')
    parts.append('</tbody></table>')
    menu = records[-1].get('menu')
    if menu:
        parts.append('<h2>Appearance menu</h2><p>Images taken on the home screen before selecting a theme.</p>')
        parts.append('<table><thead><tr>')
        for image in menu['frames']:
            ms = image['elapsed_ms']
            title = image['label'].title() if ms is None else f'{ms:.0f} ms'
            parts.append(f'<th>{title}</th>')
        parts.append('</tr></thead><tbody><tr>')
        for key in ('before', '25', '55', '85', '120', '160', '230', 'after'):
            path = 'menu-' + key + '.png'
            parts.append(f'<td><a href="{path}"><img src="{path}" alt="Theme menu {key}"></a></td>')
        parts.append('</tr></tbody></table>')
    parts.append('</html>\n')
    return ''.join(parts)


def gallery(directory):
    records = json.loads((directory/'summary.json').read_text())['controls']
    with (directory/'index.html').open('x') as file:
        file.write(render(records))


def review(folder, reference):
    summary = folder/'summary.json'
    data = json.loads(summary.read_bytes())
    assert data['complete'] and not data['system_reduce']
    assert data['input']['retained'] == 8827 and data['input']['axis'] == 'raw'
    assert 0 < data['peak'] < 2400*1024**2
    if reference:
        assert 'raw-8827-after' in summarise([reference])
        baseline = json.loads(reference.read_bytes())
        assert data['input'] == baseline['input']
        for key in ('desktop_sha256', 'cli_sha256', 'summaries_sha256'):
            assert baseline['client'][key] == data['client'][key], key
    assert [item['name'] for item in data['controls']] == list(LABELS)
    assert render(data['controls']) == (folder/'index.html').read_text()
    checks = {item['name']: control(folder, item) for item in data['controls']}
    pictures = sum(entry.get('images', 0) for entry in checks.values())
    assert len(list(folder.glob('*.png'))) == pictures
    return dict(summary_sha256=sha(summary), gallery_sha256=sha(folder/'index.html'),
                desktop_sha256=data['client']['desktop_sha256'], retained=8827, screenshots=pictures,
                controls=checks)


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    parser = ArgumentParser(description=__doc__)
    parser.add_argument('directory', type=Path)
    parser.add_argument('reference', type=Path)
    args = parser.parse_args()
    print(json.dumps(review(args.directory, args.reference), indent=2))
