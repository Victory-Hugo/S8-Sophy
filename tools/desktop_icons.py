#!/usr/bin/env python3
"""Check that the packaged GUI executables contain the Sophy UI Kit branch."""
import argparse
import hashlib
import json
from pathlib import Path
import struct
import xml.etree.ElementTree as ET

from PIL import Image


def path_data(path):
    return ET.parse(path).find('{http://www.w3.org/2000/svg}path').attrib['d']


def sha(path):
    with path.open('rb') as file:
        digest = hashlib.sha256()
        for block in iter(lambda: file.read(1 << 20), b''):
            digest.update(block)
        return digest.hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--windows', type=Path, default=Path('bin/sophy-desktop.exe'))
    parser.add_argument('--linux', type=Path, default=Path('bin/sophy-desktop'))
    args = parser.parse_args()
    if not __debug__:
        parser.error('run without Python -O')
    desktop = Path('apps/desktop')
    icons = desktop / 'src-tauri/icons'
    branch = path_data(desktop / 'src/ui/assets/sophy.svg')
    assert path_data(icons / 'icon.svg') == branch
    assert branch in (desktop / 'src/ice/Shell.tsx').read_text()
    conf = json.loads((desktop / 'src-tauri/tauri.conf.json').read_bytes())
    for ext in ('png', 'icns', 'ico'):
        assert 'icons/icon.' + ext in conf['bundle']['icon']

    ico = (icons / 'icon.ico').read_bytes()
    win = args.windows.read_bytes()
    reserved, kind, count = struct.unpack_from('<HHH', ico)
    assert (reserved, kind) == (0, 1) and win.startswith(b'MZ')
    sizes = []
    for index in range(count):
        width, height, _, _, _, depth, length, offset = struct.unpack_from('<BBBBHHII', ico, 6 + 16 * index)
        assert width == height and depth == 32 and offset + length <= len(ico)
        entry = ico[offset:offset + length]
        assert entry.startswith(b'\x89PNG\r\n\x1a\n') and entry in win
        sizes.append(width or 256)
    assert {16, 24, 32, 48, 64, 256} <= set(sizes)
    del win
    with Image.open(icons / 'icon.png') as png:
        assert png.size == (512, 512) and png.mode == 'RGBA'
        assert png.getpixel((0, 0))[3] == 0
        assert png.getpixel((256, 16)) == (4, 20, 26, 255)
        assert (135, 226, 221, 255) in {value for _, value in png.getcolors(65536)}
        assert png.tobytes() in args.linux.read_bytes()
    with Image.open(icons / 'icon.icns') as mac:
        assert mac.size == (1024, 1024) and mac.getpixel((0, 0))[3] == 0
        mac_sizes = sorted({w * scale for w, _, scale in mac.info['sizes']})
    print(json.dumps(dict(status='PASS', windows_sha256=sha(args.windows), linux_sha256=sha(args.linux),
                          windows_embedded=sizes, linux_embedded=512, icns_resource_only=mac_sizes,
                          assets={f.name: sha(f) for f in sorted(icons.glob('icon.*'))}), indent=2))


if __name__ == '__main__':
    main()
