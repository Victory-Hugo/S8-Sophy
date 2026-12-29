#!/usr/bin/env python3
"""Exercise the desktop transport with mock processes and an isolated SSH server.

Runs without a desktop build. Real SSH checks require OpenSSH, AsyncSSH and
a local Sophy worker. The ephemeral server listens on IPv4 loopback only, has
no operating-system accounts and accepts only the literal worker command.
"""

import argparse
import asyncio
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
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


async def exercise(root, probe, worker, report):
    # Some distro combinations emit dependency warnings containing absolute
    # user paths at import. Keep their categories only.
    with warnings.catch_warnings(record=True) as alerts:
        import asyncssh
        import cryptography

    report.update(asyncssh=asyncssh.__version__, cryptography=cryptography.__version__,
                  import_warnings=[w.category.__name__ for w in alerts], worker_sha256=digest(worker))
    host = asyncssh.generate_private_key("ssh-ed25519")
    client = asyncssh.generate_private_key("ssh-ed25519")
    other = asyncssh.generate_private_key("ssh-ed25519")
    for name, key in [("allowed", client), ("wrong", other)]:
        fd = os.open(root / name, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, "wb") as stream:
            stream.write(key.export_private_key("openssh"))

    class Server(asyncssh.SSHServer):
        def begin_auth(self, username):
            return True

        def public_key_auth_supported(self):
            return True

        def validate_public_key(self, username, key):
            return username == "sophy-test" and key.public_data == client.public_data

    for number, mode in enumerate(["unknown", "changed", "wrong-key", "ok", "disconnect", "ok"], 1):
        work = root / f"worker-{number}"
        work.mkdir()
        header = "state\tsignal\tweight\n"
        rows = [f"{9007199254740993 + i * 1000}\t{i}.125\t{i % 3}\n" for i in range(20)]
        (work / "remote.log").write_bytes((header + "".join(rows)).encode())
        export = work / "remote-output.log"
        trial = {"mode": mode, "sessions": 0, "calls": [], "eof": False}
        done = asyncio.Event()
        errors = []

        async def serve(process):
            proc = None
            try:
                require(process.command == "sophy worker --stdio", "command mismatch")
                require(mode in ("ok", "disconnect"), "unauthorized request reached worker")
                trial["sessions"] += 1
                require(trial["sessions"] == 1, "unexpected new connection")
                if mode == "disconnect":
                    await process.stdin.readline()
                    process.exit(1)
                    return
                proc = await asyncio.create_subprocess_exec(
                    worker, "worker", "--stdio", cwd=work, env=isolated(work),
                    stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
                    stderr=asyncio.subprocess.DEVNULL, limit=(8 << 20) + 2)
                while True:
                    line = await asyncio.wait_for(process.stdin.readline(), 15)
                    if not line:
                        break
                    request = json.loads(line)
                    trial["calls"].append(request["op"])
                    if request.get("mode") == "export":
                        require(not export.exists(), "preview wrote the destination")
                    proc.stdin.write(line)
                    await proc.stdin.drain()
                    reply = await asyncio.wait_for(proc.stdout.readline(), 10)
                    require(reply.endswith(b"\n"), "worker returned a partial reply")
                    process.stdout.write(reply)
                    await process.stdout.drain()
                proc.stdin.close()
                require(await asyncio.wait_for(proc.wait(), 5) == 0, "worker did not shut down")
                trial["eof"] = True
                process.exit(0)
            except Exception as err:
                errors.append(type(err).__name__)
                process.exit(1)
            finally:
                if proc and proc.returncode is None:
                    proc.kill()
                    await proc.wait()
                done.set()

        server = await asyncssh.create_server(
            Server, "127.0.0.1", 0, config=None, server_host_keys=[host], encoding=None,
            public_key_auth=True, password_auth=False, kbdint_auth=False,
            allow_pty=False, agent_forwarding=False, process_factory=serve)
        try:
            address, port = server.sockets[0].getsockname()
            require(address == "127.0.0.1", "test server must be local")
            trust = root / "known_hosts"
            key = other if mode == "changed" else host
            record = f"[127.0.0.1]:{port} ".encode() + key.export_public_key()
            trust.write_bytes(record if mode != "unknown" else b"")
            config = root / "ssh-config"
            identity = root / ("wrong" if mode == "wrong-key" else "allowed")
            config.write_text(f"""Host isolated
    HostName 127.0.0.1
    Port {port}
    IdentityAgent none
    IdentityFile "{identity.as_posix()}"
    IdentitiesOnly yes
    GlobalKnownHostsFile none
    UserKnownHostsFile "{trust.as_posix()}"
    StrictHostKeyChecking yes
    UpdateHostKeys no
    CanonicalizeHostname no
    BatchMode yes
""")
            before = (digest(trust), digest(config))
            child = await asyncio.create_subprocess_exec(
                probe, "loopback", config, mode, cwd=root, env=isolated(root),
                stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE)
            try:
                stdout, stderr = await asyncio.wait_for(child.communicate(), 30)
            finally:
                if child.returncode is None:
                    child.kill()
                    await child.wait()
            require(before == (digest(trust), digest(config)), "OpenSSH changed a test configuration")
            if child.returncode:
                # The probe only prints fixed diagnostic codes on success. Never
                # persist raw stderr, private keys, user paths or socket names.
                known = [b"untrusted", b"changed", b"authentication failed", b"connection closed",
                         b"worker unavailable", b"timed out", b"Invalid SSH", b"column search",
                         b"preview count", b"exact state", b"unexpected task state"]
                reason = next((s.decode() for s in known if s in stderr), "protocol")
                raise RuntimeError(f"loopback {mode} failed after {len(trial['calls'])} requests ({reason}, {errors})")
            require(b"verified" in stdout, "missing verification")
            if mode in ("ok", "disconnect"):
                await asyncio.wait_for(done.wait(), 6)
                require(not errors and trial["sessions"] == 1, f"worker session error: {errors}")
            else:
                require(trial["sessions"] == 0, "unexpected worker authentication")
            if mode == "ok":
                require(trial["eof"] and trial["calls"][:3] == ["catalog", "invalid-test", "catalog"],
                        "failed request interrupted the session")
                require(export.read_bytes() == (header + "".join(rows[1:])).encode(), "remote export mismatch")
                require(not (root / export.name).exists(), "export escaped remote job directory")
                require("cancel" in trial["calls"] and trial["calls"].count("start") == 4,
                        "missing watch and cancellation")
                trial.update(remote_retained=19, export_sha256=digest(export),
                             exact_first_state="9007199254741993", eof_with_active_watch=True)
            report["loopback"].append(trial)
            print(f"{number}/6 loopback {mode} verified", flush=True)
        finally:
            server.close()
            await server.wait_closed()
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
