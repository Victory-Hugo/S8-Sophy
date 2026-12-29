#!/usr/bin/env python3
"""Build once and audit one immutable candidate. Never install, upload or publish artifacts.

The default creates an isolated detached worktree. Use --candidate only inside
that fresh tree. Timings and builds are run serially under separate cgroups.
"""
import argparse
import fcntl
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import time

from check_release import snapshot
from measure import date, host, save, sha, relative


ROOT=Path(__file__).resolve().parents[1]
REPORT=Path('reports')
E=REPORT/'evidence'
LOGS=E/'runs'
ORACLE=E/'oracles'
CLI=Path('target/release/sophy')
DESK=Path('apps/desktop/src-tauri/target/release/sophy-desktop')
CORE=Path('target/release/examples/replay')
KIT=Path('references/kit/Sophy-v0.0.1')
PY='python3'
GUARD=['bash','tools/guard.sh']
GUI_WORKLOADS=(('raw',740),('index',740),('raw',0),('index',0),('single',0),('segments',0))
KEYS=('CARGO_TARGET_DIR','SOPHY_CLI_TARGET','SOPHY_DESKTOP_TARGET','RUSTC_WRAPPER',
      'RUSTC_WORKSPACE_WRAPPER','CARGO_ENCODED_RUSTFLAGS','CARGO_BUILD_TARGET','RUSTC_BOOTSTRAP',
      'VITE_DEV_SERVER_URL','CARGO_PROFILE_RELEASE_LTO','CARGO_PROFILE_RELEASE_DEBUG')


def require(ok,text):
    if not ok:
        raise RuntimeError(text)


def read(path):
    return json.loads(path.read_bytes())


def git(*args):
    return sp.check_output(['git',*args],text=True).strip()


def note(text):
    print(date(),text,flush=True)
    sp.run(['bash','tools/state.sh',text],check=True)


def ui_root():
    return Path(os.environ.get('SOPHY_UI_KIT','Sophy-UI-Kit/Sophy-UI-Kit')).resolve()


def prerequisites():
    require(sys.platform=='linux' and os.geteuid()!=0,'run unprivileged on a Linux graphical test host')
    require(__debug__ and not os.environ.get('PYTHONOPTIMIZE'),'enable Python assertions')
    require(Path.cwd()==ROOT==Path(git('rev-parse','--show-toplevel')),'use the Sophy repository root')
    require((KIT/'KIT.sha256').is_file() and (ui_root()/'CHECKSUMS.sha256').is_file(),'missing local handoff')
    require(sha(ui_root()/'CHECKSUMS.sha256')==sha(Path('specs/ui-kit.sha256')),'wrong UI kit')
    require(sha(Path('KIT.sha256'))==sha(KIT/'KIT.sha256'),'wrong original manifest')
    for p in ('cargo','rustc','rustup','npm','node','xvfb-run','Rscript','bwrap','systemd-run'):
        require(shutil.which(p) is not None,'missing '+p)


def fresh(a):
    prerequisites()
    require(not git('status','--porcelain','--untracked-files=no'),'commit candidate sources first')
    revision=git('rev-parse','HEAD')
    tag=('preflight-' if a.preflight else 'rc-')+revision[:10]+'-'+time.strftime('%m%d-%H%M%S',time.gmtime())
    tree=Path('worktrees')/tag
    require(not tree.exists() and not tree.parent.is_symlink(),'choose a new candidate directory')
    require(shutil.disk_usage('.').free>(35 if a.preflight else 260)*(1<<30),'not enough free space for audit')
    note('Creating '+str(tree)+' from '+revision)
    sp.run(['git','worktree','add','--detach',tree,revision],check=True)
    for source in ('references','.local'):
        if Path(source).is_dir():
            sp.run(['cp','-a','--reflink=auto',source,tree],check=True)
    for name in ('KIT.sha256','TASKS.md','START.txt','AGENTS.md'):
        if not (tree/name).exists():
            shutil.copyfile(KIT/name,tree/name)
    for p in (KIT/'tasks').glob('*.md'):
        require(not (tree/'tasks'/p.name).exists(),'old task already present')
        shutil.copyfile(p,tree/'tasks'/p.name)
    # A candidate never imports old measurements. The immutable input hash
    # manifest is checked again after regeneration.
    (tree/'reports').mkdir(exist_ok=True)
    if (REPORT/'workload-v1.json').is_file():
        shutil.copyfile(REPORT/'workload-v1.json',tree/REPORT/'workload-v1.json')
    env=dict(os.environ,SOPHY_UI_KIT=str(ui_root()))
    argv=[sys.executable,'tools/acceptance.py','--candidate']
    if a.windows:argv.append('--windows')
    if a.apple:argv.append('--apple-checks')
    if a.preflight:argv.append('--preflight')
    proc=sp.Popen(argv,cwd=tree,env=env)
    note('Candidate '+str(tree)+' PID '+str(proc.pid)+'. Monitor reports/STATE.md in this worktree.')
    code=proc.wait()
    note(str(tree)+' candidate exited '+str(code)+' | '+str(tree/'dist'))
    return code


def env_base():
    env={k:v for k,v in os.environ.items() if k not in KEYS}
    home=Path.home()
    env.update(RUSTFLAGS=f'--remap-path-prefix={home}/.cargo/registry/src=vendor --remap-path-prefix={home}=. --remap-path-prefix={ROOT}=.',
               CARGO_BUILD_JOBS='3',CARGO_NET_OFFLINE='true',CARGO_INCREMENTAL='0',
               CARGO_TERM_COLOR='never',npm_config_offline='true',npm_config_audit='false',
               OMP_NUM_THREADS='1',OPENBLAS_NUM_THREADS='1',PYTHONDONTWRITEBYTECODE='1',
               SOPHY_UI_KIT=str(ui_root()),CC='/usr/bin/cc',CXX='/usr/bin/c++',
               CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER='/usr/bin/cc')
    installed=list((home/'.cache/ms-playwright').glob('**/chrome-headless-shell'))
    if 'CHROMIUM' not in env and installed:
        env['CHROMIUM']=str(max((p for p in installed if p.is_file()),key=lambda p:p.stat().st_mtime))
    return env


def stage_list(a):
    """All paths in the evidence are relative to the root of this candidate."""
    suite=[]
    def run(name,cap,*args,**kw):
        suite.append((name,cap,list(map(str,args)),kw))
    def test(name,cap,script,*args,**kw):
        run(name,cap,PY,'tools/'+script+'.py',*args,**kw)
    def system_test(name,cap,script,*args,**kw):
        run(name,cap,'/usr/bin/python3','-E','-s','-B','tools/'+script+'.py',*args,**kw)
    def gui(name,script,*args,cap=2550,**kw):
        run(name,cap,'bash','tools/desktop-test.sh','tools/desktop_'+script+'.py',*args,'--out',E/name,**kw)
    ssh=dict(PYTHONPATH=str(ROOT/'.local/ssh/usr/lib/python3/dist-packages'))
    pyte=dict(PYTHONPATH=str(ROOT/'.local/python'))
    run('kit',400,PY,KIT/'tools/check_kit.py')
    system_test('observer-system',540,'measure_check')
    test('observer-default',540,'measure_check')
    run('platform',6100,'bash','tools/offline.sh','--desktop','--out',E/'platform.json')
    test('licenses-linux',1650,'dependency_licenses','--out',E/'licenses-linux')
    # Use the host's isolated Draft 2020-12 verifier, independent of the
    # active environment and the Python adapters for other test programs.
    run('schemas',1350,'/usr/bin/python3','-I','-B','tools/check_schemas.py',
        '--exe',CLI,'--out',E/'schemas')
    test('host',1800,'host_checks','--exe',CLI,'--out',E/'host')
    test('pty-smoke',600,'pty_smoke',CLI,env=pyte)
    test('pty-live',850,'pty_live',CLI)
    run('pty-workflow',1150,'/usr/bin/python3','-u','tools/tui_workflow.py',
        '--exe',CLI,'--out',E/'pty-workflow',env=pyte)
    run('terminal-gallery',1250,'bash','tools/desktop-test.sh','tools/tui_screens.py',
        '--exe',CLI,'--out',E/'terminal-gallery',env=pyte)
    test('oracles',5750,'oracles','--exe',CLI,'--core',CORE,'--out',ORACLE)
    test('entries',1900,'entry_evidence','--root',ORACLE,'--reports',REPORT,'--negative-controls')
    test('figures',1960,'figure_audit','--exe',CLI,'--out',E/'figures','--oracles',ORACLE)
    run('ui-kit',1600,'node','tools/ui_kit.cjs',E/'ui-kit.json')
    test('browser',2500,'browser_audit','browser','--out',E/'browser')
    test('trace-browser',2500,'browser_audit','trace','--out',E/'trace-browser')
    test('publication',1700,'browser_audit','publication','--out',E/'publication')
    gui('desktop-ice','ice','--desktop',DESK,'--cli',CLI)
    gui('desktop-recovery','recovery','--desktop',DESK)
    gui('desktop-live','live','--desktop',DESK)
    gui('desktop-real','real','--desktop',DESK,'--cli',CLI,'--core',CORE)
    gui('desktop-scroll','scroll','--desktop',DESK,'--cli',CLI,cap=1536)
    gui('desktop-cases','trace_cases','--desktop',DESK,'--cli',CLI,'--core',CORE)
    gui('desktop-controls','controls','--desktop',DESK,'--cli',CLI,env=pyte)
    gui('desktop-interaction','interaction','--desktop',DESK,'--cli',CLI,env=pyte)
    gui('desktop-matrix','matrix','--desktop',DESK,'--pty',ORACLE/'pty')
    run('ssh',2200,'/usr/bin/python3','tools/ssh_check.py','--worker',CLI,'--out',E/'ssh.json',env=ssh)
    gui('desktop-ssh','ssh','--exe',DESK,'--worker',CLI,env=ssh)
    if a.windows:
        run('windows-build',5150,'bash','tools/cross-windows.sh','scratch/ship-windows')
        run('windows-terminal',850,'bash','tools/windows-terminal.sh','scratch/ship-windows/sophy.exe',
            E/'windows-terminal')
        run('windows-precision',1100,'bash','tools/windows-precision.sh')
        test('licenses-windows',1550,'dependency_licenses','--target','x86_64-pc-windows-gnu','--out',E/'licenses-windows')
        test('windows',2000,'windows_ssh','--bin','scratch/ship-windows','--out',E/'windows','--worker',CLI,env=ssh)
        run('windows-real',1250,'/usr/bin/python3','-u','tools/windows_real.py',
            '--bin','scratch/ship-windows','--out',E/'windows-real',env=pyte)
        test('windows-motion',1450,'windows_motion','--bin','scratch/ship-windows',
             '--raw',REPORT/'private/windows-frames','--out',E/'windows-motion')
    if a.apple:
        for cpu in ('x86_64','aarch64'):
            run('apple-'+cpu,2600,'cargo','check','--workspace','--locked','--offline','--target',cpu+'-apple-darwin')
    test('programs',1250,'package_release','programs',*(['--windows'] if a.windows else []))
    test('unpacked',2100,'unpacked_check','--archive','dist/sophy-linux-x86_64.tar.gz','--out',E/'unpacked',env=pyte)
    gui('desktop-unpacked','unpacked','--archive','dist/sophy-linux-x86_64.tar.gz',cap=1980)
    test('generate',1950,'prepare_bench')
    test('layout',650,'bench_nexus')
    gui('desktop-scale','scale','--desktop',DESK,'--cli',CLI,cap=3800,env={'RAYON_NUM_THREADS':'1'})
    test('gallery',450,'interface_gallery',*(['--windows'] if a.windows else []))
    run('fixed-generator',1200,'rustc','--edition','2024','-O','tools/fixed_workload.rs','-o','scratch/fixed_workload')
    run('floor-generator',1050,'rustc','--edition','2024','-O','tools/io_floor.rs','-o','scratch/io_floor')
    # These are loaded-window timings, separate from the nine CLI/core benchmarks.
    # Pair each supported input with the upstream window on the same machine.
    for index,(axis,burn) in enumerate(GUI_WORKLOADS):
        for app in (('after','tracer') if index%2==0 else ('tracer','after')):
            if app=='tracer' and axis=='segments':
                continue
            name=f'ui-{app}-{axis}-{burn}'
            run(name,2400,'bash','tools/desktop-test.sh','tools/ui_performance.py','--app',app,
                '--desktop',DESK,'--cli',CLI,'--axis',axis,'--burn',burn,'--out',E/'ui-timing'/(name+'.json'))
    test('precheck',2000,'evidence','--precheck')
    run('bench',11264,'xvfb-run','-a',PY,'-u','tools/benchmark.py','--exe',CLI,'--out',E/'bench')
    test('threads',5400,'thread_scale','--out',E/'threads','--bench',E/'bench')
    test('profiles',5850,'profiles','--out',E/'profiles','--bench',E/'bench')
    test('fixed',4450,'fixed_cases','--out',E/'fixed')
    test('fixed-many',2450,'large_fixed','--out',E/'fixed-many')
    test('tree-ess',4300,'ess_scale','--out',E/'tree-ess')
    system_test('scales',6656,'scale_cases','--out',E/'scales','--memory-mib','2048')
    system_test('capacity',500,'partition_capacity','--scales',E/'scales','--out',E/'capacity.json')
    system_test('interrupt',3650,'stream_soak','--out',E/'soak','--stop-after','1',expected=75)
    system_test('soak',3650,'stream_soak','--out',E/'soak','--resume')
    for name in ('log','tree'):
        run('fuzz-'+name,3500,'bash','tools/fuzz.sh',name)
    system_test('endurance',1536,'endurance','--exe',CLI,'--seconds','7201')
    test('evidence',2000,'evidence')
    test('check-release',650,'check_release')
    test('final-archive',1900,'package_release','evidence')
    test('verify-bundle',1100,'verify_delivery','dist')
    return suite

def sanitized(src,dst):
    """The local console transcript remains untouched outside the evidence archive."""
    with src.open('rb') as raw,dst.open('xb') as cleaned:
        for line in raw:
            for value,replacement in ((ROOT,b'.'),(Path.home(),b'<home>')):
                line=line.replace(str(value).encode(),replacement)
            cleaned.write(line)


def check_candidate(head):
    require(snapshot()==head,'candidate changed during validation')
    p=E/'platform.json'
    if p.exists():
        artifacts=read(p)
        require(artifacts['status']=='PASS','build did not pass')
        for path in [CLI,DESK]:
            require(sha(path)==artifacts['artifacts'][path.name]['sha256'],'candidate binary changed')


def run_stage(step,head,environment):
    name,cap,cmd,options=step
    check_candidate(head)
    expected=options.get('expected',0)
    log=LOGS/(name+'.log')
    path=LOGS/(name+'.json')
    command=GUARD+[str(cap)]+cmd
    values=options.get('env',{})
    env=dict(environment,**values)
    record=dict(stage=name,commit=head,command=command,expected=expected,
                env={k:relative(v) for k,v in values.items()},log=str(log))
    if path.exists():
        stored=read(path)
        require(all(stored[k]==v for k,v in record.items()) and stored['status']=='PASS'
                and stored['sha256']==sha(log),'cannot resume a failed, modified or mismatched stage '+name)
        return
    raw=REPORT/'private'/(name+'.log')
    require(not raw.exists() and not log.exists(),'interrupted stage, preserve its evidence before retrying '+name)
    started=time.monotonic()
    record.update(started=date(),status='RUNNING')
    with raw.open('xb') as stream:
        proc=sp.Popen(command,env=env,stdout=stream,stderr=sp.STDOUT)
        record.update(pid=proc.pid)
        save(REPORT/'session.json',record)
        note(name+' PID '+str(proc.pid)+' | '+str(raw))
        code=proc.wait()
    sanitized(raw,log)
    text=log.read_text(errors='replace').splitlines()
    events={line.split()[0]:int(line.split()[1]) for line in text
            if line.startswith(('oom ','oom_kill ','oom_group_kill ')) and len(line.split())==2
            and line.split()[1].isdecimal()}
    peaks=[int(line.split()[-1]) for line in text if line.startswith('Memory peak bytes ') and line.split()[-1].isdigit()]
    success=code==expected and 'oom_kill' in events and not any(events.values()) and bool(peaks)
    if name=='interrupt':
        checkpoint=E/'soak/checkpoint.json'
        success=success and checkpoint.is_file() and read(checkpoint)['total']==200
    record.update(status='PASS' if success else 'FAIL',exit=code,finished=date(),seconds=time.monotonic()-started,
                  sha256=sha(log),original_sha256=sha(raw),memory_events=events,peak_bytes=max(peaks,default=None))
    save(path,record)
    save(REPORT/'session.json',record)
    note(name+' exit '+str(code)+' '+record['status']+' | '+str(log))
    require(success,'acceptance stage failed, inspect '+str(log))
    if name=='oracles':
        for k in ['upstream.lock.tsv','upstream-runtime.json','package-sources.json']:
            shutil.copyfile(ORACLE/k,REPORT/k)
    if name=='bench':
        shutil.copyfile(E/'bench/benchmarks.tsv',REPORT/'benchmarks.tsv')
    if name=='check-release':
        save(REPORT/'check-release.json',record)


def candidate(a):
    prerequisites()
    head=snapshot()
    Path('scratch').mkdir(exist_ok=True)
    env=env_base()
    settings=dict(windows=a.windows,apple=a.apple,commit=head,preflight=a.preflight)
    with Path('scratch/acceptance.lock').open('a+') as lock:
        fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
        manifest=E/'candidate.json'
        if a.resume:
            require(read(manifest)['settings']==settings,'candidate or platform set changed')
        else:
            for p in [Path('target'),Path('apps/desktop/node_modules'),Path('apps/desktop/src-tauri/target'),
                      Path('dist'),E]:
                require(not p.exists() and not p.is_symlink(),'need a fresh candidate, found '+str(p))
            LOGS.mkdir(parents=True)
            (REPORT/'private').mkdir(mode=0o700)
            info=host()
            info.update(settings=settings,started=date(),head=head,clean=True,
                tree=git('rev-parse','HEAD^{tree}'),kit=sha(Path('KIT.sha256')),ui=sha(Path('specs/ui-kit.sha256')),
                build_flags=relative(env['RUSTFLAGS']),serial=True,jobs=3)
            save(manifest,info)
        for step in stage_list(a):
            if a.preflight and step[0]=='bench':
                check_candidate(head)
                note('Preflight only. No formal timings, stress results or release verdict for this worktree.')
                return 0
            run_stage(step,head,env)
        check_candidate(head)
        sp.run(['sha256sum','-c','SHA256SUMS'],cwd='dist',check=True)
        note('All programmed gates satisfied for '+head+'. Human review uses reports/FINAL.md, raw measurements and images.')
    return 0


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--candidate',action='store_true',help='use the current empty, detached and prepared candidate')
    parser.add_argument('--resume',action='store_true',help='verify and reuse successful stages only within the same candidate')
    parser.add_argument('--windows',action='store_true',help='include cross compilation and actual Windows WebView2 via WSL')
    parser.add_argument('--apple-checks',dest='apple',action='store_true',help='include both Apple headless target checks')
    parser.add_argument('--preflight',action='store_true',help='rehearse through the generators, without issuing release results')
    a=parser.parse_args()
    if a.resume and not a.candidate:parser.error('resume only in the existing candidate with --candidate')
    return candidate(a) if a.candidate else fresh(a)


if __name__=='__main__':sys.exit(main())
