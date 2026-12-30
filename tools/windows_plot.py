#!/usr/bin/env python3
"""Windows regression for the three-frequency histogram and SkyGrid view.
Takes a local copy of an existing, combined log. The disposable directory
holds no input metadata and is removed even after a failed check.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import tempfile

def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--bin', required=True, type=Path)
    ap.add_argument('--log', required=True, type=Path)
    ap.add_argument('--out', required=True, type=Path)
    args = ap.parse_args()
    assert __debug__ and not args.out.exists()
    root = Path(__file__).resolve().parents[1]
    (root/'scratch').mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='plot-',dir=root/'scratch') as tmp:
        base = Path(tmp)
        (base/'tools').mkdir()
        for script in ('windows_desktop.cjs', 'windows-test.sh'):
            shutil.copyfile(root/'tools'/script, base/'tools'/script)
        shutil.copyfile(root/'tools/windows_plot.cjs', base/'tools/windows_review.cjs')
        for part in ('docs/examples','tests/fixtures/inputs'):
            shutil.copytree(root/part,base/part)
        module=Path('apps/desktop/node_modules/playwright-core')
        (base/module).mkdir(parents=True)
        relative=os.path.relpath(root/module,base/module)
        (base/module/'index.js').write_text('module.exports = require('+json.dumps(relative)+')\n')
        inputs=base/'Imported logs'
        inputs.mkdir()
        log=inputs/'combine-chain.log'
        with args.log.open('rb') as src, log.open('xb') as dst:
            for row in src:
                if not row.startswith(b'#'):
                    dst.write(row)
        before=hashlib.sha256(log.read_bytes()).hexdigest()
        run=sp.run(['bash','tools/windows-test.sh',os.path.relpath(args.bin.resolve(),base),
                    'capture','--real',inputs.name],cwd=base)
        assert hashlib.sha256(log.read_bytes()).hexdigest()==before
        (base/'capture').rename(args.out)
        for ext in ('pdf','svg'):
            for file in inputs.glob('*.'+ext):
                file.rename(args.out/file.name)
        run.check_returncode()
        session=json.loads((args.out/'summary.json').read_bytes())
        assert session['status']=='PASS' and session['exit']==0 and not session.get('forced_close')
        (args.out/'input.sha256').write_text(before+'  combine-chain.log\n')

if __name__ == '__main__':
    main()
