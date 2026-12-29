use anyhow::Result;
use clap::{Arg, ArgAction, Command};
use sophy_model::*;
use std::{io::Write, path::PathBuf};
fn command() -> Command {
    let mut cmd = Command::new("sophy")
        .version(env!("CARGO_PKG_VERSION"))
        .subcommand_required(true);
    for name in Action::names().into_iter().chain(["tui".into()]) {
        let mut sub = Command::new(name.clone())
            .arg(
                Arg::new("inputs")
                    .num_args(1..)
                    .value_parser(clap::value_parser!(PathBuf)),
            )
            .arg(
                Arg::new("compat")
                    .long("compat")
                    .value_parser(Compat::names()),
            )
            .arg(
                Arg::new("input-format")
                    .long("input-format")
                    .value_parser(InputFormat::names()),
            )
            .arg(
                Arg::new("format")
                    .long("format")
                    .value_parser(Format::names()),
            )
            .arg(Arg::new("column").long("column").action(ArgAction::Append))
            .arg(Arg::new("output").short('o').long("output"))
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
                .map(|x| Arg::new(x).long(x)),
            )
            .args(
                ["burnin-percent", "burnin-samples", "burnin-states"]
                    .map(|x| Arg::new(x).long(x).group("burnin")),
            );
        if name == "tui" {
            sub = sub.arg(
                Arg::new("action")
                    .long("action")
                    .value_parser(Action::names()),
            );
        } else {
            for s in sophy_service::specs(name.parse().unwrap()) {
                let a = Arg::new(s.name).long(s.name).help(s.help);
                sub = sub.arg(if s.value.is_empty() {
                    a.action(ArgAction::SetTrue)
                } else {
                    a.value_name(s.value)
                });
            }
        }
        cmd = cmd.subcommand(sub);
    }
    cmd
}
fn start() -> Result<()> {
    let matches = command().get_matches();
    let (name, m) = matches.subcommand().unwrap();
    let arg = |k: &str| m.get_one::<String>(k).map(String::as_str);
    let mut r: Request = if let Some(path) = arg("config") {
        serde_json::from_reader(std::fs::File::open(path)?)?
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
    set!("memory-limit", memory_limit);
    set!("temp-limit", temp_limit);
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
    if tui {
        return sophy_tui::run(r, arg("save-config"));
    }
    for s in sophy_service::specs(r.action) {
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
    if let Some(p) = arg("save-config") {
        atomic(p.as_ref(), |w| Ok(serde_json::to_writer_pretty(w, &r)?))?
    }
    let c = Context::default();
    let token = c.clone();
    ctrlc::set_handler(move || token.cancel())?;
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    sophy_service::run(&r, &c, &mut out)?;
    out.flush()?;
    Ok(())
}
fn main() {
    if let Err(e) = start() {
        eprintln!("sophy: {e:#}");
        std::process::exit(3)
    }
}
