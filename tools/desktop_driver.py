"""Native Linux test driver. Uses the app's own WebKit webview, no replacement backend."""
import base64
import contextlib
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import signal
import socket
import subprocess as sp
import tempfile
import time


class Rejected(Exception):
    """The analysis backend returned a structured request failure."""


class Native:
    def __init__(self, exe, folder, *, args=()):
        self.exe = exe.resolve()
        self.args = list(args)
        self.folder = folder
        self.port = None
        self.process = None
        self.sid = None
        self.startup_s = None

    def http(self, path, value=None, method=None):
        conn = HTTPConnection('127.0.0.1', self.port, timeout=35)
        if method is None:
            method = 'GET' if value is None else 'POST'
        try:
            conn.request(method,path,None if value is None else json.dumps(value).encode(),
                         {'Content-Type':'application/json'})
            r = conn.getresponse()
            reply=json.loads(r.read())['value']
            if r.status!=200:
                raise RuntimeError(f'{r.status} {reply.get("error","")} {reply.get("message","")[:300]}')
            return reply
        finally:
            conn.close()

    def launch(self):
        self.tmp = tempfile.TemporaryDirectory(dir='scratch', prefix='view-')
        d=Path(self.tmp.name).absolute()
        env=dict(os.environ, HOME=str(d), XDG_CACHE_HOME=str(d/'cache'),XDG_DATA_HOME=str(d/'data'),
                 XDG_CONFIG_HOME=str(d/'conf'), XDG_STATE_HOME=str(d/'state'),
                 TAURI_WEBVIEW_AUTOMATION='true', GDK_BACKEND='x11',LANG='C.UTF-8',
                 XDG_RUNTIME_DIR=str(d), NO_AT_BRIDGE='1')
        for k in ['WAYLAND_DISPLAY','GDK_SCALE','GTK_THEME','WEBKIT_INSPECTOR_SERVER']:
            env.pop(k,None)
        with socket.socket() as s:
            s.bind(('127.0.0.1',0))
            self.port=s.getsockname()[1]
        with (self.folder/'driver.log').open('xb') as log:
            self.process=sp.Popen(['WebKitWebDriver','--host=127.0.0.1','--port='+str(self.port)],
                       env=env,stdout=log,stderr=sp.STDOUT,start_new_session=True)
        for _ in range(100):
            if self.process.poll() is not None:
                raise RuntimeError('WebKitWebDriver exited')
            try:
                if self.http('/status')['ready']: break
            except ConnectionError:
                time.sleep(.025)
        self.t0=time.perf_counter()
        info=self.http('/session',{'capabilities':{'alwaysMatch':{
            'webkitgtk:browserOptions':{'binary':str(self.exe),'args':self.args}}}})
        self.sid=info['sessionId']
        # React can mount controls while the native window is still hidden.
        # Include the reveal and transition in startup_s. A stuck splash or
        # hidden window must fail here, before WebDriver issues any clicks.
        self.wait('document.visibilityState === "visible" && !document.getElementById("sophy-launch") && '
                  'document.querySelector("nav") && document.querySelector("button")')
        self.startup_s=time.perf_counter()-self.t0
        return self

    def do(self,path,*args,**kwargs):
        return self.http('/session/'+self.sid+path,*args,**kwargs)

    def js(self,script,*args):
        return self.do('/execute/sync',dict(script=script,args=args))

    def eval(self,expr,*args):
        return self.js('return ('+expr+');',*args)

    def rpc(self, request):
        """Cross the real native bridge via the webview's own invoke API."""
        msg=self.do('/execute/async', dict(script="""
          const [request, done] = arguments;
          window.__TAURI_INTERNALS__.invoke('rpc', { request }).then(
            v=>done({ok:true,result:v}),
            e=>done({ok:false,error:String(e)})
          );""", args=[request]))
        if not msg['ok']: raise Rejected(msg['error'])
        return msg['result']

    def wait(self, expr, timeout=12):
        deadline=time.monotonic()+timeout
        while time.monotonic()<deadline:
            if self.eval('Boolean('+expr+')'):
                return
            time.sleep(.04)
        raise TimeoutError('no match: '+expr[:120])

    def find(self,selector):
        return next(iter(self.do('/element',{'using':'css selector','value':selector}).values()))

    def click(self,selector):
        self.do('/element/'+self.find(selector)+'/click',{})

    def button(self,text):
        b = self.js("return [...document.querySelectorAll('button')].find(b=>b.textContent.trim()===arguments[0]);",text)
        if not b: raise RuntimeError('missing button '+text)
        self.do('/element/'+next(iter(b.values()))+'/click',{})

    def type(self,selector,value):
        element='/element/'+self.find(selector)
        self.do(element+'/clear',{})
        # React may restore a controlled numeric default after WebDriver's
        # clear event. Select that value again before typing so 740 replaces
        # 0 instead of being appended as 0740. Text inputs retain W3C clear.
        if self.eval("document.querySelector(arguments[0])?.type==='number'",selector):
            self.js("const e=document.querySelector(arguments[0]);e.focus();e.select()",selector)
        self.do(element+'/value',{'text':str(value)})

    def shot(self,name):
        raw=base64.b64decode(self.do('/screenshot'))
        assert raw.startswith(b'\x89PNG')
        (self.folder/(name+'.png')).write_bytes(raw)

    def close(self):
        if self.sid:
            with contextlib.suppress(Exception):
                self.do('',method='DELETE')
        if self.process is not None:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(self.process.pid,signal.SIGTERM)
            try:
                self.process.wait(timeout=4)
            except sp.TimeoutExpired:
                os.killpg(self.process.pid,signal.SIGKILL)
                self.process.wait()
        self.tmp.cleanup()

    def __enter__(self):
        try:return self.launch()
        except BaseException:
            self.close()
            raise

    def __exit__(self,*args):
        self.close()


if __name__=='__main__':
    import sys
    out=Path(sys.argv[2])
    out.mkdir(exist_ok=False,parents=True)
    with Native(Path(sys.argv[1]),out) as app:
        print('startup_s',app.startup_s)
        print(app.eval("[innerWidth,innerHeight,document.querySelectorAll('button').length]"))
        app.shot('first')
