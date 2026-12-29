#!/usr/bin/env python3
"""Exercise the Linux release in an empty Bubblewrap mount and network namespace."""
import argparse
import csv
import fcntl
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import pty
import re
import select
import shlex
import signal
import struct
import subprocess as sp
import sys
import tarfile
import tempfile
import termios
import time
import xml.etree.ElementTree as ET


ROOT = Path(__file__).resolve().parents[1]
TOP = "sophy-linux-x86_64"
ACTIONS = ("analyse", "trace", "combine", "annotate", "treetrace", "demography", "monitor")
COMMANDS = (*ACTIONS, "completion", "worker", "tui")
LIBS = ("/lib64/ld-linux-x86-64.so.2", "/lib/x86_64-linux-gnu/libc.so.6",
        "/lib/x86_64-linux-gnu/libm.so.6", "/lib/x86_64-linux-gnu/libgcc_s.so.1")
HOST = {"PATH": "/usr/bin:/bin", "LC_ALL": "C"}
ENV = {"PATH": "/release/bin", "HOME": "/tmp/home", "TMPDIR": "/tmp", "TERM": "xterm-256color",
       "LANG": "C.UTF-8", "RAYON_NUM_THREADS": "1"}
PRIVATE = tuple(str(path).encode() for path in (ROOT, Path.home()) if str(path) != "/")
BWRAP = "/usr/bin/bwrap"


def sha(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        while data := f.read(1 << 20):
            h.update(data)
    return h.hexdigest()


def save(path, record):
    data = json.dumps(record, indent=2, ensure_ascii=False, allow_nan=False).encode() + b"\n"
    assert not any(p in data for p in PRIVATE), "private path in evidence"
    part = path.with_suffix(".part")
    part.write_bytes(data)
    part.replace(path)


def extract(archive, dest):
    """Copy ordinary files without applying archive ownership, links or special modes."""
    files, seen, private = {}, set(), []
    with tarfile.open(archive, "r:gz") as tar:
        for item in tar:
            parts = item.name.split("/")
            assert parts[0] == TOP and not set(parts) & {
                "", ".", "..", ".sophy", ".git", "__pycache__", ".venv", "node_modules", "references"
            }, "invalid archive member"
            assert "\\" not in item.name and item.name.isprintable() and item.name not in seen
            assert not any(p in item.name.encode() for p in PRIVATE)
            assert item.isdir() or item.isfile(), "links and special files are forbidden"
            seen.add(item.name)
            path = dest.joinpath(*parts)
            if item.isdir():
                path.mkdir(parents=True, exist_ok=True)
                continue
            assert len(parts) > 1
            path.parent.mkdir(parents=True, exist_ok=True)
            name = "/".join(parts[1:])
            h = hashlib.sha256()
            tail, leak = b"", False
            with tar.extractfile(item) as source, path.open("xb") as target:
                while chunk := source.read(1 << 20):
                    data = tail + chunk
                    leak |= any(p in data for p in PRIVATE)
                    tail = data[-max(map(len, PRIVATE)):]
                    h.update(chunk)
                    target.write(chunk)
            if leak:
                private.append(name)
            path.chmod(0o600 | item.mode & 0o100)
            assert path.stat().st_size == item.size
            files[name] = dict(bytes=item.size, sha256=h.hexdigest(), mode=oct(item.mode))
    package = dest / TOP
    assert {p.name for p in (package / "bin").iterdir()} == {"sophy", "sophy-desktop"}
    for exe in ("bin/sophy", "bin/sophy-desktop"):
        path = package / exe
        with path.open("rb") as f:
            hdr = f.read(20)
        assert hdr[:6] == b"\x7fELF\x02\x01" and hdr[18:20] == b"\x3e\x00" and os.access(path, os.X_OK)
    assert (package / "docs/README.md").is_file() and (package / "tests/fixtures/inputs").is_dir()
    for name, member in files.items():
        # Only the frozen kit's ten data files are eligible for redistribution.
        # A substituted example or a repackaged reference tool is not a test input.
        path = package / name
        if name.startswith(("tests/fixtures/", "docs/examples/")):
            assert member["sha256"] == sha(ROOT / name), "fixture or example differs from candidate"
        if path.suffix.lower() in {".log", ".trees", ".tree", ".tre", ".nex", ".nexus"}:
            assert name.startswith("tests/fixtures/inputs/"), "unregistered analysis data"
        assert path.suffix.lower() not in {".jar", ".class", ".exe", ".dll", ".py", ".pyc", ".whl", ".r"}
        if not name.startswith("bin/"):
            with path.open("rb") as f:
                magic = f.read(4)
            assert magic not in {b"\x7fELF", b"PK\x03\x04"} and not magic.startswith(b"#!")
    for source in (ROOT / "tests/fixtures/inputs").iterdir():
        if source.is_file():
            assert str(source.relative_to(ROOT)) in files
    return package, files, sorted(private)


def fixtures(pkg):
    """Small deterministic, synthetic substitutes for the README's user-supplied files."""
    generated = {}
    for delta, k in enumerate("ab"):
        generated[k + ".log"] = "state\tnumMuts\tlikelihood_really_logG\n" + "".join(
            f"{i*1000}\t{(i+delta)%13+7}\t-{(i+delta)/10:.1f}\n" for i in range(100))
        generated[k + ".trees"] = "#NEXUS\nBegin trees;\n" + "".join(
            f"tree STATE_{i*1000} = [&R] ((A:1,B:1):4,(C:2,D:2):3);\n" for i in range(100)) + "End;\n"
    generated["fixed.trees"] = generated["a.trees"]
    generated["posterior.trees"] = (pkg / "tests/fixtures/inputs/all.trees").read_text()
    for name, data in generated.items():
        with (pkg / name).open("x") as f:
            f.write(data)
    (pkg / "scratch").mkdir()
    return {k: sha(pkg / k) for k in generated}


def sandbox(pkg):
    args = [BWRAP, "--unshare-all", "--unshare-user", "--disable-userns", "--as-pid-1",
            "--die-with-parent", "--new-session", "--hostname", "sophy-test",
            "--cap-drop", "ALL", "--clearenv"]
    for k, v in ENV.items():
        args.extend(["--setenv", k, v])
    for lib in LIBS:
        args.extend(["--ro-bind", lib, lib])
    args.extend(["--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp", "--dir", ENV["HOME"],
                 "--bind", str(pkg), "/release"])
    for subdir in ("bin", "docs", "tests"):
        args.extend(["--ro-bind", str(pkg / subdir), "/release/" + subdir])
    return args + ["--chdir", "/release"]


def audit(pid, pkg):
    """Observe the live product before closing stdin. Only retain non-identifying facts."""
    proc = Path("/proc") / str(pid)
    assert (proc / "exe").samefile(pkg / "bin/sophy")
    assert "NSpid:" in (proc / "status").read_text()
    namespaces = ("user", "mnt", "net", "pid", "uts", "ipc")
    for name in namespaces:
        assert (proc / "ns" / name).readlink() != (Path("/proc/self/ns") / name).readlink()
    env = dict(v.split("=", 1) for v in (proc / "environ").read_text().split("\0") if v)
    assert env == dict(ENV, PWD="/release")
    root = proc / "root"
    entries = sorted(p.name for p in root.iterdir())
    assert entries == ["dev", "lib", "lib64", "proc", "release", "tmp"]
    libraries = sorted("/" + str(p.relative_to(root)) for k in ("lib", "lib64")
                       for p in (root / k).rglob("*") if p.is_file())
    assert libraries == sorted(LIBS)
    loaded = sorted({line.rsplit("/", 1)[1] for line in (proc / "maps").read_text().splitlines()
                     if "/" in line})
    assert "sophy" in loaded and set(loaded) <= {"sophy", *(Path(name).name for name in LIBS)}
    return dict(private_namespaces=list(namespaces), root=entries, loaded=loaded, env=env,
                library_sha256={name: sha(Path(name)) for name in LIBS})


def read_line(pipe):
    start = time.monotonic()
    buf = bytearray()
    while not buf.endswith(b"\n"):
        assert time.monotonic() - start < 12 and select.select([pipe], [], [], 12)[0]
        data = os.read(pipe.fileno(), 65536)
        assert data and len(buf) < 8 << 20
        buf.extend(data)
    return bytes(buf)


def interrupt_monitor(pid, pkg):
    # Some Python builds omit pidfds even when the running glibc provides them.
    if hasattr(os, "pidfd_open") and hasattr(signal, "pidfd_send_signal"):
        create, send = os.pidfd_open, signal.pidfd_send_signal
    else:
        import ctypes
        libc = ctypes.CDLL(None)
        create, send = libc.pidfd_open, libc.pidfd_send_signal
    fd = create(pid, 0)
    assert fd >= 0
    try:
        observed = audit(pid, pkg)
        assert send(fd, signal.SIGINT, None, 0) in (None, 0)
        return observed
    finally:
        os.close(fd)


class Checks:
    def __init__(self, package, out, report):
        self.pkg, self.out, self.report = package, out, report
        self.base = sandbox(package)
        (out / "cases").mkdir()

    def case(self, tag, argv, goal, expected=0):
        self.report["phase"] = tag
        self.row = dict(id=tag, argv=argv, expected=goal, expected_exit=expected, status="FAIL")
        self.report["cases"].append(self.row)
        self.path = self.out / "cases" / tag
        self.path.mkdir()

    def raw(self, name, data):
        path = self.path / name
        # Never copy a diagnostic containing a build path into the evidence.
        result = dict(bytes=len(data), sha256=hashlib.sha256(data).hexdigest())
        if not any(p in data for p in PRIVATE):
            path.write_bytes(data)
            result["path"] = str(path.relative_to(ROOT))
        else:
            result["withheld"] = True
        self.row[name] = result

    def finish(self, **actual):
        self.row.update(status="PASS", actual=actual, difference="none")

    def streams(self, code, stdout, stderr):
        self.raw("stdout", stdout)
        self.raw("stderr", stderr)
        self.row["exit"] = code
        assert self.row["expected_exit"] == code
        return stdout

    def cli(self, tag, argv, goal):
        self.case(tag, argv, goal)
        p = sp.run(self.base + ["--", *argv], env=HOST, input=b"", capture_output=True, timeout=25)
        return self.streams(p.returncode, p.stdout, p.stderr)

    def live(self, follow=None):
        argv = follow or ["sophy", "worker", "--stdio"]
        if follow:
            self.case("readme-monitor", argv, "Two 100-record paired chains, 90 retained, then SIGINT", 130)
            stdin = b""
        else:
            self.case("worker", argv, "Isolated worker version 0.0.1, protocol 1, exits on EOF")
            stdin = b'{"op":"catalog"}\n'
            self.raw("stdin", stdin)
        with tempfile.TemporaryFile(dir=self.out) as info:
            fd = info.fileno()
            args = self.base + ["--info-fd", str(fd), "--", *argv]
            p = sp.Popen(args, stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.PIPE, env=HOST, pass_fds=(fd,))
            first = b""
            try:
                if stdin:
                    p.stdin.write(stdin)
                    p.stdin.flush()
                first = read_line(p.stdout)
                info.seek(0)
                pid = json.load(info)["child-pid"]
                observed = interrupt_monitor(pid, self.pkg) if follow else audit(pid, self.pkg)
                stdout, stderr = p.communicate(timeout=12)
            except BaseException:
                p.kill()
                stdout, stderr = p.communicate()
                self.raw("stderr", stderr)
                self.raw("stdout", first + stdout)
                raise
        self.streams(p.returncode, first + stdout, stderr)
        value = json.loads(first)
        if follow:
            assert observed == self.report["isolation"]
            assert len(value["chains"]) == 2
            for chain in value["chains"]:
                assert chain["status"] == "ready" and chain["pairing"]["matched"] == 100
                assert [chain[k] for k in ("first", "latest", "retained", "tree_count")] == [10000, 99000, 90, 100]
            self.finish(matched=[100, 100], retained=[90, 90], signal="SIGINT")
        else:
            assert not stdout and value["ok"]
            catalog = value["result"]
            assert catalog["version"] == "0.0.1" and catalog["protocol"] == 1
            self.report["isolation"] = observed
            self.finish(protocol=catalog["protocol"], version=catalog["version"], eof=True)

    def tui(self, argv, reference=None, *, monitor=False):
        # pyte is loaded by the outer driver only. Neither Python nor this
        # module is mounted in the tested namespace.
        if monitor:
            self.case("readme-tui-monitor", argv,
                      "Two chains, all numeric columns, 90 retained in each, terminal restoration")
        else:
            self.case("tui" if reference is None else "readme-tui", argv,
                      "Real PTY help and replay keys, clean terminal restoration" if reference is None
                      else "Real PTY preview, replay, export identical to trace config CLI")
        if str(ROOT / ".local/python") not in sys.path:
            sys.path.insert(0, str(ROOT / ".local/python"))
        import pyte
        events, raw = [], bytearray()
        self.row.update(terminal=[134, 39], events=events)
        screen = pyte.Screen(134, 39)
        parser = pyte.ByteStream(screen)
        master, slave = pty.openpty()
        before = termios.tcgetattr(slave)
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 39, 134, 0, 0))

        def read():
            if select.select([master], [], [], .05)[0]:
                data = os.read(master, 65536)
                parser.feed(data)
                raw.extend(data)

        def until(text, keys=b""):
            if keys:
                os.write(master, keys)
            deadline = time.monotonic() + 10
            while time.monotonic() < deadline:
                frame = "\n".join(s.rstrip() for s in screen.display)
                if text in frame:
                    key = f"frame-{len(events):02}.txt"
                    self.raw(key, frame.encode())
                    events.append(dict(keys=keys.decode(), match=text, frame=key))
                    return frame
                read()
                if p.poll() is not None:
                    break
            raise TimeoutError("terminal frame did not match")

        try:
            p = sp.Popen(self.base + ["--", *argv], env=HOST, stdin=slave, stdout=slave, stderr=slave)
            try:
                until("Sophy")
                if monitor:
                    frame = until("Watching")
                    assert "Results · 2 chains" in frame and "2 parameters" in frame
                    assert all(f in frame for f in ("numMuts", "likelihood_really_logG"))
                    for chain in (1, 2):
                        assert re.search(rf"\b{chain}\s+ready\s+100\s+90\s+99000\s+99000\b", frame)
                    until("Choose parameters", b"v")
                    columns = until("likelihood_really_logG")
                    assert "All columns" in columns and "numMuts" in columns and columns.count("[*]") == 2
                    until("Results · 2 chains", b"\x1b")
                    until("Replay ·", b"!")
                    replay = until("a.log b.log")
                    assert "sophy monitor" in replay and "--cutoffs=" in replay
                elif reference is None:
                    until("WORKSPACE", b"?")
                    until("PARAMETERS")
                    until("Replay ·", b"!")
                else:
                    until("Ready ·")
                    until("Replay ·", b"!")
                    until("sophy trace")
                    until("Results ·", b"!")
                    until("output ›", b"o")
                    until("Destination", b"tui.json\r")
                    assert not (self.pkg / "tui.json").exists()
                    until("Exported ·", b"x")
                    data = (self.pkg / "tui.json").read_bytes()
                    self.raw("tui.json", data)
                    assert data == reference
                os.write(master, b"q")
                end = time.monotonic() + 5
                while p.poll() is None and time.monotonic() < end:
                    read()
                assert p.wait(timeout=1) == 0
                while select.select([master], [], [], 0)[0]:
                    read()
                assert termios.tcgetattr(slave) == before
            finally:
                if p.poll() is None:
                    p.kill()
                    p.wait()
                self.row["exit"] = p.returncode
                self.raw("tty.bin", raw)
        finally:
            os.close(slave)
            os.close(master)
        self.finish(exit_key="q", restored=True, compared_to_cli=reference is not None)

    def commands(self):
        version = self.cli("version", ["sophy", "--version"], "Exact version 0.0.1")
        assert version.strip() == b"sophy 0.0.1"
        self.finish(version=version.decode().strip())
        help_text = self.cli("help", ["./bin/sophy", "--help"], "Every top-level command represented")
        commands = help_text.decode().split("Commands:\n")[1].split("\n\n")[0]
        found = [line.split()[0] for line in commands.splitlines()]
        assert sorted(found) == sorted([*COMMANDS, "help"])
        self.finish(commands=found)
        for action in COMMANDS:
            data = self.cli("help-" + action, ["sophy", action, "--help"], "Help and usage for " + action)
            assert f"Usage: sophy {action}".encode() in data
            self.finish(usage=action)
        data = self.cli("subcommand-help", ["sophy", "help", "trace"], "Help dispatch to trace")
        assert b"Usage: sophy trace" in data
        self.finish(usage="trace")
        for shell in ("bash", "elvish", "fish", "powershell", "zsh"):
            data = self.cli("completion-" + shell, ["sophy", "completion", shell],
                            "Completion script names the program and every scientific command")
            assert all(k.encode() in data for k in ("sophy", *ACTIONS))
            self.finish(shell=shell, actions=len(ACTIONS))
        self.live()
        self.tui(["./bin/sophy", "tui"])
        self.tui(["./bin/sophy", "tui", "--action", "monitor", "a.log", "b.log"], monitor=True)

    def configs(self):
        for action in ACTIONS:
            config = f"docs/examples/{action}.json"
            data = self.cli("config-" + action, ["sophy", action, "--config", config],
                            "Reproduce the shipped request and independently known fixture values")
            v = json.loads(data)
            if action == "analyse":
                assert len(v) == 1 and v[0]["count"] == 4
                assert v[0]["median"] == 2 and v[0]["hpd95"] == [1, 100]
                self.finish(median=2, hpd95=[1, 100])
            elif action == "trace":
                assert len(v) == 1 and v[0]["count"] == 10 and v[0]["mean"] == 14.5
                assert v[0]["preview"][0]["points"] == [[i*1000, x] for i, x in enumerate([*range(1,10),100])]
                self.trace = data
                self.finish(retained=10, mean=14.5, points=10)
            elif action == "combine":
                assert v["total"] == 103 and [r["retained"] for r in v["chains"]] == [13, 90]
                self.finish(retained=[13,90])
            elif action == "annotate":
                actual = {"".join(sorted(r["clade"])): [r["count"], r["total"], r["support"], r["mean"],
                          r["ca"], int(r["on_mcc"])] for r in v}
                with (self.pkg / "tests/fixtures/expected-trees.tsv").open() as f:
                    expected = {r[0]: list(map(float, r[1:])) for r in list(csv.reader(f, delimiter="\t"))[1:]}
                assert actual == expected and len(v) == len(expected) == 5
                self.finish(clades=actual)
            elif action == "treetrace":
                assert v["pairs"] == 10 and v["distinct_rf_topologies"] == 2
                assert next(r for r in v["clades"] if sorted(r["clade"]) == ["A","B"])["count"] == [2,1]
                self.finish(pairs=10, distinct=2, ab_count=[2,1])
            elif action == "demography":
                points = v[0]["points"]
                assert len(points) == 7 and all(x["mean"] == 14.5 and x["median"] == 5.5 for x in points)
                self.finish(points=7, mean=14.5, median=5.5)
            elif action == "monitor":
                assert [r["retained"] for r in v["chains"]] == [10,20]
                assert [r["latest"] for r in v["chains"]] == [9000,19000]
                assert all(r["error"] is None for r in v["chains"])
                self.finish(retained=[10,20], latest=[9000,19000])
        replay = self.cli("config-save", ["sophy", "trace", "--config", "docs/examples/trace.json",
                                         "--save-config", "run.json"], "Saving a request leaves results unchanged")
        assert replay == self.trace
        self.raw("run.json", (self.pkg / "run.json").read_bytes())
        self.finish(identical=True)
        replay = self.cli("config-replay", ["sophy", "trace", "--config", "run.json"],
                          "Replay the saved request byte for byte")
        assert replay == self.trace
        self.finish(identical=True)

    def generated(self, name):
        data = (self.pkg / name).read_bytes()
        self.raw(name, data)
        return data

    def example(self, argv):
        action = argv[1]
        if action == "tui":
            self.tui(argv, self.trace)
        elif action == "monitor":
            self.live(argv)
        elif action == "analyse" and "--input-format" not in argv:
            for mode, median, hpd in (("beastx", 2, [1,100]), ("beast2", 3, [1,3])):
                test = [mode if s == "beastx" else s for s in argv]
                raw = self.cli("readme-" + mode, test, "Four samples, documented compatibility median and HPD")
                row, = json.loads(raw)
                assert (row["count"], row["median"], row["hpd95"]) == (4, median, hpd)
                self.finish(count=4, median=median, hpd95=hpd)
        elif action == "analyse":
            raw = self.cli("readme-analysis", argv, "Delphy TSV, two parameters in each of two chains")
            rows = table(raw)
            assert sorted((r["chain"], r["column"]) for r in rows) == [
                (k, field) for k in ("1","2") for field in ("likelihood_really_logG","numMuts")]
            assert all(r["retained"] == "90" and r["first_state"] == "10000" for r in rows)
            self.finish(rows=len(rows), retained=90)
        elif action == "trace":
            self.cli("readme-trace", argv, "Two 90-point series plus reusable request, PDF, SVG and plot data")
            config = json.loads(self.generated("trace.json"))
            assert config["inputs"] == ["a.log", "b.log"] and config["input_format"] == "delphy"
            result = json.loads(self.generated("trace-results.json"))
            assert [(v["column"],v["chain"],v["count"]) for v in result] == [("numMuts",1,90),("numMuts",2,90)]
            points = table(self.generated("mutations.tsv"))
            assert [(int(v["chain"]), int(v["state"]), float(v["y"])) for v in points] == [
                (c+1, i*1000, (i+c)%13+7) for c in (0,1) for i in range(10,100)]
            pdf = self.generated("mutations.pdf")
            assert pdf.startswith(b"%PDF-") and pdf.rstrip().endswith(b"%%EOF")
            svg = ET.fromstring(self.generated("mutations.svg"))
            assert svg.tag.endswith("}svg") and svg.findall(".//{*}path")
            self.finish(chains=2, points=len(points), svg_paths=len(svg.findall(".//{*}path")), pdf_bytes=len(pdf))
        elif action == "combine" and "--preview" in argv:
            data = self.cli("readme-combine", argv, "Global 10%, chain 2 overridden to 50 samples")
            value = json.loads(data)
            assert value["total"] == 140
            assert [(c["burned"], c["retained"]) for c in value["chains"]] == [(10,90), (50,50)]
            self.finish(retained=[90,50], total=140)
        elif action == "combine":
            self.cli("readme-trees", argv, "All 180 source states and output states match their origins")
            rows = table(self.generated("origins.tsv"))
            actual = [tuple(int(r[k]) for k in ("chain","index","state","output_state")) for r in rows]
            assert actual == [(c+1,i,i*1000,90*c+i-10) for c in (0,1) for i in range(10,100)]
            states = re.findall(rb"(?m)^tree STATE_(\d+) =", self.generated("merged.trees"))
            assert list(map(int, states)) == list(range(180))
            self.finish(mapped=len(rows), first=0, last=179)
        elif action == "annotate":
            external = "--external" in argv
            mode, output, summary, n, support, heights = (
                ("external","ca.tree","external.json",5,.6,"ca") if external
                else ("fixed","result.tree","selection.json",90,1.0,"mean"))
            self.cli("readme-" + mode, argv, "Verify branch support, topology and height method")
            info = json.loads(self.generated(summary))
            assert info["settings"][mode] and info["settings"]["heights"] == heights
            assert (info["samples"], info["leaves"], info["weakest_internal_support"]) == (n,4,support)
            tree = self.generated(output)
            assert tree.startswith(b"#NEXUS") and b"tree TREE1" in tree
            assert (b"CAheight_mean=3.2" if external else b"posterior=1.0") in tree
            assert not any((self.pkg / "scratch").iterdir())
            self.finish(mode=mode, samples=n, support=support, leaves=4, heights=heights, temp_files=0)
        else:
            raise AssertionError("README example has no verifier")

    def readme(self):
        doc = (self.pkg / "docs/README.md").read_text()
        blocks = re.findall(r"^```(?:sh|bash)\n(.*?)^```", doc, re.M | re.S)
        # Accept the documented PATH assignment but do not run arbitrary shell
        # code. In the empty namespace the old PATH contributes no directories.
        lines = [line.strip() for block in blocks for line in block.replace("\\\n"," ").splitlines()
                 if line.strip() and not line.strip().startswith("#")]
        assert lines.pop(0) == 'export PATH="$PWD/bin:$PATH"'
        self.report["readme"] = dict(path=ENV["PATH"], examples=[], shell_blocks=len(blocks))
        for line in lines:
            argv = shlex.split(line)
            assert argv[0] == "sophy"
            if argv != ["sophy", "--version"]:
                self.example(argv)
            self.report["readme"]["examples"].append(argv)
        self.report["phase"] = "README coverage"
        done = {tuple(row["argv"]): row["id"] for row in self.report["cases"] if row["status"] == "PASS"}
        inline = [shlex.split(cmd) for cmd in re.findall(r"`((?:\./bin/)?sophy [^`\n]+)`", doc)]
        for argv in [*inline, *self.report["readme"]["examples"]]:
            assert tuple(argv) in done, "README command did not run"
        required = {"version","readme-tui","readme-tui-monitor","readme-beastx","readme-beast2","readme-analysis",
                    "readme-trace","readme-monitor","readme-combine","readme-trees","readme-fixed","readme-external"}
        assert required <= set(done.values())
        self.report["readme"]["inline"] = inline


def table(data):
    return list(csv.DictReader(io.StringIO(data.decode()), delimiter="\t"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    src, out = args.archive.resolve(), args.out.resolve()
    if not __debug__:
        parser.error("run without Python -O")
    if not src.is_file() or ROOT not in src.parents:
        parser.error("choose a local Linux release under the project")
    if ROOT not in out.parents or out.exists() or ".sophy" in out.parts:
        parser.error("choose a new output directory under the project")
    out.mkdir(mode=0o700, parents=True)
    report = dict(status="FAIL", phase="environment", cases=[], scope="Linux x86_64 CLI and TUI",
                  requirements=["QA-08","QA-09"], archive_sha256=sha(src), driver_sha256=sha(Path(__file__)),
                  command=["python3","tools/unpacked_check.py","--archive",str(src.relative_to(ROOT)),
                           "--out",str(out.relative_to(ROOT))])
    try:
        assert platform.system() == "Linux" and platform.machine() == "x86_64"
        report["environment"] = dict(kernel=platform.release(), architecture=platform.machine(),
            driver_python=platform.python_version(),
            bubblewrap=sp.check_output([BWRAP, "--version"], env=HOST, text=True).strip())
        report["phase"] = "safe extraction"
        (ROOT / "scratch").mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=ROOT / "scratch", prefix="unpacked-") as tmp:
            pkg, inventory, private = extract(src, Path(tmp))
            save(out / "inventory.json", inventory)
            report.update(inventory_sha256=sha(out / "inventory.json"), members=len(inventory),
                          inventory=str((out / "inventory.json").relative_to(ROOT)),
                          cli_sha256=inventory["bin/sophy"]["sha256"],
                          desktop_sha256=inventory["bin/sophy-desktop"]["sha256"],
                          readme_sha256=inventory["docs/README.md"]["sha256"])
            report["phase"] = "synthetic files"
            inputs = report["synthetic_inputs"] = fixtures(pkg)
            suite = Checks(pkg, out, report)
            suite.commands()
            suite.configs()
            suite.readme()
            report["phase"] = "unchanged inputs"
            assert all(sha(pkg / k) == v for k, v in inputs.items())
            assert all(sha(pkg / k) == v["sha256"] for k, v in inventory.items())
            assert sha(src) == report["archive_sha256"]
            assert all(row["status"] == "PASS" for row in report["cases"])
            report["runtime"] = "PASS"
            report["phase"] = "private build paths"
            report["private_path_members"] = private
            assert not private, "package contains local build paths"
            assert all(not item.get("withheld") for case in report["cases"]
                       for item in case.values() if isinstance(item, dict))
        report.update(status="PASS", phase="complete")
    except Exception as error:
        report.update(error_type=type(error).__name__, error_line=last_line(error))
    finally:
        report["passed"] = sum(case["status"] == "PASS" for case in report["cases"])
        save(out / "summary.json", report)
    print(json.dumps({k: report[k] for k in ("status","phase","passed","error_type","error_line") if k in report}))
    return int(report["status"] != "PASS")


def last_line(error):
    frame = error.__traceback__
    while frame.tb_next and frame.tb_next.tb_frame.f_code.co_filename == __file__:
        frame = frame.tb_next
    return frame.tb_lineno


if __name__ == "__main__":
    sys.exit(main())
