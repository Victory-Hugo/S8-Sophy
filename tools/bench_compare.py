"""Independent correctness checks for full-size v1 trials. Validation tools only."""
from pathlib import Path
import csv
import math
import json
import re
from prepare_bench import sha
from trace_check import KEYS, select
from tree_compare import compare


def combined(inputs, upstream, output, tree, fx):
    """Read every retained source row against the serialized stream.

    In the frozen input all Translate tables are identical and every tree
    occupies one terminated line. Exact body comparison therefore verifies
    every annotation, every edge, and every original descendant set.
    """
    expected, actual = sha(upstream), sha(output)
    if expected != actual:
        with upstream.open('rb') as a, output.open('rb') as b:
            for i, line in enumerate(a):
                if line != b.readline():
                    raise ValueError(f'first different line {1+i}')
        raise ValueError('candidate has extra bytes')
    assert len(inputs) == 4
    n = 2500 if tree else 1000000
    skip = n // 10
    emitted = 0
    with output.open('rb', buffering=1<<20) as result:
        for part, src in enumerate(inputs):
            with src.open('rb', buffering=1<<20) as raw:
                if tree:
                    header = bytearray()
                    for line in raw:
                        header.extend(line)
                        if line.strip() == b'1000 T1000;':
                            break
                    if not part:
                        common = header
                        assert result.read(len(common)) == common
                        if fx:
                            assert result.readline() == b'\n'
                    else:
                        assert header == common
                else:
                    header = raw.readline()
                    if not part:
                        common = header
                        assert result.readline() == (common[:-1] + b'\t\n' if fx else common)
                    else:
                        assert header == common
                for i in range(n):
                    row = raw.readline()
                    if i < skip:
                        continue
                    if tree:
                        key, sep, body = row.partition(b' = ')
                        assert key == b'tree STATE_%d' % (i*1000) and sep
                        expected_row = b'tree STATE_%d = ' % emitted + body
                    else:
                        key, sep, body = row.partition(b'\t')
                        assert int(key) == i*1000 and sep
                        expected_row = b'%d\t' % emitted + (body[:-1] + b'\t\n' if fx else body)
                    if result.readline() != expected_row:
                        raise ValueError(f'incorrect body or number at chain {part+1} row {i}, output {emitted}')
                    emitted += 1
                assert raw.read() == (b'End;\n' if tree else b'')
        assert result.read() == (b'End;\n' if tree else b'')
    assert emitted == 4 * (n-skip)
    return dict(status='PASS', byte_identical=True, retained_each=n-skip, removed_each=skip,
                total=emitted, ordered_sources=4, sha256=actual, verified_source_bodies=emitted,
                original_first=skip*1000, original_last=(n-1)*1000, output_states=[0, emitted-1])


def probe(path, tracer=False):
    parsed = {}
    with path.open() as f:
        if tracer:
            for row in csv.DictReader(f, delimiter='\t'):
                name = row.pop('column')
                row.pop('type')
                for prefix in ['hpd95','hpd50','cpd95']:
                    row[prefix+'.0'] = row.pop(prefix+'_low')
                    row[prefix+'.1'] = row.pop(prefix+'_high')
                assert name not in parsed
                parsed[name] = {k:float(v) for k,v in row.items()}
        else:
            for line in f:
                if not line.startswith('RESULT\t'):
                    continue
                _, name, count, *values = line.rstrip().split('\t')
                assert name not in parsed and len(values) in (9,18)
                parsed[name] = dict(count=int(count), **dict(zip(KEYS,map(float, values))))
    assert len(parsed) == 32
    return parsed


def report(source, reference, result, tracer=False):
    expected = probe(reference, tracer)
    rows = json.loads(result.read_text())
    with source.open('rb') as f:
        header = f.readline().decode().split()[1:]
    assert list(expected) == header == [r['column'] for r in rows]
    comparisons = 0
    largest = dict(summary_scaled=0., diagnostics_relative=0.)
    errors = []
    for r in rows:
        col = r['column']
        assert r['first_state'] == 100000000 and r['last_state'] == 999999000
        assert r['count'] == r['retained'] == 900000 and r['removed'] == 100000
        assert r['input_step'] == 1000 and r['missing'] == 0
        for field, truth in expected[col].items():
            value = select(r,field)
            comparisons += 1
            if field == 'count':
                assert value == truth
                continue
            if math.isnan(truth) and value is None and field == 'geometric_mean':
                continue
            diagnostic = field in ('ess','act','mcse') and truth != 0
            name = 'diagnostics_relative' if diagnostic else 'summary_scaled'
            if value is None or not math.isfinite(truth) or not math.isfinite(value):
                errors.append([col,field,str(truth),str(value)])
                continue
            delta = abs(value - truth) / (abs(truth) if diagnostic else max(1.,abs(truth)))
            largest[name] = max(delta, largest[name])
            if delta > (1e-6 if diagnostic else 1e-10):
                errors.append([col,field,truth,value])
    return dict(status='FAIL' if errors else 'PASS', columns=32, rows=900000,
                state_range=[100000000,999999000], comparisons=comparisons,
                max_error=largest, failures=len(errors), first=errors[:10])


def native_report(reference, result):
    lines = reference.read_text().splitlines()
    actual = [v for v in result.read_text().splitlines() if v.strip()]
    assert any('independent_01' in x for x in actual)
    parameters = [v.split()[0] for v in actual if re.match(r'^(independent|weak|strong|skewed)_\d\d\s', v)]
    assert len(set(parameters)) == len(parameters) == 32
    mismatches = [v for v in actual if v not in lines]
    return dict(status='FAIL' if mismatches else 'PASS', compared=len(actual),
                missing=len(mismatches), first=mismatches[:3])


def annotation(reference, result, tips=1000):
    info = compare(reference,result,verbose=True)
    assert info['candidate_tips'] == info['reference_tips'] == tips
    assert info['reference_nodes'] == tips * 2 - 1
    assert info['numeric_fields'] > tips * 3
    return info
