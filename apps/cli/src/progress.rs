use crate::display;
use sophy_model::{Context, Progress};
use sophy_tui::progress::{Meter, clock, unit};
use std::{
    io::{IsTerminal, Write},
    sync::mpsc::{self, RecvTimeoutError, Sender},
    thread,
    time::Duration,
};

pub struct Reporter {
    end: Sender<&'static str>,
    worker: thread::JoinHandle<()>,
}

fn utf8() -> bool {
    ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|s| !s.is_empty())
        .is_none_or(|s| s.to_ascii_lowercase().replace('-', "").contains("utf8"))
}
fn render(m: &Meter, width: usize, color: bool, unicode: bool) -> String {
    let label = m.label(width);
    let stage = &m.event.stage;
    let slots = width.saturating_sub(stage.len() + label.len() + 5).min(32);
    let mut bar = String::new();
    if slots >= 5 {
        let active = m.ratio().map(|v| (v * slots as f64).floor() as usize);
        for i in 0..slots {
            let done = active.map_or(i == (m.elapsed().as_millis() / 125) as usize % slots, |n| {
                i < n
            });
            if color && (i == 0 || active == Some(i) || active.is_none()) {
                bar.push_str(if done {
                    "\x1b[38;2;40;165;253m"
                } else {
                    "\x1b[90m"
                });
            }
            bar.push(match (unicode, done, color) {
                (true, true, _) | (true, false, true) => '━',
                (true, false, false) => '─',
                (_, true, _) => '=',
                _ => '-',
            });
        }
        if color {
            bar.push_str("\x1b[0m")
        }
        bar.push_str("  ");
    }
    if width < stage.len() + label.len() + 3 {
        return format!("{stage}  {label}").chars().take(width).collect();
    }
    format!("{stage}  {bar}{label}")
}

impl Reporter {
    pub fn begin(mode: &str, c: &mut Context, files: usize) -> Option<Self> {
        let interactive = std::io::stderr().is_terminal()
            && std::io::stdout().is_terminal()
            && std::env::var("TERM").as_deref() != Ok("dumb");
        if mode == "off" || mode == "auto" && !interactive {
            return None;
        }
        let json = mode == "json";
        let explicit = mode == "bar";
        let (tx, rx) = mpsc::sync_channel::<Progress>(32);
        let (end, done) = mpsc::channel::<&'static str>();
        c.progress = Some(tx);
        let worker = thread::spawn(move || {
            let mut meter = Meter::default();
            let unicode = utf8();
            let color = display::styled();
            let mut visible = false;
            let mut stderr = std::io::stderr();
            let status = loop {
                match rx.recv_timeout(Duration::from_millis(25)) {
                    Ok(p) => {
                        if json && p.stage != "complete" {
                            let _ = writeln!(
                                stderr,
                                "{}",
                                serde_json::json!({"stage":p.stage,"done":p.done,"total":p.total,"unit":unit(&p.stage),"elapsed_s":meter.elapsed().as_secs_f64()})
                            );
                        }
                        if p.stage != "complete" {
                            meter.set(p)
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        break done.try_recv().unwrap_or("interrupted");
                    }
                }
                if let Ok(status) = done.try_recv() {
                    for p in rx.try_iter() {
                        if p.stage != "complete" {
                            if json {
                                let _ = writeln!(
                                    stderr,
                                    "{}",
                                    serde_json::json!({"stage":p.stage,"done":p.done,"total":p.total,"unit":unit(&p.stage),"elapsed_s":meter.elapsed().as_secs_f64()})
                                );
                            }
                            meter.set(p)
                        }
                    }
                    break status;
                }
                if !json && interactive && meter.last.elapsed() >= Duration::from_millis(125) {
                    let width = crossterm::terminal::size()
                        .map_or(80, |s| s.0 as usize)
                        .saturating_sub(1);
                    let _ = write!(stderr, "\r\x1b[2K{}", render(&meter, width, color, unicode));
                    let _ = stderr.flush();
                    meter.last = std::time::Instant::now();
                    visible = true;
                }
            };
            let succeeded = status == "complete";
            let elapsed = meter.elapsed();
            if json {
                let _ = writeln!(
                    stderr,
                    "{}",
                    serde_json::json!({"stage":status,"unit":"tasks","done":u8::from(succeeded),"total":1,"inputs":files,"elapsed_s":elapsed.as_secs_f64(),"failed":u8::from(status=="failed"),"skipped":0,"cancelled":u8::from(status=="cancelled")})
                );
            } else if visible || explicit || !succeeded {
                if visible {
                    let _ = write!(stderr, "\r\x1b[2K");
                }
                let outcome = match status {
                    "complete" => "100%  1/1 task",
                    "cancelled" => "cancelled  0/1 task",
                    _ => "failed  0/1 task",
                };
                let mark = if interactive && color {
                    if succeeded { "\x1b[96m" } else { "\x1b[93m" }
                } else {
                    ""
                };
                let reset = if mark.is_empty() { "" } else { "\x1b[0m" };
                let noun = if files == 1 { "input" } else { "inputs" };
                if interactive && succeeded {
                    let width = crossterm::terminal::size()
                        .map_or(80, |s| s.0 as usize)
                        .saturating_sub(1);
                    meter.set(Progress {
                        stage: "complete".into(),
                        done: 1,
                        total: Some(1),
                    });
                    let _ = writeln!(stderr, "{}", render(&meter, width, color, unicode));
                } else {
                    let _ = writeln!(
                        stderr,
                        "{mark}{outcome}{reset}  {files} {noun}  {}  {:.3}s",
                        clock(elapsed),
                        elapsed.as_secs_f64()
                    );
                }
            }
        });
        Some(Self { end, worker })
    }
    pub fn finish(self, context: &mut Context, status: &'static str) {
        let _ = self.end.send(status);
        context.progress = None;
        let _ = self.worker.join();
    }
}
