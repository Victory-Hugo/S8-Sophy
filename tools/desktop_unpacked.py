#!/usr/bin/env python3
"""Open a freshly extracted Linux desktop using only the platform GUI runtime.

The WebDriver client is outside Bubblewrap. The webview and Sophy see the
read-only archive, runtime libraries, display sockets and a disposable home.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile

from desktop_driver import Native
from desktop_ice import add, check_values, wait_ready
from desktop_controls import select
from unpacked_check import BWRAP,extract,save,sha

BASE=Path('/app')
LIBS=['/usr/lib/x86_64-linux-gnu','/lib64','/usr/bin/bwrap','/usr/bin/xdg-dbus-proxy',
      '/etc/ld.so.cache','/etc/fonts','/etc/localtime','/etc/hosts','/etc/nsswitch.conf',
      '/etc/passwd','/etc/group','/usr/share/glib-2.0','/usr/share/fonts','/usr/share/themes',
      '/usr/share/locale','/usr/share/icons','/usr/share/X11','/usr/share/mime','/usr/share/zoneinfo',
      '/usr/share/glvnd','/usr/share/gtk-3.0','/usr/share/drirc.d','/usr/share/icu','/usr/share/libdrm',
      '/usr/lib/locale','/var/cache/fontconfig','/tmp/.X11-unix']


def command(pkg,home):
    args=['--die-with-parent','--unshare-pid','--unshare-uts','--proc','/proc','--dev','/dev',
          '--tmpfs','/tmp','--symlink','usr/lib','/lib','--ro-bind',str(pkg),str(BASE),
          '--bind',str(home),'/work','--chdir',str(BASE)]
    for name in LIBS:
        if Path(name).exists():args+=['--ro-bind',name,name]
    if os.environ.get('XAUTHORITY'):
        args+=['--ro-bind',os.environ['XAUTHORITY'],'/tmp/auth','--setenv','XAUTHORITY','/tmp/auth']
    bus=os.environ.get('DBUS_SESSION_BUS_ADDRESS','')
    if bus.startswith('unix:path='):
        path=bus.split('=',1)[1].split(',')[0]
        if path.startswith('/tmp/') and Path(path).is_socket():
            args+=['--ro-bind',path,path]
    for k in ['LD_LIBRARY_PATH','GI_TYPELIB_PATH','GSETTINGS_SCHEMA_DIR','PYTHONPATH','PYTHONHOME',
              'JAVA_HOME','R_HOME','GIO_EXTRA_MODULES','GDK_PIXBUF_MODULE_FILE']:
        args+=['--unsetenv',k]
    for k,v in dict(HOME='/work',XDG_RUNTIME_DIR='/work',XDG_CONFIG_HOME='/work/config',
                    XDG_CACHE_HOME='/work/cache',XDG_DATA_HOME='/work/data',XDG_STATE_HOME='/work/state',
                    PATH='/app/bin:/usr/bin',LANG='C.UTF-8').items():
        args+=['--setenv',k,v]
    return args


def exercise(archive,folder,info):
    with tempfile.TemporaryDirectory(dir='scratch',prefix='packaged-view-') as tmp:
        root=Path(tmp).resolve()
        pkg,files,private=extract(archive,root)
        assert not private
        home=root/'home'
        home.mkdir(mode=0o700)
        info.update(cli_sha256=sha(pkg/'bin/sophy'),desktop_sha256=sha(pkg/'bin/sophy-desktop'),
                    status='FAIL',runtime=[s for s in LIBS if Path(s).exists()])
        args=command(pkg,home)
        info['phase']='launch'
        with Native(Path(BWRAP),folder,args=[*args,'/app/bin/sophy-desktop']) as app:
            app.wait('document.body.textContent.includes("Ready")')
            info['startup_s']=app.startup_s
            app.do('/window/rect',dict(width=1440,height=900))
            info['phase']='import'
            inputs=[BASE/'tests/fixtures/inputs'/f'stats{n}.log' for n in (10,20)]
            add(app,inputs)
            wait_ready(app,2)
            if app.eval('document.querySelector("#detail").getAttribute("aria-expanded")')=='false':
                app.click('#detail')
            select(app,'#burn','20')
            app.wait("[...document.querySelectorAll('#rows [data-field=retained]')].map(el=>el.dataset.value).join(',')==='8,16'")
            wait_ready(app,2)
            info['phase']='export'
            app.button('Export')
            app.wait('document.querySelector("input[aria-label=\'Primary output\']")')
            app.type('input[aria-label="Primary output"]','/work/trace.json')
            app.button('Write files')
            app.wait('document.querySelector("[role=dialog]")?.textContent.includes("Export complete")')
            app.button('Done')
            dest=home/'trace.json'
            result=json.loads(dest.read_bytes())
            width=result[0]['workspace']['width']
            assert [d['retained'] for d in result]==[8,16]
            wait_ready(app,2)
            fields=check_values(app,result)
            info.update(fields=fields,output_sha256=sha(dest),retained=[r['retained'] for r in result])
        info['phase']='cli'
        expected=sp.check_output([BWRAP,*args,'/app/bin/sophy','trace','--workspace','--panel','trace',
              '--column','x','--burnin-percent','20','--preview-width',str(width),*inputs],timeout=20)
        assert expected==dest.read_bytes()
        assert all(sha(pkg/k)==d['sha256'] for k,d in files.items())
        assert sha(archive)==info['archive_sha256']
        info.update(status='PASS',phase='complete',unchanged=True,identical_bytes=True)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--out',type=Path,required=True)
    p.add_argument('--archive',type=Path,required=True)
    o=p.parse_args()
    assert __debug__ and Path.cwd() in o.archive.resolve().parents and Path.cwd() in o.out.resolve().parents
    o.out.mkdir(parents=True,exist_ok=False)
    report=dict(status='FAIL',phase='extract',archive_sha256=sha(o.archive),driver_sha256=sha(Path(__file__)),
                scope='extracted Linux desktop and CLI in mount namespaces sharing WebDriver loopback and Xvfb')
    try:
        exercise(o.archive,o.out,report)
        print(report['status'],report['fields'],'fields and identical JSON from both extracted binaries')
    finally:save(o.out/'summary.json',report)


if __name__=='__main__':main()
