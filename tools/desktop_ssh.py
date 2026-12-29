#!/usr/bin/env python3
"""Drive the native Linux desktop against an isolated OpenSSH loopback worker."""
import argparse
import asyncio
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
import time

from desktop_driver import Native, Rejected
from ssh_check import ROOT, digest, loopback, private_file, require, ssh_versions


def rejected(app, request, token):
    try:
        app.rpc(request)
    except Rejected as err:
        require(token in str(err), "unexpected rejection")
        return
    raise RuntimeError("request unexpectedly accepted")


def wait_job(app, job, status):
    end = time.monotonic() + 8
    while time.monotonic() < end:
        reply = app.rpc({"op": "poll", "id": job["id"]})
        if reply["status"] == status:
            return
        require(reply["status"] == "running", "unexpected job state")
        time.sleep(.025)
    raise TimeoutError("worker did not finish")


def drive(exe, root, peer, report):
    client = root / "local"
    client.mkdir()
    (client / "scratch").mkdir()
    decoy = client / "remote.log"
    decoy.write_bytes(b"state\tlocal_only\n0\t-999.125\n1\t-998.125\n")
    decoy_sha = digest(decoy)
    config = root / "client config"
    old_dir, old_env = Path.cwd(), dict(os.environ)
    try:
        os.chdir(client)
        for name in ("SSH_AUTH_SOCK", "SSH_ASKPASS", "SSH_AGENT_PID", "SSH_CONNECTION"):
            os.environ.pop(name, None)
        os.environ["SOPHY_SSH_CONFIG"] = str(config)
        report["phase"] = "startup"
        with Native(exe, client) as app:
            report["phase"] = "configuration gate"
            # The missing -F path must fail first. An old binary or missing
            # launch variable rejects the invalid host before spawning SSH.
            request = {"op": "connect", "host": "-probe", "executable": peer.executable,
                       "SOPHY_SSH_CONFIG": str(peer.config), "config": str(peer.config)}
            rejected(app, request, "SOPHY_SSH_CONFIG")
            report["launch_environment_only"] = True
            report["phase"] = "unknown host"
            empty = root / "empty"
            private_file(empty, b"")
            private_file(config, peer.configuration(peer.identity, empty).encode())
            rejected(app, {**request, "host": peer.host}, "untrusted")
            require(not empty.read_bytes(), "unknown host was enrolled")
            report["unknown_rejected"] = True
            replacement = root / "verified"
            private_file(replacement, peer.config.read_bytes())
            replacement.replace(config)
            report["phase"] = "connect controls"
            app.click('nav [aria-label="Settings"]')
            selector = '[placeholder="Alias or user@host"]'
            app.wait("document.querySelector('[placeholder=\"Alias or user@host\"]')")
            app.type(selector, peer.host)
            app.button("Connect via SSH")
            app.wait("document.querySelector('.engine-name')?.textContent === 'sophy-test@isolated'")
            app.wait("!document.querySelector('[role=dialog]')")
            visible = app.eval("[document.body.innerText,...Array.from(document.querySelectorAll('input'),x=>x.value)].join('\\n')")
            require(not any(marker in visible for marker in ("/home/", "/Users/", str(root), str(ROOT))),
                    "private path on settings screen")
            app.shot("connected")
            report["phase"] = "catalog"
            info = app.rpc({"op": "catalog"})
            require(info["version"] == "0.0.1" and info["protocol"] == 1, "wrong protocol")
            report.update(version=info["version"], protocol=info["protocol"])
            task = {"action": "combine", "inputs": ["remote.log"], "format": "native", "threads": 1,
                    "burnin": {"states": "9007199254741993"}, "output": peer.export.name}
            report["phase"] = "columns"
            columns = app.rpc({"op": "columns", "task": task, "search": "SIG"})
            require(columns["names"] == ["signal"], "remote columns missing")
            report["phase"] = "preview"
            job = app.rpc({"op": "start", "mode": "preview", "task": task})
            wait_job(app, job, "ready")
            page = app.rpc({"op": "page", "id": job["id"], "index": 0})["data"]
            first = page["chains"][0]["first_state"]
            require(page["total"] == 19 and first == "9007199254741993", "preview mismatch")
            require(not peer.export.exists(), "preview published a result")
            report.update(first_state=first, retained=page["total"])
            report["phase"] = "export"
            job = app.rpc({"op": "start", "mode": "export", "task": task})
            wait_job(app, job, "written")
            require(peer.export.read_bytes() == peer.expected, "wrong export")
            require(not (client / peer.export.name).exists(), "export written on the client")
            report["export_sha256"] = digest(peer.export)
            report["phase"] = "local project"
            project = {"host": peer.host, "workspace": {"name": "isolated project"}}
            app.rpc({"op": "save_project", "path": "workspace.json", "project": project})
            saved = app.rpc({"op": "open_project", "path": "workspace.json"})
            require(saved == project and (client / "workspace.json").is_file()
                    and not (peer.work / "workspace.json").exists(), "project not local")
            report["project_local"] = True
            report["phase"] = "watch"
            watch = {"action": "monitor", "inputs": ["remote.log"], "options": {"interval-ms": "25"}}
            job = app.rpc({"op": "start", "mode": "watch", "task": watch})
            wait_job(app, job, "watching")
            reply = app.rpc({"op": "cancel", "id": job["id"]})
            require(reply["cancelled"] is True, "watch not cancelled")
            report["cancelled"] = True
            report["phase"] = "disconnect controls"
            app.button("Disconnect")
            app.wait("document.querySelector('.engine-name')?.textContent === 'This computer'")
            app.wait("!document.querySelector('[role=dialog]')")
            report["phase"] = "local recovery"
            local = app.rpc({"op": "columns", "task": task, "search": "local"})
            require(local["names"] == ["local_only"], "local session not restored")
            require(digest(decoy) == decoy_sha and digest(config) == digest(peer.config), "input changed")
            report["local_recovered"] = True
    finally:
        os.chdir(old_dir)
        os.environ.clear()
        os.environ.update(old_env)


async def run(exe, worker, out, report):
    (ROOT / "scratch").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT / "scratch", prefix="ssh-gui-") as folder:
        root = Path(folder)
        async with loopback(root, worker) as peer:
            await asyncio.to_thread(drive, exe, root, peer, report)
            report["phase"] = "worker EOF"
            proof = await peer.wait()
            require({"catalog", "columns", "poll", "page", "start", "cancel"} <= set(proof["calls"]),
                    "missing remote operations")
            require(not {"open_project", "save_project", "connect", "disconnect"}.intersection(proof["calls"]),
                    "local operation forwarded")
            report["server"] = proof
            shutil.copyfile(root / "local/connected.png", out / "connected.png")
            report["screen_sha256"] = digest(out / "connected.png")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=Path("bin/sophy-desktop"))
    parser.add_argument("--worker", type=Path, default=Path("bin/sophy"))
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    exe, worker, out = args.exe.resolve(), args.worker.resolve(), args.out.resolve()
    if ROOT not in out.parents or out.exists() or ".sophy" in out.parts:
        parser.error("choose a new output directory in this project")
    out.mkdir(parents=True, mode=0o700)
    report = {"status": "FAIL", "phase": "dependencies"}
    try:
        report.update(ssh_versions(), desktop_sha256=digest(exe), worker_sha256=digest(worker),
                      driver_sha256=digest(Path(__file__)), peer_sha256=digest(ROOT / "tools/ssh_check.py"))
        asyncio.run(run(exe, worker, out, report))
        require(digest(exe) == report["desktop_sha256"] and digest(worker) == report["worker_sha256"],
                "binaries changed")
        report.update(status="PASS", phase="complete")
    except Exception as error:
        report["error_type"] = type(error).__name__
    with (out / "summary.json").open("x", encoding="utf-8") as stream:
        json.dump(report, stream, indent=2)
        stream.write("\n")
    print(json.dumps({k: report[k] for k in ("status", "phase", "error_type") if k in report}))
    return int(report["status"] != "PASS")


if __name__ == "__main__":
    sys.exit(main())
