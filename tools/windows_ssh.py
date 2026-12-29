#!/usr/bin/env python3
"""Use actual Windows OpenSSH and WebView2 to access an ephemeral Linux worker."""
import argparse
import asyncio
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import tempfile

from ssh_check import loopback
from measure import date, save, sha
from platform_output import COMMANDS, check_output, guard_comparison


def local_comparison(o):
    raw=json.loads((o.out/'summary.json').read_bytes())
    assert raw['status']=='PASS' and raw['exit']==0 and not raw.get('forced_close')
    assert raw['remote']['local_workspace_restored']
    assert set(raw['commands'])==COMMANDS
    (o.out/'linux').mkdir()
    commands={}
    for action,win in raw['commands'].items():
        candidate=o.out/(action+'.json')
        assert win['sha256']==sha(candidate)
        cli=sp.run([o.worker,action,'--config',win['config']],check=True,capture_output=True,timeout=20)
        with (o.out/'linux'/(action+'.json')).open('xb') as stream:
            stream.write(cli.stdout)
        observation=check_output(action,candidate.read_bytes(),cli.stdout)
        assert win['sha256']==observation['sha256']
        commands[action]=dict(win,**observation,status='PASS')
    return commands


async def check(o):
    assert __debug__ and not o.out.exists()
    assert not Path('remote-output.log').exists() and not Path('remote.log').exists()
    start=date()
    with tempfile.TemporaryDirectory(dir='scratch',prefix='local-server-') as base:
        root=Path(base)
        staging=root/'staging'
        staging.mkdir(mode=0o700)
        srv=root/'server'
        srv.mkdir(mode=0o700)
        async with loopback(srv.resolve(),o.worker.resolve()) as server:
            assert server.host=='sophy-test@isolated' and server.executable=='sophy'
            for name,source in [('identity',server.identity),('known_hosts',server.trust)]:
                shutil.copyfile(source,staging/name)
                os.chmod(staging/name,0o600)
            text=server.configuration('C:/SOPHY_TEMP_PATH/identity','C:/SOPHY_TEMP_PATH/known_hosts')
            (staging/'config.in').write_text(text)
            before=sha(server.work/'remote.log')
            proc=await asyncio.create_subprocess_exec('bash','tools/windows-test.sh',o.bin,o.out,staging)
            # The Windows runner owns the browser, private profile and native
            # window, and awaits its own shutdown before returning.
            assert await proc.wait()==0,'native WebView2 verification failed'
            proof=await server.wait()
            assert proof['eof'] and proof['sessions']==1
            assert set(['catalog','columns','start','page','poll']).issubset(proof['calls'])
            assert server.export.read_bytes()==server.expected
            assert sha(server.work/'remote.log')==before
            assert not Path('remote-output.log').exists()
            export=sha(server.export)
    receipt=dict(started=start,finished=date(),linux_worker_sha256=sha(o.worker),
        status='PASS',mode='Windows WebView2 UI / Windows OpenSSH / Linux worker on loopback',
        protocol=proof,input_sha256=before,output_sha256=export,source_unchanged=True,
        server_only=True,negative_controls=guard_comparison(),commands=local_comparison(o),
        windows_sha256=sha(o.out/'summary.json'))
    save(o.out/'verification.json',receipt)
    print('SSH through real Windows GUI, remote output and all seven platform comparisons PASS')


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--bin',type=Path,default=Path('bin'))
    p.add_argument('--out',type=Path,required=True)
    p.add_argument('--worker',type=Path,default=Path('target/release/sophy'))
    asyncio.run(check(p.parse_args()))
