#!/usr/bin/env python3
"""Short Windows Tracer Analysis check. Keep original data off the desktop client."""
import argparse
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile

from trace_check import make_gui
from trace_history import fixtures
from ui_performance import prepare


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bin', required=True, type=Path)
    parser.add_argument('--out', required=True, type=Path)
    args = parser.parse_args()
    assert __debug__ and not args.out.exists()
    Path('scratch').mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir='scratch') as folder:
        root = Path(folder)
        files, _, info = prepare(root, 'raw', 740)
        assert len(files) == 7
        trees = root/'history.trees'
        fixtures(root/'history.log', trees)
        # Exercise a first read via the Windows WSL share. When the access
        # time precedes mtime, WSL can revise its synthetic creation timestamp
        # during that read. Only the temporary fixture is touched here.
        written = trees.stat().st_mtime_ns
        os.utime(trees, ns=(written - 4_000_000_000, written))
        make_gui(root/'categories.log')
        sp.run(['bash', 'tools/windows-test.sh', args.bin, args.out, '--analysis', root], check=True)
    result = json.loads((args.out/'summary.json').read_bytes())
    assert result['status'] == 'PASS' and result.get('exit') == 0 and not result.get('forced_close')
    with (args.out/'input-kinds.json').open('x') as handle:
        json.dump({'real': {'chain': 1, 'sha256': info['measured_sha256'][0], 'burnin_percent': 10},
                   'fixtures': ['trace_history.fixtures', 'trace_check.make_gui']}, handle, indent=2)


if __name__ == '__main__':
    main()
