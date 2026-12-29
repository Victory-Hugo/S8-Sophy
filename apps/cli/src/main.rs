mod aliases;
mod display;
mod progress;
mod worker;
use anyhow::{Context as _, Result, ensure};
use clap::{Arg, ArgAction, Command};
use sophy_model::*;
use std::{
    ffi::OsString,
    io::{IsTerminal, Write},
    path::PathBuf,
};

/// Some flags (e.g. --trees) require a path for one action and are boolean
/// for another. Pick the form first and leave validation to the same parser.
fn selected_action(raw: &[OsString]) -> Option<Action> {
    let mut it = raw.iter().take_while(|arg| *arg != "--");
    while let Some(arg) = it.next() {
        if arg == "--action" {
            return it.next()?.to_str()?.parse().ok();
        }
        if let Some(name) = arg.to_str().and_then(|a| a.strip_prefix("--action=")) {
            return name.parse().ok();
        }
    }
    None
}

fn command(active: Option<Action>) -> Command {
    let mut cmd = Command::new("sophy")
        .styles(display::styles())
        .color(display::choice())
        .after_help("Quick start\n  sophy tui chain.log\n  sophy analyse --burnin-percent 10 chain.log\n  sophy annotate --topology mcc posterior.trees")
        .arg(Arg::new("color").long("color").global(true)
            .value_parser(["auto","always","never"])
            .help("Terminal colour policy. Explicit always overrides NO_COLOR on a TTY"))
        .version(env!("CARGO_PKG_VERSION"))
        .about("Summaries of Phylogenies · trace and tree analysis")
        .subcommand(
            Command::new("completion")
                .about("Print shell completions")
                .arg(
                    Arg::new("shell")
                        .required(true)
                        .value_parser(clap::value_parser!(clap_complete::Shell)),
                ),
        )
        .subcommand(Command::new("worker")
            .about("Serve a single Sophy desktop session over standard streams")
            .arg(Arg::new("stdio").long("stdio").required(true).action(ArgAction::SetTrue)
                .help("Read newline-delimited JSON requests, stop at EOF")))
        .subcommand_required(true);
    for name in Action::names().into_iter().chain(["tui".into()]) {
        let mut sub = Command::new(name.clone())
            .about(display::about(&name))
            .styles(display::styles())
            .arg(
                Arg::new("inputs")
                    .help("Input paths in chain order, or - for stdin")
                    .num_args(1..)
                    .value_parser(clap::value_parser!(PathBuf)),
            )
            .arg(
                Arg::new("compat")
                    .long("compat")
                    .help("Statistical rules, independent of input format")
                    .value_parser(Compat::names()),
            )
            .arg(
                Arg::new("input-format")
                    .long("input-format")
                    .help("Input dialect")
                    .value_parser(InputFormat::names()),
            )
            .arg(
                Arg::new("format")
                    .long("format")
                    .help("Explicit machine-readable output or original file syntax")
                    .value_parser(Format::names()),
            )
            .arg(
                Arg::new("chain-burnin")
                    .long("chain-burnin")
                    .action(ArgAction::Append)
                    .value_name("ID:percent|samples|states:N")
                    .help("Override burn-in per chain, numbered from 1"),
            )
            .arg(
                Arg::new("progress")
                    .long("progress")
                    .num_args(0..=1)
                    .require_equals(true)
                    .default_missing_value("bar")
                    .default_value("auto")
                    .value_parser(["bar", "json", "off", "auto"])
                    .help("Stage progress on stderr. Use --progress=json for events"),
            )
            .arg(
                Arg::new("column")
                    .long("column")
                    .help("Select a parameter by name (repeatable)")
                    .action(ArgAction::Append),
            )
            .arg(
                Arg::new("output")
                    .short('o')
                    .long("output")
                    .help("New file, compressed if the path ends in .gz"),
            )
            .args(
                [
                    "config",
                    "save-config",
                    "thin",
                    "threads",
                    "memory-limit",
                    "temp-limit",
                    "temp-dir",
                ]
                .map(|x| Arg::new(x).long(x).help(display::help(x))),
            )
            .args(
                ["burnin-percent", "burnin-samples", "burnin-states"].map(|x| {
                    Arg::new(x)
                        .long(x)
                        .help(display::help(x))
                        .group("burnin")
                        .allow_negative_numbers(x == "burnin-states")
                }),
            );
        if matches!(name.as_str(), "trace" | "tui") {
            sub = sub.after_help("Press ? in the terminal workspace for keys.\nCompatibility reference · Tracer 1.7.2 · https://beast.community/tracer");
        }
        if name == "tui" {
            sub = sub.arg(
                Arg::new("action")
                    .long("action")
                    .help("Choose a workspace and enable its options. Try --action annotate --help")
                    .value_parser(Action::names()),
            );
        } else {
            sub = sub.arg(
                Arg::new("timings")
                    .long("timings")
                    .action(ArgAction::SetTrue)
                    .help("Write monotonic phase timestamps in nanoseconds to stderr as JSON"),
            );
        }
        let options = if name == "tui" {
            active
        } else {
            name.parse().ok()
        };
        if let Some(action) = options {
            for s in sophy_service::specs(action) {
                let a = Arg::new(s.name).long(s.name).help(s.help);
                sub = sub.arg(if s.value.is_empty() {
                    a.action(ArgAction::SetTrue)
                } else {
                    a.value_name(s.value)
                        .allow_negative_numbers(matches!(
                            s.name,
                            "age-of-youngest" | "until-state" | "resample-start"
                        ))
                        .allow_hyphen_values(matches!(s.value, "MIN..MAX" | "START..END"))
                });
            }
        }
        cmd = cmd.subcommand(sub);
    }
    cmd
}

fn start() -> Result<()> {
    display::init();
    let raw = aliases::normalize(std::env::args_os().collect()).context("invalid request")?;
    let matches = match command(selected_action(&raw)).try_get_matches_from(raw) {
        Ok(matches) => matches,
        Err(help) if help.exit_code() == 0 => {
            help.print()
                .and_then(|_| std::io::stdout().flush())
                .context("output may be partial")?;
            return Ok(());
        }
        Err(error) => error.exit(),
    };
    let (name, m) = matches.subcommand().unwrap();
    if name == "worker" {
        return worker::serve(std::io::stdin().lock(), std::io::stdout().lock());
    }
    if name == "completion" {
        // clap_complete's sink is infallible by contract. Perform actual I/O
        // here so a consumer closing its pipe cannot panic in the generator.
        let mut bytes = Vec::new();
        clap_complete::generate(
            *m.get_one::<clap_complete::Shell>("shell").unwrap(),
            &mut command(None),
            "sophy",
            &mut bytes,
        );
        let mut output = std::io::stdout().lock();
        output
            .write_all(&bytes)
            .and_then(|_| output.flush())
            .context("output may be partial")?;
        return Ok(());
    }
    let arg = |k: &str| m.get_one::<String>(k).map(String::as_str);
    let mut r: Request = if let Some(path) = arg("config") {
        Request::read_config(std::fs::File::open(path)?).context("invalid config")?
    } else {
        Request::default()
    };
    let tui = name == "tui";
    if !tui {
        r.action = name.parse()?
    } else if let Some(a) = arg("action") {
        r.action = a.parse()?
    }
    if let Some(v) = m.get_many::<PathBuf>("inputs") {
        r.inputs = v.cloned().collect()
    }
    if let Some(v) = m.get_many::<String>("column") {
        r.columns = v.cloned().collect()
    }
    macro_rules! set {
        ($key:literal,$field:ident) => {
            if let Some(x) = arg($key) {
                r.$field = x.parse()?
            }
        };
    }
    set!("compat", compat);
    set!("input-format", input_format);
    set!("format", format);
    set!("thin", thin);
    set!("threads", threads);
    if let Some(v) = arg("memory-limit") {
        r.memory_limit = parse_bytes(v).context("invalid request for --memory-limit")?;
    }
    if let Some(v) = arg("temp-limit") {
        r.temp_limit = parse_bytes(v).context("invalid request for --temp-limit")?;
    }
    set!("temp-dir", temp_dir);
    if let Some(x) = arg("output") {
        r.output = Some(x.into())
    }
    if let Some(x) = arg("burnin-percent") {
        r.burnin = Some(Burnin::Percent(x.parse()?))
    }
    if let Some(x) = arg("burnin-samples") {
        r.burnin = Some(Burnin::Samples(x.parse()?))
    }
    if let Some(x) = arg("burnin-states") {
        r.burnin = Some(Burnin::States(x.parse()?))
    }
    if let Some(v) = m.get_many::<String>("chain-burnin") {
        let mut ids = std::collections::BTreeSet::new();
        for x in v {
            let (id, b) = x
                .split_once(':')
                .context("invalid request for --chain-burnin, expected ID:UNIT:VALUE")?;
            let id = id.parse()?;
            ensure!(
                ids.insert(id),
                "invalid request, duplicate chain burn-in override"
            );
            r.chain_burnin
                .insert(id, b.parse().context("invalid request for --chain-burnin")?);
        }
    }
    for s in sophy_service::specs(r.action) {
        if tui && arg("action").is_none() {
            break;
        }
        if m.value_source(s.name) == Some(clap::parser::ValueSource::CommandLine) {
            r.options.insert(
                s.name.into(),
                if s.value.is_empty() {
                    "true".into()
                } else {
                    arg(s.name).unwrap().into()
                },
            );
        }
    }
    if tui {
        return sophy_tui::run_colored(r, arg("save-config"), display::styled());
    }
    sophy_service::validate(&r).context("invalid request")?;
    if let Some(p) = arg("save-config") {
        validate_destinations(
            std::iter::once(std::path::Path::new(p))
                .chain(r.output.as_deref())
                .chain(
                    sophy_service::AUX_OUTPUTS
                        .iter()
                        .filter_map(|name| r.opt(name).map(std::path::Path::new)),
                ),
        )
        .context("invalid request for --save-config")?;
        atomic(p.as_ref(), |w| Ok(serde_json::to_writer_pretty(w, &r)?))?
    }
    let mut c = Context {
        timeline: m.get_flag("timings").then(Timeline::default),
        ..Default::default()
    };
    let stop = c.cancelled.clone();
    ctrlc::set_handler(move || stop.store(true, std::sync::atomic::Ordering::Relaxed))?;
    let reporter = progress::Reporter::begin(
        if r.flag("quiet") {
            "off"
        } else {
            arg("progress").unwrap()
        },
        &mut c,
        r.inputs.len(),
    );
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let mut source = std::io::stdin().lock();
    let human = std::io::stdout().is_terminal()
        && r.output.is_none()
        && arg("format").is_none()
        && arg("config").is_none()
        && matches!(r.action, Action::Analyse | Action::Trace | Action::Annotate)
        && !r.flag("short")
        && !r.flag("oneline");
    let task = if human {
        let mut terminal = display::TerminalOutput::new(&mut out, &r);
        sophy_service::run_with_input(&r, &c, &mut source, &mut terminal)
            .and_then(|()| Ok(terminal.finish(&r)?))
    } else {
        sophy_service::run_with_input(&r, &c, &mut source, &mut out)
    };
    if let Some(rep) = reporter {
        let status = if task.is_ok() {
            "complete"
        } else if c.check().is_err() {
            "cancelled"
        } else {
            "failed"
        };
        rep.finish(&mut c, status)
    }
    if let Some(timeline) = &c.timeline {
        eprintln!(
            "{}",
            serde_json::json!({"timings_ns":timeline.events(),"success":task.is_ok()})
        );
    }
    if let Err(err) = task {
        if r.output.is_none() {
            eprintln!("sophy: output may be partial");
        }
        return Err(err);
    }
    out.flush()?;
    Ok(())
}
fn main() -> std::process::ExitCode {
    if let Err(e) = start() {
        display::report_error(&format!("{e:#}"));
        let detail = format!("{e:#}");
        let code = if detail.contains("cancelled") {
            130
        } else if [
            "memory limit",
            "temporary space",
            "temp-dir",
            "No space left",
            "File too large",
            "Disk quota exceeded",
            "out of memory",
            "budget",
        ]
        .iter()
        .any(|q| detail.contains(q))
        {
            4
        } else if e.is::<std::num::ParseIntError>()
            || detail.starts_with("invalid request")
            || detail.starts_with("invalid config")
        {
            2
        } else if ["computation", "numerical", "convergence"]
            .iter()
            .any(|q| detail.contains(q))
        {
            5
        } else {
            3
        };
        std::process::ExitCode::from(code)
    } else {
        std::process::ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod argument_tests {
    use super::*;

    #[test]
    fn workspace_uses_the_same_action_specific_flags() {
        for invocation in [
            "sophy tui --action=annotate --fixed-topology --heights mean a.trees",
            "sophy tui --action monitor --trees a.trees a.log",
            "sophy tui --action combine --trees a.trees",
            "sophy tui --action trace --panel trace a.log",
            "sophy tui --action treetrace --matrix rf.tsv a.trees",
            "sophy tui --action demography --age-of-youngest -5.0 a.log",
            "sophy tui --action analyse --until-state 200 a.log",
        ] {
            let raw = invocation
                .split_whitespace()
                .map(OsString::from)
                .collect::<Vec<_>>();
            let action = selected_action(&raw).unwrap();
            command(Some(action)).try_get_matches_from(raw).unwrap();
        }
        assert!(
            selected_action(&["sophy", "tui", "--", "--action", "monitor"].map(Into::into))
                .is_none()
        );
    }

    #[test]
    fn signed_dates_and_axes_are_values_and_flags_remain_exclusive() {
        for (name, value) in [
            ("--age-of-youngest", "-1.5"),
            ("--burnin-states", "-7"),
            ("--x-range", "-3.0..5"),
            ("--time-range", "-420..-15"),
            ("--workspace-range", "-120..150"),
        ] {
            let matches = command(None)
                .try_get_matches_from(["sophy", "demography", name, value, "x.log"])
                .unwrap();
            assert_eq!(
                matches
                    .subcommand_matches("demography")
                    .unwrap()
                    .get_one::<String>(&name[2..])
                    .unwrap(),
                value
            );
        }
        assert!(
            command(None)
                .try_get_matches_from([
                    "sophy",
                    "analyse",
                    "--burnin-states",
                    "0",
                    "--burnin-percent",
                    "2",
                    "a.log"
                ])
                .is_err()
        );
    }
}
