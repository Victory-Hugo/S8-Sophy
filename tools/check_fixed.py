#!/usr/bin/env python3
"""Independent exhaustive check for a native summary of fixed_workload.rs.

Derive all rooted bipartitions, heights, lengths and rates from the generating
formula. Translate the exported leaf identifiers before checking sister sets.
Only the validation process uses NumPy. The application has no such dependency.
"""
import argparse
import json
import re
from pathlib import Path

import numpy as np
from prepare_bench import sha

ATTRS = ('height', 'length', 'rate')
TERM = re.compile(r'(\d+|\))\[&([^\]]+)\](?::([-+\d.eE]+))?')
FIELD = re.compile(r'([^=,]+)=(\{[^}]+\}|[^,]+)')
LIMIT = 1e-10


def hierarchy(tips):
    # Breadth-first, with the root as its own parent.
    nodes = [(1, tips)]
    parents = [0]
    spans = []
    start = 0
    while start < len(nodes):
        stop = len(nodes)
        spans.append((start, stop))
        for i in range(start, stop):
            lo, n = nodes[i]
            if n > 1:
                k = n // 2
                nodes.extend(((lo, k), (lo + k, n - k)))
                parents.extend([i, i])
        start = stop
    return nodes, np.asarray(parents), spans


def formula(nodes, parents, spans, draws, first):
    code = np.array([lo * 97 + n * 31 for lo, n in nodes], dtype=np.int64)
    base = np.array([(n - 1).bit_length() * 1000000 for lo, n in nodes])
    times = np.arange(first, draws)
    def height(ids):
        b = base[ids, None]
        return np.where(b, b + (times * 17777 + code[ids, None] * 137) % 400000, 0)
    # Generate edge lengths in integer micro-years. The exported heights use
    # distances from the root, so account for binary64 accumulation before
    # breaking ties between HPD windows with almost identical widths.
    distances = np.zeros((len(nodes), len(times)))
    for start, stop in spans[1:]:
        for i in range(start, stop, 4096):
            s = slice(i, min(i + 4096, stop))
            parent = parents[s]
            distances[s] = distances[parent] + (height(parent) - height(s)) / 1000000
    np.subtract(distances[base == 0].max(axis=0), distances, out=distances)
    return distances, code, times


def read(path, nodes, parents, tips):
    by_node = {node: i for i, node in enumerate(nodes)}
    observed = np.full((len(nodes), 3, 6), np.nan)
    branches = np.full(len(nodes), np.nan)
    seen = set()
    translate = {}
    with path.open() as f:
        for line in f:
            if line.strip().lower() == 'translate':
                break
        for line in f:
            if line.strip().lower().startswith('tree '):
                newick = line.split('[&R]', 1)[1].strip()
                break
            m = re.fullmatch(r'\s*(\d+)\s+T(\d+)[,;]?\s*', line)
            if m:
                key, label = map(int, m.groups())
                assert key not in translate
                translate[key] = {tips: 2, 2: tips}.get(label, label)
        assert f.read().strip().lower() == 'end;'
    assert sorted(translate.values()) == list(range(1, tips + 1))
    stack = []
    pos = 0
    while newick[pos] != ';':
        if newick[pos] in '(,':
            stack.append(newick[pos])
            pos += 1
            continue
        m = TERM.match(newick, pos)
        assert m, pos
        key, values, length = m.groups()
        pos = m.end()
        fields = dict(FIELD.findall(values))
        assert ','.join(k + '=' + v for k, v in fields.items()) == values
        if key == ')':
            right = stack.pop()
            assert stack.pop() == ','
            left = stack.pop()
            assert stack.pop() == '('
            (lo, n), (lo2, n2) = sorted((left, right))
            assert lo + n == lo2 and n == (n + n2) // 2
            node = (lo, n + n2)
            assert float(fields.pop('posterior')) == 1
        else:
            node = (translate[int(key)], 1)
        stack.append(node)
        idx = by_node[node]
        assert idx not in seen
        seen.add(idx)
        if idx:
            branches[idx] = float(length)
        else:
            assert length is None
        for j, name in enumerate(ATTRS):
            observed[idx,j,0] = float(fields.pop(name))
            if name + '_median' in fields:
                observed[idx,j,1] = float(fields.pop(name + '_median'))
                for k, tag in ((2, '_range'), (4, '_95%_HPD')):
                    pair = fields.pop(name + tag)
                    assert pair.startswith('{') and pair.endswith('}')
                    observed[idx,j,k:k+2] = list(map(float, pair[1:-1].split(',')))
        assert not fields
    assert pos + 1 == len(newick) and stack == [(1, tips)] and len(seen) == len(nodes)
    return observed, branches


def stats(x):
    avg = x.mean(axis=1)
    v = np.sort(x, axis=1)
    n = x.shape[1]
    w = max(1, int(0.95*n + 0.5))
    first = (v[:,w-1:] - v[:,:n-w+1]).argmin(axis=1)
    rows = np.arange(len(x))
    s = np.column_stack((avg, (v[:,n//2] + v[:,(n-1)//2])/2, v[:,0], v[:,-1],
                         v[rows,first], v[rows,first+w-1]))
    s[v[:,0] == v[:,-1],1:] = np.nan
    return s


def verify(path, tips, draws, first=0):
    nodes, parents, spans = hierarchy(tips)
    got, branches = read(path, nodes, parents, tips)
    heights, code, times = formula(nodes, parents, spans, draws, first)
    maximum = {}
    counts = {}
    def check(name, observed, expected, start):
        error = np.abs(observed - expected) / np.maximum(1, np.abs(expected))
        bad = np.isnan(observed) != np.isnan(expected)
        bad |= (error > LIMIT) | np.isinf(observed)
        if bad.any():
            idx = tuple(np.argwhere(bad)[0])
            raise ValueError((name, nodes[start + idx[0]], idx[1:], observed[idx], expected[idx]))
        maximum[name] = max(maximum.get(name, 0.), float(np.nanmax(error)))
        counts[name] = counts.get(name, 0) + int(np.isfinite(expected).sum())
    for i in range(0, len(nodes), 4096):
        s = slice(i, i+4096)
        samples = (heights[s], heights[parents[s]] - heights[s],
                   (500000 + (code[s,None] * 101 + times * 7907) % 1000000) / 1000000)
        for j, name in enumerate(ATTRS):
            check(name, got[s,j], stats(samples[j]), i)
    h = heights.mean(axis=1)
    check('newick_length', branches[1:], h[parents[1:]] - h[1:], 1)
    return dict(sha256=sha(path), size=path.stat().st_size, tips=tips, draws=draws,
                burnin=first, internal_support_one=tips - 1, nodes=len(nodes),
                max_scaled_error=maximum, values_checked=counts)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('tree', type=Path)
    parser.add_argument('tips', type=int)
    parser.add_argument('draws', type=int)
    parser.add_argument('--burnin', type=int, default=0)
    args = parser.parse_args()
    print(json.dumps(verify(args.tree, args.tips, args.draws, args.burnin), indent=2))
