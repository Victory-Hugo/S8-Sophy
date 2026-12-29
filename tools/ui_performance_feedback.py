#!/usr/bin/env python3
"""Verify native control feedback in an isolated Xvfb and fresh WebKit profile.

Only fixed, public controls are captured. Parameter values and user data never
enter the images. The animation recorder observes the unmodified application.
"""
from argparse import ArgumentParser
import ctypes as C
import json
from pathlib import Path
import struct
import tempfile
import time
import zlib

from ui_performance import Display, cgroup, hover, io_audit, prepare, sha, sophy
from ui_performance_x11 import bind

HOME = 'button.sp-brand[data-screen=Dashboard]'
NAV = 'button.sp-rail-item[data-screen=Traces]'
TRACE = 'button[data-tracer-tab=trace]'
ESTIMATES = 'button[data-tracer-tab=estimates]'
SETTINGS = 'button[aria-label="View settings"]'
PANEL = 'section.sp-popup[aria-label="View settings"]'
REDUCE = PANEL + ' label:nth-of-type(2) input[type=checkbox]'
RESET = PANEL + ' .sp-row.sp-between > button.sp-btn'
THEME = 'label.sp-pick.theme-picker'
ROW = '#parameterList .sp-param[data-index="1"]'
TIMES = (25, 55, 85, 120, 160, 205, 250, 315, 410, 515, 660)


def send_key(display, name):
    """Send an actual keyboard gesture only on the display verified by Display."""
    x11 = C.CDLL('libX11.so.6')
    xtst = C.CDLL('libXtst.so.6')
    ptr, num, word = C.c_void_p, C.c_int, C.c_ulong
    sym = bind(x11, 'XStringToKeysym', word, C.c_char_p)(name.encode('ascii'))
    code = bind(x11, 'XKeysymToKeycode', C.c_ubyte, ptr, word)(display.d, sym)
    inject = bind(xtst, 'XTestFakeKeyEvent', num, ptr, C.c_uint, num, word)
    assert sym and code
    for down in (1, 0):
        assert inject(display.d, code, down, 0)
        display._flush(display.d)


def grab(display, rect):
    """Read the full-colour root framebuffer without webview screenshot APIs."""
    x, y, w, h = rect
    assert 0 <= x < x+w <= display.width and 0 <= y < y+h <= display.height
    assert w < 350 and h < 215
    source = display._capture(display.d, display.root, x, y, w, h, -1, 2)
    assert source
    try:
        frame = source.contents
        assert frame.bits_per_pixel == 32 and frame.stride == w*4 and frame.order == 0
        bgrx = C.string_at(frame.data, frame.stride*h)
        rgb = bytearray(3*w*h)
        for channel in range(3):
            rgb[channel::3] = bgrx[2-channel::4]
        return bytes(rgb)
    finally:
        display._free(source)


def image_data(width, height, pixels):
    """Lossless PNG, RGB8. Do not rescale or annotate the source pixels."""
    assert len(pixels) == width*height*3

    def chunk(tag, payload):
        crc = zlib.crc32(tag + payload)
        return struct.pack('>I', len(payload)) + tag + payload + struct.pack('>I', crc)

    header = struct.pack('>IIBBBBB', width, height, 8, 2, 0, 0, 0)
    stride = 3*width
    rows = b''.join(b'\0' + pixels[i:i+stride] for i in range(0, len(pixels), stride))
    parts = (b'\x89PNG\r\n\x1a\n', chunk(b'IHDR', header),
             chunk(b'IDAT', zlib.compress(rows)), chunk(b'IEND', b''))
    return b''.join(parts)


def arm(app, selector):
    """Read WAAPI keyframes, trusted events, CSS pseudo-element and live opacity."""
    app.js("""
        const target = document.querySelector(arguments[0]);
        const data = {events:[], effects:[], samples:[], pulse:false, wave:false};
        const select = target.querySelector('select');
        if (select) data.supports = {
            base:CSS.supports('appearance:base-select'),
            picker:CSS.supports('selector(select::picker(select))'),
            open:CSS.supports('selector(select:open)'),
            discrete:CSS.supports('transition-behavior:allow-discrete')
        };
        const timer = performance.now();
        const when = () => Math.round((performance.now() - timer)*10)/10;
        const seen = new WeakSet();
        function inspect() {
            const enabled = target.dataset.sophyPulse === 'on';
            data.pulse ||= enabled;
            const appearance = getComputedStyle(target);
            const pseudo = getComputedStyle(target,'::before');
            const hasWave = pseudo.animationName.includes('sophy-press-wave');
            data.wave ||= hasWave;
            data.samples.push({
                ms:when(), pulse:enabled, active:target.matches(':active'),
                opacity:Number(appearance.opacity), scale:appearance.scale,
                indicator:target.hasAttribute('data-tracer-tab') ?
                    Number(getComputedStyle(target, '::after').opacity) : null,
                wave:hasWave ? Number(pseudo.opacity) : null,
                open:select && data.supports.open ? select.matches(':open') : null,
                popup:select && data.supports.picker ?
                    Number(getComputedStyle(select,'::picker(select)').opacity) : null
            });
            for (const animation of target.getAnimations({subtree:true})) {
                if (animation.animationName==='sophy-press-wave') data.wave = true;
                if (seen.has(animation) || animation.effect?.target!==target ||
                    'transitionProperty' in animation || 'animationName' in animation) continue;
                const keyframes = animation.effect.getKeyframes();
                if (!keyframes.some(k=>k.opacity!==undefined)) continue;
                seen.add(animation);
                const effect = {
                    start:when(), duration:animation.effect.getTiming().duration,
                    keyframes:keyframes.map(f=>[f.computedOffset, f.opacity, f.scale]),
                    state:animation.playState
                };
                data.effects.push(effect);
                for (const event of ['finish','cancel']) {
                    animation.addEventListener(event,()=>{
                        effect.ended=when(); effect.outcome=event;
                    }, {once:true});
                }
            }
        }
        const observer = new MutationObserver(inspect);
        observer.observe(target, {attributes:true,attributeFilter:['data-sophy-pulse']});
        const types=['pointerdown','pointerup','keydown','keyup','click','change',
                     'animationstart','animationend','animationcancel','transitionrun','transitionend'];
        function record(e) {
            if (!(e.target instanceof Element) || !target.contains(e.target)) return;
            const item={kind:e.type, trusted:e.isTrusted, ms:when()};
            if (e.type.startsWith('animation')) {
                if (e.animationName!=='sophy-press-wave') return;
                data.wave=true;
                item.pseudo=e.pseudoElement;
            }
            if (e.type.startsWith('transition')) {
                if(e.pseudoElement!=='::after' || !target.hasAttribute('data-tracer-tab')) return;
                item.pseudo=e.pseudoElement;
                item.property=e.propertyName;
            }
            data.events.push(item);
        }
        for(const type of types) document.addEventListener(type,record,true);
        let pending;
        function next(){
            inspect();
            pending=requestAnimationFrame(next);
        }
        next();
        window.sophyControlRecord = () => {
            cancelAnimationFrame(pending);
            observer.disconnect();
            for(const type of types) document.removeEventListener(type,record,true);
            inspect();
            data.clean = !target.hasAttribute('data-sophy-pulse');
            data.connected = target.isConnected;
            delete window.sophyControlRecord;
            return data;
        };
    """, selector)


def persist(folder, name, rect, frames):
    saved = []
    for label, ms, pixels in frames:
        path = folder / f'{name}-{label}.png'
        with path.open('xb') as file:
            file.write(image_data(*rect[2:], pixels))
        saved.append(dict(file=path.name, sha256=sha(path), label=label, elapsed_ms=ms))
    return saved


def exercise(ui, display, output, name, selector, gesture='tap'):
    app = ui.app
    (rect,) = ui.boxes(selector)
    hover(display, rect)
    time.sleep(.36)
    if gesture in ('key', 'choose'):
        focus = selector + (' select' if gesture == 'choose' else '')
        app.js("document.querySelector(arguments[0]).focus({preventScroll:true})", focus)
        assert app.eval("document.activeElement===document.querySelector(arguments[0])", focus)
    # Never save an image of a row containing data or parameter names.
    capture = selector != ROW
    frames, popup = [], []
    if selector == THEME:
        # The right-aligned picker changes width as its label changes.
        x, y, w, h = rect
        rect = (x - 22, y, w + 26, h)
        if gesture == 'picker':
            # This is only recorded on the home screen, never above data.
            assert app.eval("document.querySelector('.sp-app').dataset.screenActive==='Dashboard'")
            region = (x - 40, max(y - 12, 0), w + 82, 175)
            popup.append(('before', None, grab(display, region)))
    if capture:
        frames.append(('before', None, grab(display, rect)))
    arm(app, selector)
    if gesture == 'hold':
        display.button(True)
        try:
            time.sleep(.16)
            frames.append(('held', None, grab(display, rect)))
        finally:
            start = time.monotonic_ns()
            display.button(False)
    elif gesture == 'picker':
        # The native GTK popup receives navigation until the selection is committed.
        opening = display.click()
        try:
            for ms in (25, 55, 85, 120, 160, 230):
                remaining = ms/1000 - (time.monotonic_ns()-opening)/1e9
                if remaining > 0:
                    time.sleep(remaining)
                pixels = grab(display, region)
                popup.append((str(ms), round((time.monotonic_ns()-opening)/1e6, 3), pixels))
            frames.append(('opened', None, grab(display, rect)))
            send_key(display, 'Home')
            time.sleep(.055)
        finally:
            start = time.monotonic_ns()
            send_key(display, 'Return')
    elif gesture in ('key', 'choose'):
        start = time.monotonic_ns()
        send_key(display, 'space' if gesture == 'key' else 'End')
    else:
        assert gesture == 'tap'
        start = display.click()
    for ms in TIMES:
        remain = ms/1000 - (time.monotonic_ns()-start)/1e9
        if remain > 0:
            time.sleep(remain)
        if capture:
            pixels = grab(display, rect)
            elapsed = round((time.monotonic_ns()-start)/1e6, 3)
            frames.append((str(ms), elapsed, pixels))
    record = app.eval('window.sophyControlRecord()')
    if popup:
        popup.append(('after', None, grab(display, region)))
        record['menu'] = dict(rect=region, frames=persist(output, 'menu', region, popup))
    record.update(name=name, gesture=gesture, rect=list(rect), frames=persist(output, name, rect, frames))
    print(name, 'pulse', record['pulse'], 'wave', record['wave'],
          'effects', [item.get('outcome') for item in record['effects']], flush=True)
    return record


def toggle(ui, display, selector):
    (rect,) = ui.boxes(selector)
    hover(display, rect)
    display.click()
    time.sleep(.5)


def actions(ui, display, output, data):
    app = ui.app
    data['system_reduce'] = app.eval("matchMedia('(prefers-reduced-motion: reduce)').matches")
    assert not data['system_reduce'], 'isolated host requests reduced motion'
    assert app.eval("document.querySelector('.sp-app').dataset.motion==='on'")

    def check(name, selector, gesture='tap'):
        result = exercise(ui, display, output, name, selector, gesture)
        data['controls'].append(result)

    check('home', HOME)
    ui.check(1, 'dashboard')
    check('navigation', NAV)
    app.wait("document.querySelector('#trace')?.dataset.tab==='estimates'")
    check('trace', TRACE)
    app.wait("document.querySelector('#trace')?.dataset.tab==='trace'")
    check('estimates', ESTIMATES, 'hold')
    app.wait("document.querySelector('#trace')?.dataset.tab==='estimates'")
    check('parameter', ROW)
    ui.check(1, 'estimates')
    check('settings', SETTINGS, 'hold')
    app.wait("document.querySelector(" + json.dumps(PANEL) + ")!==null")
    check('layout', RESET)
    check('keyboard', RESET, 'key')
    toggle(ui, display, REDUCE)
    app.wait("document.querySelector('.sp-app').dataset.motion==='off'")
    toggle(ui, display, SETTINGS)
    check('reduced', TRACE)
    app.wait("document.querySelector('#trace')?.dataset.tab==='trace'")
    ui.check(1, 'trace')
    toggle(ui, display, SETTINGS)
    toggle(ui, display, REDUCE)
    app.wait("document.querySelector('.sp-app').dataset.motion==='on'")
    toggle(ui, display, SETTINGS)
    check('theme', THEME, 'choose')
    app.wait("document.querySelector('.sp-app').dataset.theme==='dark'", 3)
    check('dark', ESTIMATES)
    app.wait("document.querySelector('#trace')?.dataset.tab==='estimates'")
    ui.check(1, 'estimates')
    toggle(ui, display, HOME)
    ui.check(1, 'dashboard')
    check('picker', THEME, 'picker')
    send_key(display, 'Escape')
    app.wait("document.querySelector('.sp-app').dataset.theme==='system'", 3)
    toggle(ui, display, NAV)
    app.wait("document.querySelector('#trace')?.dataset.ready==='true'")
    ui.check(1, 'estimates')


def run(args):
    assert args.out.resolve().is_relative_to(Path.cwd()) and not args.out.exists()
    args.out.mkdir(parents=True)
    args.burn, args.app = 740, 'after'
    data = dict(start=io_audit.now(), driver=sha(Path(__file__)), controls=[], complete=False)
    try:
        with tempfile.TemporaryDirectory(prefix='controls-', dir='scratch') as tmp, Display() as display:
            root = Path(tmp)
            files, names, data['input'] = prepare(root, 'raw', args.burn)
            with sophy(root, files, names, args) as ui:
                data['client'] = ui.report()
                actions(ui, display, args.out, data)
                data['complete'] = True
    finally:
        data.update(finished=io_audit.now(), peak=int((cgroup() / 'memory.peak').read_text()))
        with (args.out / 'summary.json').open('x') as file:
            print(json.dumps(data, indent=2, allow_nan=False), file=file)
    from ui_performance_feedback_report import gallery, review
    gallery(args.out)
    review(args.out, None)


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    parser = ArgumentParser(description=__doc__)
    for key in ('desktop', 'cli', 'out'):
        parser.add_argument('--'+key, type=Path, required=True)
    run(parser.parse_args())
