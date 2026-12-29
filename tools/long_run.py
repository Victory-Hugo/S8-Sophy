#!/usr/bin/env python3
"""Run one local validation command now, with logs surviving terminal disconnects.

Use a new attempt directory for each measurement. No background schedules.
"""
import datetime as dt
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import traceback


def stamp():
    return dt.datetime.now(dt.timezone.utc).isoformat()


def write(folder, obj):
    pending = folder / 'status.part'
    pending.write_text(json.dumps(obj, indent=2, ensure_ascii=False) + '\n')
    pending.replace(folder/'status.json')


def runner(folder, command):
    info = dict(supervisor=os.getpid(), started=stamp(), command=command,
                commit=sp.check_output(['git','rev-parse','HEAD'],text=True).strip())
    try:
        proc = sp.Popen(command)
        info['pid'] = proc.pid
        write(folder, info)
        info['exit'] = proc.wait()
    except Exception:
        traceback.print_exc()
        info['exit'] = 125
    info['finished'] = stamp()
    write(folder, info)
    return info['exit']


if __name__ == '__main__':
    if len(sys.argv) < 3:
        sys.exit('usage: python3 tools/long_run.py reports/<new-dir> COMMAND [OPTIONS...]')
    if sys.argv[1] == '--worker':
        sys.exit(runner(Path(sys.argv[2]),sys.argv[3:]))
    name = Path(sys.argv[1])
    if not name.resolve().is_relative_to((Path.cwd()/'reports').resolve()):
        sys.exit('validation logs belong in reports/')
    name.mkdir(parents=True, exist_ok=False)
    with (name/'run.log').open('xb') as out:
        proc=sp.Popen([sys.executable,'-u',__file__,'--worker',*sys.argv[1:]],
                      stdin=sp.DEVNULL, stdout=out, stderr=sp.STDOUT,
                      start_new_session=True, close_fds=True)
    print('supervisor',proc.pid,'logs',name)
