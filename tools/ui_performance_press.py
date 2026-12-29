#!/usr/bin/env python3
"""Time highlight while a physical button is held, and results after its release.

This extra diagnostic is separate from the no-delay, down-to-frame benchmark.
"""
from argparse import ArgumentParser
import json
import os
from pathlib import Path
import tempfile
import time

from ui_performance import (Display, FileWatch, ROWS, background_sample, busy_percent,
                            cgroup, cpu_ticks, describe, hover, io_audit, prepare,
                            sha, sophy, warm)


def run(args):
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    assert args.out.resolve().is_relative_to(Path.cwd()) and not args.out.exists()
    assert not os.getenv('WEBKIT_DISABLE_COMPOSITING_MODE')
    Path('scratch').mkdir(exist_ok=True)
    args.burn, args.app = 740, 'after'
    background = background_sample()
    host_start = cpu_ticks()
    result = dict(start=io_audit.now(), initial_load=os.getloadavg(), cpu_before_pct=background,
                  driver_sha256=sha(Path(__file__)), benchmark_sha256=sha(Path('tools/ui_performance.py')),
                  minimum_hold_ms=160, groups={})
    with tempfile.TemporaryDirectory(dir='scratch', prefix='pressed-') as temp, Display() as display:
        root = Path(temp)
        paths, names, result['input'] = prepare(root, 'raw', args.burn)
        with sophy(root, paths, names, args) as ui, FileWatch(paths) as watch:
            result['client'] = ui.report()
            for page in ('estimates', 'trace'):
                if page == 'trace':
                    hover(display, ui.switch(page))
                    display.click()
                    time.sleep(1)
                expected = warm(display, ui, page, .9)
                samples, gaps = [], []
                for i, row in enumerate(ROWS * 5):
                    previous = ROWS[(i - 1) % len(ROWS)]
                    hover(display, ui.rows()[row])
                    for group in expected[row].values():
                        assert any((display.pixels(rect) ^ target).bit_count() > margin
                                   for rect, target, margin in group)
                    watch.opens()
                    start = time.monotonic_ns()
                    display.button(True)
                    try:
                        timing, intervals = display.until(start, {'highlight_ms': expected[row]['highlight_ms']})
                        gaps.extend(intervals)
                        while time.monotonic_ns() - start < 160_000_000:
                            time.sleep(.002)
                        # The selection must reach the new row immediately, but
                        # the displayed committed result must remain unchanged.
                        assert ui.app.js("""
                            return document.querySelector('.sp-param[aria-selected=true]')?.dataset.column
                                    ===arguments[0] &&
                                document.querySelector('#traceHeading')?.dataset.column===arguments[1]
                        """, names[row], names[previous])
                        timing['before_release_opens'] = watch.opens()
                    finally:
                        release = time.monotonic_ns()
                        display.button(False)
                    drawn, intervals = display.until(release, {'result_ms': expected[row]['result_ms']})
                    gaps.extend(intervals)
                    timing.update(drawn, row=row, actual_hold_ms=round((release-start)*1e-6, 3),
                                  post_release_opens=watch.opens())
                    ui.check(row, page)
                    samples.append(timing)
                summary = {key: describe([s[key] for s in samples])
                           for key in ('highlight_ms', 'result_ms', 'actual_hold_ms')}
                result['groups'][page] = dict(events=samples, poll_ms=describe(gaps), **summary)
                print(page, summary)
    result.update(finished=io_audit.now(), final_load=os.getloadavg(),
                  cpu_during_pct=busy_percent(host_start, cpu_ticks()),
                  cpu_after_pct=background_sample(), memory_peak_bytes=int((cgroup() / 'memory.peak').read_text()))
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open('x') as out:
        json.dump(result, out, allow_nan=False, indent=2)
        out.write('\n')


if __name__ == '__main__':
    parser = ArgumentParser(description=__doc__)
    for field in ('desktop', 'cli', 'out'):
        parser.add_argument('--' + field, required=True, type=Path)
    run(parser.parse_args())
