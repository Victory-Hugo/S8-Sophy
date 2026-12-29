"""Compare two raw CLI files. Only the monitor's wall timer varies per invocation."""
import hashlib
import json
import math
import re

COMMANDS = frozenset(('analyse', 'trace', 'combine', 'annotate', 'treetrace', 'demography', 'monitor'))
TIMER = re.compile(rb'("observed_seconds"\s*:\s*)([0-9]+(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?)(?=\s*[,}])')


def check_output(action, windows, linux):
    if action not in COMMANDS:
        raise ValueError('unknown command')
    fields = {}
    def payload(raw, platform):
        doc = json.loads(raw)
        if action != 'monitor':
            return raw
        dt = doc.get('observed_seconds') if isinstance(doc, dict) else None
        if type(dt) not in (int, float) or not math.isfinite(dt) or dt < 0:
            raise ValueError('invalid monitor wall time')
        if raw.count(b'"observed_seconds"') != 1:
            raise ValueError('repeated or missing monitor wall time')
        result, count = TIMER.subn(rb'\g<1>0', raw)
        if count != 1:
            raise ValueError('expected a single numeric wall timer')
        fields[platform + '_observed_seconds'] = dt
        return result
    a, b = payload(windows, 'windows'), payload(linux, 'linux')
    if a != b:
        raise ValueError(action + ' platform byte mismatch')
    return dict(sha256=hashlib.sha256(windows).hexdigest(),
                linux_sha256=hashlib.sha256(linux).hexdigest(),
                compared_sha256=hashlib.sha256(a).hexdigest(), **fields)


def guard_comparison():
    """Regression for the volatile timer. Even the last bit of data must be visible."""
    x = b'{"observed_seconds":0.23,"ess":11.0,"elapsed_seconds":9.1}'
    y = x.replace(b'0.23', b'9.88e-05')
    result = check_output('monitor', x, y)
    if result['sha256'] == result['linux_sha256']:
        raise ValueError('raw platform file hashes were not preserved')
    bad = [y.replace(b'11.0', b'11.000000000000002'),
           y.replace(b'9.1', b'9.2'),
           y.replace(b'9.88e-05', b'null'), y.replace(b'9.88e-05', b'-3'),
           y.replace(b'9.88e-05', b'true'), y.replace(b'9.88e-05', b'NaN'),
           y.replace(b'9.88e-05', b'1e999'),
           y.replace(b'"observed_seconds":9.88e-05,', b''),
           y.replace(b'"ess"', b'"observed_seconds":1.34,"ess"')]
    for cmd, sample in [('monitor', b) for b in bad] + [('trace', y)]:
        try:
            check_output(cmd, x, sample)
        except ValueError:
            continue
        raise ValueError('undetected output mutation')
    return len(bad) + 1
