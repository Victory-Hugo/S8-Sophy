// Compiled only by tools/ssh_check.py in an isolated, temporary Cargo workspace.
pub mod transport {

    pub fn fixture(mode: &str) -> Result<Remote> {
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.args(["fixture", mode]);
        let mut remote = Remote::start(cmd, "session@test-host", "~/bin/sophy")?;
        if matches!(mode, "blocked-read" | "blocked-write") {
            remote.timeout = Duration::from_millis(350);
        }
        Ok(remote)
    }

    pub fn loopback(config: &str) -> Result<Remote> {
        let mut ssh = system_ssh();
        ssh.args([
            "-F",
            config,
            "-o",
            "HostName=127.0.0.1",
            "-o",
            "ProxyCommand=none",
            "-o",
            "IdentityAgent=none",
            "-o",
            "IdentitiesOnly=yes",
        ]);
        Remote::start(ssh, "sophy-test@isolated", "sophy")
    }

    pub fn closed(remote: &Remote) -> bool {
        remote.jobs.is_none() && remote.child.is_none() && remote.threads.is_empty()
    }
    include!(env!("SOPHY_REMOTE_SOURCE"));
}

use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    time::{Duration, Instant},
};

fn fixture(mode: &str, args: &[String]) -> Result<()> {
    ensure!(args.ends_with(&[
        "--".into(),
        "session@test-host".into(),
        "~/bin/sophy worker --stdio".into()
    ]));
    match mode {
        "blocked-write" => std::thread::sleep(Duration::from_secs(15)),
        "unknown" => {
            io::stderr().write_all(&vec![b'X'; 1 << 20])?;
            eprintln!("PRIVATE_MARKER host key verification failed");
            return Ok(());
        }
        "auth" => {
            eprintln!("PRIVATE_MARKER Permission denied (publickey)");
            return Ok(());
        }
        _ => {}
    }
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line?;
        ensure!(line.len() <= 4 << 20);
        let request: Value = serde_json::from_str(&line)?;
        match mode {
            "blocked-read" => std::thread::sleep(Duration::from_secs(15)),
            "malformed" => writeln!(out, "PRIVATE_MARKER")?,
            "short" => write!(out, "{}", json!({"ok":true,"result":22}))?,
            "long" => out.write_all(&vec![b'x'; (8 << 20) + 1])?,
            "disconnect" => return Ok(()),
            "echo" => {
                let reply = if request["op"] == "refuse" {
                    json!({"ok":false,"error":"test business rejection"})
                } else {
                    json!({"ok":true,"result":{"echo":request,"pid":std::process::id()}})
                };
                writeln!(out, "{reply}")?;
                out.flush()?;
                continue;
            }
            _ => bail!("unexpected fixture"),
        }
        out.flush()?;
        return Ok(());
    }
    std::fs::write("fixture-eof", "closed")?;
    Ok(())
}

fn lost(mut remote: transport::Remote, request: &Value, expected: &str) -> Result<()> {
    let message = remote.call(request).unwrap_err().to_string();
    ensure!(
        message.contains(expected) && !message.contains("PRIVATE_MARKER"),
        "wrong diagnostic for {expected}"
    );
    ensure!(transport::closed(&remote), "child was not reaped");
    ensure!(
        remote
            .call(request)
            .unwrap_err()
            .to_string()
            .contains("Reconnect")
    );
    Ok(())
}

fn mock() -> Result<()> {
    for (mode, expected) in [
        ("auth", "authentication failed"),
        ("unknown", "untrusted"),
        ("malformed", "Invalid SSH"),
        ("short", "Invalid SSH"),
        ("long", "8 MiB"),
        ("disconnect", "connection closed"),
        ("blocked-read", "timed out"),
        ("blocked-write", "timed out"),
    ] {
        let remote = transport::fixture(mode)?;
        let request = if mode == "blocked-write" {
            Value::String("x".repeat((4 << 20) - 2))
        } else {
            json!({"op":"catalog"})
        };
        let start = Instant::now();
        lost(remote, &request, expected)?;
        ensure!(start.elapsed() < Duration::from_secs(6));
    }
    let mut worker = transport::fixture("echo")?;
    let request = json!({"nested":["行\n分隔", true, 9_007_199_254_740_993_i128]});
    let answer = worker.call(&request)?;
    ensure!(answer["echo"] == request);
    let err = worker.call(&json!({"op":"refuse"})).unwrap_err();
    ensure!(err.to_string() == "test business rejection");
    let big = Value::String("x".repeat((4 << 20) - 2));
    ensure!(worker.call(&big)?["echo"] == big);
    ensure!(
        worker
            .call(&Value::String("y".repeat(4 << 20)))
            .unwrap_err()
            .to_string()
            .contains("4 MiB")
    );
    ensure!(worker.call(&request)? == answer);
    drop(worker);
    ensure!(
        std::fs::read_to_string("fixture-eof")? == "closed",
        "no EOF"
    );
    println!("mock verified");
    Ok(())
}

fn wait(worker: &mut transport::Remote, id: &Value, expected: &str) -> Result<()> {
    let start = Instant::now();
    loop {
        let state = worker.call(&json!({"op":"poll","id":id}))?;
        if state["status"] == expected {
            return Ok(());
        }
        ensure!(state["status"] == "running", "unexpected task state");
        ensure!(start.elapsed() < Duration::from_secs(5), "task timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn workflow(worker: &mut transport::Remote, mut task: Value) -> Result<()> {
    task["threads"] = json!(1);
    task["action"] = json!("combine");
    task["format"] = json!("native");
    task["inputs"] = json!(["remote.log"]);
    task["output"] = json!("remote-output.log");
    task["burnin"] = json!({"states":"9007199254741993"});
    let columns = worker.call(&json!({"op":"columns","task":task,"search":"SIG"}))?;
    ensure!(columns["names"] == json!(["signal"]), "column search");
    let start = worker.call(&json!({"op":"start","mode":"preview","task":task}))?;
    let id = &start["id"];
    wait(worker, id, "ready")?;
    let page = worker.call(&json!({"op":"page","id":id,"index":0}))?;
    ensure!(page["data"]["total"] == 19, "preview count");
    ensure!(
        page["data"]["chains"][0]["first_state"] == "9007199254741993",
        "exact state"
    );
    let export = worker.call(&json!({"op":"start","mode":"export","task":task}))?;
    wait(worker, &export["id"], "written")?;
    ensure!(
        worker
            .call(&json!({"op":"page","id":id,"index":0}))
            .is_err()
    );

    task["action"] = json!("monitor");
    task["format"] = json!("json");
    task["output"] = Value::Null;
    task["options"] = json!({"interval-ms":"25"});
    let launch = json!({"op":"start","mode":"watch","task":task});
    let first = worker.call(&launch)?;
    wait(worker, &first["id"], "watching")?;
    let quit = worker.call(&json!({"op":"cancel","id":first["id"]}))?;
    ensure!(quit["cancelled"] == true);
    let active = worker.call(&launch)?;
    wait(worker, &active["id"], "watching")?;
    // Deliberately drop the SSH connection with this second watch active.
    Ok(())
}

fn real(config: &str, mode: &str) -> Result<()> {
    let mut worker = transport::loopback(config)?;
    let catalog = json!({"op":"catalog"});
    match mode {
        "unknown" => lost(worker, &catalog, "untrusted")?,
        "changed" => lost(worker, &catalog, "changed")?,
        "wrong-key" => lost(worker, &catalog, "authentication failed")?,
        "disconnect" => lost(worker, &catalog, "connection closed")?,
        "ok" => {
            let status = worker.call(&catalog)?;
            ensure!(status["version"] == "0.0.1" && status["protocol"] == 1);
            ensure!(worker.call(&json!({"op":"invalid-test"})).is_err());
            ensure!(worker.call(&catalog)? == status);
            workflow(&mut worker, status["defaults"].clone())?;
            drop(worker);
        }
        _ => bail!("invalid mode"),
    }
    println!("loopback {mode} verified");
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("fixture") => fixture(&args[2], &args[3..]),
        Some("mock") => mock(),
        Some("loopback") => real(&args[2], &args[3]),
        _ => bail!("invalid probe arguments"),
    }
}
