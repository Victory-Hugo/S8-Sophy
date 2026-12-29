"""Prepare the shared X + FX reader layout without modifying the frozen workload.

BEAST.app 2.7.8 MemoryFriendlyTreeSet.parseTranslateBlock ends its loop
only on a line containing just the semicolon. Add one LF in front of the
semicolon for all four annotation invocations. Audit the inverse byte for
byte, including every tree, branch length, label, attribute and state.
"""
import hashlib
import json
from pathlib import Path
from prepare_bench import BASE, digest, sha

LAYOUT = Path('specs/benchmark-nexus-layout.json')


def check(layout):
    disk = json.loads(Path('reports/workload-v1.json').read_text())
    source = disk['batches']['annotate']
    src, = (BASE / name for name in source['paths'])
    assert source['sha256'] == digest([src])
    assert layout['frozen'] == source
    desc = layout['shared']
    dest, = (BASE / name for name in desc['paths'])
    assert desc['sha256'] == digest([dest])
    assert src.stat().st_size + 1 == dest.stat().st_size
    assert layout['generator_sha256'] == disk['freeze']
    assert layout['format'] == 'insert one LF immediately before the Translate semicolon'
    offset = layout['offset']
    body = hashlib.sha256()
    with src.open('rb') as original, dest.open('rb') as compatible:
        assert original.read(offset) == compatible.read(offset)
        assert compatible.read(1) == b'\n'
        assert original.readline() == compatible.readline() == b';\n'
        for i in range(10000):
            row = original.readline()
            assert row.startswith(f'tree STATE_{i * 1000} = [&R] '.encode()) and row.endswith(b';\n')
            assert compatible.readline() == row
            body.update(row)
        assert original.read() == compatible.read() == b'End;\n'
    assert layout['tree_rows_sha256'] == body.hexdigest()
    return desc


def prepare():
    disk = json.loads(Path('reports/workload-v1.json').read_text())
    source = disk['batches']['annotate']
    src, = (BASE / name for name in source['paths'])
    dest = BASE / (src.stem + '-translate-lf.trees')
    assert sha(src) == disk['files'][src.name]['sha256']
    body = hashlib.sha256()
    with src.open('rb') as f:
        while f.readline().strip() != b'Translate':
            assert f.tell() < 65536
        for _ in range(1000):
            line = f.readline()
        assert line == b' 1000 T1000;\n'
        offset = f.tell() - 2
        for _ in range(10000):
            body.update(f.readline())
        if not dest.exists():
            import shutil
            f.seek(0)
            part = dest.with_suffix('.part')
            with part.open('xb') as g:
                g.write(f.read(offset))
                g.write(b'\n')
                shutil.copyfileobj(f, g, 1024 * 1024)
            part.rename(dest)
    layout = dict(frozen=source, generator_sha256=disk['freeze'],offset=offset,
                  format='insert one LF immediately before the Translate semicolon',
                  tree_rows_sha256=body.hexdigest(),shared=dict(paths=[dest.name],sha256=digest([dest])))
    check(layout)
    if LAYOUT.exists():
        assert layout == json.loads(LAYOUT.read_text())
    else:
        with LAYOUT.open('x') as f:
            json.dump(layout, f, indent=2,sort_keys=True)
            f.write('\n')
    print(layout['shared']['sha256'], '10000 identical tree records checked')


if __name__ == '__main__':
    if not __debug__:
        raise SystemExit('run with assertions enabled')
    prepare()
