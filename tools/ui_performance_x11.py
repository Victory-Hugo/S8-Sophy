"""End-to-end frame probes for an isolated Linux Xvfb session.

Select with the XTEST extension. Read the *root* framebuffer to include the
web process, toolkit and compositing path. Do not write or log pixel data.
"""
import ctypes as C
from functools import lru_cache
import os
from pathlib import Path
import re
import struct
import time


def cgroup():
    group = Path('/proc/self/cgroup').read_text().split('::', 1)[1].strip().lstrip('/')
    return Path('/sys/fs/cgroup') / group


def verify_isolation():
    """Never inject input into a workstation display."""
    display = os.getenv('DISPLAY', '')
    assert re.fullmatch(r':\d+', display)
    for pid in (cgroup() / 'cgroup.procs').read_text().split():
        try:
            args = Path(f'/proc/{pid}/cmdline').read_bytes().split(b'\0')
            if Path(os.fsdecode(args[0])).name == 'Xvfb' and args[1] == os.fsencode(display):
                return
        except (FileNotFoundError, IndexError):
            continue
    raise RuntimeError('Run via tools/guard.sh and tools/desktop-test.sh in an isolated Xvfb session')


class Image(C.Structure):
    _fields_ = [(k, C.c_int) for k in ('width', 'height', 'offset', 'format')] + [
        ('data', C.c_void_p)] + [(k, C.c_int) for k in (
            'order', 'unit', 'bit_order', 'pad', 'depth', 'stride', 'bits_per_pixel')]


def bind(lib, name, result, *args):
    function = getattr(lib, name)
    function.restype = result
    function.argtypes = list(args)
    return function


@lru_cache(maxsize=64)
def mask(size):
    # Omit X11's padding byte and low bits susceptible to antialiasing.
    return int.from_bytes(b'\xf0\xf0\xf0\x00' * size, 'little')


def reference(rect, target, alternatives):
    # A match must be substantially closer to the intended warmed frame
    # than any competing selection. Never accept an ambiguous probe.
    separation = min((target ^ other).bit_count() for other in alternatives)
    if separation < 12:
        raise ValueError(f'insufficient distinction for {rect[2]} × {rect[3]} probe ({separation} bits)')
    return (rect, target, separation // 8)


class Display:
    def __init__(self):
        verify_isolation()
        lib = C.CDLL('libX11.so.6')
        xtst = C.CDLL('libXtst.so.6')
        ptr, num, word = C.c_void_p, C.c_int, C.c_ulong
        self.d = bind(lib, 'XOpenDisplay', ptr, C.c_char_p)(None)
        assert self.d
        self.root = bind(lib, 'XDefaultRootWindow', word, ptr)(self.d)
        self._motion = bind(xtst, 'XTestFakeMotionEvent', num, ptr, num, num, num, word)
        self._button = bind(xtst, 'XTestFakeButtonEvent', num, ptr, C.c_uint, num, word)
        self._capture = bind(lib, 'XGetImage', C.POINTER(Image),
                             ptr, word, num, num, C.c_uint, C.c_uint, word, num)
        self._free = bind(lib, 'XDestroyImage', num, C.POINTER(Image))
        self._flush = bind(lib, 'XFlush', num, ptr)
        self._close = bind(lib, 'XCloseDisplay', num, ptr)
        self.width = bind(lib, 'XDisplayWidth', num, ptr, num)(self.d, 0)
        self.height = bind(lib, 'XDisplayHeight', num, ptr, num)(self.d, 0)
        assert (self.width, self.height) == (1600, 1000)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self._close(self.d)

    def move(self, x, y):
        assert 0 <= x < self.width and 0 <= y < self.height
        assert self._motion(self.d, 0, int(x), int(y), 0)
        self._flush(self.d)

    def button(self, down):
        assert self._button(self.d, 1, int(down), 0)
        self._flush(self.d)

    def click(self):
        start = time.monotonic_ns()
        self.button(True)
        self.button(False)
        return start

    def pixels(self, rect):
        x, y, w, h = rect
        assert 0 <= x < x + w <= self.width and 0 <= y < y + h <= self.height
        image = self._capture(self.d, self.root, x, y, w, h, -1, 2)
        assert image
        try:
            data = image.contents
            assert data.bits_per_pixel == 32 and data.stride == w * 4
            raw = C.string_at(data.data, data.stride * h)
            return int.from_bytes(raw, 'little') & mask(w * h)
        finally:
            self._free(image)

    def until(self, start, targets, timeout=5):
        """Return ms when *all* target regions in each named group match.

        We use each selection's own prewarmed pixels as the oracle. Do not
        count a change to an intermediate background, spinner, or hover.
        """
        pending, times = dict(targets), {}
        gaps, last = [], start
        while pending:
            for name, expected in tuple(pending.items()):
                if all((self.pixels(rect) ^ sample).bit_count() <= tolerance
                       for rect, sample, tolerance in expected):
                    times[name] = round((time.monotonic_ns() - start) * 1e-6, 3)
                    del pending[name]
            now = time.monotonic_ns()
            gaps.append((now - last) * 1e-6)
            last = now
            if (now - start) * 1e-9 > timeout:
                raise TimeoutError('frame did not match warmed ' + ', '.join(pending))
            if pending:
                time.sleep(.001)
        return times, gaps


class FileWatch:
    """Monitor the individual isolated snapshots. No source paths in the log."""
    def __init__(self, files):
        lib = C.CDLL(None, use_errno=True)
        self.fd = lib.inotify_init1(os.O_NONBLOCK | os.O_CLOEXEC)
        assert self.fd >= 0
        # Record closes too, so identical adjacent opens cannot coalesce.
        for f in files:
            assert lib.inotify_add_watch(self.fd, os.fsencode(f), 0x20 | 0x10) >= 0

    def __enter__(self):
        return self

    def __exit__(self, *_):
        os.close(self.fd)

    def opens(self):
        count = 0
        while True:
            try:
                events = os.read(self.fd, 65536)
            except BlockingIOError:
                return count
            for _, mask, _, length in struct.iter_unpack('iIII', events):
                assert length == 0 and not mask & (0x4000 | 0x8000)
                count += bool(mask & 0x20)
