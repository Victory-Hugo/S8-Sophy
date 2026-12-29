"""Use Poppler to compare every rendered page and text bounding box from three real exports."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile


def fingerprint(path):
    def checked(*args):
        run=subprocess.run(args,capture_output=True,timeout=30,check=True)
        if run.stderr:
            raise ValueError('PDF reader issued a diagnostic',run.stderr[:160])
        return run.stdout
    def identify(data):
        return hashlib.sha256(data).hexdigest()
    boxes=checked('pdftotext','-bbox',path,'-')
    assert boxes.count(b'<word ')>0
    with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
        prefix=Path(tmp)/'render'
        checked('pdftoppm','-r','144',path,prefix)
        pages=[p.read_bytes() for p in sorted(Path(tmp).glob('render-*.ppm'))]
        assert len(pages)==boxes.count(b'<page ') and len(pages)>0
        assert all(page.startswith(b'P6') and len(set(page[40:]))>3 for page in pages)
        return dict(pages=len(pages),word_count=boxes.count(b'<word '),
                    text_and_bboxes_sha256=identify(boxes),
                    pixels_sha256=[identify(page) for page in pages],dpi=144)


def verify(paths):
    series=[fingerprint(p) for p in paths]
    assert len(series)==3 and series.count(series[0])==3, 'rendered PDF differences'
    return series[0]


if __name__=='__main__':
    for root in sys.argv[1:]:
        for p in sorted(Path(root).glob('*/cli/*.pdf')):
            print(p.parent.parent.name,json.dumps(verify(
                [p.parent.parent/key/p.name for key in ('cli','core','tui')])))
