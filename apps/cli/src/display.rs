//! Colour only human-facing terminal output. Machine streams bypass this layer.
use clap::builder::styling::{AnsiColor, Styles};
use serde_json::Value;
use sophy_model::{Action, Request};
use std::io::{self, IsTerminal, Write};

static COLOR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
pub fn init() {
    let mut args = std::env::args_os().skip(1);
    let mut enabled = std::env::var_os("NO_COLOR").is_none_or(|x| x.is_empty());
    while let Some(arg) = args.next() {
        if arg == "--" {
            break;
        }
        let v = if arg == "--color" {
            args.next().and_then(|v| v.into_string().ok())
        } else {
            arg.to_str()
                .and_then(|s| s.strip_prefix("--color="))
                .map(str::to_owned)
        };
        match v.as_deref() {
            Some("always") => enabled = true,
            Some("never") => enabled = false,
            _ => {}
        }
    }
    let _ = COLOR.set(enabled && std::env::var("TERM").as_deref() != Ok("dumb"));
}
pub fn styled() -> bool {
    COLOR.get().copied().unwrap_or(false)
}
pub fn choice() -> clap::ColorChoice {
    if styled() && std::io::stdout().is_terminal() && std::io::stderr().is_terminal() {
        clap::ColorChoice::Always
    } else {
        clap::ColorChoice::Never
    }
}
pub fn styles() -> Styles {
    Styles::styled()
        .header(AnsiColor::BrightCyan.on_default().bold())
        .usage(AnsiColor::BrightCyan.on_default().bold())
        .literal(AnsiColor::BrightBlue.on_default().bold())
        .placeholder(AnsiColor::BrightMagenta.on_default())
        .valid(AnsiColor::Green.on_default())
        .invalid(AnsiColor::BrightYellow.on_default())
}
fn paint(s: &str, code: &str, enable: bool) -> String {
    if enable {
        format!("\x1b[{code}m{s}\x1b[0m")
    } else {
        s.into()
    }
}
pub fn report_error(err: &str) {
    let mark = paint("× Sophy", "1;91", styled() && io::stderr().is_terminal());
    eprintln!("{mark}  {}", clean(err));
}
fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
pub fn about(name: &str) -> &'static str {
    match name {
        "analyse" => "Summarize parameters, intervals and convergence by chain",
        "trace" => "Inspect marginal and joint distributions, traces and autocorrelation",
        "combine" => "Filter and merge logs or posterior trees, retaining source identities",
        "annotate" => "Choose a representative topology and summarize branches",
        "treetrace" => "Compare topology frequencies and tree-space mixing",
        "demography" => "Reconstruct population history on a common time axis",
        "monitor" => "Follow growing chains and export replayable diagnostics",
        "tui" => "Open the interactive terminal workspace",
        _ => "",
    }
}
pub fn help(key: &str) -> &'static str {
    match key {
        "thin" => "Keep every Nth record after burn-in",
        "config" => "Read a versioned JSON request",
        "save-config" => "Save the resolved request to a new file",
        "threads" => "Maximum parallel workers",
        "memory-limit" => "Working memory in bytes or e.g. 1GiB",
        "temp-limit" => "Temporary space in bytes or e.g. 16GiB",
        "temp-dir" => "Directory for temporary data",
        "burnin-percent" => "Discard a percentage of each chain (0–100)",
        "burnin-samples" => "Discard N records at the start of each chain",
        "burnin-states" => "Apply a state-based cutoff using the selected profile",
        _ => "",
    }
}
fn num(v: &Value) -> String {
    match v.as_f64() {
        Some(x) if x != 0. && !(1e-4..1e6).contains(&x.abs()) => format!("{x:.3e}"),
        Some(x) => format!("{x:.5}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .into(),
        None => "—".into(),
    }
}
fn band(v: &Value) -> String {
    if v.is_array() {
        format!("{} … {}", num(&v[0]), num(&v[1]))
    } else {
        "—".into()
    }
}
fn summary(r: &Request, rows: &[Value], out: &mut dyn Write) -> io::Result<()> {
    let bright = styled();
    let color = |s: &str, c: &str| paint(s, c, bright);
    let tree = r.action == Action::Annotate;
    let width = crossterm::terminal::size()
        .map_or(90, |s| s.0 as usize)
        .clamp(40, 120);
    let rule = color(&"─".repeat(width.saturating_sub(4)), "90");
    writeln!(
        out,
        "\n  {}   {}  {}  {}  {}",
        color("╭─┬ Sophy", "1;96"),
        color(&r.action.to_string(), "1;97"),
        color("·", "90"),
        color(&r.compat.to_string(), "95"),
        color(
            &format!(
                "{} input{}",
                r.inputs.len(),
                if r.inputs.len() == 1 { "" } else { "s" }
            ),
            "90"
        )
    )?;
    writeln!(out, "  {rule}")?;
    let heading = if width < 70 && !tree {
        "chain  parameter and summary"
    } else if tree {
        "clade                    count    support       mean        CA"
    } else {
        "chain  parameter             n         mean       median        ESS"
    };
    writeln!(out, "  {}", color(heading, "1;94"))?;
    let mut warnings = std::collections::BTreeSet::new();
    for row in rows {
        if tree {
            let label = row["clade"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            let mark = if row["on_target"] == true {
                color("◆", "96")
            } else {
                color("·", "90")
            };
            let support = row["support"].as_f64().unwrap_or(0.);
            let bar = (support * 10.).round().clamp(0., 10.) as usize;
            let gauge = if width >= 80 {
                format!(
                    " {}{}",
                    color(&"━".repeat(bar), "96"),
                    color(&"─".repeat(10 - bar), "90")
                )
            } else {
                String::new()
            };
            writeln!(
                out,
                "  {mark} {:21} {:>6}   {:>8.2}% {:>10} {:>10}{gauge}",
                clean(&label),
                row["count"].to_string(),
                support * 100.,
                num(&row["mean"]),
                num(&row["ca"])
            )?;
        } else {
            let chain = &row["chain"];
            let id = chain.as_u64().unwrap_or(0) as usize;
            let cname = color(&format!("{id:>4}"), ["95", "96", "94", "92"][(id + 3) % 4]);
            let column = clean(row["column"].as_str().unwrap_or("—"));
            let ess = &row["ess"];
            let tag = if ess.as_f64().is_some_and(|n| n < 100.) {
                "93"
            } else {
                "92"
            };
            if width >= 70 {
                writeln!(
                    out,
                    "  {cname}   {column:16} {:>6} {:>12} {:>12} {}",
                    row["count"].to_string(),
                    num(&row["mean"]),
                    num(&row["median"]),
                    color(&format!("{:>10}", num(ess)), tag)
                )?;
            } else {
                writeln!(out, "  {cname}  {column}   n={}", row["count"])?;
                writeln!(
                    out,
                    "        mean {}   median {}   ESS {}",
                    num(&row["mean"]),
                    num(&row["median"]),
                    color(&num(ess), tag)
                )?;
            }
            if let Some(mode) = row.get("mode") {
                writeln!(out, "         mode  {}", clean(&mode.to_string()))?
            }
            if !row["hpd95"].is_null() {
                let hint = format!(
                    "95% HPD  {}    R-hat  {}    MCSE  {}",
                    band(&row["hpd95"]),
                    num(&row["diagnostics"]["rhat"]),
                    num(&row["mcse"])
                );
                writeln!(out, "         {}", color(&hint, "90"))?;
            }
            for msg in row["warnings"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                warnings.insert(clean(msg));
            }
        }
    }
    writeln!(out, "  {rule}")?;
    for warning in warnings {
        writeln!(out, "  {}  {warning}", color("!", "1;93"))?
    }
    let note = if tree {
        "◆ target  ·  CA = mean common-ancestor height"
    } else {
        "— unavailable  ·  use --format json for full precision"
    };
    writeln!(out, "  {}\n", color(note, "90"))
}

/// Bounded presentation buffer. Large results pass through byte for byte.
pub struct TerminalOutput<'a> {
    out: &'a mut dyn Write,
    buf: Vec<u8>,
    limit: usize,
    raw: bool,
}
impl<'a> TerminalOutput<'a> {
    pub fn new(out: &'a mut dyn Write, r: &Request) -> Self {
        Self {
            out,
            buf: vec![],
            limit: (r.memory_limit / 32).min(2 << 20) as usize,
            raw: false,
        }
    }
    pub fn finish(self, r: &Request) -> io::Result<()> {
        if !self.raw {
            if let Ok(rows) = serde_json::from_slice::<Vec<Value>>(&self.buf)
                && rows
                    .first()
                    .is_some_and(|v| v.get("column").is_some() || v.get("clade").is_some())
            {
                summary(r, &rows, self.out)?;
            } else {
                self.out.write_all(&self.buf)?;
            }
        }
        self.out.flush()
    }
}
impl Write for TerminalOutput<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if !self.raw && self.buf.len() + b.len() > self.limit {
            self.out.write_all(&self.buf)?;
            self.buf.clear();
            self.raw = true;
        }
        if self.raw {
            self.out.write(b)
        } else {
            self.buf.write(b)
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}
