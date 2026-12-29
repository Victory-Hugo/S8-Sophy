"""Read the largest admissible paired output once, without double-counting archives."""

import hashlib
from pathlib import Path

import io_audit


def large_input(root, split):
    sources = []
    for candidate in io_audit.SOURCE.rglob('*.log'):
        if not any(tag in str(candidate).lower() for tag in ('chry', 'mtdna')):
            continue
        if 'chain' not in candidate.name.lower():
            continue
        tree = candidate.with_suffix('.trees')
        if not all(not p.is_symlink() and p.is_file() and p.resolve().is_relative_to(
                io_audit.SOURCE.resolve()) for p in (candidate, tree)):
            continue
        sources.append(candidate)
    largest = max(p.stat().st_size for p in sources)
    candidates = sorted(p for p in sources if p.stat().st_size == largest)
    original = root / 'large.log'
    info = io_audit.snapshot(candidates[0], original)
    # Never count a byte-identical archive as a second chain.
    for path in candidates[1:]:
        assert file_digest(path) == info['sha256'], 'multiple distinct longest outputs'
    prefix, steps, previous = [], set(), None
    names, total = [], 0
    with original.open('rb') as stream:
        for line in stream:
            assert line.endswith(b'\n')
            first, tab, body = line.partition(b'\t')
            if not first.isdigit():
                assert total == 0, 'non-data line after header'
                prefix.append(line)
                if tab and not line.startswith(b'#'):
                    names = body.decode().rstrip().split('\t')
                continue
            assert len(body.rstrip().split(b'\t')) == len(names)
            current = int(first)
            if previous is not None:
                steps.add(current - previous)
            previous = current
            total += 1
    assert (total, len(names), len(steps)) == (47573, 131, 1)
    count = 7 if split else 1
    sizes = [total * (i+1) // count - total*i // count for i in range(count)]
    files = [original]
    if split:
        # Stress display only. Contiguous blocks are not independent chains.
        files = []
        with original.open('rb') as stream:
            for line in prefix:
                assert line == stream.readline()
            for i, size in enumerate(sizes):
                path = root / f'window-{i+1}.log'
                with path.open('xb') as dest:
                    dest.writelines(prefix)
                    for _ in range(size):
                        dest.write(stream.readline())
                files.append(path)
            assert not stream.read(1)
        check = hashlib.sha256(b''.join(prefix))
        for path in files:
            with path.open('rb') as stream:
                for line in prefix:
                    assert stream.readline() == line
                for line in stream:
                    check.update(line)
        assert check.hexdigest() == info['sha256'], 'data records changed when partitioning'
    return files, names, dict(axis='segments' if split else 'single', files=len(files), parameters=len(names),
                              unique_sources=1, archive_copies=len(candidates), rows_per_file=sizes,
                              removed_per_file=0, retained=total, source_sha256=[info['sha256']],
                              measured_sha256=list(map(file_digest, files)))


def file_digest(path: Path):
    digest = hashlib.sha256()
    with path.open('rb') as stream:
        while block := stream.read(1 << 20):
            digest.update(block)
    return digest.hexdigest()
