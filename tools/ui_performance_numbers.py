#!/usr/bin/env python3
"""Check every original CLI field and the extrema behind the two GUI sampling budgets.

The GUI benchmark checks actual rendered values for every timed selection.
This separate diagnostic broadens the comparison to all 77 source columns.
"""
from argparse import ArgumentParser
from array import array
from collections import Counter
from itertools import groupby
import hashlib
import json
import math
from pathlib import Path
import subprocess as sp
import tempfile

from ui_performance import io_audit, prepare, sha


def read(path, n):
    states = []
    values = [array('d') for _ in range(n)]
    with path.open('rb') as stream:
        for line in stream:
            tokens = line.rstrip().split(b'\t')
            if not tokens[0].isdigit():
                continue
            states.append(int(tokens[0]))
            try:
                for column, token in zip(values, tokens[1:], strict=True):
                    column.append(float(token))
            except ValueError:
                raise ValueError('non-numeric input in this fixed workload') from None
    assert len(states) == 2001 and all(a < b for a, b in zip(states, states[1:]))
    return states, values


def invoke(cli, files, name, burn, width):
    p = sp.run([cli, 'trace', '--workspace', '--threads', '1', '--compat', 'sophy',
                '--burnin-samples', str(burn), '--panel', 'trace', '--preview-width', str(width),
                '--column', name, *files], capture_output=True, timeout=60)
    assert not p.returncode, 'CLI trace failed'
    rows = json.loads(p.stdout)
    assert len(rows) == 7 and all(r['retained'] == 2001 - burn and r['removed'] == burn for r in rows)
    return rows


def check_envelope(workspace, states, series, burn, width, totals):
    """Use raw file order, exact integer pixel bins, and the earliest tied extremum."""
    lo, hi = int(workspace['state_min']), int(workspace['state_max'])
    assert lo == states[0] < states[-1] == hi and workspace['width'] == width
    assert int(workspace['first_retained_state']) == states[burn]
    assert int(workspace['last_retained_state']) == states[-1]

    def pixel(i):
        return min(width-1, (states[i]-lo)*width // (hi-lo))

    for key, section in [('burnin_segments', range(burn)), ('segments', range(burn, len(states)))]:
        expected = []
        for _, group in groupby((i for i in section if math.isfinite(series[i])), pixel):
            seq = list(group)
            first, last = seq[0], seq[-1]
            low = min(seq, key=series.__getitem__)
            high = max(seq, key=series.__getitem__)
            expected.extend(sorted({first, last, low, high}))
            totals['nonempty_pixel_bins'] += 1
        points = [p for line in workspace[key] for p in line]
        assert len(expected) == len(points), 'wrong number of envelope vertices'
        for i, (state, value) in zip(expected, points, strict=True):
            assert str(states[i]) == state and series[i].hex() == float(value).hex(), 'extremum or order changed'
        totals['validated_points'] += len(expected)


def same_fields(before, after, *, allow_additions=False):
    """Match every original key, list position and exact scalar without rounding."""
    if type(before) is not type(after):
        raise AssertionError('JSON type changed')
    if isinstance(before, dict):
        assert before.keys() <= after.keys() and (allow_additions or before.keys() == after.keys())
        return sum(same_fields(v, after[k], allow_additions=allow_additions) for k, v in before.items())
    if isinstance(before, list):
        return sum(same_fields(a, b, allow_additions=allow_additions) for a, b in zip(before, after, strict=True))
    if isinstance(before, float):
        assert before.hex() == after.hex(), 'floating-point result changed'
    else:
        assert before == after, 'scalar changed'
    return int(type(before) in (int, float))


def run(args):
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    assert args.out.resolve().is_relative_to(Path.cwd()) and not args.out.exists()
    report = dict(start=io_audit.now(), before_sha256=sha(args.before), after_sha256=sha(args.after),
                  driver_sha256=sha(Path(__file__)), columns=args.columns, groups=[])
    with tempfile.TemporaryDirectory(dir='scratch', prefix='values-') as temp:
        paths, headers, source = prepare(Path(temp), 'raw', 0)
        report['source_sha256'] = source['source_sha256']
        originals = [read(path, len(headers)) for path in paths]
        for burn in (740, 0):
            totals = Counter()
            digests = [hashlib.sha256(), hashlib.sha256()]
            for i, name in enumerate(headers[:args.columns]):
                reference = None
                try:
                    for width in (4, 512):
                        outputs = [invoke(cli, paths, name, burn, width) for cli in (args.before, args.after)]
                        for old, new in zip(*outputs, strict=True):
                            for key in ('burnin_segments', 'segments'):
                                assert old['workspace'][key] == new['workspace'][key], 'changed trace segments'
                        for rows in outputs:
                            for row, (states, values) in zip(rows, originals, strict=True):
                                view = row['workspace']
                                check_envelope(view, states, values[i], burn, width, totals)
                                for field in ['segments', 'burnin_segments', 'width']:
                                    del view[field]
                        totals['old_numeric_fields'] += same_fields(*outputs, allow_additions=True)
                        if reference is None:
                            reference = outputs
                            for digest, rows in zip(digests, outputs):
                                stable = json.dumps(rows, sort_keys=True, allow_nan=False)
                                stable = stable.replace(str(Path(temp).resolve()), 'fixture').replace(temp, 'fixture')
                                digest.update(stable.encode())
                        else:
                            totals['cross_width_numeric_fields'] += same_fields(reference, outputs)
                except (AssertionError, ValueError, KeyError, TypeError) as exc:
                    raise AssertionError(f'column {i+1}, burn-in {burn}, width {width}, {type(exc).__name__}') from exc
                if (i+1) % 10 == 0:
                    print('checked', i+1, 'columns at burn-in', burn)
            report['groups'].append(dict(removed_per_file=burn, widths=[4, 512],
                                         fields_sha256=[d.hexdigest() for d in digests], **totals))
    report['finished'] = io_audit.now()
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open('x') as stream:
        json.dump(report, stream, indent=2, allow_nan=False)
        stream.write('\n')


if __name__ == '__main__':
    parser = ArgumentParser(description=__doc__)
    for name in ('before', 'after', 'out'):
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--columns', type=int, default=77, choices=range(1, 78), metavar='1..77')
    run(parser.parse_args())
