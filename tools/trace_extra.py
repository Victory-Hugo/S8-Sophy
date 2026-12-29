"""Extra PTY cases for Sophy-only diagnostics. Use only synthetic logs and frozen fixtures."""
from bisect import bisect_left, bisect_right
import csv
import hashlib
import json
import math
from pathlib import Path
from statistics import NormalDist, fmean, median, variance


METRICS = ('rhat', 'rhat_rank', 'rhat_folded', 'ess_bulk', 'ess_tail', 'ess_mean', 'mcse_mean')
PLOT = ['--panel-data', 'points.tsv', '--pdf', 'panel.pdf', '--svg', 'panel.svg']
SECONDS = (1800, 300, 7200)
SOURCE = 'synthetic scheduler fixture, retained interval only'


def cases(trace):
    ref = trace.parent / 'trace-ref'
    fixtures = Path('tests/fixtures/inputs')
    inputs = [ref / f'n45-{chain}.log' for chain in range(3)]
    unequal = [inputs[0], ref / 'n100-1.log']
    constant = ref / 'constant.log'

    def case(name, files, columns, *options, burn=0):
        argv = ['trace', '--compat', 'sophy', '--threads', '1', '--burnin-samples', str(burn),
                '--selected-trace', 'retained.tsv']
        for column in columns.split():
            argv.extend(['--column', column])
        # These are independent cases, not new upstream controls.
        return 'TRACE-' + name, [], [*argv, *options, *map(str, files)], 'trace-extra', None

    yield case('ACF-PAIRS', [fixtures / 'stats10.log'], 'x', '--panel', 'acf', '--lags', '9', *PLOT)
    yield case('DISCRETE-TIE', [fixtures / 'stats20.log'], 'x', '--types', 'x=categorical')
    yield case('DIAG-COMBINED', inputs, 'ar', '--combined')
    yield case('DIAG-RANK', inputs, 'tied shift scale')
    yield case('DIAG-TAIL', inputs, 'normal negative ar heavy multimodal')
    yield case('DIAG-UNEQUAL', unequal, 'normal', burn=2)
    yield case('DIAG-PREFIX', unequal, 'normal', '--common-prefix', burn=2)
    yield case('DIAG-SINGLE', inputs[:1], 'heavy')
    yield case('DIAG-CONSTANT', [constant, constant], 'constant')
    yield case('DIAG-RUNTIME', inputs, 'normal', '--runtime-seconds', ','.join(map(str, SECONDS)),
               '--runtime-source', SOURCE, '--diagnostic-step', '6500', '--panel', 'diagnostics', *PLOT)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def table(path):
    with path.open(newline='') as stream:
        return list(csv.DictReader(stream, delimiter='\t'))


def classic(draws):
    """Exhaust all retained lag pairs, including those *after* the truncation decision."""
    n = len(draws)
    mean = fmean(draws)
    cov = [fmean((a - mean) * (b - mean) for a, b in zip(draws, draws[k:])) for k in range(n)]
    if cov[0] == 0:
        return dict(ess=None)
    pairs = [(k, cov[k-1] + cov[k]) for k in range(2, min(n, 2000), 2)]
    cutoff = next((k for k, pair in pairs if pair <= 0), None)
    retained = [(k, p) for k, p in pairs if cutoff is None or k < cutoff]
    integral = cov[0] + 2 * math.fsum(p for _, p in retained)
    return dict(ess=n * cov[0] / integral, mcse=math.sqrt(integral/n), act=1000 * integral / cov[0],
                cutoff=cutoff, last_lag=retained[-1][0] if retained else 0, covariance=cov)


def rank_rhat(chains, folded):
    """Independent order statistics and split variances, including odd length and tied ranks."""
    n = len(chains[0]) // 2
    center = median(v for chain in chains for v in chain)
    parts = [part for chain in chains for part in (chain[:n], chain[-n:])]
    if folded:
        parts = [[abs(x-center) for x in part] for part in parts]
    values = sorted(v for part in parts for v in part)
    normal = NormalDist()

    def score(v):
        rank = (bisect_left(values, v) + 1 + bisect_right(values, v)) / 2
        return normal.inv_cdf((rank - 3/8) / (len(values) + 1/4))

    transformed = [[score(x) for x in part] for part in parts]
    within = fmean(map(variance, transformed))
    return math.sqrt((n-1)/n + variance(map(fmean, transformed))/within)


def posterior(ref):
    # Same frozen reference version as trace_check.py, with no invocation by the product.
    path = ref / 'posterior-4.out'
    header, *lines = path.read_text().splitlines()
    assert header == 'posterior\t1.8.1'
    truth = {}
    for line in lines:
        key, *numbers = line.split('\t')
        truth[key] = dict(zip(METRICS, map(float, numbers), strict=True))
    assert set(truth) == set('normal tied negative ar shift scale heavy multimodal'.split())
    return truth, dict(path=str(path), sha256=digest(path), version='posterior 1.8.1')


def verify(trace, root, record):
    """Compare exact observation identity first, then statistics and exported layer points."""
    name = record['id'].removeprefix('TRACE-')
    cli = root / 'cli'
    req = json.loads((root / 'cli.json').read_bytes())
    rows = json.loads((cli / 'main.out').read_bytes())
    columns = req['columns']
    expected_skip = 2 if name in ('DIAG-PREFIX', 'DIAG-UNEQUAL') else 0
    assert req['burnin'] == {'samples': expected_skip} and req['compat'] == 'sophy'
    original = [table(Path(p)) for p in req['inputs']]
    kept = [source[expected_skip:] for source in original]
    assert all(int(row['state']) == i*1000 for source in original for i, row in enumerate(source))
    selected = [dict(chain=str(chain), index=str(i), state=row['state'],
                     **{c: row[c] for c in columns})
                for chain, source in enumerate(kept, 1) for i, row in enumerate(source, expected_skip)]
    assert table(cli / 'selected-trace.tsv') == selected, 'wrong selected rows, chain, state, label or index'
    ids = [(i, c) for i in range(1, len(kept)+1) for c in columns]
    if name == 'DIAG-COMBINED':
        ids.append((0, 'ar'))
    assert [(r['chain'], r['column']) for r in rows] == ids, 'parameter or chain order mismatch'
    evidence = record['independent'] = dict(driver_sha256=digest(Path(__file__)), selected=len(selected),
        lengths=list(map(len, kept)), columns=columns, checks=[], reference='enumeration of source records')
    checks = evidence['checks']

    def near(label, value, expected, *, diagnostic=True):
        bound = ((1e-6 * abs(expected) if expected else 1e-10) if diagnostic
                 else 1e-10 * max(1, abs(expected)))
        delta = None if value is None else abs(value - expected)
        result = dict(field=label, actual=value, reference=expected, absolute_error=delta, threshold=bound)
        checks.append(result)
        assert delta is not None and delta <= bound, result

    for row in rows:
        index = row['chain'] - 1
        if index < 0:
            continue
        source = kept[index]
        assert row['raw'] == len(original[index]) and row['removed'] == expected_skip
        assert row['count'] == row['retained'] == len(source) and row['missing'] == 0
        assert (row['first_state'], row['last_state']) == (int(source[0]['state']), int(source[-1]['state']))
        if name != 'DIAG-RUNTIME' and name != 'DISCRETE-TIE':
            assert row['ess_per_hour'] is None and 'unavailable' in row['runtime_source']

    if name == 'DISCRETE-TIE':
        row, = rows
        labels = [r['x'] for r in kept[0]]
        assert len(set(labels)) == row['unique'] == 20
        assert row['mode'] == labels[0] and row['mode_frequency'] == 1 and row['mode_probability'] == .05
        near('mode_probability', row['mode_probability'], 1 / len(labels), diagnostic=False)
        assert row['credible95'] == labels[:19] and row['complement95'] == labels[19:]
        assert row['frequencies'] == [dict(label=x, frequency=1, probability=.05) for x in labels]
        evidence.update(credible95=labels[:19], complement95=labels[19:], tie='first occurrence')
        return

    truth = {}
    if name in ('DIAG-COMBINED', 'DIAG-RANK', 'DIAG-TAIL', 'DIAG-RUNTIME'):
        truth, evidence['posterior'] = posterior(trace.parent / 'trace-ref')
        assert [Path(p).name for p in req['inputs']] == [f'n45-{i}.log' for i in range(3)]
        assert list(map(len, kept)) == [45,45,45]
    for column in columns:
        group = [r for r in rows if r['column'] == column]
        first = group[0]
        draws = [[float(r[column]) for r in chain] for chain in kept]
        expected = []
        for row in group:
            chain = row['chain']
            if chain:
                data = draws[chain-1]
            else:
                assert row['combined'] and 'diagnostics' not in row
                data = [x for series in draws for x in series]
                assert row['count'] == len(data)
            if chain != 1:
                assert 'diagnostics' not in row and 'ess_sum' not in row
            result = classic(data)
            near(f'{column}/{chain}/mean', row['mean'], fmean(data), diagnostic=False)
            if result['ess'] is None:
                assert row['constant'] and row['ess'] is None
                continue
            if chain:
                expected.append(result['ess'])
            for key in ('ess', 'act', 'mcse'):
                near(f'{column}/{chain}/{key}', row[key], result[key])
            assert row['last_lag'] == result['last_lag'] and row['cutoff'] == result['cutoff']
            if name == 'ACF-PAIRS':
                cov = result['covariance']
                points = table(cli / 'panel-data.tsv')
                assert len(row['acf']) == len(cov) == len(points) == 10
                for k, (lag, point) in enumerate(zip(row['acf'], points)):
                    assert lag['lag'] == k and lag['pairs'] == len(cov)-k
                    assert point['panel'] == 'acf' and int(point['x']) == k
                    assert int(point['cutoff']) == result['cutoff'] and int(point['count']) == lag['pairs']
                    near(f'covariance/{k}', lag['covariance'], cov[k], diagnostic=False)
                    near(f'correlation/{k}', lag['correlation'], cov[k]/cov[0])
                    near(f'panel/{k}', float(point['y']), cov[k]/cov[0])
                evidence.update(cutoff=result['cutoff'], last_lag=result['last_lag'], pairs=list(range(10,0,-1)))
        if expected:
            near(f'{column}/ess_sum', first['ess_sum'], math.fsum(expected))
        else:
            assert first['ess_sum'] is None
        diag = first['diagnostics']
        failure = {'ACF-PAIRS': 'at least two chains required', 'DIAG-SINGLE': 'at least two chains required',
                   'DIAG-UNEQUAL': 'unequal chain lengths; request a common prefix',
                   'DIAG-CONSTANT': 'constant draws'}.get(name)
        assert diag['reason'] == failure
        if failure:
            assert all(diag[k] is None for k in METRICS)
            assert diag['used'] == [0]*len(kept) and diag['discarded'] == list(map(len, kept))
            assert diag['state_ranges'] == [None]*len(kept)
            evidence['reason'] = failure
            continue
        n = min(map(len, kept))
        assert diag['split_length'] == n//2 and diag['used'] == [n]*len(kept)
        assert diag['discarded'] == [len(x)-n for x in kept]
        assert diag['state_ranges'] == [[int(x[0]['state']), int(x[n-1]['state'])] for x in kept]
        truncated = [values[:n] for values in draws]
        for key, folded in [('rhat_rank', False), ('rhat_folded', True)]:
            near(f'{column}/independent/{key}', diag[key], rank_rhat(truncated, folded))
        assert diag['rhat'] == max(diag['rhat_rank'], diag['rhat_folded'])
        if truth:
            for key in METRICS:
                near(f'{column}/posterior/{key}', diag[key], truth[column][key])
        if name == 'DIAG-RUNTIME':
            for i, (elapsed, row) in enumerate(zip(SECONDS, group, strict=True)):
                assert row['runtime_seconds'] == elapsed and row['runtime_source'] == SOURCE
                near(f'chain-{i+1}/ess_per_hour', row['ess_per_hour'], expected[i] * 3600 / elapsed)
            states = [*range(0, 44000, 6500), 44000]
            points = table(cli / 'panel-data.tsv')
            assert [int(p['state']) for p in points] == states
            assert [s['state'] for s in first['diagnostic_series']] == states
            for step, point in zip(first['diagnostic_series'], points):
                state = step['state']
                assert point['panel'] == 'diagnostics' and int(point['x']) == state
                prefix = [[float(x[column]) for x in chain if int(x['state']) <= state] for chain in kept]
                assert step['cutoff'] == [max(int(r['state']) for r in c if int(r['state']) <= state) for c in kept]
                if state == 0:
                    assert point['y'] == 'NA' and step['ess'] == [None]*3
                    assert step['diagnostics']['reason'] == 'need at least four retained draws per chain'
                    assert all(step['diagnostics'][k] is None for k in METRICS)
                    continue
                for i, (chain, actual) in enumerate(zip(prefix, step['ess'], strict=True)):
                    near(f'{state}/{i+1}/ess', actual, classic(chain)['ess'])
                target = max(rank_rhat(prefix, False), rank_rhat(prefix, True))
                near(f'{state}/rhat', step['diagnostics']['rhat'], target)
                near(f'{state}/panel', float(point['y']), target)
            evidence.update(states=states, elapsed_seconds=SECONDS, source=SOURCE)
    assert checks
    evidence['largest_absolute_error'] = max(checks, key=lambda c:c['absolute_error'])
