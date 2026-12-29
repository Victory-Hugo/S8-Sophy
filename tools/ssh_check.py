#!/usr/bin/env python3
"""Exercise the desktop transport with mock processes and an isolated SSH server.

Runs without a desktop build. Real SSH checks require OpenSSH, AsyncSSH and
a local Sophy worker. The ephemeral server listens on IPv4 loopback only, has
no operating-system accounts and accepts only the literal worker command.
"""

import argparse
import asyncio
import datetime as dt
from contextlib import asynccontextmanager, suppress
import hashlib
import json
import os
from pathlib import Path, PureWindowsPath
import shutil
import subprocess
import sys
import tempfile
import warnings

ROOT = Path(__file__).resolve().parents[1]
MODULE = ROOT / "apps/desktop/src-tauri/src/remote.rs"
PROBE = ROOT / "tools/ssh_probe.rs"
CARGO = """[workspace]
resolver = "3"

[package]
name = "sophy-ssh-probe"
version = "0.0.1"
edition = "2024"
publish = false

[dependencies]
anyhow = "1"
serde_json = { version = "1", features = ["arbitrary_precision", "float_roundtrip"] }
"""


def require(test, message):
    if not test:
        raise RuntimeError(message)


def digest(path):
    with path.open("rb") as stream:
        value = hashlib.sha256()
        for block in iter(lambda: stream.read(1 << 20), b""):
            value.update(block)
        return value.hexdigest()


def build(root):
    (root / "src").mkdir()
    (root / "Cargo.toml").write_text(CARGO)
    shutil.copyfile(PROBE, root / "src/main.rs")
    env = dict(os.environ, SOPHY_REMOTE_SOURCE=str(MODULE), CARGO_TARGET_DIR=str(root / "target"))
    for action in ["test", "build"]:
        run = subprocess.run(["cargo", action, "--offline", "--quiet"], cwd=root, env=env,
                             capture_output=True, timeout=180)
        require(run.returncode == 0, f"isolated cargo {action} failed")
        if action == "test":
            print(next(line.decode().strip() for line in run.stdout.splitlines()
                       if line.startswith(b"test result:")), flush=True)
    return root / "target/debug" / ("sophy-ssh-probe.exe" if os.name == "nt" else "sophy-ssh-probe")


def isolated(root):
    # Do not pass login credentials, desktop variables or an agent socket to
    # either child. OpenSSH additionally gets -F with an isolated configuration.
    retained = ("PATH", "SystemRoot", "WINDIR", "COMSPEC", "PATHEXT", "LD_LIBRARY_PATH")
    env = {k: os.environ[k] for k in retained if k in os.environ}
    for key in ["HOME", "USERPROFILE", "TMP", "TEMP", "TMPDIR", "XDG_CONFIG_HOME"]:
        env[key] = str(root)
    return env


def ssh_versions():
    # Distro dependency warnings can contain absolute user paths.
    with warnings.catch_warnings(record=True) as alerts:
        import asyncssh
        import cryptography
    return {"asyncssh": asyncssh.__version__, "cryptography": cryptography.__version__,
            "import_warnings": [w.category.__name__ for w in alerts]}


def private_file(path, data):
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "wb") as stream:
        stream.write(data)


class Loopback:
    """A one-session test peer. Paths and private key bytes must stay out of evidence."""
    host = "sophy-test@isolated"
    executable = "sophy"

    def __init__(self, root, worker, mode):
        self.worker = worker
        self.work = root / "server"
        self.work.mkdir()
        self.mode = mode
        self.config = root / "ssh-config"
        self.identity = root / "identity"
        self.trust = root / "known_hosts"
        self.export = self.work / "remote-output.log"
        self.port = None
        self.report = {"mode": mode, "sessions": 0, "calls": [], "eof": False}
        self.done = asyncio.Event()
        self.errors = []
        self.connections = set()
        self.handlers = set()
        header = "state\tsignal\tweight\n"
        rows = [f"{9007199254740993 + i * 1000}\t{i}.125\t{i % 3}\n" for i in range(20)]
        self.source = self.work / "remote.log"
        self.source.write_bytes((header + "".join(rows)).encode())
        self.expected = (header + "".join(rows[1:])).encode()

    def configuration(self, identity, trust):
        """Generate a config for an isolated client, including Windows native paths."""
        def safe(path):
            text = str(path).replace("\\", "/")
            require(Path(text).is_absolute() or PureWindowsPath(text).is_absolute(),
                    "the client needs absolute file paths")
            require(not any(c in text for c in '"\r\n\x00%$'), "unsafe isolated SSH path")
            return text

        # Keep *every* name on this single ephemeral loopback port, including
        # an accidentally mistyped test alias. Never consult real identities.
        return f"""Host *
    HostName 127.0.0.1
    User sophy-test
    Port {self.port}
    IdentityAgent none
    IdentityFile "{safe(identity)}"
    IdentitiesOnly yes
    GlobalKnownHostsFile none
    UserKnownHostsFile "{safe(trust)}"
    StrictHostKeyChecking yes
    UpdateHostKeys no
    CanonicalizeHostname no
    ProxyCommand none
    BatchMode yes
"""

    def fingerprints(self):
        return tuple(digest(path) for path in (self.config, self.trust, self.identity, self.source))

    async def serve(self, process):
        task = asyncio.current_task()
        self.handlers.add(task)
        proc = None
        try:
            require(process.command == "sophy worker --stdio", "command mismatch")
            require(self.mode in ("ok", "disconnect"), "unauthorized request reached worker")
            self.report["sessions"] += 1
            require(self.report["sessions"] == 1, "unexpected new connection")
            if self.mode == "disconnect":
                await asyncio.wait_for(process.stdin.readline(), 15)
                process.exit(1)
                return
            env = isolated(self.work)
            # Catalog defaults can be rendered in a screenshot. Keep the
            # worker's scratch setting relative to its private working folder.
            env.update(TMP=".", TEMP=".", TMPDIR=".")
            proc = await asyncio.create_subprocess_exec(
                self.worker, "worker", "--stdio", cwd=self.work, env=env,
                stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
                stderr=asyncio.subprocess.DEVNULL, limit=(8 << 20) + 2)
            while True:
                line = await asyncio.wait_for(process.stdin.readline(), 60)
                if not line:
                    break
                request = json.loads(line)
                self.report["calls"].append(request["op"])
                if request.get("mode") == "export":
                    require(not self.export.exists(), "preview wrote the destination")
                proc.stdin.write(line)
                await proc.stdin.drain()
                reply = await asyncio.wait_for(proc.stdout.readline(), 15)
                require(reply.endswith(b"\n"), "worker returned a partial reply")
                process.stdout.write(reply)
                await process.stdout.drain()
            proc.stdin.close()
            require(await asyncio.wait_for(proc.wait(), 5) == 0, "worker did not shut down")
            self.report["eof"] = True
            process.exit(0)
        except Exception as err:
            self.errors.append(type(err).__name__)
            with suppress(Exception):
                process.exit(1)
        finally:
            if proc and proc.returncode is None:
                with suppress(ProcessLookupError):
                    proc.kill()
                await proc.wait()
            self.handlers.discard(task)
            self.done.set()

    async def wait(self):
        """Call after the client disconnects. Returns only the safe session summary."""
        if self.mode in ("ok", "disconnect"):
            await asyncio.wait_for(self.done.wait(), 8)
            require(self.report["sessions"] == 1, "missing or duplicate worker session")
            require(self.report["eof"] == (self.mode == "ok"), "wrong worker exit state")
        else:
            require(self.report["sessions"] == 0, "unexpected worker authentication")
        require(not self.errors, f"worker session error: {self.errors}")
        require(self.before == self.fingerprints(), "test configuration or source changed")
        return {**self.report, "unchanged": True}


@asynccontextmanager
async def loopback(root, worker, mode="ok"):
    """Bind only 127.0.0.1. Inside the block, drive clients asynchronously or
    use asyncio.to_thread for a synchronous GUI driver. Await server.wait()
    after disconnecting. All server paths expire upon leaving the block.
    """
    ssh_versions()
    import asyncssh

    root, worker = Path(root).resolve(), Path(worker).resolve()
    require(mode in ("unknown", "changed", "wrong-key", "ok", "disconnect"), "invalid server mode")
    require(worker.is_file() and root.is_dir(), "missing local worker or isolated working directory")
    with tempfile.TemporaryDirectory(dir=root, prefix="loopback-") as name:
        peer = Loopback(Path(name), worker, mode)
        host = asyncssh.generate_private_key("ssh-ed25519")
        client = asyncssh.generate_private_key("ssh-ed25519")
        other = asyncssh.generate_private_key("ssh-ed25519")

        class Server(asyncssh.SSHServer):
            def connection_made(self, conn):
                self.conn = conn
                peer.connections.add(conn)

            def connection_lost(self, exc):
                peer.connections.discard(self.conn)

            def begin_auth(self, username):
                return True

            def public_key_auth_supported(self):
                return True

            def validate_public_key(self, username, key):
                return username == "sophy-test" and key.public_data == client.public_data

        listener = await asyncssh.create_server(
            Server, "127.0.0.1", 0, config=None, server_host_keys=[host], encoding=None,
            public_key_auth=True, password_auth=False, kbdint_auth=False,
            allow_pty=False, agent_forwarding=False, process_factory=peer.serve)
        try:
            address, peer.port = listener.sockets[0].getsockname()
            require(address == "127.0.0.1", "test server must be local")
            key = other if mode == "changed" else host
            record = f"[127.0.0.1]:{peer.port} ".encode() + key.export_public_key()
            private_file(peer.trust, record if mode != "unknown" else b"")
            identity = other if mode == "wrong-key" else client
            private_file(peer.identity, identity.export_private_key("openssh"))
            private_file(peer.config, peer.configuration(peer.identity, peer.trust).encode())
            peer.before = peer.fingerprints()
            yield peer
        finally:
            listener.close()
            await listener.wait_closed()
            for conn in list(peer.connections):
                conn.close()
            for task in list(peer.handlers):
                task.cancel()
            if peer.handlers:
                await asyncio.gather(*peer.handlers, return_exceptions=True)


async def exercise(root, probe, worker, report):
    report.update(ssh_versions(), worker_sha256=digest(worker))
    for number, mode in enumerate(["unknown", "changed", "wrong-key", "ok", "disconnect", "ok"], 1):
        async with loopback(root, worker, mode) as peer:
            child = await asyncio.create_subprocess_exec(
                probe, "loopback", peer.config, mode, cwd=root, env=isolated(root),
                stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE)
            try:
                stdout, stderr = await asyncio.wait_for(child.communicate(), 30)
            finally:
                if child.returncode is None:
                    child.kill()
                    await child.wait()
            if child.returncode:
                known = [b"untrusted", b"changed", b"authentication failed", b"connection closed",
                         b"worker unavailable", b"timed out", b"Invalid SSH", b"column search",
                         b"preview count", b"exact state", b"unexpected task state"]
                reason = next((s.decode() for s in known if s in stderr), "protocol")
                raise RuntimeError(f"loopback {mode} failed after {len(peer.report['calls'])} requests ({reason})")
            require(b"verified" in stdout, "missing verification")
            trial = await peer.wait()
            if mode == "ok":
                require(trial["calls"][:3] == ["catalog", "invalid-test", "catalog"],
                        "failed request interrupted the session")
                require(peer.export.read_bytes() == peer.expected, "remote export mismatch")
                require(not (root / peer.export.name).exists(), "export escaped remote job directory")
                require("cancel" in trial["calls"] and trial["calls"].count("start") == 4,
                        "missing watch and cancellation")
                trial.update(remote_retained=19, export_sha256=digest(peer.export),
                             exact_first_state="9007199254741993", eof_with_active_watch=True)
            report["loopback"].append(trial)
            print(f"{number}/6 loopback {mode} verified", flush=True)
    require(digest(worker) == report["worker_sha256"], "worker changed during verification")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--worker", type=Path, default=ROOT / "bin/sophy")
    parser.add_argument("--mock-only", action="store_true", help="Explicitly omit real SSH tests.")
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    if args.out:
        require(ROOT in args.out.resolve().parents and not args.out.exists(), "choose a fresh local output")
    scratch = ROOT / "scratch"
    scratch.mkdir(exist_ok=True)
    require(scratch.resolve().parent == ROOT, "scratch must be in the project")
    record = {"started": dt.datetime.now(dt.timezone.utc).isoformat(),
              "python": sys.version.split()[0],
              "module_sha256": digest(MODULE), "probe_sha256": digest(PROBE),
              "driver_sha256": digest(Path(__file__)), "loopback": []}
    with tempfile.TemporaryDirectory(dir=scratch, prefix="ssh-check-") as name:
        root = Path(name)
        probe = build(root)
        mock = subprocess.run([probe, "mock"], cwd=root, env=isolated(root), timeout=35, capture_output=True)
        require(mock.returncode == 0 and b"mock verified" in mock.stdout, "mock transport failed")
        print("mock verified", flush=True)
        record["mock"] = True
        if not args.mock_only:
            require(args.worker.is_file(), "provide an executable Sophy worker")
            version = subprocess.run(["ssh", "-V"], env=isolated(root), capture_output=True, check=True)
            record["openssh"] = (version.stdout + version.stderr).decode().strip().split(",")[0]
            asyncio.run(exercise(root, probe, args.worker.resolve(), record))
    record["finished"] = dt.datetime.now(dt.timezone.utc).isoformat()
    record["mode"] = "mock-only" if args.mock_only else "mock-and-loopback"
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        with args.out.open("x", encoding="utf-8") as stream:
            json.dump(record, stream, indent=2)
            stream.write("\n")
    print("verification complete:", record["mode"])


if __name__ == "__main__":
    try:
        main()
    except RuntimeError as error:
        sys.exit(str(error))
    except ImportError:
        sys.exit("Install AsyncSSH and cryptography for the isolated loopback test.")
    except Exception as error:
        sys.exit(f"SSH verification stopped ({type(error).__name__})")
