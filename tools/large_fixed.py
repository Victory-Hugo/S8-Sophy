#!/usr/bin/env python3
"""Additional same-topology posterior study. Run in a candidate with the tested generator.
An exact, tiled version of the independent fixed-tree check uses disjoint on-disk
bands. No sample, target node or output value is dropped by this scheme.
"""
import argparse
import json
from pathlib import Path
import shutil
import tempfile
import time

import numpy as np

import check_fixed as oracle
from fixed_cases import generate
from measure import date, host, lock, run, save, sha


def tiled(tree, work, tips, n, first):
    started = time.monotonic()
    nodes, parents, spans = oracle.hierarchy(tips)
    got, branches = oracle.read(tree, nodes, parents, tips)
    band = 256
    block = 128
    # Every band stores the independent reference height and branch length
    # for one set of nodes, with draws in input order. No result file is
    # consulted to predict a branch, ancestor, attribute or sample value.
    parts = [(work / f'expected-{i}', i, min(i + band, len(nodes)))
             for i in range(0, len(nodes), band)]
    for pos in range(first, n, block):
        end = min(n, pos + block)
        heights, code, _ = oracle.formula(nodes, parents, spans, end, pos)
        for path, left, right in parts:
            x = heights[left:right]
            edge = heights[parents[left:right]] - x
            with path.open('ab') as stream:
                np.stack((x.T, edge.T), axis=1).tofile(stream)
        del heights, x, edge
    expected = 16 * len(nodes) * (n - first)
    assert sum(p.stat().st_size for p, _, _ in parts) == expected
    print('Independent heights and lengths spooled', expected, flush=True)
    errors = {}
    counts = {}

    def check(name, actual, value, start):
        diff = np.abs(actual - value) / np.maximum(1, np.abs(value))
        bad = (np.isnan(actual) != np.isnan(value)) | np.isinf(value) | np.isinf(actual) | (diff > oracle.LIMIT)
        if bad.any():
            idx = tuple(np.argwhere(bad)[0])
            raise ValueError((name, nodes[start + idx[0]], idx[1:], actual[idx], value[idx]))
        errors[name] = max(errors.get(name, 0.), float(np.nanmax(diff)))
        counts[name] = counts.get(name, 0) + int(np.isfinite(value).sum())

    times = np.arange(first, n)
    average = np.empty(len(nodes))
    for path, left, right in parts:
        estimates = np.fromfile(path, dtype=np.float64).reshape((n - first, 2, right - left))
        path.unlink()
        for i, name in enumerate(oracle.ATTRS):
            if i < 2:
                rows = np.ascontiguousarray(estimates[:, i, :].T)
            else:
                assert name == 'rate'
                rows = (500000 + (code[left:right, None] * 101 + times * 7907) % 1000000) / 1000000
            if i == 0:
                average[left:right] = rows.mean(axis=1)
            check(name, got[left:right, i], oracle.stats(rows), left)
            del rows
        del estimates
    check('newick_length', branches[1:], average[parents[1:]] - average[1:], 1)
    result = dict(sha256=sha(tree), size=tree.stat().st_size, tips=tips, draws=n, burnin=first,
                  internal_support_one=tips-1, nodes=len(nodes), max_scaled_error=errors, values_checked=counts)
    # Verify the tiled derivation against the original full verifier when small.
    if tips * n <= 4000000:
        assert result == oracle.verify(tree, tips, n, first)
        print('Small-run check against complete oracle passed', flush=True)
    result.update(wall_s=time.monotonic()-started, temporary_bytes=expected, time_tile=block, node_band=band)
    return result


def exercise(o):
    n, tips = o.draws, o.tips
    assert __debug__ and 20 <= n <= 10000 and 16 <= tips <= 25001
    assert shutil.disk_usage('scratch').free > 75 * n * tips + (43 << 30)
    assert o.out.resolve().is_relative_to(Path('reports').resolve())
    o.out.mkdir(parents=True)
    meta = dict(started=date(), machine=host(), tips=tips, draws=n, retained=n-n//10,
                scope='supplementary fixed topology', hashes={str(p): sha(p) for p in
                 [o.exe, o.generator, Path('tools/check_fixed.py'), Path('tools/fixed_cases.py'),
                  Path('tools/fixed_workload.rs')]},
                driver_sha256=sha(Path(__file__)))
    save(o.out/'settings.json', meta)
    with tempfile.TemporaryDirectory(prefix='fixed-extra-', dir='scratch') as tmp:
        work = Path(tmp)
        data, source = generate(o.generator, work, tips, n)
        save(o.out/'source.json', source)
        print(date(), 'Created', tips, n, source['bytes'], flush=True)
        temp = work/'tmp'
        temp.mkdir()
        tree = work/'target.nex'
        side = o.out/'annotation.json'
        argv = [o.exe, 'annotate', '--fixed-topology', '--low-memory', '--topology', 'mcc',
                '--heights', 'mean', '--memory-limit', '256MiB', '--temp-limit', '32GiB',
                '--threads', '4', '--burnin-percent', '10', '--format', 'native', '--nexus-header',
                '--temp-dir', temp, '--progress=off', '--tree-summary', side, data, '-o', tree]
        info = run(argv, o.out/'fixed', paths=[data], temp=temp)
        assert info['exit'] == 0 and not info['timeout'] and not info['observer_errors']
        assert not list(temp.iterdir())
        assert sha(data) == source['sha256']
        data.unlink()
        a = json.loads(side.read_bytes())
        assert a['settings']['fixed'] and a['samples'] == n-n//10 and a['leaves'] == tips
        assert a['score'] == 0 and a['selection_peak_bytes'] == 0
        assert a['settings']['hpd'] == [.95] and a['branches'] == tips-1
        assert a['temp_peak_bytes'] <= 32 << 30
        assert a['chains'][0]['first']['state'] == n//10*1000 and a['chains'][0]['last']['state'] == (n-1)*1000
        print(date(), 'Annotated', info['wall_s'], 's', info['rss_kib'], 'KiB RSS', a['temp_peak_bytes'], 'temp bytes', flush=True)
        check = tiled(tree, temp, tips, n, n//10)
        assert not list(temp.iterdir()) and check['nodes'] == 2*tips-1
        assert max(check['max_scaled_error'].values()) <= 1e-10
        save(o.out/'summary.json', dict(**meta, status='PASS', finished=date(), independent=check, source=source,
             program=info, passes=a['passes'], batches=a['batches'], temporary_bytes=a['temp_peak_bytes'],
             summary_sha256=sha(side)))
        print('PASS', check['max_scaled_error'], check['values_checked'], flush=True)


if __name__ == '__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--out', type=Path, required=True)
    p.add_argument('--tips', type=int, default=25001)
    p.add_argument('--draws', type=int, default=10000)
    p.add_argument('--exe', type=Path, default=Path('target/release/sophy'))
    p.add_argument('--generator', type=Path, default=Path('scratch/fixed_workload'))
    opt=p.parse_args()
    with lock():
        exercise(opt)
