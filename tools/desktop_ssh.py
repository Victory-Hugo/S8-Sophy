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

from desktop_controls import trace_tab, verify_rail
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


def private_screen(app, root, name):
    visible = app.eval("[document.body.innerText,...Array.from(document.querySelectorAll('input,textarea'),x=>x.value)].join('\\n')")
    require(not any(marker in visible for marker in ("/home/", "/Users/", str(root), str(ROOT))),
            "private path on " + name + " screen")
    app.shot(name)


def remote_trace(app, root, client, peer, report):
    """The client and server have different synthetic logs at the same relative path."""
    report["phase"] = "server paths"
    app.click('.sp-brand[data-screen=Dashboard]')
    app.wait("document.querySelector('button[aria-label=\"Enter server paths\"]')")
    app.click('button[aria-label="Enter server paths"]')
    app.wait('document.querySelector("textarea")')
    app.type('textarea[aria-label="File paths"]', "remote.log")
    app.button("Import")
    report["phase"] = "remote inspection"
    app.wait("document.querySelectorAll('.review-file').length===1")
    hint = app.eval("document.querySelector('.review-file .hint').textContent")
    require(app.eval("document.querySelector('.review-file select').value") == "logs" and
            all(token in hint for token in ("BEAST X-style", "2 parameters", "20 records",
                                           "State 9007199254740993 – 9007199254759993")),
            "inspection used another input or rounded states")
    app.wait("[...document.querySelectorAll('button')].some(b=>b.textContent==='Import files'&&!b.disabled)")
    app.button("Import files")
    report["phase"] = "remote trace statistics"
    trace_tab(app)
    app.wait("""!document.querySelector('[role=dialog]') &&
        document.querySelectorAll('#rows tr').length===1 && document.querySelector('#traces svg') &&
        document.querySelector('#mean') && !document.querySelector('button[aria-label=Export]').disabled &&
        document.querySelector('#traceHeading')?.dataset.column==='signal'""")
    app.wait("document.querySelectorAll('#parameterList [data-ess]').length===2")
    names = app.eval("Array.from(document.querySelectorAll('#parameterList [data-column]'), x=>x.dataset.column)")
    require(names == ["signal", "weight"], "wrong server parameters")
    require(app.eval("document.querySelector('#rows [data-field=retained]').dataset.value") == "18"
            and float(app.eval("document.querySelector('#mean').dataset.value")) == 10.625,
            "wrong remote statistics")
    report["phase"] = "remote sampling details"
    app.click("#detail")
    app.wait("document.querySelector('#analysis').dataset.detail==='open'")
    app.wait("document.querySelector('#more').getBoundingClientRect().height > 100 && "
             "document.querySelector('#more').getAnimations().length===0")
    app.button("Sampling")
    app.wait("document.querySelector('#rows [data-field=first_state]')")
    states = app.eval("['first_state','last_state'].map(f=>document.querySelector('#rows [data-field='+f+']').textContent)")
    require(states == ["9007199254742993", "9007199254759993"], "rounded retained states")
    private_screen(app, root, "remote-trace")
    report["phase"] = "remote publish controls"
    name = "remote-trace.json"
    dest = peer.work / name
    require(not dest.exists(), "preview wrote trace")
    app.button("Export")
    app.wait('document.querySelector("[role=dialog] input")')
    app.type('input[aria-label="Primary output"]', name)
    app.button("Write files")
    app.wait('document.querySelector("[role=dialog]")?.textContent.includes("Export complete")')
    app.button("Done")
    app.wait("!document.querySelector('[role=dialog]')")
    require(dest.is_file() and not (client / name).exists(), "wrong trace destination")
    rows = json.loads(dest.read_bytes())
    view = rows[0]["workspace"]
    require(len(rows) == 1 and rows[0]["column"] == "signal" and rows[0]["retained"] == 18
            and rows[0]["mean"] == view["summary"]["mean"] == 10.625
            and [view["first_retained_state"], view["last_retained_state"]] == states,
            "published data differs from the selected remote workspace")
    report["trace"] = dict(columns=names, retained=18, mean=10.625, states=states, sha256=digest(dest))
    app.click('nav [data-screen=Settings]')
    app.wait("document.querySelector('.engine-name')?.textContent === 'sophy-test@isolated'")


def columns_during_watch(app, task, columns):
    start = {"op": "columns_start", "task": task, "search": "SIG"}
    old = app.rpc(start)["id"]
    new = app.rpc(start)["id"]
    for op in ("columns_poll", "columns_cancel"):
        rejected(app, {"op": op, "id": old}, "stale column job ID")
    end = time.monotonic() + 8
    while time.monotonic() < end:
        response = app.rpc({"op": "columns_poll", "id": new})
        if response["status"] == "ready":
            break
        require(response["status"] == "running", "remote column job failed")
        time.sleep(.025)
    else:
        raise TimeoutError("remote column job timed out")
    require(response["result"] == columns and columns["indexes"] == [0], "remote columns changed")
    require(app.rpc({"op": "columns_cancel", "id": new})["cancelled"], "remote column cancel failed")
    cancelled = app.rpc({"op": "columns_poll", "id": new})
    require(cancelled["status"] == "cancelled" and cancelled["result"] is None,
            "cancelled header still available")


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
            app.do('/window/rect', {'width': 1440, 'height': 900})
            app.wait("innerWidth===1440 && innerHeight===900")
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
            app.click('nav [data-screen=Settings]')
            selector = '[placeholder="Alias or user@host"]'
            app.wait("document.querySelector('[placeholder=\"Alias or user@host\"]')")
            app.type(selector, peer.host)
            app.button("Connect via SSH")
            app.wait("document.querySelector('.engine-name')?.textContent === 'sophy-test@isolated'")
            app.wait("!document.querySelector('[role=dialog]')")
            private_screen(app, root, "connected")
            report["phase"] = "catalog"
            info = app.rpc({"op": "catalog"})
            require(info["version"] == "0.0.1" and info["protocol"] == 1, "wrong protocol")
            report.update(version=info["version"], protocol=info["protocol"])
            remote_trace(app, root, client, peer, report)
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
            watch = {"action": "monitor", "inputs": ["remote.log"], "columns": ["signal"],
                     "burnin": {"samples": 0}, "options": {"interval-ms": "25", "curve-points": "5"}}
            job = app.rpc({"op": "start", "mode": "watch", "task": watch})
            wait_job(app, job, "watching")
            report["phase"] = "columns during watch"
            columns_during_watch(app, task, columns)
            require(app.rpc({"op": "poll", "id": job["id"]})["status"] == "watching",
                    "column lookup replaced the active monitor")
            report["columns_independent"] = True
            report["phase"] = "watch history"
            page = app.rpc({"op": "page", "id": job["id"], "index": 0})["data"]
            history = [point["state"] for point in page["parameters"][0]["history"]]
            require(history == [str(9007199254740993 + 1000 * i) for i in range(3, 20, 4)]
                    and history[-1] == page["chains"][0]["latest"], "watch rounded states")
            report["history_states"] = history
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
            require({"catalog", "columns", "poll", "page", "start", "cancel", "publish",
                     "inspect_start", "columns_start", "columns_poll", "columns_cancel"} <= set(proof["calls"]),
                    "missing remote operations")
            require(not {"open_project", "save_project", "connect", "disconnect"}.intersection(proof["calls"]),
                    "local operation forwarded")
            report["server"] = proof
            shutil.copyfile(root / "local/connected.png", out / "connected.png")
            report["screen_sha256"] = digest(out / "connected.png")
            shutil.copyfile(root / "local/remote-trace.png", out / "remote-trace.png")
            report["trace_screen_sha256"] = digest(out / "remote-trace.png")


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
