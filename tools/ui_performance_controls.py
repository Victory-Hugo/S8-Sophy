"""Reference windows only. Pixel timing and no scientific model."""
import ctypes as C
import sys
import time
from ui_performance_x11 import Display, bind, verify_isolation

X, Y, WIDTH, ROWS, HEIGHT = 140, 260, 260, 7, 24
BASE, ACTIVE = 0xf4faf9, 0x147274

def stamp(event):
    print(event,time.monotonic_ns(),flush=True)

def xwindow():
    class Button(C.Structure):
        _fields_=[('kind',C.c_int),('serial',C.c_ulong),('sent',C.c_int),
                  ('display',C.c_void_p),('window',C.c_ulong),('root',C.c_ulong),('sub',C.c_ulong),
                  ('t',C.c_ulong),('x',C.c_int),('y',C.c_int),('storage',C.c_ulong*24)]

    with Display() as d:
        x=C.CDLL('libX11.so.6')
        ptr,word,num=C.c_void_p,C.c_ulong,C.c_int
        win=bind(x,'XCreateSimpleWindow',word,ptr,word,num,num,num,num,num,word,word)(
            d.d,d.root,0,0,1440,900,0,0,BASE)
        select=bind(x,'XSelectInput',num,ptr,word,word)
        mapwin=bind(x,'XMapRaised',num,ptr,word)
        gc=bind(x,'XCreateGC',ptr,ptr,word,word,ptr)(d.d,win,0,None)
        fg=bind(x,'XSetForeground',num,ptr,ptr,word)
        fill=bind(x,'XFillRectangle',num,ptr,word,ptr,num,num,num,num)
        next_event=bind(x,'XNextEvent',num,ptr,ptr)
        select(d.d,win,(1<<2)|(1<<3)|(1<<6))
        mapwin(d.d,win)
        def show(a,b):
            for j in range(ROWS):
                fg(d.d,gc,ACTIVE if min(a,b)<=j<=max(a,b) else BASE)
                fill(d.d,win,gc,X,Y+j*HEIGHT,WIDTH,HEIGHT)
            d._flush(d.d)
        show(0,0)
        event=Button()
        print('ready 0',flush=True)
        origin=None
        while True:
            next_event(d.d,C.byref(event))
            row=(event.y-Y)//HEIGHT
            if event.kind==4:
                stamp('down')
                origin=row
                show(origin,row)
            if event.kind==5:
                origin=None
            if event.kind==6 and origin is not None:
                show(origin,row)

def gtk_window(mode):
    import gi
    gi.require_version('Gtk','3.0')
    gi.require_version('Gdk','3.0')
    from gi.repository import Gdk,Gtk,GLib
    win=Gtk.Window()
    win.set_decorated(False)
    win.set_default_size(1440,900)
    win.move(0,0)
    if mode=='gtk':
        stylesheet=Gtk.CssProvider()
        stylesheet.load_from_data(b'.plain {background: #f4faf9;} .plain.active {background: #147274;}')
        Gtk.StyleContext.add_provider_for_screen(Gdk.Screen.get_default(),stylesheet,700)
        host=Gtk.Fixed()
        area=Gtk.EventBox()
        area.set_above_child(True)
        area.set_visible_window(True)
        box=Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        area.add(box)
        host.put(area,X,Y)
        win.add(host)
        items=[]
        for j in range(ROWS):
            item=Gtk.EventBox()
            item.set_size_request(WIDTH,HEIGHT)
            item.get_style_context().add_class('plain')
            box.add(item)
            items.append(item)
        def show(a,b):
            for i,item in enumerate(items):
                css=item.get_style_context()
                if min(a,b)<=i<=max(a,b):
                    css.add_class('active')
                else:
                    css.remove_class('active')
        origin=None
        def mouse(_,event):
            nonlocal origin
            row=int(event.y)//HEIGHT
            if event.type==Gdk.EventType.BUTTON_PRESS:
                stamp('down')
                origin=row
                show(row,row)
            elif event.type==Gdk.EventType.BUTTON_RELEASE:
                origin=None
            elif origin is not None:
                show(origin,row)
            return True
        for event in ('button-press','button-release','motion-notify'):
            area.connect(event+'-event',mouse)
        area.add_events(Gdk.EventMask.BUTTON_PRESS_MASK|Gdk.EventMask.BUTTON_RELEASE_MASK|Gdk.EventMask.POINTER_MOTION_MASK)
        show(0,0)
    else:
        ptr,num=C.c_void_p,C.c_int
        web=C.CDLL('libwebkit2gtk-4.1.so.0')
        gtk=C.CDLL('libgtk-3.so.0')
        parent=bind(C.pythonapi,'PyCapsule_GetPointer',ptr,C.py_object,C.c_char_p)(win.__gpointer__,None)
        view=bind(web,'webkit_web_view_new',ptr)()
        settings=bind(web,'webkit_web_view_get_settings',ptr,ptr)(view)
        if mode=='2d':
            bind(web,'webkit_settings_set_hardware_acceleration_policy',None,ptr,num)(settings,2)
        policy=bind(web,'webkit_settings_get_hardware_acceleration_policy',num,ptr)(settings)
        print('policy',policy,flush=True)
        bind(gtk,'gtk_container_add',None,ptr,ptr)(parent,view)
        page="""<!doctype html><style>
            body{margin:0;background:#f4faf9}
            #rows{position:absolute;left:140px;top:260px;width:260px;}
            i{display:block;height:24px}
            i.on{background:#147274}
            </style><div id="rows"><i class=on></i><i></i><i></i><i></i><i></i><i></i><i></i></div>
            <script>
            const pane=document.getElementById('rows');
            let origin=null;
            function show(n){
              Array.from(pane.children).forEach((item,i)=>item.classList.toggle('on',
                  i>=Math.min(origin,n) && i<=Math.max(origin,n)));
            }
            pane.onpointerdown=e=>{
               e.preventDefault();
               origin=Math.floor((e.clientY-260)/24);
               pane.setPointerCapture(e.pointerId);
               show(origin);
            };
            pane.onpointermove=e=>{if(origin!==null) show(Math.floor((e.clientY-260)/24));};
            pane.onpointerup=e=>{origin=null;};
            </script>"""
        bind(web,'webkit_web_view_load_html',None,ptr,C.c_char_p,C.c_char_p)(view,page.encode(),None)
    win.show_all()
    screen=win.get_display().get_primary_monitor()
    if not screen:
        screen=win.get_display().get_monitor(0)
    print('ready',screen.get_refresh_rate(),flush=True)
    def frame(_):
        stamp('paint')
    win.get_frame_clock().connect('after-paint',frame)
    GLib.io_add_watch(sys.stdin,GLib.IO_IN|GLib.IO_HUP,lambda *_:Gtk.main_quit())
    Gtk.main()

if __name__=='__main__':
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    verify_isolation()
    mode=sys.argv[1]
    if mode=='x11':xwindow()
    else:gtk_window(mode)
