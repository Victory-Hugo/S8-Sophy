#!/usr/bin/env python3
"""Exercise Linux resource sampling without running a benchmark or editing any fixture."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
from unittest.mock import patch

import measure
from scale_cases import checked


def check_exit_race():
    done=threading.Event()
    def denied(file):
        return PermissionError(13,'Permission denied',str(file))
    with subprocess.Popen([sys.executable,'-I','-B','-c','input()'],stdin=subprocess.PIPE) as child:
        process=Path('/proc')/str(child.pid)
        try:
            done.set()
            assert not measure.reaped_descriptor(denied(process/'fd'),process,done,0)
            done.clear()
        finally:
            child.communicate(b'\n',timeout=10)
        assert child.returncode==0
    assert not measure.reaped_descriptor(denied(process/'fd'),process,done,0)
    done.set()
    for file in (process/'fd',process/'fd/4'):
        assert measure.reaped_descriptor(denied(file),process,done,0)
    for file in (process/'status',process/'fd/other',process/'fd/4/x',Path('/proc/self/fd/4'),
                 Path('scratch/spill')):
        assert not measure.reaped_descriptor(denied(file),process,done,0)


def check(base):
    check_exit_race()
    workspace=base/'spill'
    workspace.mkdir()
    nested=workspace/'part'
    nested.mkdir()
    named=nested/'named'
    named.write_bytes(b'x'*111)
    os.link(named,workspace/'linked')
    external=base/'spill-elsewhere'
    external.mkdir()
    outside=external/'other'
    outside.write_bytes(b'y'*6001)
    (workspace/'redirect').symlink_to(external.resolve(),target_is_directory=True)
    fd_root=Path('/proc/self/fd')
    with named.open('rb') as f, outside.open('rb') as g, (workspace/'hidden').open('wb') as hidden:
        hidden.write(b'z'*701)
        hidden.flush()
        (workspace/'hidden').unlink()
        fds=[fd_root/str(h.fileno()) for h in (f,g,hidden)]
        fds.append(fd_root/'999999999')
        # Multiple links, named and anonymous files, and a closed descriptor.
        directory=str(workspace.resolve())
        assert measure.temporary_bytes(directory,fds)==812
        assert measure.temporary_bytes(directory,[])==111
        for _ in range(200):
            assert measure.temporary_bytes(directory,fds)==812

    command=[sys.executable,'-I','-B','-c',
             'import os,sys,time; from pathlib import Path; '
             'p=Path(sys.argv[1]); f=p.open("wb"); f.write(b"a"*4097); '
             'f.flush(); p.unlink(); time.sleep(.37)',str(workspace/'active')]
    resolve=Path.resolve
    resolutions=[]
    def traced_resolve(p,*args,**kwargs):
        if p==workspace:
            resolutions.append(threading.current_thread() is threading.main_thread())
        return resolve(p,*args,**kwargs)

    with patch.object(Path,'resolve',traced_resolve):
        receipt=measure.run(command,base/'verified',temp=workspace,timeout=10)
    assert resolutions==[True]
    assert receipt['exit']==0 and not receipt['timeout'] and not receipt['observer_errors'], {
        k:receipt.get(k) for k in ('exit','timeout','observer_errors','observer_stack','temporary_scans')}
    assert receipt['temporary_scans']>=2 and receipt['temporary_peak_bytes']==4208
    assert receipt['sampled_rss_kib']>0 and receipt['rss_kib']>0 and receipt['fd_peak']>=4
    assert json.loads((base/'verified.json').read_bytes())==receipt

    def fail_scan(*_):
        raise UnboundLocalError("local variable 'b' referenced before assignment")

    with patch.object(measure,'temporary_bytes',fail_scan):
        try:
            checked(command,base/'negative',[],temp=workspace,timeout=10)
        except AssertionError:
            failure=json.loads((base/'negative.json').read_bytes())
        else:
            raise AssertionError('the invalid measurement was not rejected')
    assert failure['exit']==0 and not failure['timeout'] and failure['observer_errors']
    assert failure['observer_stack'][-1][1]=='fail_scan'
    assert all('/' not in frame[0] for frame in failure['observer_stack'])

    def deny_live(_,files):
        if files:
            raise PermissionError(13,'Permission denied',str(files[0]))
        return 0
    with patch.object(measure,'temporary_bytes',deny_live):
        denial=measure.run(command,base/'denied',temp=workspace,timeout=10)
    assert denial['exit']==0 and not denial['timeout'] and 'reaped_fd_lookup' not in denial
    assert denial['observer_stack'][-1][1]=='deny_live' and denial['observer_errors']
    return dict(python=receipt['observer_python'],scans=receipt['temporary_scans'],
                resolutions=len(resolutions),bytes=receipt['temporary_peak_bytes'],
                live_denial=denial['observer_errors'][0],
                rejected_error=failure['observer_errors'][0],stack=failure['observer_stack'])


if __name__=='__main__':
    assert __debug__ and sys.platform=='linux'
    with tempfile.TemporaryDirectory(prefix='monitor-',dir='scratch') as tmp:
        print(json.dumps(check(Path(tmp)),sort_keys=True))
