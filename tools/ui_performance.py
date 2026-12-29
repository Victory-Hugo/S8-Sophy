#!/usr/bin/env python3
"""Loaded-interaction measurements on Sophy and Tracer 1.7.2.

Run only under tools/guard.sh and tools/desktop-test.sh. The only persisted
output contains dimensions, hashes, control indices, counts and timings.
See docs/ui-performance.md for the experimental design.
"""
import argparse
from collections import Counter
from contextlib import contextmanager
import hashlib
import json
import math
import os
from pathlib import Path
import select
import statistics
import subprocess as sp
import tempfile
import time

from desktop_real import Native, exact, inspector, io_audit, launch, select as choose, sha
from ui_performance_x11 import Display, FileWatch, cgroup, reference


# One-based displayed rows 2..5, all visible, in original header order.
ROWS = (1, 2, 3, 4)
CHAIN_FIELDS = ('retained', 'mean', 'median', 'sd', 'mcse', 'hpd95', 'ess')
JAR = Path('references/releases/lib/tracer.jar')
JDK = Path('references/jdk-21.0.13.1+2/bin')


def hash_json(data):
    return hashlib.sha256(json.dumps(data, sort_keys=True).encode()).hexdigest()


def describe(values):
    ordered = sorted(values)
    assert ordered
    return dict(n=len(ordered), median=round(statistics.median(ordered), 3),
                p95=round(ordered[math.ceil(len(ordered) * .95) - 1], 3),
                maximum=round(ordered[-1], 3))


def prepare(root, axis, burn):
    files, original, headers, payload_hashes = [], [], [], []
    source = io_audit.reference_pairs(io_audit.SOURCE, group='Y', logs_only=True)
    assert len(source) == 7
    for i, (path, _, ref) in enumerate(source):
        snapshot = root / f'chain-{i+1}.log'
        captured = io_audit.snapshot(path, snapshot)
        io_audit.check_reference(ref, captured)
        original.append(captured['sha256'])
        rows, states, digest = [], [], hashlib.sha256()
        with snapshot.open('rb') as stream:
            for line in stream:
                assert line.endswith(b'\n')
                first, tab, body = line.partition(b'\t')
                if first.isdigit():
                    assert tab and len(body.rstrip().split(tab)) == 77
                    rows.append(str(len(states)*1000).encode() + tab + body)
                    states.append(int(first))
                else:
                    rows.append(line)
                    if tab and not line.startswith(b'#'):
                        headers.append(body.decode().rstrip().split('\t'))
                digest.update(tab + body if first.isdigit() else line)
        assert len(states) == 2001 and len({b - a for a, b in zip(states, states[1:])}) == 2
        if axis == 'index':
            # Diagnostic copy only. Tracer refuses the native unequal state steps.
            snapshot = root / f'indexed-{i+1}.log'
            with snapshot.open('xb') as stream:
                stream.writelines(rows)
            check = hashlib.sha256()
            with snapshot.open('rb') as stream:
                for line in stream:
                    first, tab, body = line.partition(b'\t')
                    check.update(tab + body if first.isdigit() else line)
            assert check.digest() == digest.digest()
        files.append(snapshot)
        payload_hashes.append(digest.hexdigest())
    assert len(headers) == 7 and all(h == headers[0] and len(h) == 77 for h in headers)
    info = dict(axis=axis, files=7, parameters=77, rows_per_file=2001, removed_per_file=burn,
                retained=7 * (2001 - burn), source_sha256=original,
                measured_sha256=list(map(sha, files)), excluding_states_sha256=payload_hashes)
    return files, headers[0], info


def memory(pids):
    """PSS avoids counting the same shared WebKit mappings repeatedly."""
    total, parts = Counter(), Counter()
    for pid in pids:
        name = Path(f'/proc/{pid}/comm').read_text().strip()
        role = {'sophy-desktop': 'desktop', 'WebKitWebProces': 'webview', 'WebKitNetworkPr': 'network',
                'java': 'jvm'}.get(name, 'other')
        with Path(f'/proc/{pid}/smaps_rollup').open() as stream:
            for line in stream:
                if line.startswith(('Rss:', 'Pss:')):
                    key, n, _ = line.split()
                    total[key[:-1].lower() + '_kib'] += int(n)
                    if key == 'Pss:':
                        parts[role] += int(n)
    assert total['pss_kib'] > 0
    return dict(total, processes=len(pids), pss_by_role_kib=dict(parts))


def cpu_ticks():
    with Path('/proc/stat').open() as stream:
        counters = list(map(int, stream.readline().split()[1:9]))
    return sum(counters), counters[3] + counters[4]


def busy_percent(start, stop):
    elapsed = stop[0] - start[0]
    assert elapsed > 0
    return round(100 * (1 - (stop[1] - start[1]) / elapsed), 2)


def background_sample():
    # Half-second sample before launch/after exit, outside all scored phases.
    ticks = cpu_ticks()
    time.sleep(.5)
    return busy_percent(ticks, cpu_ticks())


def point(rect):
    x, y, w, h = rect
    return (x + min(w // 2, 60), y + h // 2)


def row_probe(rect):
    x, y, _, h = rect
    return (x + 9, y + 3, 56, h - 6)


class Tracer:
    def __init__(self, process, retained, columns, chains):
        self.chains = chains
        self.process = process
        self.rects = {}
        self.rejections = []
        self.selected = None
        while self.selected is None:
            key, *fields = self.receive()
            if key == 'reject':
                self.rejections.append(fields[1])
            elif key == 'rejected':
                assert int(fields[0]) == len(self.rejections) == self.chains
                return
            elif key == 'workload':
                assert list(map(int, fields)) == [columns, retained]
            elif key == 'selected':
                self.selected = list(map(int, fields))
            else:
                self.rects[key] = tuple(map(int, fields))
        assert self.selected == [0, self.chains, 0, 1]

    def receive(self):
        stream = self.process.stdout
        while select.select([stream], [], [], 135)[0]:
            line = stream.readline()
            if not line:
                raise RuntimeError('Tracer exited prematurely')
            if line.startswith(b'UI_PROBE '):
                fields = line.decode().split()[1:]
                if fields[0] == 'failed':
                    raise RuntimeError('Tracer ' + fields[1])
                return fields
        raise TimeoutError('Tracer readiness')

    def state(self):
        self.process.stdin.write(b'state\n')
        key, *fields = self.receive()
        assert key == 'selected'
        return list(map(int, fields))

    def check(self, row, page):
        assert self.state() == [3 if page == 'trace' else 0, self.chains, row, 1]

    def memory(self):
        return memory([self.process.pid])

    def rows(self):
        return [self.rects['row' + str(i)] for i in range(8)]

    def switch(self, page):
        return self.rects['tab3' if page == 'trace' else 'tab0']

    def areas(self, page):
        x, y, w, h = self.rects['panel']
        if page == 'trace':
            return [(x + 5, y + 30, 158, h - 80), (x + w // 2, y + 30, 36, h - 80)]
        if self.chains == 1:
            # The single-file Estimates pane uses a two-column table and a histogram.
            return [(x + w // 2 - 20, y + 25, min(440, w // 2), 128),
                    (x + 60, y + h - 102, w - 120, 22), (x + w // 2, y + 345, 24, h - 398)]
        # Include the entire value range of the interval plot. All of some
        # integer distributions can sit outside the bottom half of the chart.
        return [(x + 205, y + 25, 290, 150), (x + 8, y + 225, 245, h - 260)]

    def report(self):
        return dict(tracer_sha256=sha(JAR), jdk_sha256=sha(JDK / 'java'),
                    version='1.7.2', rejections=self.rejections)


@contextmanager
def tracer(root, files, burn, counts, columns):
    assert len(set(counts)) == 1
    sp.run([JDK / 'javac', '-J-Xmx256m', '-cp', JAR, '-d', root,
            'tools/trace_Tracer.java', 'tools/ui_performance_tracer.java'],
           capture_output=True, check=True, timeout=60)
    with (root / 'diagnostics').open('xb') as stderr:
        with sp.Popen([JDK / 'java', '-Xmx900m', f'-Duser.home={root.resolve()}',
                       '-cp', f'{JAR}:{root}', 'tracer.application.PerformanceTracer',
                       str(burn), str(counts[0]), str(columns), *files],
                      stderr=stderr, stdin=sp.PIPE, stdout=sp.PIPE, bufsize=0) as process:
            try:
                yield Tracer(process, sum(counts), columns, len(files))
            finally:
                process.stdin.close()
                try:
                    process.wait(timeout=3)
                except sp.TimeoutExpired:
                    process.terminate()
                    process.wait(timeout=5)


def cli_results(cli, files, names, burn, counts):
    references = {}
    for slot in ROWS:
        call = sp.run([cli, 'trace', '--workspace', '--threads', '1', '--compat', 'sophy',
                       '--burnin-samples', str(burn), '--panel', 'trace',
                       '--preview-width', '512', '--column', names[slot], *files],
                      capture_output=True, timeout=60)
        assert not call.returncode, 'CLI reference failed'
        rows = json.loads(call.stdout)
        assert [r['retained'] for r in rows] == counts
        summary = rows[0]['workspace']['summary']
        references[slot] = dict(summary=[summary[k] for k in ('mean', 'hpd95', 'ess')],
                                chains=[[r[k] for k in CHAIN_FIELDS] for r in rows])
    return references


def sample_burn_in(app, count):
    """Replace the initial zero in one keyboard gesture before any timings.

    WebDriver's clear command blurs the numeric input and can restore its
    controlled value before the text command. Use the same selection and
    replacement gesture as a keyboard user, without changing application state
    through a second API. Retained counts are checked independently below.
    """
    inspector(app, True)
    choose(app, 'select[aria-label="Compatibility"]', 'sophy')
    choose(app, '[data-testid=inspector] select[aria-label="Burn-in unit"]', 'samples')
    field = '[data-testid=burn-in]'
    app.wait("document.querySelector('[data-testid=burn-in]')?.value==='0'")
    if count:
        app.click(field)
        ctrl = '\ue009'
        events = [('keyDown', ctrl), ('keyDown', 'a'), ('keyUp', 'a'), ('keyUp', ctrl)]
        for digit in str(count):
            events.extend([('keyDown', digit), ('keyUp', digit)])
        keys = [{'type': action, 'value': key} for action, key in events]
        app.do('/actions', {'actions': [{'type': 'key', 'id': 'burn-in', 'actions': keys}]})
    app.wait("document.querySelector('[data-testid=burn-in]').value===" + json.dumps(str(count)))
    inspector(app, False)


class Sophy:
    def __init__(self, app, files, names, args, counts):
        self.app = app
        self.after = args.app == 'after'
        self.names = names
        self.expected = cli_results(args.cli, files, names, args.burn, counts)
        self.meta = dict(desktop_sha256=sha(args.desktop), cli_sha256=sha(args.cli),
                         summaries_sha256=hash_json(self.expected))
        self.chains = len(files)
        launch(app)
        assert app.eval('devicePixelRatio===1')
        app.button('Enter paths')
        app.wait('document.querySelector("textarea")')
        app.type('textarea[aria-label="File paths"]', '\ue007'.join(str(f.resolve()) for f in files))
        app.button('Import')
        app.wait(f"""document.querySelectorAll('.review-file').length==={self.chains} &&
            [...document.querySelectorAll('button')].some(b=>b.textContent==='Import files' && !b.disabled)""", 30)
        app.button('Import files')
        app.wait("!document.querySelector('[role=dialog]') && document.querySelector('#mean')", 60)
        if app.eval("document.querySelector('#detail').getAttribute('aria-expanded')") != 'true':
            app.click('#detail')
        app.wait("document.querySelector('#analysis').dataset.detail==='open'")
        sample_burn_in(app, args.burn)
        app.wait(f"""document.querySelectorAll('#rows tr').length==={self.chains} &&
            JSON.stringify([...document.querySelectorAll('#rows tr [data-field=retained]')]
             .map(e=>Number(e.dataset.value)))===JSON.stringify({json.dumps(counts)}) &&
            document.querySelectorAll('#parameterList .sp-param[data-column]').length>={max(ROWS)+1} &&
            document.querySelector('#density svg') &&
            !document.querySelector('button[aria-label=Export]').disabled""", 60)
        time.sleep(1.5)
        self.meta['dom'] = app.eval("""({
            svg:document.querySelectorAll("svg").length, svg_descendants:document.querySelectorAll("svg *").length,
            nodes:document.querySelectorAll("*").length, canvas:document.querySelectorAll("canvas").length})""")
        assert app.eval("""[...document.querySelectorAll('#parameterList .sp-param[data-column]')]
                    .slice(0,5).map(e=>e.dataset.column)""") == names[:5], 'column order differs'

    def memory(self):
        sid = self.app.process.pid
        pids = []
        for pid in (cgroup() / 'cgroup.procs').read_text().split():
            try:
                if int(pid) != sid and os.getsid(int(pid)) == sid:
                    pids.append(pid)
            except ProcessLookupError:
                continue
        return memory(pids)

    def check(self, row, page):
        if page == 'dashboard':
            assert self.app.eval("""document.querySelector('[data-screen=Dashboard][aria-current=page]') ||
                        document.querySelector('nav [aria-label=Dashboard][aria-current=page]') ? true : false""")
            return
        selected, column, values, chains = self.app.eval("""[
            [...document.querySelectorAll('#parameterList .sp-param[data-column]')].filter(
               e=>e.ariaSelected==='true'||e.ariaPressed==='true').map(e=>e.dataset.column),
            document.querySelector('#traceHeading')?.dataset.column,
            ['mean','hpd','essValue'].map(id=>document.getElementById(id)?.dataset.value),
            [...document.querySelectorAll('#rows tr')].map(row=>arguments[0].map(key=>
               row.querySelector('[data-field='+key+']')?.dataset.value))]""", CHAIN_FIELDS)
        assert selected == [self.names[row]] and column == self.names[row], 'wrong parameter'
        assert len(chains) == self.chains, f'different chain count: {len(chains)}'
        for value, expected in zip(values, self.expected[row]['summary'], strict=True):
            exact(value, expected)
        for fields, reference_fields in zip(chains, self.expected[row]['chains'], strict=True):
            for value, expected in zip(fields, reference_fields, strict=True):
                exact(value, expected)

    def boxes(self, selector):
        return self.app.js("""return [...document.querySelectorAll(arguments[0])].map(e=>{
            const r=e.getBoundingClientRect();
            return [r.x+screenX, r.y+screenY, r.width, r.height].map(Math.round);
        }).filter(r=>r[2]>0 && r[3]>0)""", selector)

    def rows(self):
        return self.boxes('#parameterList .sp-param[data-column]')[:12]

    def switch(self, page):
        if page in ('dashboard', 'tool'):
            name = 'Dashboard' if page == 'dashboard' else 'Traces'
            selector = f'[data-screen={name}]' if self.after else f'nav [aria-label={name}]'
        else:
            selector = f'[role=tab][data-tracer-tab={page}]'
        return self.boxes(selector)[0]

    def areas(self, page):
        x, y, w, h = self.boxes('#mean')[0]
        mean = (x + w - 76, y + 1, 76, h - 2)
        if page == 'trace':
            x, y, w, h = self.boxes('#traces .ice-trace-row svg')[0]
            return [mean, (x + 70, y + 4, min(w - 78, 190), h - 8)]
        x, y, w, h = self.boxes('#density svg')[0]
        return [mean, (x + w // 2 - 36, y + 8, 72, h - 16)]

    def report(self):
        return self.meta


@contextmanager
def sophy(root, files, names, args, counts=None):
    with Native(args.desktop, root) as app:
        yield Sophy(app, files, names, args, counts or [2001 - args.burn] * len(files))


def hover(display, rect):
    display.move(*point(rect))
    time.sleep(.08)


def warm(display, ui, page, wait):
    targets = {}
    # Approach the first timed row from the same predecessor as later cycles.
    for row in (ROWS[-1], *ROWS):
        hover(display, ui.rows()[row])
        display.click()
        time.sleep(wait)
        ui.check(row, page)
        rects = [row_probe(ui.rows()[i]) for i in ROWS]
        if not targets:
            areas = ui.areas(page)
        charts = [display.pixels(area) for area in areas]
        if isinstance(ui, Tracer) and ui.chains == 1:
            # The EDT selection can precede an expensive histogram repaint.
            # Verify stability during calibration, never during scored clicks.
            stable, limit = 0, time.monotonic() + 5
            while stable < 2:
                if time.monotonic() >= limit:
                    raise TimeoutError('single-file Tracer calibration still changing')
                time.sleep(.1)
                updated = [display.pixels(area) for area in areas]
                stable = stable + 1 if updated == charts else 0
                charts = updated
        targets[row] = (charts, [display.pixels(rect) for rect in rects])
    expected = {}
    for j, row in enumerate(ROWS):
        alternatives = [v for k, v in targets.items() if k != row]
        charts, highlights = targets[row]
        # The release can display identical intervals for two parameters.
        # Require an exact match on any shared region, and at least one
        # separate, unambiguous result region per selection.
        probes = []
        distinct = False
        for i, area in enumerate(areas):
            competitors = [v[0][i] for v in alternatives]
            if charts[i] in competitors:
                probes.append((area, charts[i], 0))
            else:
                probes.append(reference(area, charts[i], competitors))
                distinct = True
        assert distinct, 'no unique visible result'
        expected[row] = dict(
            highlight_ms=[reference(rects[j], highlights[j], [v[1][j] for v in alternatives])],
            result_ms=probes)
    return expected


def measured(display, rect, expected, watch):
    hover(display, rect)
    # Reject a probe already satisfied by hover or by the preceding row.
    for group in expected.values():
        assert any((display.pixels(r) ^ v).bit_count() > margin for r, v, margin in group)
    preceding_opens = watch.opens()
    start = display.click()
    times, gaps = display.until(start, expected, timeout=7)
    times['preceding_opens'] = preceding_opens
    times['opens'] = watch.opens()
    return times, gaps


def aggregate(samples, gaps):
    return dict(events=samples, timing_ms={k: describe([s[k] for s in samples])
                    for k in samples[0] if k.endswith('_ms')},
                poll_interval_ms=describe(gaps),
                click_to_frame_opens=sum(s['opens'] for s in samples),
                between_clicks_opens=sum(s['preceding_opens'] for s in samples))


def selections(display, ui, page, watch, args):
    slow = args.app == 'before' or (isinstance(ui, Tracer) and ui.chains == 1)
    expected = warm(display, ui, page, 2.3 if slow else .7)
    samples, gaps = [], []
    memory = [{'clicks': 0, **ui.memory()}]
    watch.opens()
    for i in range(args.count):
        row = ROWS[i % len(ROWS)]
        result, intervals = measured(display, ui.rows()[row], expected[row], watch)
        gaps.extend(intervals)
        ui.check(row, page)
        result.update(row=row)
        samples.append(result)
        if (i+1) % 10 == 0 or i == args.count - 1:
            memory.append({'clicks': i+1, **ui.memory()})
            print(page, i+1, 'measurements', describe([s['result_ms'] for s in samples]))
    time.sleep(1.6)
    return dict(**aggregate(samples, gaps), memory=memory, after_idle=ui.memory(),
                trailing_opens=watch.opens())


def pages(display, ui, pair, watch, args):
    slow = args.app == 'before' or (isinstance(ui, Tracer) and ui.chains == 1)
    wait = 2.4 if slow else .8
    # Compare a wide vertical and a horizontal strip across the results pane.
    candidates = ui.areas('trace') + [(740, 250, 186, 30), (840, 435, 20, 290), (1130, 300, 18, 400)]
    targets = {}
    for page in pair:
        rect = ui.switch(page)
        hover(display, rect)
        display.click()
        time.sleep(wait)
        ui.check(ROWS[-1], page)
        targets[page] = [display.pixels(r) for r in candidates]
    refs = {}
    for page, other in (pair, tuple(reversed(pair))):
        refs[page] = [reference(rect, a, [b]) for rect, a, b in zip(
            candidates, targets[page], targets[other]) if (a ^ b).bit_count() >= 100]
        assert len(refs[page]) >= 2
    samples, gaps = [], []
    watch.opens()
    for i in range(args.pages):
        page = pair[i % 2]
        result, intervals = measured(display, ui.switch(page), {'page_ms': refs[page]}, watch)
        ui.check(ROWS[-1], page)
        samples.append(dict(**result, target=page))
        gaps.extend(intervals)
    return aggregate(samples, gaps)


def profile(ui, display, watch, app):
    """Post-benchmark IPC timing. Use a separate pass to avoid instrumenting the scored clicks."""
    web = ui.app
    web.js("""
        const original = window.fetch;
        let event, target;
        window.perfEvents=[];
        document.addEventListener('pointerdown',e=>{
            const el=e.target.closest('.sp-param[data-column]');
            if (!el) return;
            target=el.dataset.column;
            event={trusted:e.isTrusted,start:performance.now(),calls:[],mutations:0};
            window.perfEvents.push(event);
        },true);
        const observer=new MutationObserver(records=>{
            if (!event) return;
            event.mutations+=records.length;
            const selected=document.querySelector('#parameterList .sp-param[aria-selected=true],'+
                '#parameterList .sp-param[aria-pressed=true]');
            if (selected?.dataset.column!==target) return;
            if (event.selected_ms==null) event.selected_ms=Math.round(performance.now()-event.start);
            if (selected && event.summary_ms==null && document.querySelector('#mean') &&
                document.querySelector('#traceHeading')?.dataset.column===selected.dataset.column &&
                !document.querySelector('button[aria-label=Export]')?.disabled)
                event.summary_ms=Math.round(performance.now()-event.start);
        });
        observer.observe(document.body,{childList:true,attributes:true,subtree:true,characterData:true});
        window.endPerfObservation=()=>observer.disconnect();
        window.fetch=function(...args){
            const p=original(...args);
            if (!event || !args[1]?.body) return p;
            let req;
            try {req=JSON.parse(args[1].body).request} catch {return p}
            if (!req || !/^[a-z_]+$/.test(req.op)) return p;
            const t=event.start;
            const call={op:req.op,t:Math.round(performance.now()-t)};
            if (req.task?.options?.['preview-width']) call.width=Number(req.task.options['preview-width']);
            event.calls.push(call);
            p.then(res=>{
                call.end=Math.round(performance.now()-t);
                res.clone().arrayBuffer().then(b=>{call.bytes=b.byteLength});
            });
            return p;
        }
    """)
    data = []
    for row in ROWS:
        hover(display, ui.rows()[row])
        watch.opens()
        display.click()
        time.sleep(2.6 if app == 'before' else .7)
        ui.check(row, 'trace')
        item = web.eval("window.perfEvents.at(-1)")
        assert item['trusted']
        item.pop('start')
        data.append(dict(**item, row=row, snapshot_opens=watch.opens()))
    # Verify that the observer actually sees a real RPC, even when all
    # parameter choices were cached and their pass had zero fetch calls.
    web.js('window.endPerfObservation()')
    web.rpc({'op': 'catalog'})
    assert web.eval("window.perfEvents.at(-1).calls.some(c=>c.op==='catalog')")
    return data


def drag(display, ui, watch):
    """Compare visible highlight states against stationary drag calibration.

    Move every 1/60 s without waiting for the renderer; an input delayed or
    dropped by the application must not increase the apparent frame rate.
    """
    rows = ui.rows()[1:8]
    assert len(rows) == 7
    # Include selection text and background; exclude ESS refresh and charts.
    region = (rows[0][0] + 5, rows[0][1] + 2, 22,
              rows[-1][1] + rows[-1][3] - rows[0][1] - 4)
    hover(display, rows[0])
    time.sleep(.3)
    display.button(True)
    try:
        states = []
        for index, row in enumerate(rows):
            display.move(*point(row))
            time.sleep(.23)
            if isinstance(ui, Tracer):
                assert ui.state()[2:] == [1, index+1]
            else:
                assert ui.app.eval("document.querySelectorAll('#parameterList .sp-param[aria-selected=true]').length") == index + 1
            states.append(display.pixels(region))
        references = [reference(region, value, states[:i] + states[i+1:])
                      for i, value in enumerate(states)]
        display.move(*point(rows[0]))
        time.sleep(.3)
        assert (display.pixels(region) ^ states[0]).bit_count() <= references[0][2]
        watch.opens()
        trajectory = (list(range(1, 7)) + list(range(5, -1, -1))) * 10
        start = time.monotonic_ns()
        fired, shown, last = [], [], 0
        while (now := time.monotonic_ns()) - start < 2_000_000_000:
            if len(fired) < len(trajectory) and now - start >= len(fired)*1e9/60:
                display.move(*point(rows[trajectory[len(fired)]]))
                fired.append(round((now - start) * 1e-6, 3))
            sample = display.pixels(region)
            for index, (_, value, margin) in enumerate(references):
                if (sample ^ value).bit_count() <= margin:
                    if index != last:
                        shown.append([index, round((time.monotonic_ns() - start)*1e-6, 3)])
                        last = index
                    break
            time.sleep(.001)
        duration = (time.monotonic_ns() - start) * 1e-9
        # End in a nontrivial range, allowing a final frame before release.
        display.move(*point(rows[2]))
        time.sleep(.3)
        opens = watch.opens()
        if isinstance(ui, Tracer):
            assert ui.state()[2:] == [1, 3]
            commands = None
        else:
            assert ui.app.eval("document.querySelectorAll('#parameterList .sp-param[aria-selected=true]').length") == 3
            commands = ui.app.eval("window.perfEvents.at(-1).calls.map(c=>c.op)")
    finally:
        display.button(False)
    time.sleep(.75)
    if isinstance(ui, Tracer):
        assert ui.state()[2:] == [1, 3]
    else:
        assert ui.app.eval("document.querySelectorAll('#parameterList .sp-param[aria-selected=true]').length") == 3
    return dict(duration_s=round(duration, 3), motion_ms=fired, changes=shown,
                changes_per_second=round(len(shown)/duration, 2), before_release_opens=opens,
                during_drag_commands=commands, after_release_opens=watch.opens())


def run(args):
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    assert args.count % len(ROWS) == 0 and args.pages % 2 == 0
    assert args.count > 0 and args.pages >= 0
    assert not args.out.exists()
    assert args.out.resolve().is_relative_to(Path.cwd()), 'output must remain inside the workspace'
    Path('scratch').mkdir(exist_ok=True)
    background = background_sample()
    host_start = cpu_ticks()
    result = dict(start=io_audit.now(), app=args.app, count=args.count, page_count=args.pages,
                  x11=[1600, 1000], window=[1440, 900], memory_max_bytes=int((cgroup() / 'memory.max').read_text()),
                  platform=dict(kernel=os.uname().release, architecture=os.uname().machine,
                                cpus=len(os.sched_getaffinity(0)), initial_load=os.getloadavg(),
                                cpu_before_pct=background,
                                disable_compositing=os.environ.get('WEBKIT_DISABLE_COMPOSITING_MODE') == '1'),
                  drivers_sha256={name: sha(Path('tools') / name) for name in (
                      'ui_performance.py', 'ui_performance_x11.py', 'ui_performance_tracer.java',
                      'desktop_driver.py', 'desktop_real.py', 'trace_Tracer.java', 'io_audit.py')})
    with tempfile.TemporaryDirectory(dir='scratch', prefix='frames-') as temp, Display() as display:
        root = Path(temp)
        if args.axis in ('single', 'segments'):
            from ui_performance_large import large_input
            assert args.burn == 0, 'large workload retains all rows'
            assert args.axis != 'segments' or args.app != 'tracer', 'unequal blocks are a Sophy stress case only'
            result['drivers_sha256']['ui_performance_large.py'] = sha(Path('tools/ui_performance_large.py'))
            files, names, result['input'] = large_input(root, args.axis == 'segments')
            counts = result['input']['rows_per_file']
        else:
            files, names, result['input'] = prepare(root, args.axis, args.burn)
            counts = [2001 - args.burn] * len(files)
        context = (tracer(root, files, args.burn, counts, len(names)) if args.app == 'tracer'
                   else sophy(root, files, names, args, counts))
        with context as ui, FileWatch(files) as watch:
            result['client'] = ui.report()
            if args.app == 'tracer' and ui.rejections:
                assert args.axis == 'raw'
                result['status'] = 'input_rejected'
            else:
                if args.app != 'before':
                    result['estimates'] = selections(display, ui, 'estimates', watch, args)
                    hover(display, ui.switch('trace'))
                    display.click()
                    time.sleep(.9)
                result['trace'] = selections(display, ui, 'trace', watch, args)
                if args.pages:
                    if args.app != 'before':
                        result['tabs'] = pages(display, ui, ('estimates', 'trace'), watch, args)
                    if args.app != 'tracer':
                        result['tools'] = pages(display, ui, ('dashboard', 'tool'), watch, args)
                if args.app != 'tracer':
                    time.sleep(1)
                    result['profile'] = profile(ui, display, watch, args.app)
                if args.app != 'before':
                    result['drag'] = drag(display, ui, watch)
                result['status'] = 'measured'
    result['finished'] = io_audit.now()
    result['platform']['final_load'] = os.getloadavg()
    result['platform']['cpu_during_pct'] = busy_percent(host_start, cpu_ticks())
    result['platform']['cpu_after_pct'] = background_sample()
    result['memory_peak_bytes'] = int((cgroup() / 'memory.peak').read_text())
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open('x') as stream:
        json.dump(result, stream, indent=2, allow_nan=False)
        stream.write('\n')
    print(result['status'], {k: v['timing_ms'] for k, v in result.items()
                             if isinstance(v, dict) and 'timing_ms' in v})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--app', choices=['before', 'after', 'tracer'], required=True)
    parser.add_argument('--desktop', type=Path, default=Path('bin/sophy-desktop'))
    parser.add_argument('--cli', type=Path, default=Path('bin/sophy'))
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--axis', choices=['raw', 'index', 'single', 'segments'], default='raw')
    parser.add_argument('--burn', type=int, choices=[0, 740], default=740)
    parser.add_argument('--count', type=int, default=100)
    parser.add_argument('--pages', type=int, default=20)
    run(parser.parse_args())


if __name__ == '__main__':
    main()
