#!/usr/bin/env python3
"""Exercise a built Sophy CLI on synthetic files using only POSIX and Python.

Each case gets a private temporary directory. A new evidence directory keeps
the exact argv, input digests, stream captures, filesystem effects and verdict.
No shell, external server, elevated privilege or host disk filling is needed.
"""

import argparse
import contextlib
import datetime
import errno
import fcntl
import gzip
import hashlib
import json
import os
from pathlib import Path
import platform
import pty
import re
import resource
import selectors
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time
from dataclasses import dataclass

ROOT = Path(__file__).resolve().parents[1]
DRIVER = Path(__file__).resolve()
ENV = {"PATH": os.defpath, "HOME": ".", "TMPDIR": "tmp", "TERM": "xterm-256color",
       "LC_ALL": "C.UTF-8", "RUST_BACKTRACE": "0"}
SGR = re.compile(rb"\x1b\[[0-9;]*m")
CASES = {}
TIMEOUT = 8


def stamp():
    return datetime.datetime.now(datetime.timezone.utc).isoformat()


def sha(data):
    return hashlib.sha256(data).hexdigest()


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def dump(path, value):
    with path.open("x", encoding="utf-8") as stream:
        json.dump(value, stream, indent=2, ensure_ascii=False, allow_nan=False)
        stream.write("\n")


def relative(path):
    return Path(os.path.relpath(path, ROOT)).as_posix()


def log(rows=20, offset=0):
    return b"state\tx\ty\n" + b"".join(
        f"{i * 100}\t{i + offset}.25\t{i * 2}.5\n".encode() for i in range(rows))


LOG = log()
NATIVE = ["combine", "a.log", "--format", "native", "--burnin-percent", "0", "--threads", "1"]
ANALYSE = ["analyse", "a.log", "--column", "x", "--burnin-percent", "0", "--threads", "1"]


def case(key, requirements, expected):
    def register(fn):
        name = "HOST-" + key
        if name in CASES:
            raise ValueError(name)
        CASES[name] = (requirements.split(), expected, fn)
        return fn
    return register


@dataclass
class Result:
    code: int
    out: bytes
    err: bytes


def child_limit(size):
    # Applied only after fork, only in the single-threaded harness. Leave pipes
    # unrestricted so the normal CLI diagnostic still arrives on stderr.
    def configure():
        signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
        resource.setrlimit(resource.RLIMIT_FSIZE, (size, size))
    return configure


def terminal(stack, columns):
    master, slave = pty.openpty()
    stack.callback(os.close, master)
    attrs = termios.tcgetattr(slave)
    attrs[1] &= ~termios.OPOST  # compare the emitted bytes, before tty CRLF expansion
    termios.tcsetattr(slave, termios.TCSANOW, attrs)
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, columns, 0, 0))
    return master, slave


def reap(process):
    if process.poll() is None:
        process.kill()
    process.wait(timeout=3)
    for stream in (process.stdin, process.stdout, process.stderr):
        if stream and not stream.closed:
            stream.close()


class Trial:
    def __init__(self, exe, root, reports, record):
        self.exe, self.root, self.reports, self.record = exe, root, reports, record
        self.before = None
        self.changes = set()
        (root / "tmp").mkdir()
        self.put("a.log", LOG)

    def put(self, name, content):
        if isinstance(content, dict):
            content = (json.dumps(content, sort_keys=True) + "\n").encode()
        with (self.root / name).open("xb") as out:
            out.write(content)

    def check(self, label, want, got):
        self.record["checks"].append({"test": label, "expected": want, "actual": got,
                                      "pass": got == want})

    def exact(self, label, want, got):
        self.check(label, sha(want), sha(got))

    def artifact(self, data):
        # Tempfile errors can include a canonical absolute path. Some panic
        # hooks also print a compiler source path. Retain the original digest.
        safe = data.replace(os.fsencode(self.root), b"$CASE").replace(os.fsencode(ROOT), b"$ROOT")
        safe = re.sub(rb"/(?:home|Users)/[^/\s]+", b"/<home>", safe)
        item = {"bytes": len(data), "sha256": sha(data)}
        if safe != data:
            item.update(redacted=True, stored_sha256=sha(safe))
        if safe:
            target = self.reports / "raw" / sha(safe)
            if not target.exists():
                with target.open("xb") as stream:
                    stream.write(safe)
            item["artifact"] = relative(target)
        return item

    def stream(self, data):
        item = self.artifact(data)
        if item.get("artifact"):
            safe = (ROOT / item["artifact"]).read_bytes()
            brief = safe if len(safe) <= 620 else safe[:260] + b"\n...\n" + safe[-300:]
            item["excerpt"] = brief.decode("utf-8", "replace")
        return item

    def inventory(self):
        files, ids = {}, {}
        for path in sorted(self.root.rglob("*")):
            name = path.relative_to(self.root).as_posix()
            st = path.lstat()
            ids[name] = (st.st_dev, st.st_ino, st.st_nlink, st.st_mode, st.st_mtime_ns)
            if path.is_symlink():
                files[name] = {"link": os.readlink(path)}
            elif path.is_dir():
                files[name] = {"directory": True}
                ids[name] = ids[name][:2]  # creating a temp file changes dir mtime
            elif path.is_file():
                files[name] = {**self.artifact(path.read_bytes()), "links": st.st_nlink}
            else:
                files[name] = {"unexpected_type": True}
        return files, ids

    def before_command(self, argv, stdin=None, **extra):
        if self.before is None:
            self.before = self.inventory()
            self.record["inputs"] = self.before[0]
        files = {v: digest(self.root / v) for v in argv if (self.root / v).is_file()}
        entry = {"argv": [relative(self.exe), *argv], "cwd": "$CASE", "argument_sha256": files, **extra}
        if stdin is not None:
            entry["stdin"] = self.artifact(stdin)
        self.record["commands"].append(entry)
        return entry

    def finish(self):
        if not self.before:
            self.check("launched CLI", True, False)
            return
        before, ids = self.before
        after, current = self.inventory()
        changed = {name for name in set(before) | set(after)
                   if before.get(name) != after.get(name) or ids.get(name) != current.get(name)}
        self.check("all filesystem changes, including temporary files and input identity",
                   sorted(self.changes), sorted(changed))
        self.record["after"] = {k: after.get(k) for k in sorted(changed)}
        self.record["tmp_empty"] = not any((self.root / "tmp").iterdir())
        self.check("temporary directory empty", True, self.record["tmp_empty"])

    def result(self, entry, code, out, err):
        entry.update(exit=code, stdout=self.stream(out), stderr=self.stream(err))
        self.check("no panic or termination by signal", True,
                   code >= 0 and code != 101 and b"panicked at" not in err)
        return Result(code, out, err)

    def run(self, args, code=0, *, env=None, stdin=None, terminal_mode="", width=92,
            event="", limit=None):
        """Drain independent stdout/stderr handles, including PTYs, to EOF."""
        options = dict(ENV, **(env or {}))
        entry = self.before_command(args, stdin, environment=options)
        if terminal_mode:
            entry["pty"] = {"streams": terminal_mode, "rows": 24, "cols": width,
                            "postprocess_output": False}
        if limit is not None:
            entry.update(RLIMIT_FSIZE=limit, SIGXFSZ="SIG_IGN")
        if event:
            entry["inject"] = event
        buffers = {"stdout": bytearray(), "stderr": bytearray()}
        with contextlib.ExitStack() as stack:
            selector = stack.enter_context(selectors.DefaultSelector())
            handles, readers = {}, {}
            with contextlib.ExitStack() as child_ends:
                for key in buffers:
                    if key == "stdout" and event == "closed":
                        read_end, handles[key] = os.pipe()
                        os.close(read_end)
                    elif key in terminal_mode:
                        readers[key], handles[key] = terminal(stack, width)
                    elif key == "stdout" and event in ("break", "replace", "occupy"):
                        readers[key], handles[key] = os.pipe()
                        stack.callback(os.close, readers[key])
                        if hasattr(fcntl, "F_SETPIPE_SZ"):
                            fcntl.fcntl(readers[key], fcntl.F_SETPIPE_SZ, 4096)
                        if hasattr(fcntl, "F_GETPIPE_SZ"):
                            entry["pipe_size"] = fcntl.fcntl(readers[key], fcntl.F_GETPIPE_SZ)
                    else:
                        handles[key] = subprocess.PIPE
                        continue
                    child_ends.callback(os.close, handles[key])
                proc = subprocess.Popen([self.exe, *args], cwd=self.root, env=options, **handles,
                                        stdin=subprocess.PIPE if stdin is not None else subprocess.DEVNULL,
                                        preexec_fn=child_limit(limit) if limit is not None else None,
                                        start_new_session=True, bufsize=0)
                stack.callback(reap, proc)
            for key, stream in (("stdout", proc.stdout), ("stderr", proc.stderr)):
                if stream is not None:
                    readers[key] = stream.fileno()
            for key, fd in readers.items():
                selector.register(fd, selectors.EVENT_READ, key)
            if stdin is not None:
                if len(stdin) > 4096:
                    raise ValueError("test stdin exceeds the minimum pipe capacity")
                proc.stdin.write(stdin)
                if event != "hold":
                    proc.stdin.close()
            deadline = time.monotonic() + TIMEOUT
            fired = event in ("", "closed")
            while selector.get_map() and time.monotonic() < deadline:
                for key, _ in selector.select(0.025):
                    try:
                        chunk = os.read(key.fd, 16384)
                    except OSError as exc:
                        if exc.errno != errno.EIO or key.data not in terminal_mode:
                            raise
                        chunk = b""
                    if not chunk:
                        selector.unregister(key.fd)
                        continue
                    buffers[key.data].extend(chunk)
                if not fired:
                    fired = self.inject(proc, entry, buffers, selector, readers)
            if selector.get_map():
                entry["timeout"] = True
                proc.kill()
            if event:
                self.check("fault or synchronization point reached", True, fired)
            status = proc.wait(timeout=2)
        result = self.result(entry, status, bytes(buffers["stdout"]), bytes(buffers["stderr"]))
        self.check("exit", code, status)
        return result

    def inject(self, proc, entry, buffers, selector, readers):
        event = entry["inject"]
        out, err = buffers["stdout"], buffers["stderr"]
        if event == "hold" and b"\r\x1b[2K" in err:
            proc.stdin.close()
        elif event == "cancel-stream" and b"\n" in out:
            entry["snapshot_bytes_before_signal"] = len(out)
            proc.send_signal(signal.SIGINT)
        elif event == "cancel-file" and b'"stage":"reading"' in err:
            staged = [p.stat().st_size for p in self.root.iterdir()
                      if p.is_file() and p.name not in self.before[0]]
            if not any(staged):
                return False
            self.check("monitor output not published before signal", False,
                       (self.root / "watch.json").exists())
            entry["staged_bytes_before_signal"] = staged
            proc.send_signal(signal.SIGINT)
        elif event == "replace" and out:
            source, replacement = self.root / "large.log", self.root / "replacement.log"
            st = source.stat()
            os.utime(replacement, ns=(st.st_atime_ns, st.st_mtime_ns))
            replacement.replace(source)
            now = source.stat()
            self.check("same size and mtime, new file identity", True,
                       st.st_size == now.st_size and st.st_mtime_ns == now.st_mtime_ns
                       and st.st_ino != now.st_ino)
        elif event == "occupy" and out:
            self.put("mapping.tsv", b"other writer\n")
        elif event == "break" and out:
            fd = readers["stdout"]
            selector.unregister(fd)
            # Replace just this owned descriptor. ExitStack closes it later.
            with open(os.devnull, "rb") as null:
                os.dup2(null.fileno(), fd)
        else:
            return False
        entry["stdout_bytes_at_injection"] = len(out)
        return True

    def race(self, shared, number):
        """Hold stdin open until all contenders have validated the absent names."""
        runs = []
        with contextlib.ExitStack() as stack:
            pending = stack.enter_context(selectors.DefaultSelector())
            for i in range(4):
                main = f"{number}-" + ("result.log" if shared == "main" else f"result-{i}.log")
                aux = f"{number}-" + ("map.tsv" if shared == "aux" else f"map-{i}.tsv")
                args = ["combine", "-", "--burnin-samples", "0", "--temp-dir", "tmp",
                        "--threads", "1", "--progress=json", "-o", main, "--mapping", aux]
                source = log(offset=i * 100)
                entry = self.before_command(args, source, environment=ENV, round=number, concurrent=i + 1)
                process = subprocess.Popen([self.exe, *args], cwd=self.root, env=ENV,
                                           stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                           stderr=subprocess.PIPE, start_new_session=True, bufsize=0)
                stack.callback(reap, process)
                prefix = bytearray()
                runs.append((entry, process, source, main, aux, prefix))
                pending.register(process.stderr, selectors.EVENT_READ, (entry, prefix))
                process.stdin.write(source)
            deadline = time.monotonic() + TIMEOUT
            while pending.get_map() and time.monotonic() < deadline:
                for key, _ in pending.select(0.05):
                    entry, prefix = key.data
                    block = os.read(key.fd, 4096)
                    prefix.extend(block)
                    if not block or b"\n" in prefix:
                        entry["at_barrier"] = b'"stage":"staging"' in prefix
                        pending.unregister(key.fd)
            self.check("four simultaneous CLI processes past destination validation",
                       [True] * 4, [e.get("at_barrier", False) for e, *_ in runs])
            self.check("one private staged input per process", 4, len(list((self.root / "tmp").iterdir())))
            for _, proc, *_ in runs:
                proc.stdin.close()
                proc.stdin = None
            successful = 0
            for entry, process, source, main, aux, prefix in runs:
                out, err = process.communicate(timeout=TIMEOUT)
                result = self.result(entry, process.returncode, out, bytes(prefix) + err)
                self.check("file-only command stdout empty", 0, len(out))
                if result.code == 0:
                    successful += 1
                    self.changes.update((main, aux))
                    self.exact("winning result bytes", source, (self.root / main).read_bytes())
                    self.exact("mapping belongs to same writer", mapping(source), (self.root / aux).read_bytes())
                    events(self, result, "complete")
                else:
                    self.check("conflict returns a request or I/O error", True, result.code in (2, 3))
                    self.check("conflict identifies existing name", True, b"exist" in result.err.lower())
                    events(self, result, "failed")
            self.check("successful writers", 4 if shared == "none" else 1, successful)


def mapping(source):
    lines = source.splitlines(keepends=True)
    offset = len(lines[0])
    out = bytearray(b"output\tchain\tindex\tstate\toutput_state\tsegment\tbyte\treason\n")
    for i, line in enumerate(lines[1:]):
        state = int(line.split(b"\t", 1)[0])
        out.extend(f"{i}\t1\t{i}\t{state}\t{state}\t1\t{offset}\tkept\n".encode())
        offset += len(line)
    return bytes(out)


def events(c, result, status, timing=False):
    lines = result.err.splitlines()
    values = [json.loads(row) for row in lines if row.startswith(b"{")]
    if status == "complete":
        c.check("all stderr lines are JSON records", len(lines), len(values))
    if timing:
        times = values.pop()
        c.check("timing success", True, times["success"])
        marks = times["timings_ns"]
        c.check("load through closed output", ["load_start", "output_closed"], [marks[0][0], marks[-1][0]])
        ns = [item[1] for item in marks]
        c.check("monotonic nanoseconds", True, all(type(x) is int and x >= 0 for x in ns)
                and sorted(ns) == ns)
    c.check("final stage", status, values[-1]["stage"] if values else None)
    if not values:
        return []
    c.check("one terminal event", 1, sum(e["stage"] in ("complete", "failed", "cancelled") for e in values))
    elapsed = [v["elapsed_s"] for v in values]
    c.check("elapsed seconds monotonic", True, min(elapsed) >= 0 and elapsed == sorted(elapsed))
    c.check("units and bounded counts", True, all(
        v["unit"] and type(v["done"]) is int and v["done"] >= 0
        and (v["total"] is None or type(v["total"]) is int and v["done"] <= v["total"])
        for v in values))
    final = {"done": int(status == "complete"), "total": 1, "unit": "tasks", "inputs": 1,
             "failed": int(status == "failed"), "cancelled": int(status == "cancelled"), "skipped": 0}
    c.check("task counters", final, {key: values[-1].get(key) for key in final})
    return values


@case("VERSION", "CORE-01 QA-09", "Both version forms identify Sophy 0.0.1 and emit no diagnostics.")
def version(c):
    for option in ("-V", "--version"):
        result = c.run([option])
        c.check("version", "sophy 0.0.1\n", result.out.decode())
        c.check("version stderr", 0, len(result.err))


@case("HELP", "CORE-01 QA-09", "Root help lists all applications. Each entry has its own plain-text usage.")
def help_text(c):
    names = ["analyse", "trace", "demography", "annotate", "combine", "treetrace",
             "monitor", "tui", "completion", "worker"]
    root = c.run(["--color=always", "--help"])
    for name in names:
        c.check(f"{name} listed", True, b"  " + name.encode() + b" " in root.out)
        sub = c.run([name, "--help"])
        c.check(f"{name} usage", True, f"Usage: sophy {name}".encode() in sub.out)
        c.check(f"{name} redirected help", True, not sub.err and b"\x1b" not in sub.out)
    c.check("root plain text under redirection", True, not root.err and b"\x1b" not in root.out)


for shell, marker in {"bash": "_sophy()", "elvish": "edit:completion:arg-completer[sophy]",
                      "fish": "complete -c sophy", "powershell": "Register-ArgumentCompleter",
                      "zsh": "#compdef sophy"}.items():
    @case("COMPLETION-" + shell.upper(), "QA-09", "Generate a script with shell-specific registration and Sophy commands.")
    def completion(c, shell=shell, marker=marker):
        r = c.run(["completion", shell])
        c.check("shell registration", True, marker.encode() in r.out)
        c.check("commands and options", True, all(x in r.out for x in
                (b"analyse", b"combine", b"monitor", b"burnin-percent", b"progress")))
        c.check("clean shell code", True, not r.err and b"\x1b" not in r.out)


@case("PROGRESS-JSON", "CORE-03 CORE-04", "All events and nanosecond timings go to stderr, native stdout equals the source.")
def progress_json(c):
    r = c.run([*NATIVE, "--progress=json", "--timings"])
    c.exact("unaltered native stdout", LOG, r.out)
    progress = events(c, r, "complete", timing=True)
    rows = [(p["done"], p["total"], p["unit"]) for p in progress if p["stage"] == "combine records"]
    c.check("exact source record count and unit", (20, 20, "records"), rows[-1] if rows else None)


@case("PROGRESS-PLAIN", "CORE-03 CORE-04", "Check the plain option according to the advertised CLI choices.")
def progress_plain(c):
    text = c.run(["combine", "--help"]).out
    choices = re.search(rb"--progress\[.*?possible values:\s*([^\]]+)", text, re.S)
    supported = [s.strip().decode() for s in choices.group(1).split(b",")]
    c.record["advertised_progress"] = supported
    c.check("required progress modes", True, {"json", "auto", "bar", "off"} <= set(supported))
    if "plain" in supported:
        r = c.run([*NATIVE, "--progress=plain"])
        c.exact("plain mode leaves stdout untouched", LOG, r.out)
        c.check("plain text progress", True, bool(r.err) and b"\x1b" not in r.err and b"\r" not in r.err)
    else:
        r = c.run([*NATIVE, "--progress=plain"], 2)
        c.check("unadvertised option rejected with valid choices", True, not r.out and
                all(token in r.err for token in (b"plain", b"bar", b"auto", b"json", b"off")))


for mode in ("auto", "off", "bar", "flag"):
    @case("PROGRESS-" + mode.upper(), "CORE-03 CORE-04", "Redirected output stays byte-exact. Explicit bars end in a plain completion line.")
    def progress_pipe(c, mode=mode):
        option = "--progress" if mode == "flag" else "--progress=" + mode
        r = c.run([*NATIVE, option, "--color=always"])
        c.exact("native stream unchanged", LOG, r.out)
        if mode in ("auto", "off"):
            c.check("silent stderr", 0, len(r.err))
        else:
            c.check("plain completion on stderr", True, b"100%" in r.err and b"1/1 task" in r.err
                    and b"\x1b" not in r.err and b"\r" not in r.err and len(r.err.splitlines()) == 1)


PTY = "stdout stderr"
for key, mode, env, color, fmt, colored, progress in [
        ("BAR", "bar", {}, "auto", PTY, True, True),
        ("OFF", "off", {}, "always", PTY, False, False),
        ("NO-COLOR", "bar", {"NO_COLOR": "1"}, "auto", PTY, False, True),
        ("FORCED", "bar", {"NO_COLOR": "1"}, "always", PTY, True, True),
        ("NEVER", "bar", {}, "never", PTY, False, True),
        ("DUMB", "auto", {"TERM": "dumb"}, "always", PTY, False, False),
        ("DUMB-BAR", "bar", {"TERM": "dumb"}, "always", PTY, False, True),
        ("MIXED", "auto", {}, "always", "stderr", False, False),
        ("MIXED-BAR", "bar", {}, "always", "stderr", False, True)]:
    @case("PTY-" + key, "CORE-03 CORE-04", "Check real terminal detection, colour policy and channel separation.")
    def pty_policy(c, mode=mode, env=env, color=color, fmt=fmt, colored=colored, progress=progress):
        r = c.run([*NATIVE, "--progress=" + mode, "--color=" + color], env=env, terminal_mode=fmt)
        c.exact("native terminal stdout", LOG, r.out)
        c.check("progress displayed", progress, bool(r.err))
        c.check("ANSI colour policy", colored, bool(SGR.search(r.err)))
        if progress:
            c.check("successful final status", True, b"100%" in r.err or b"complete" in r.err)
        if fmt != PTY or env.get("TERM") == "dumb":
            c.check("no cursor controls", True, b"\x1b" not in r.err and b"\r" not in r.err)


@case("PTY-AUTO", "CORE-03 CORE-04", "Hold the input open until a real terminal redraw is observed, then finish successfully.")
def pty_auto(c):
    r = c.run(["combine", "-", "--temp-dir", "tmp", "--burnin-percent", "0", "--progress=auto"],
              stdin=LOG, terminal_mode=PTY, event="hold")
    c.exact("auto progress separated from native stream", LOG, r.out)
    c.check("visible redraw and completion", True, b"\r\x1b[2K" in r.err and b"complete" in r.err)


@case("PTY-MACHINE", "CORE-03 CORE-04", "Explicit JSON and TSV stay identical to redirected streams on a coloured TTY.")
def pty_machine(c):
    for fmt in ("json", "tsv"):
        args = [*ANALYSE, "--format", fmt]
        golden = c.run([*args, "--progress=off"])
        r = c.run([*args, "--progress=json", "--color=always"], terminal_mode=PTY)
        c.exact(fmt + " transport equality", golden.out, r.out)
        c.check("machine streams have no controls", True, b"\x1b" not in r.out + r.err)
        events(c, r, "complete")
        if fmt == "json":
            row = json.loads(r.out)[0]
            c.check("machine units and missing reason", [20, 9.75, "states", None, "at least two chains required"],
                    [row["count"], row["mean"], row["act_unit"], row["diagnostics"]["rhat"],
                     row["diagnostics"]["reason"]])
        else:
            fields, values = [line.split(b"\t") for line in r.out.splitlines()]
            c.check("TSV column and sample count", ["x", "20"],
                    [values[fields.index(k)].decode() for k in (b"column", b"count")])


@case("PTY-HELP", "CORE-04 QA-09", "Help and parser errors honour terminal colour controls on independent PTYs.")
def pty_help(c):
    for env, color in (({}, True), ({"NO_COLOR": "1"}, False), ({"TERM": "dumb"}, False)):
        help_result = c.run(["analyse", "--help"], env=env, terminal_mode=PTY)
        error = c.run(["analyse", "--unknown-option"], 2, env=env, terminal_mode=PTY)
        c.check("help is only on stdout", True, not help_result.err and b"Usage" in help_result.out)
        c.check("parser report is only on stderr", True, not error.out and b"unknown-option" in error.err)
        c.check("help SGR", color, bool(SGR.search(help_result.out)))
        c.check("error SGR", color, bool(SGR.search(error.err)))


@case("PTY-HUMAN", "CORE-04 QA-09", "Interactive summaries are readable at narrow width and honour NO_COLOR.")
def pty_human(c):
    for width in (48, 110):
        r = c.run([*ANALYSE, "--progress=off"], env={"NO_COLOR": "1"}, terminal_mode=PTY, width=width)
        c.check("plain human summary", True, not r.err and b"\x1b" not in r.out and
                all(x in r.out for x in (b"Sophy", b"9.75", b"ESS")))
        c.check("narrow layout switches at small width", width < 70, b"n=20" in r.out)

V0 = {"version": 0, "action": "analyse", "inputs": ["a.log"], "burnin_percent": 25,
      "input_format": "beastx", "compat": "beast2", "thin": 2, "columns": ["x"],
      "temp_dir": "tmp", "threads": 1}
V1 = {**{k: v for k, v in V0.items() if k != "burnin_percent"}, "version": 1, "burnin": {"percent": 25},
      "chain_burnin": {}, "output": None, "format": "json", "memory_limit": 4 << 30,
      "temp_limit": 16 << 30, "options": {}}


def replay(c, config, cli, expected, stats):
    c.put("source.json", config)
    c.changes.add("resolved.json")
    r = c.run(["analyse", "--config", "source.json", "--save-config", "resolved.json", *cli])
    saved = json.loads((c.root / "resolved.json").read_bytes())
    c.check("exact resolved v1 request including defaults", expected, saved)
    rows = json.loads(r.out)
    c.check("one selected result", 1, len(rows))
    c.check("selected indices, count, mean and modes", stats, {k: rows[0].get(k) for k in stats})
    replayed = c.run(["analyse", "--config", "resolved.json"])
    c.exact("replay matches every serialized field", r.out, replayed.out)
    c.check("silent replay", 0, len(r.err + replayed.err))


@case("CONFIG-V0", "CORE-02 CORE-04", "Migrate v0 burnin_percent, keep distinct reader and statistical modes, then replay.")
def migrate(c):
    replay(c, V0, [], V1, {"first_index": 5, "last_index": 19, "count": 8, "column": "x",
                           "mean": 12.25, "compat": "beast2", "input_format": "beastx",
                           "burnin": {"percent": 25}})


@case("CONFIG-CLI", "CORE-02", "Explicit CLI fields override the stored request. Per-chain values override global burn-in.")
def overrides(c):
    start = {**V1, "inputs": ["absent.log"], "burnin": {"percent": 90}, "chain_burnin": {"1": {"percent": 80}},
             "action": "trace", "format": "tsv"}
    flags = ["a.log", "--column", "y", "--compat", "sophy", "--input-format", "beast2", "--thin", "3",
             "--format", "json", "--threads", "2", "--memory-limit", "1MiB", "--temp-limit", "1MiB",
             "--burnin-states", "400", "--chain-burnin", "1:samples:2"]
    expected = {**V1, "burnin": {"states": 400}, "chain_burnin": {"1": {"samples": 2}},
                "columns": ["y"], "compat": "sophy", "input_format": "beast2", "thin": 3,
                "threads": 2, "memory_limit": 1 << 20, "temp_limit": 1 << 20}
    replay(c, start, flags, expected, {"first_index": 2, "last_index": 17, "count": 6, "column": "y",
                                     "mean": 19.5, "compat": "sophy", "input_format": "beast2",
                                     "burnin": {"samples": 2}})


def invalid(c, argv, token):
    r = c.run(argv, 2)
    c.check("rejection identifies " + token, True, token.encode() in r.err)
    c.check("rejected before reading or writing", True, not r.out and b"partial" not in r.err
            and b"cannot open input" not in r.err)


for key, config, token in [
        ("AMBIGUOUS", {**V0, "burnin": {"samples": 3}}, "conflicting"),
        ("FUTURE", {**V1, "version": 2}, "unsupported request version"),
        ("UNKNOWN", {**V1, "undeclared": 1}, "unknown field"),
        ("OPTION", {**V1, "options": {"undeclared": "true"}}, "unsupported option"),
        ("OLD-FIELD", {**V1, "burnin_percent": 10}, "unknown field"),
        ("BROKEN", b'{"version":1,"inputs":', "invalid config")]:
    @case("CONFIG-" + key, "CORE-02", "Invalid or ambiguous configuration fails before any file is published.")
    def bad_config(c, config=config, token=token):
        c.put("bad.json", config)
        invalid(c, ["analyse", "--config", "bad.json", "--save-config", "saved.json", "-o", "result"], token)


for key, flags, token in [
        ("BURNIN", ["--burnin-percent", "5", "--burnin-samples", "1"], "cannot be used with"),
        ("BURNIN-STATES", ["--burnin-states", "1", "--burnin-samples", "1"], "cannot be used with"),
        ("BURNIN-UNIT", ["--chain-burnin", "1:other:0"], "percent:N"),
        ("BURNIN-RANGE", ["--burnin-percent", "101"], "burnin outside"),
        ("THREADS", ["--threads", "0"], "threads"),
        ("MEMORY", ["--memory-limit", "not-bytes"], "--memory-limit"),
        ("DUPLICATE-CHAIN", ["--chain-burnin", "1:samples:4", "--chain-burnin", "1:samples:5"], "duplicate"),
        ("CHAIN-RANGE", ["--chain-burnin", "2:percent:5"], "chain numbers"),
        ("RENUMBER", ["--renumber", "--keep-states"], "--keep-states"),
        ("MAP-AUDIT", ["--mapping", "m.tsv", "--audit", "a.tsv"], "--mapping"),
        ("THIN", ["--thin", "2", "--resample", "100"], "--resample"),
        ("COMPAT", ["--compat", "tracer"], "tracer requires"),
        ("STDIN", ["-", "-"], "stdin can only be consumed once")]:
    @case("INVALID-" + key, "CORE-02 CORE-04", "Invalid combination takes precedence over a missing input path.")
    def bad_options(c, flags=flags, token=token):
        invalid(c, ["combine", "absent.log", "--save-config", "saved.json", *flags], token)


for key, args, token in [
        ("SAME", ["-o", "a.log"], "refusing overwrite"),
        ("HARDLINK", ["-o", "hard.log"], "refusing overwrite"),
        ("SYMLINK", ["-o", "soft.log"], "refusing overwrite"),
        ("DANGLING", ["-o", "dangling.log"], "refusing overwrite"),
        ("EXISTING", ["-o", "owner.log"], "refusing overwrite"),
        ("DIRECTORY", ["-o", "tmp"], "refusing overwrite"),
        ("NO-DIR", ["-o", "absent/output"], "missing output directory"),
        ("AUX-INPUT", ["-o", "main.log", "--mapping", "soft.log"], "refusing overwrite"),
        ("AUX-MAIN", ["-o", "out.log", "--mapping", "./out.log"], "duplicate output"),
        ("AUX-ALIAS", ["-o", "tmp/out.log", "--mapping", "alias/out.log"], "duplicate output"),
        ("SAVE-MAIN", ["-o", "out.log", "--save-config", "out.log"], "duplicate output"),
        ("SAVE-AUX", ["--mapping", "map.tsv", "--save-config", "map.tsv"], "duplicate output"),
        ("SAVE-INPUT", ["--save-config", "hard.log"], "refusing overwrite")]:
    @case("PATH-" + key, "CORE-06 QA-07", "Reject path aliases, existing files and invalid output parents without touching inputs.")
    def path_guard(c, args=args, token=token):
        os.link(c.root / "a.log", c.root / "hard.log")
        (c.root / "soft.log").symlink_to("a.log")
        (c.root / "dangling.log").symlink_to("never-created.log")
        (c.root / "alias").symlink_to("tmp", target_is_directory=True)
        c.put("owner.log", b"original\n")
        invalid(c, ["combine", "a.log", *args], token)


@case("PATH-AUX-AUX", "CORE-06 QA-07", "Two auxiliary outputs must not resolve to the same path.")
def auxiliary_collision(c):
    invalid(c, [*ANALYSE, "--raw-trace", "data.tsv", "--selected-trace", "./data.tsv", "-o", "results"],
            "duplicate output")


@case("PATH-UNICODE", "CORE-02 CORE-06", "Treat spaces, a leading hyphen and UTF-8 in paths as literal file names.")
def unicode_path(c):
    name = "-多链 输入(1).log"
    target = "合并 结果.log.gz"
    c.put(name, LOG)
    (c.root / name).chmod(0o444)
    c.changes.add(target)
    r = c.run(["combine", "--burnin-percent", "0", "--output", target, "--", name])
    c.check("no incidental output", 0, len(r.out + r.err))
    c.exact("compressed output decodes to original bytes", LOG, gzip.decompress((c.root / target).read_bytes()))


for key, input_name, token in [("MISSING", "missing.log", "No such file"),
                               ("DIRECTORY", "tmp", "directory"),
                               ("GZIP", "truncated.gz", "unexpected end"),
                               ("SHORT", "short.log", "expected 3 fields")]:
    @case("READ-" + key, "CORE-04 CORE-06 QA-07", "Unreadable or incomplete input fails with no file or mapping published.")
    def read_failure(c, name=input_name, token=token):
        if name == "truncated.gz":
            c.put(name, gzip.compress(LOG, mtime=0)[:-4])
        if name == "short.log":
            c.put(name, LOG + b"2200\t1.5\n")
        r = c.run(["combine", name, "--mapping", "map.tsv", "-o", "output", "--progress=json"], 3)
        c.check("read error identified", True, token.encode() in r.err and not r.out)
        events(c, r, "failed")


@case("NUMERICAL", "CORE-04 CORE-06", "An unrepresentable KDE grid is reported as a computation error.")
def numerical(c):
    r = c.run(["trace", "a.log", "--panel", "kde", "--column", "x", "--bandwidth", "1e308",
               "--panel-data", "data.tsv", "-o", "result", "--progress=json"], 5)
    c.check("distinguish numerical failure", True, not r.out and b"numerical resolution" in r.err)
    events(c, r, "failed")


@case("STABLE", "CORE-05 QA-07", "Results remain identical under serial and parallel worker counts and different budgets.")
def stability(c):
    c.put("second.log", log(20, 100))
    results = []
    for n, ram in ((1, "1MiB"), (4, "32MiB")):
        r = c.run(["analyse", "a.log", "second.log", "--threads", str(n), "--memory-limit", ram,
                   "--burnin-samples", "0", "--format", "json"])
        rows = json.loads(r.out)
        chosen = [(x["chain"], x["column"], x["count"], x["mean"]) for x in rows if x["chain"] in (1, 2)]
        c.check("complete per-chain rows", [(1, "x", 20, 9.75), (1, "y", 20, 19.5),
                (2, "x", 20, 109.75), (2, "y", 20, 19.5)], sorted(chosen))
        results.append(r.out)
    c.exact("byte-identical serialized statistics", *results)


@case("STDIN", "CORE-03 CORE-06", "Successful exact-limit staging removes its copy and publishes both files.")
def stage(c):
    c.changes.update(("result.log", "map.tsv"))
    r = c.run(["combine", "-", "--temp-dir", "tmp", "--temp-limit", str(len(LOG)),
               "--burnin-samples", "0", "--mapping", "map.tsv", "-o", "result.log", "--progress=json"], stdin=LOG)
    c.check("result only in files", 0, len(r.out))
    c.exact("merged input", LOG, (c.root / "result.log").read_bytes())
    c.exact("source mapping", mapping(LOG), (c.root / "map.tsv").read_bytes())
    progress = events(c, r, "complete")
    counts = [e["done"] for e in progress if e["stage"] == "staging"]
    c.check("staged all bytes", len(LOG), counts[-1] if counts else None)


for key, flags, marker in [
        ("MEMORY", ["--memory-limit", "63KiB"], b"memory limit"),
        ("TEMP", ["--temp-limit", str(len(LOG) - 1)], b"temporary space"),
        ("TEMP-DIR", ["--temp-dir", "missing"], b"temp-dir")]:
    @case("BUDGET-" + key, "CORE-03 CORE-04 QA-07", "Budget or staging directory failure gives resource status and leaves no output.")
    def budgets(c, flags=flags, marker=marker):
        r = c.run(["combine", "-", "-o", "dest", "--mapping", "map.tsv", *flags], 4, stdin=LOG)
        c.check("resource failure reason", True, marker in r.err and not r.out)


for key, args, size, use_input in [
        ("STAGING", ["combine", "-", "--temp-dir", "tmp", "-o", "dest"], 64, True),
        ("MAIN", [*NATIVE, "-o", "dest"], 64, False),
        ("GZIP", [*NATIVE, "-o", "dest.gz"], 32, False),
        ("AUX", [*NATIVE, "-o", "dest", "--mapping", "map.tsv"], 384, False),
        ("BATCH", ["analyse", "a.log", "--raw-trace", "raw.tsv", "-o", "result.json"], 1024, False)]:
    @case("RLIMIT-" + key, "CORE-03 CORE-06 QA-07", "Inject a child-only file-size error. No partial temporary, main or auxiliary output may survive.")
    def quota(c, key=key, args=args, size=size, use_input=use_input):
        if key == "BATCH":
            c.changes.update(("control.tsv", "control.json"))
            c.run(["analyse", "a.log", "--raw-trace", "control.tsv", "-o", "control.json"])
            raw = (c.root / "control.tsv").stat().st_size
            main = (c.root / "control.json").stat().st_size
            c.record["control_bytes"] = {"raw_trace": raw, "main": main}
            c.check("only main exceeds the cap", True, 0 < raw < size < main)
        elif key == "AUX":
            c.check("only auxiliary exceeds the cap", True, len(LOG) < size < len(mapping(LOG)))
        r = c.run([*args, "--progress=json"], 4, stdin=LOG if use_input else None, limit=size)
        c.check("EFBIG delivered without SIGXFSZ", True, b"File too large" in r.err and not r.out)
        events(c, r, "failed")

for key, args in [("VERSION", ["--version"]), ("HELP", ["--help"]), ("COMPLETION", ["completion", "bash"]),
                  ("RESULT", [*NATIVE, "--mapping", "aux.tsv", "--progress=json"])]:
    @case("CLOSED-" + key, "CORE-04 CORE-06 QA-07", "A pipe closed before launch must yield an I/O error and a partial-output warning.")
    def closed(c, args=args):
        r = c.run(args, 3, event="closed")
        c.check("broken pipe and partial-output warning", True,
                b"Broken pipe" in r.err and b"output may be partial" in r.err)
        if "--progress=json" in args:
            events(c, r, "failed")


for action in ("break", "replace", "occupy"):
    @case("DURING-" + action.upper(), "CORE-06 QA-07", "Inject a fault after receiving the first output bytes while the pipe is backpressured.")
    def during(c, action=action):
        data = log(16384)
        c.put("large.log", data)
        if action == "replace":
            c.put("replacement.log", data.replace(b"\t0.25\t", b"\t9.25\t", 1))
            c.changes.update(("large.log", "replacement.log"))
        if action == "occupy":
            c.changes.add("mapping.tsv")
        r = c.run(["combine", "large.log", "--threads", "1", "--burnin-samples", "0",
                   "--mapping", "mapping.tsv", "--progress=json"], 3, event=action)
        c.check("partial-output warning", True, b"output may be partial" in r.err)
        c.check("stdout prefix from original data", True, bool(r.out) and data.startswith(r.out))
        if action == "break":
            c.check("short read and EPIPE", True, len(r.out) < len(data) and b"Broken pipe" in r.err)
        elif action == "replace":
            c.check("input identity change detected", True, b"changed" in r.err)
        else:
            c.check("late name conflict identified", True, b"exist" in r.err.lower())
            c.exact("other writer preserved", b"other writer\n", (c.root / "mapping.tsv").read_bytes())
        events(c, r, "failed")


for shared in ("none", "main", "aux"):
    @case("RACE-" + shared.upper(), "CORE-03 CORE-05 CORE-06 QA-07", "Four writers synchronize at stdin staging. Only disjoint pairs of outputs can succeed.")
    def race(c, shared=shared):
        for number in range(1, 2 if shared == "none" else 4):
            c.race(shared, number)


for mode in ("stream", "file"):
    @case("CANCEL-" + mode.upper(), "CORE-03 CORE-04 CORE-06 QA-07", "Send SIGINT only after a live monitor has written snapshot bytes. Verify cancellation and cleanup.")
    def cancel(c, mode=mode):
        args = ["monitor", "a.log", "--follow", "--interval-ms", "25", "--progress=json",
                "--snapshot-config", "snapshot.json", "--burnin-samples", "2"]
        if mode == "file":
            args.extend(["-o", "watch.json"])
        r = c.run(args, 130, event="cancel-" + mode)
        events(c, r, "cancelled")
        c.check("partial warning limited to stdout mode", mode == "stream", b"output may be partial" in r.err)
        if mode == "file":
            c.check("no streamed output", 0, len(r.out))
        else:
            frames = [json.loads(line) for line in r.out.splitlines()]
            c.check("one complete snapshot", 1, len(frames))
            expected = {"status": "ready", "complete": 20, "retained": 18, "first": 200, "cutoff": 1900}
            c.check("committed monitor boundary", expected, {k: frames[0]["chains"][0][k] for k in expected})


def run_case(exe, reports, scratch, name, base):
    requirements, expectation, fn = CASES[name]
    record = {**base, "id": name, "requirements": requirements, "started": stamp(),
              "expected": expectation, "commands": [], "checks": [],
              "replay": ["python3", relative(DRIVER), "--exe", relative(exe), "--case", name,
                         "--out", relative(reports) + "-" + name]}
    with tempfile.TemporaryDirectory(prefix="host-check-", dir=scratch) as temp:
        c = Trial(exe, Path(temp), reports, record)
        try:
            fn(c)
        except Exception as exc:
            record["error_type"] = type(exc).__name__
            c.check("all probes completed", True, False)
        finally:
            c.finish()
    failures = [check["test"] for check in record["checks"] if not check["pass"]]
    record.update(status="FAIL" if failures else "PASS", differences=failures, finished=stamp())
    path = reports / (name + ".json")
    dump(path, record)
    return {"id": name, "status": record["status"], "evidence": relative(path), "sha256": digest(path),
            "checks": len(record["checks"]), "differences": failures}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True, help="Project-local Sophy executable")
    parser.add_argument("--out", type=Path, required=True, help="Fresh report directory under the project")
    parser.add_argument("--case", action="append", choices=sorted(CASES), help="Repeatable single-case selector")
    args = parser.parse_args()
    exe = args.exe.resolve()
    project = ROOT.parent.parent if ROOT.parent.name == "worktrees" else ROOT
    if project not in exe.parents or not exe.is_file() or not os.access(exe, os.X_OK):
        parser.error("supply a local built Sophy CLI executable")
    reports = args.out.resolve()
    if ROOT not in reports.parents or reports.exists() or ".sophy" in reports.parts:
        parser.error("choose a new output directory under this project")
    scratch = ROOT / "scratch"
    if scratch.is_symlink():
        parser.error("scratch must be project-local")
    scratch.mkdir(exist_ok=True)
    reports.mkdir(mode=0o700, parents=True)
    (reports / "raw").mkdir()
    commit = subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, capture_output=True, check=True)
    base = {"driver": relative(DRIVER), "driver_sha256": digest(DRIVER),
            "commit": commit.stdout.decode().strip(), "exe": relative(exe), "exe_sha256": digest(exe),
            "environment": {"os": platform.system(), "arch": platform.machine(),
                            "kernel": platform.release(), "python": platform.python_version()}}
    chosen = list(dict.fromkeys(args.case or CASES))
    summary = {**base, "started": stamp(), "selection": "subset" if args.case else "all",
               "total": len(chosen), "cases": []}
    for i, name in enumerate(chosen, 1):
        item = run_case(exe, reports, scratch, name, base)
        summary["cases"].append(item)
        print(f"[{i}/{len(chosen)}] {name} {item['status']}", ", ".join(item["differences"]),
              file=sys.stderr, flush=True)
    failed = [r["id"] for r in summary["cases"] if r["status"] != "PASS"]
    stable = base["exe_sha256"] == digest(exe) and base["driver_sha256"] == digest(DRIVER)
    summary.update(finished=stamp(), failed=failed, passed=len(chosen) - len(failed),
                   checks=sum(r["checks"] for r in summary["cases"]), stable_artifacts=stable,
                   status="PASS" if not failed and stable else "FAIL")
    dump(reports / "summary.json", summary)
    print(json.dumps({k: summary[k] for k in ("status", "total", "checks", "passed", "failed", "stable_artifacts")}))
    return 0 if summary["status"] == "PASS" else 1


if __name__ == "__main__":
    raise SystemExit(main())
