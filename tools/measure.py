"""Linux wall-time/RSS instrumentation for local validation (never product code).

The workloads use one direct process with OS threads. wait4 measures peak RSS
in KiB independent of sampling frequency. A private Xvfb runs outside the
timed child. Shared cgroup usage is recorded separately, never used as RSS.
"""
from contextlib import contextmanager
from datetime import datetime, timezone
import fcntl
import json
import os
from pathlib import Path
import platform
import re
import signal
import stat
import subprocess as sp
import threading
import time
import traceback

from prepare_bench import sha


def date():
    return datetime.now(timezone.utc).isoformat()


def save(path, record):
    temp=path.with_name(path.name+'.part')
    with temp.open('w') as f:
        json.dump(record,f,indent=2,ensure_ascii=False,allow_nan=False)
        f.write('\n')
        f.flush()
        os.fsync(f.fileno())
    temp.replace(path)


def relative(s):
    return str(s).replace(str(Path.cwd()),'.').replace(str(Path.home()),'<home>')


def cg():
    for line in Path('/proc/self/cgroup').read_text().splitlines():
        if line.startswith('0::'):
            return Path('/sys/fs/cgroup') / line[3:].lstrip('/')
    raise RuntimeError('need cgroup v2 for Linux formal resource notes')


def read_int(file):
    try:
        return int(file.read_text().strip())
    except (FileNotFoundError, ValueError, PermissionError):
        return None


def load():
    return [round(n,3) for n in os.getloadavg()]


def cpu_limits():
    """A leaf scope can have only the memory controller delegated."""
    path=cg()
    result=[]
    while path.is_relative_to('/sys/fs/cgroup'):
        try:
            result.append(dict(depth=len(cg().parts)-len(path.parts),maximum=(path/'cpu.max').read_text().strip()))
        except FileNotFoundError:
            pass
        path=path.parent
    return result


def host():
    limits=cpu_limits()
    def command(*argv):
        p=sp.run(argv,capture_output=True,text=True,check=True)
        return relative((p.stdout+p.stderr).strip())
    return dict(architecture=platform.machine(),kernel=platform.release(),
                cpu_model=re.search(r'model name\s*:\s*(.+)', Path('/proc/cpuinfo').read_text())[1],
                cpu_ids=sorted(os.sched_getaffinity(0)),
                mem_total_kib=read_mem('MemTotal'),cgroup_memory_max=read_int(cg()/'memory.max'),
                cgroup_cpu_max=limits[0]['maximum'] if limits else None,cgroup_cpu_limits=limits,
                rustc=command('rustc','-Vv'),cargo=command('cargo','-V'),
                git=command('git','rev-parse','HEAD'),build='cargo build --release --locked',
                rustflags=relative(os.environ.get('RUSTFLAGS','')),cargo_lock=sha(Path('Cargo.lock')),
                os_release=platform.freedesktop_os_release()['PRETTY_NAME'],
                filesystem=command('stat','-f','-c','%T', '.'))


def read_mem(key):
    return int(re.search(fr'^{key}:\s+(\d+) kB', Path('/proc/meminfo').read_text(), re.M)[1])


@contextmanager
def lock():
    """Serialise benchmark scripts within a project, including its worktrees."""
    path = Path(sp.check_output(['git','rev-parse','--git-common-dir'],text=True).strip())
    with (path/'sophy-local-benchmark.lock').open('a+') as f:
        fcntl.flock(f,fcntl.LOCK_EX|fcntl.LOCK_NB)
        yield


def warm(paths):
    buf=bytearray(4<<20)
    for path in paths:
        with path.open('rb',buffering=0) as f:
            while f.readinto(buf):
                pass


def temporary_bytes(root, descriptors):
    """Count each regular file once, including open, unlinked spill files.

    The parent resolves its own directory once before timing. The sampler
    neither resolves the path per descriptor nor follows directory symlinks.
    Files can disappear while the application merges and removes partitions.
    """
    prefix=root.rstrip('/')+'/'
    sizes={}

    def include(st):
        if stat.S_ISREG(st.st_mode):
            key=(st.st_dev,st.st_ino)
            sizes[key]=max(st.st_size,sizes.get(key,0))

    for fd in descriptors:
        try:
            name=os.readlink(fd)
            if name.startswith(prefix):
                info=os.stat(fd)
                if name==os.readlink(fd):
                    include(info)
        except (FileNotFoundError,ProcessLookupError):
            continue
    folders=[root]
    while folders:
        folder=folders.pop()
        try:
            with os.scandir(folder) as contents:
                for entry in contents:
                    try:
                        info=entry.stat(follow_symlinks=False)
                    except FileNotFoundError:
                        continue
                    if stat.S_ISDIR(info.st_mode):
                        folders.append(entry.path)
                    else:
                        include(info)
        except FileNotFoundError:
            if folder==root:
                raise
    return sum(sizes.values())


def reaped_descriptor(error, target, finished, interval):
    """Recognize a /proc fd lookup racing with exit, never a live denial.

    Linux can revoke access to fd just before removing a dying process's
    /proc entry. Require loss of the address space, wait4 of GNU time
    (which reaps the target), and disappearance of this exact PID.
    """
    if target is None or not error.filename:
        return False
    path=Path(error.filename)
    if path!=target/'fd' and not (path.parent==target/'fd' and path.name.isdecimal()):
        return False
    try:
        if '\nVmSize:' in (target/'status').read_text():
            return False
    except (FileNotFoundError,ProcessLookupError):
        pass
    if not finished.wait(interval):
        return False
    try:
        target.stat()
    except (FileNotFoundError,ProcessLookupError):
        return True
    return False


def run(argv, base, *, paths=(), cache='warm', env=None, temp=None, timeout=3600, stdin=sp.DEVNULL):
    """Measure one child; keep command and logs even if it fails or times out."""
    if cache=='warm':
        warm(paths)
    elif cache!='ambient':
        raise ValueError('unsupported cache policy')
    parent=base.parent
    parent.mkdir(parents=True,exist_ok=True)
    output=parent/(base.name+'.out')
    errors=parent/(base.name+'.err')
    status=parent/(base.name+'.json')
    if output.exists() or errors.exists() or status.exists():
        raise FileExistsError('new attempt required for '+str(base))
    cgroup=cg()
    usage=cgroup/'memory.current'
    temporary=str(temp.resolve(strict=True)) if temp is not None else None
    info=dict(argv=[relative(s) for s in argv],utc=date(),input_bytes=sum(p.stat().st_size for p in paths),
              cache=cache,cpu_ids=sorted(os.sched_getaffinity(0)),load_start=load(),
              mem_available_kib=read_mem('MemAvailable'),
              shared_cgroup_start_bytes=read_int(usage),shared_cgroup_historical_peak_bytes=read_int(cgroup/'memory.peak'),
              rss_method='GNU time %M on the direct target, Linux wait4, single-process with threads',
              observer_python=platform.python_version(),sample_seconds=0.025)
    peaks=dict(shared_cgroup_sampled_peak_bytes=0,temporary_peak_bytes=0,fd_peak=0,task_peak=0,
               sampled_rss_kib=0,temporary_scans=0)
    rss_log=parent/(base.name+'.rss')
    finished=threading.Event()
    observer_fail=[]
    children=set()
    timed_out=[]
    def observe(proc):
        clock=Path('/proc')/str(proc.pid)
        p=None
        def record_temp(files):
            if temporary is not None:
                size=temporary_bytes(temporary,files)
                peaks['temporary_scans']+=1
                peaks['temporary_peak_bytes']=max(peaks['temporary_peak_bytes'],size)
        try:
            while not finished.is_set():
                if (time.monotonic_ns()-start)/1e9 > timeout and not timed_out:
                    timed_out.append(True)
                    os.killpg(proc.pid,signal.SIGKILL)
                peaks['shared_cgroup_sampled_peak_bytes']=max(peaks['shared_cgroup_sampled_peak_bytes'],read_int(usage) or 0)
                try:
                    if p is None:
                        direct=(clock/'task'/str(proc.pid)/'children').read_text().split()
                        if not direct:
                            finished.wait(.001)
                            continue
                        p=Path('/proc')/direct[0]
                        info['target_pid']=int(direct[0])
                    files=list((p/'fd').iterdir())
                    text=(p/'status').read_text()
                    rss=re.search(r'^VmRSS:\s+(\d+)',text,re.M)
                    if rss:
                        peaks['sampled_rss_kib']=max(peaks['sampled_rss_kib'],int(rss[1]))
                    threads=re.search(r'^Threads:\s+(\d+)',text,re.M)
                    if threads:
                        peaks['task_peak']=max(peaks['task_peak'],int(threads[1]))
                    peaks['fd_peak']=max(peaks['fd_peak'],len(files))
                    child_path=p/'task'/p.name/'children'
                    if child_path.exists():
                        children.update(child_path.read_text().split())
                except (FileNotFoundError,ProcessLookupError):
                    files=None
                except PermissionError as exc:
                    if not reaped_descriptor(exc,p,finished,info['sample_seconds']):
                        raise
                    info['reaped_fd_lookup']='list'
                    files=[]
                if files is not None:
                    try:
                        record_temp(files)
                    except PermissionError as exc:
                        if not reaped_descriptor(exc,p,finished,info['sample_seconds']):
                            raise
                        info['reaped_fd_lookup']='link'
                        record_temp([])
                finished.wait(info['sample_seconds'])
        except Exception as exc:
            observer_fail.append(relative(repr(exc)))
            info['observer_stack']=[[Path(f.filename).name,f.name,f.lineno]
                                    for f in traceback.extract_tb(exc.__traceback__)]
            # A broken observer invalidates the measurement. Retain the
            # failure and keep the timeout active while the child finishes.
            remaining=timeout-(time.monotonic_ns()-start)/1e9
            if not timed_out and not finished.wait(max(0,remaining)):
                timed_out.append(True)
                try:
                    os.killpg(proc.pid,signal.SIGKILL)
                except ProcessLookupError:
                    pass
    with output.open('xb') as out, errors.open('xb') as err:
        start=time.monotonic_ns()
        child=sp.Popen(['/usr/bin/time','-q','-f','%M','-o',rss_log,'--',*argv],stdout=out,stderr=err,
                       stdin=stdin,env=env,start_new_session=True)
        observer=threading.Thread(target=observe,args=(child,),daemon=True)
        observer.start()
        try:
            pid,code,u=os.wait4(child.pid,0)
            stop=time.monotonic_ns()
            child.returncode=os.waitstatus_to_exitcode(code)
        except BaseException:
            if child.poll() is None:
                os.killpg(child.pid,signal.SIGKILL)
                child.wait()
            raise
        finally:
            finished.set()
            observer.join()
    info.update(peaks)
    info.update(pid=pid,exit=child.returncode,timeout=bool(timed_out),wall_s=(stop-start)/1e9,
                cpu_s=u.ru_utime+u.ru_stime,user_s=u.ru_utime,sys_s=u.ru_stime,
                rss_kib=read_int(rss_log),read_blocks=u.ru_inblock,write_blocks=u.ru_oublock,
                majflt=u.ru_majflt,minflt=u.ru_minflt,load_end=load(),observed_child_pids=sorted(children),
                observer_errors=observer_fail,shared_cgroup_end_bytes=read_int(usage))
    for log in (output,errors):
        info[log.suffix[1:]]=dict(path=relative(log),bytes=log.stat().st_size,sha256=sha(log))
    save(status,info)
    print(date(),base,'exit',info['exit'],'wall',round(info['wall_s'],5),'rss',info['rss_kib'],flush=True)
    return info
