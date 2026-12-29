// One owned OpenSSH child per desktop connection. The desktop calls catalog
// immediately after connect and checks the worker's protocol and version.
use anyhow::{Result, anyhow, bail, ensure};
use serde_json::Value;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::Ipv6Addr,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const REQUEST_LIMIT: usize = 4 << 20;
const RESPONSE_LIMIT: usize = 8 << 20;
const START_TIMEOUT: Duration = Duration::from_secs(15);
const CALL_TIMEOUT: Duration = Duration::from_secs(45);
const CLOSED: &str = "SSH connection closed. Reconnect to the Sophy worker.";

fn component(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('-')
        && !text.ends_with('.')
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

fn destination(input: &str) -> Result<String> {
    const INVALID: &str =
        "Expected an SSH alias, host or user@host. Configure the port in OpenSSH.";
    ensure!(input.len() <= 512, INVALID);
    let (user, host) = if let Some((user, host)) = input.split_once('@') {
        ensure!(component(user) && !user.starts_with('.'), INVALID);
        (Some(user), host)
    } else {
        (None, input)
    };
    let address = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    let host = if address.parse::<Ipv6Addr>().is_ok() {
        address
    } else {
        ensure!(
            host.len() <= 253 && host.split('.').all(|s| component(s) && !s.ends_with('-')),
            INVALID
        );
        host
    };
    Ok(match user {
        Some(user) => format!("{user}@{host}"),
        None => host.to_owned(),
    })
}

// The SSH server passes this string to a shell. Only a single executable
// token is allowed, followed by two literal arguments. Never quote arbitrary
// command text or fall back to another command on connection failure.
fn worker_command(input: &str) -> Result<String> {
    const INVALID: &str =
        "Expected a Sophy executable path without spaces or shell syntax, e.g. ~/bin/sophy.";
    ensure!(input.len() <= 4096, INVALID);
    let drive = matches!(input.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic());
    let path = if drive {
        input.replace('\\', "/")
    } else {
        input.to_owned()
    };
    let rest = if drive {
        &path[3..]
    } else {
        path.strip_prefix("~/")
            .or_else(|| path.strip_prefix("./"))
            .or_else(|| path.strip_prefix('/'))
            .unwrap_or(&path)
    };
    ensure!(rest.split('/').all(component), INVALID);
    let name = rest.rsplit('/').next().unwrap_or_default();
    let name = name.strip_suffix(".exe").unwrap_or(name);
    ensure!(
        name == "sophy"
            || name
                .strip_prefix("sophy-")
                .is_some_and(|s| { component(s) && s.as_bytes()[0].is_ascii_alphanumeric() }),
        INVALID
    );
    Ok(format!("{path} worker --stdio"))
}

fn system_ssh() -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let system = std::env::var_os("SystemRoot")
            .map(|s| std::path::PathBuf::from(s).join(r"System32\OpenSSH\ssh.exe"))
            .filter(|p| p.is_absolute() && p.is_file());
        let mut ssh = Command::new(system.unwrap_or_else(|| "ssh.exe".into()));
        ssh.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        ssh
    }
    #[cfg(not(windows))]
    {
        let default = std::path::Path::new("/usr/bin/ssh");
        Command::new(if default.is_file() {
            "/usr/bin/ssh"
        } else {
            "ssh"
        })
    }
}

// Like a user's normal OpenSSH configuration, a -F file may contain commands.
// Its only source is the environment of the locally launched desktop process.
// Never accept this path from a project, a webview or a remote request.
fn local_config(ssh: &mut Command, path: Option<&std::ffi::OsStr>) -> Result<()> {
    if let Some(path) = path {
        let file = std::path::Path::new(path);
        ensure!(
            file.is_absolute() && file.is_file(),
            "SOPHY_SSH_CONFIG must be an absolute path to a trusted OpenSSH configuration file."
        );
        ssh.arg("-F").arg(file);
    }
    ssh.env_remove("SOPHY_SSH_CONFIG");
    Ok(())
}

fn configure(ssh: &mut Command, host: &str, executable: &str) -> Result<()> {
    let host = destination(host)?;
    let command = worker_command(executable)?;
    ssh.args(["-T", "-a", "-x"]);
    for setting in [
        // These options became available after some Windows OpenSSH builds.
        "IgnoreUnknown=ForkAfterAuthentication,StdinNull,SessionType,RemoteCommand",
        "ForkAfterAuthentication=no",
        "StdinNull=no",
        "SessionType=default",
        "RemoteCommand=none",
        "BatchMode=yes",
        "PreferredAuthentications=publickey",
        "PasswordAuthentication=no",
        "KbdInteractiveAuthentication=no",
        "NumberOfPasswordPrompts=0",
        "StrictHostKeyChecking=yes",
        "UpdateHostKeys=no",
        "CheckHostIP=no",
        "VerifyHostKeyDNS=no",
        "ControlMaster=no",
        "ControlPath=none",
        "ControlPersist=no",
        "ClearAllForwardings=yes",
        "PermitLocalCommand=no",
        "EscapeChar=none",
        "ConnectionAttempts=1",
        "ConnectTimeout=10",
        "ServerAliveInterval=15",
        "ServerAliveCountMax=2",
        "LogLevel=ERROR",
    ] {
        ssh.args(["-o", setting]);
    }
    ssh.arg("--")
        .arg(host)
        .arg(command)
        .env("LC_ALL", "C")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .env_remove("SSH_ASKPASS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Ok(())
}

// Keep only a classification. OpenSSH diagnostics can contain usernames,
// machine names, home directories, identities or details of proxy commands.
fn diagnostic(bytes: &[u8]) -> u8 {
    let text = String::from_utf8_lossy(bytes);
    if text.contains("host identification has changed") || text.contains("offending key") {
        6
    } else if text.contains("host key verification failed")
        || text.contains("requested strict checking")
        || text.contains("host key is known")
    {
        5
    } else if text.contains("permission denied") || text.contains("authentication failed") {
        4
    } else if text.contains("not found")
        || text.contains("not recognized")
        || text.contains("no such file")
    {
        3
    } else if text.contains("timed out") || text.contains("timeout") {
        2
    } else if text.contains("connection refused")
        || text.contains("could not resolve")
        || text.contains("unreachable")
        || text.contains("no route to host")
    {
        1
    } else {
        0
    }
}

fn drain(mut stderr: impl Read, hint: Arc<AtomicU8>) {
    let mut buf = [0_u8; 4096];
    let mut retained = 0;
    loop {
        let n = match stderr.read(&mut buf[retained..]) {
            Ok(0) => break,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
            Ok(n) => n + retained,
        };
        buf[..n].make_ascii_lowercase();
        hint.fetch_max(diagnostic(&buf[..n]), Ordering::Relaxed);
        retained = n.min(64);
        buf.copy_within(n - retained..n, 0);
    }
}

fn explanation(code: u8) -> &'static str {
    match code {
        6 => {
            "SSH host key changed. Stop and verify the new fingerprint with the server administrator."
        }
        5 => {
            "SSH host key is untrusted. Verify the fingerprint independently and register it in OpenSSH before reconnecting."
        }
        4 => {
            "SSH key authentication failed. Check the selected alias, identity and local SSH agent."
        }
        3 => "Remote Sophy worker unavailable. Check the executable path and installation.",
        2 => "SSH connection timed out. Check the network and reconnect.",
        1 => "SSH host unreachable. Check the alias, network, SSH service and port.",
        _ => CLOSED,
    }
}

struct RequestFrame(Vec<u8>);
impl Write for RequestFrame {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > REQUEST_LIMIT - self.0.len() {
            return Err(io::Error::other("SSH request exceeds 4 MiB"));
        }
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Debug)]
enum Lost {
    Closed,
    Oversize,
    Protocol,
    Timeout,
}
type Response = std::result::Result<Value, Lost>;
struct Exchange {
    line: Vec<u8>,
    reply: Sender<Response>,
}

// Value collapses duplicate object keys. Count top-level separators after
// syntax validation so a repeated "ok" cannot change the envelope's meaning.
fn two_fields(bytes: &[u8]) -> bool {
    let (mut depth, mut commas) = (0, 0);
    let (mut quoted, mut escape) = (false, false);
    for &b in bytes {
        if escape {
            escape = false
        } else if quoted {
            match b {
                b'\\' => escape = true,
                b'"' => quoted = false,
                _ => {}
            }
        } else {
            match b {
                b'"' => quoted = true,
                b'{' | b'[' => depth += 1,
                b'}' | b']' => depth -= 1,
                b',' if depth == 1 => commas += 1,
                _ => {}
            }
        }
    }
    commas == 1
}

fn response(reader: &mut impl BufRead) -> Response {
    let mut bytes = Vec::new();
    let count = reader
        .take((RESPONSE_LIMIT + 1) as u64)
        .read_until(b'\n', &mut bytes)
        .map_err(|_| Lost::Closed)?;
    if count == 0 {
        return Err(Lost::Closed);
    }
    if bytes.pop() != Some(b'\n') {
        return Err(if count > RESPONSE_LIMIT {
            Lost::Oversize
        } else {
            Lost::Protocol
        });
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| Lost::Protocol)?;
    let valid = value.as_object().is_some_and(|fields| {
        fields.len() == 2
            && match fields.get("ok").and_then(Value::as_bool) {
                Some(true) => fields.contains_key("result"),
                Some(false) => fields.get("error").is_some_and(Value::is_string),
                None => false,
            }
    });
    if !valid || !two_fields(&bytes) {
        return Err(Lost::Protocol);
    }
    Ok(value)
}

fn exchange(mut input: impl Write, output: impl Read, jobs: Receiver<Exchange>) {
    let mut reader = BufReader::new(output);
    for job in jobs {
        let received = input
            .write_all(&job.line)
            .and_then(|_| input.flush())
            .map_err(|_| Lost::Closed)
            .and_then(|_| response(&mut reader))
            .and_then(|value| {
                if reader.buffer().is_empty() {
                    Ok(value)
                } else {
                    Err(Lost::Protocol)
                }
            });
        let failed = received.is_err();
        if job.reply.send(received).is_err() || failed {
            return;
        }
    }
}

/// A serial, persistent stdio session. No command is retried automatically.
/// A transport failure permanently closes this session, so a later call
/// cannot consume a delayed reply intended for an earlier request.
pub struct Remote {
    child: Option<Child>,
    jobs: Option<Sender<Exchange>>,
    threads: Vec<JoinHandle<()>>,
    hint: Arc<AtomicU8>,
    timeout: Duration,
}

impl Remote {
    pub fn connect(host: &str, executable: &str) -> Result<Self> {
        let mut ssh = system_ssh();
        local_config(&mut ssh, std::env::var_os("SOPHY_SSH_CONFIG").as_deref())?;
        Self::start(ssh, host, executable)
    }

    fn start(mut ssh: Command, host: &str, executable: &str) -> Result<Self> {
        configure(&mut ssh, host, executable)?;
        let mut child = ssh.spawn().map_err(|_| {
            anyhow!("Could not start the system OpenSSH client. Check its installation.")
        })?;
        let (input, output, stderr) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let hint = Arc::new(AtomicU8::new(0));
        let (jobs, queue) = mpsc::channel();
        let mut session = Self {
            child: Some(child),
            jobs: Some(jobs),
            threads: Vec::new(),
            hint: hint.clone(),
            timeout: START_TIMEOUT,
        };
        let (Some(input), Some(output), Some(stderr)) = (input, output, stderr) else {
            bail!("Could not open OpenSSH pipes");
        };
        session.threads.push(
            thread::Builder::new()
                .name("sophy-ssh-errors".into())
                .spawn(move || drain(stderr, hint))?,
        );
        session.threads.push(
            thread::Builder::new()
                .name("sophy-ssh-stdio".into())
                .spawn(move || exchange(input, output, queue))?,
        );
        Ok(session)
    }

    pub fn call(&mut self, request: &Value) -> Result<Value> {
        let Some(jobs) = self.jobs.as_ref() else {
            bail!(CLOSED)
        };
        let mut frame = RequestFrame(Vec::new());
        serde_json::to_writer(&mut frame, request)?;
        ensure!(
            !frame.0.iter().any(|&b| matches!(b, b'\r' | b'\n')),
            "SSH request must fit on one line"
        );
        frame.0.push(b'\n');
        let (reply, received) = mpsc::channel();
        let result = jobs
            .send(Exchange {
                line: frame.0,
                reply,
            })
            .map_err(|_| Lost::Closed)
            .and_then(|_| match received.recv_timeout(self.timeout) {
                Ok(result) => result,
                Err(mpsc::RecvTimeoutError::Timeout) => Err(Lost::Timeout),
                Err(mpsc::RecvTimeoutError::Disconnected) => Err(Lost::Closed),
            });
        match result {
            Ok(mut envelope) => {
                self.timeout = CALL_TIMEOUT;
                if let Some(error) = envelope.get("error").and_then(Value::as_str) {
                    bail!("{error}")
                }
                Ok(envelope["result"].take())
            }
            Err(lost) => {
                self.close(matches!(lost, Lost::Timeout));
                bail!(match lost {
                    Lost::Closed => explanation(self.hint.load(Ordering::Relaxed)),
                    Lost::Oversize =>
                        "SSH worker response exceeds 8 MiB. Reconnect and request a smaller page.",
                    Lost::Protocol =>
                        "Invalid SSH worker reply. Check the worker version and remove stdout banners before reconnecting.",
                    Lost::Timeout =>
                        "Sophy worker reply timed out. Reconnect and check the job before retrying.",
                })
            }
        }
    }

    fn close(&mut self, immediate: bool) {
        // Closing the job channel drops stdin in the pipe thread. Give a
        // healthy worker time to observe EOF and cancel its outstanding jobs.
        self.jobs.take();
        let Some(mut child) = self.child.take() else {
            return;
        };
        let until = Instant::now() + Duration::from_millis(300);
        while !immediate && Instant::now() < until {
            if !matches!(child.try_wait(), Ok(None)) {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        if !matches!(child.try_wait(), Ok(Some(_))) {
            let _ = child.kill();
        }
        let _ = child.wait();
        // A proxy installed in the user's SSH configuration could have
        // inherited a pipe. It must never block desktop shutdown indefinitely.
        let until = Instant::now() + Duration::from_millis(150);
        for task in self.threads.drain(..) {
            while !task.is_finished() && Instant::now() < until {
                thread::sleep(Duration::from_millis(2));
            }
            if task.is_finished() {
                let _ = task.join();
            }
        }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.close(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;

    #[test]
    fn explicit_local_config_is_absolute_and_preserves_fixed_options() -> Result<()> {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let path = manifest.join("Cargo.toml");
        let mut command = Command::new("ssh");
        local_config(&mut command, None)?;
        assert_eq!(command.get_args().len(), 0);
        for invalid in [
            std::path::Path::new(""),
            std::path::Path::new("Cargo.toml"),
            manifest,
            &manifest.join("nonexistent-config"),
        ] {
            let err = local_config(&mut command, Some(invalid.as_os_str())).unwrap_err();
            assert!(!err.to_string().contains("nonexistent-config"));
            assert_eq!(command.get_args().len(), 0);
        }
        local_config(&mut command, Some(path.as_os_str()))?;
        configure(&mut command, "isolated", "sophy")?;
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args[0], "-F");
        assert_eq!(args[1], path);
        assert!(args.iter().any(|x| *x == "StrictHostKeyChecking=yes"));
        assert!(args.iter().any(|x| *x == "BatchMode=yes"));
        assert!(args.iter().any(|x| *x == "ClearAllForwardings=yes"));
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "SOPHY_SSH_CONFIG" && value.is_none())
        );
        Ok(())
    }

    #[test]
    fn destination_never_accepts_options_or_shell_text() -> Result<()> {
        for host in ["lab-1", "lab_node", "user.name@a.b", "127.0.0.1", "::1"] {
            assert_eq!(destination(host)?, host);
        }
        assert_eq!(destination("test@[::1]")?, "test@::1");
        for host in [
            "",
            "-V",
            "-oProxyCommand=x",
            "me@-o",
            "user@host@host",
            "me@:22",
            "@host",
            "user:password@host",
            "bad host",
            "x\ny",
            "a..b",
            "a%h",
            "ssh://host",
            "x;echo",
            "user@a&b",
            "$(command)",
            "host:2222",
            "host\0",
        ] {
            assert!(destination(host).is_err(), "accepted host {host:?}");
        }
        Ok(())
    }

    #[test]
    fn command_is_one_safe_path_and_fixed_worker_arguments() -> Result<()> {
        for name in [
            "sophy",
            "sophy.exe",
            "./bin/sophy",
            "~/bin/sophy",
            "~/.local/bin/sophy",
            "/opt/sophy-0.0.1/bin/sophy",
            "bin/sophy-x64",
            "C:/Apps/sophy.exe",
        ] {
            assert_eq!(worker_command(name)?, format!("{name} worker --stdio"));
        }
        assert_eq!(
            worker_command(r"C:\Apps\sophy.exe")?,
            "C:/Apps/sophy.exe worker --stdio"
        );
        for value in [
            "",
            "ssh",
            "bash",
            "x/sophy.sh",
            "sophy --help",
            "sophy;echo",
            "/opt/sophy | cat",
            "/opt/../bin/sophy",
            "C:bin/sophy.exe",
            "C:/Program Files/sophy.exe",
            "/tmp/${HOME}/sophy",
            "/tmp/%ARG%/sophy",
            "'",
            "~user/sophy",
            "x\n/sophy",
            "x\0/sophy",
            "sophy$(pwd)",
            "sophy-",
        ] {
            assert!(worker_command(value).is_err(), "accepted path {value:?}");
        }
        Ok(())
    }

    #[test]
    fn configure_preserves_the_alias_and_disables_prompts_and_forwarding() -> Result<()> {
        let mut ssh = Command::new("ssh");
        configure(&mut ssh, "user@lab", "~/bin/sophy")?;
        let args: Vec<_> = ssh.get_args().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(
            &args[args.len() - 3..],
            ["--", "user@lab", "~/bin/sophy worker --stdio"]
        );
        for setting in [
            "BatchMode=yes",
            "StrictHostKeyChecking=yes",
            "PasswordAuthentication=no",
            "KbdInteractiveAuthentication=no",
            "UpdateHostKeys=no",
            "ControlPath=none",
            "PermitLocalCommand=no",
            "PreferredAuthentications=publickey",
            "ClearAllForwardings=yes",
            "RemoteCommand=none",
            "ConnectTimeout=10",
        ] {
            assert!(args.windows(2).any(|a| a == ["-o", setting]));
        }
        assert!(["-T", "-a", "-x"].iter().all(|v| args.contains(v)));
        Ok(())
    }

    #[test]
    fn response_envelope_rejects_duplicates_malformed_utf8_and_partial_lines() {
        let success = json!({"ok": true, "result": [{"text":"quotes \" \\ , [ ] {}"}, null]});
        let raw = format!("{success}\n");
        assert_eq!(response(&mut raw.as_bytes()).unwrap(), success);
        let err = json!({"error":"input missing", "ok":false});
        assert_eq!(response(&mut format!("{err}\n").as_bytes()).unwrap(), err);
        for bytes in [
            &b"\xff\n"[..],
            b"\n",
            b"banner\n",
            b"{\"ok\":true,\"result\":1}",
            b"{\"ok\":1,\"result\":0}\n",
            b"{\"ok\":false,\"error\":1}\n",
            b"{\"ok\":false,\"ok\":true,\"result\":1}\n",
            b"{\"ok\":true,\"result\":0,\"extra\":1}\n",
            b"{\"ok\":true,\"result\":0}{}\n",
            b"[]\n",
            b"null\n",
        ] {
            assert!(matches!(
                response(&mut Cursor::new(bytes)),
                Err(Lost::Protocol)
            ));
        }
        assert!(matches!(response(&mut &b""[..]), Err(Lost::Closed)));
    }

    #[test]
    fn frame_limits_exclude_the_newline() -> Result<()> {
        let mut req = RequestFrame(vec![]);
        let payload = vec![b' '; REQUEST_LIMIT];
        req.write_all(&payload)?;
        assert!(req.write_all(b"x").is_err());
        let mut raw = vec![b' '; RESPONSE_LIMIT];
        let valid = br#"{"ok":true,"result":null}"#;
        raw[..valid.len()].copy_from_slice(valid);
        raw.push(b'\n');
        assert!(response(&mut Cursor::new(&raw)).unwrap()["result"].is_null());
        raw.insert(RESPONSE_LIMIT, b' ');
        assert!(matches!(
            response(&mut Cursor::new(&raw)),
            Err(Lost::Oversize)
        ));
        Ok(())
    }

    #[test]
    fn diagnostics_are_classified_across_chunks_without_echoing_secrets() {
        let mut bytes = vec![b'x'; 4090];
        bytes.extend_from_slice(b"HOST KEY VERIFICATION FAILED: PRIVATE_MARKER");
        let hint = Arc::new(AtomicU8::new(0));
        drain(Cursor::new(bytes), hint.clone());
        let message = explanation(hint.load(Ordering::Relaxed));
        assert!(message.contains("fingerprint"));
        assert!(!message.contains("PRIVATE_MARKER"));
    }
}
