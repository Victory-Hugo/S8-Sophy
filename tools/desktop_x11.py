"""Actual GTK file picker and Xdnd input for the isolated desktop acceptance display."""
import pathlib
import subprocess as sp
import sys
import time


def xdo(*args):
    return sp.check_output(['xdotool', *map(str,args)], text=True, timeout=10).strip()


def find(title):
    deadline=time.monotonic()+5
    while time.monotonic()<deadline:
        try:
            window=xdo('search','--onlyvisible','--name','^'+title+'$').splitlines()
            if window:
                return window[-1]
        except sp.CalledProcessError:
            pass
        time.sleep(.05)
    raise TimeoutError('missing GTK window '+title)


def pick(app, file):
    app.click('[aria-label="Browse files"]')
    window=find('Add posterior files')
    xdo('windowfocus','--sync',window)
    time.sleep(.24)
    xdo('key','ctrl+l')
    time.sleep(.15)
    xdo('type','--delay','2',str(file.resolve()))
    time.sleep(.4)
    xdo('key','Return')
    time.sleep(.3)


def drop(*files):
    """Send text/uri-list with a separate drag-source process. No JS injection."""
    with sp.Popen([sys.executable,__file__,*files]) as sender:
        try:
            w=find('Sophy QA drag source')
            xdo('windowraise',w,'mousemove','--window',w,38,42)
            time.sleep(.14)
            xdo('mousedown',1)
            try:
                for x,y in ((58,44),(85,48),(130,72),(240,140),(390,216),(613,316),(655,350)):
                    xdo('mousemove',x,y)
                    time.sleep(.1)
                time.sleep(.2)
            finally:
                xdo('mouseup',1)
            assert sender.wait(timeout=4)==0, 'no drag data sent'
        finally:
            if sender.poll() is None:
                sender.terminate()


def source(paths):
    import gi
    gi.require_version('Gtk','3.0')
    gi.require_version("Gdk","3.0")
    from gi.repository import Gdk, Gtk, GLib
    provided = []
    def data(_widget, _context, selection, _info, _ts):
        selection.set_uris([pathlib.Path(s).resolve().as_uri() for s in paths])
        provided.append(True)
    win=Gtk.Window(title="Sophy QA drag source")
    win.set_default_size(100,86)
    win.move(0,0)
    win.drag_source_set(Gdk.ModifierType.BUTTON1_MASK, [
        Gtk.TargetEntry.new('text/uri-list',0,0)], Gdk.DragAction.COPY)
    win.connect('drag-data-get',data)
    win.connect('drag-end',lambda *_: GLib.timeout_add(180,Gtk.main_quit))
    GLib.timeout_add_seconds(10,Gtk.main_quit)
    win.show_all()
    Gtk.main()
    return 0 if provided else 1


if __name__ == '__main__':
    sys.exit(source(sys.argv[1:]))
