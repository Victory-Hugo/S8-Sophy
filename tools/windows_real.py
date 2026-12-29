#!/usr/bin/env python3
"""Use anonymous read-only snapshots of seven irregular Delphy logs in WebView2."""
import argparse
import json
from pathlib import Path
import subprocess as sp
import tempfile

from ui_performance import prepare


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--bin', type=Path, required=True)
    p.add_argument('--out', type=Path, required=True)
    args = p.parse_args()
    assert __debug__ and not args.out.exists()
    with tempfile.TemporaryDirectory(dir='scratch') as tmp:
        _, _, evidence = prepare(Path(tmp), 'raw', 740)
        sp.run(['bash', 'tools/windows-test.sh', args.bin, args.out, '--real', tmp], check=True)
    assert json.loads((args.out/'summary.json').read_text())['status'] == 'PASS'
    with (args.out/'inputs.json').open('x') as file:
        json.dump(evidence, file, indent=2)
        file.write('\n')


if __name__ == '__main__':
    main()
