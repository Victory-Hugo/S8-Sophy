use anyhow::{Context as _, Result, ensure};
use sophy_model::*;
use std::path::PathBuf;
pub const COMMON: &[Spec] = &[
    Spec::new(
        "inputs",
        "PATHS",
        "One path or JSON array of paths in chain order. Use i to append.",
    ),
    Spec::new(
        "column",
        "NAMES",
        "Comma-separated selection or JSON string array. Empty selects all.",
    ),
    Spec::new(
        "compat",
        "PROFILE",
        "sophy, beastx, beast2 or tracer (log tasks only)",
    ),
    Spec::new(
        "input-format",
        "FORMAT",
        "auto, delphy, beastx or beast2. Independent of the estimator.",
    ),
    Spec::new(
        "burnin",
        "UNIT:N",
        "One of percent:0..100, samples:N or states:N. Empty restores profile defaults.",
    ),
    Spec::new(
        "chain-burnin",
        "LIST",
        "Overrides, numbered from 1. E.g. 1:percent:5,2:samples:25",
    ),
    Spec::new(
        "thin",
        "N",
        "Keep every Nth observation after burn-in. N >= 1.",
    ),
    Spec::new(
        "format",
        "FORMAT",
        "json, tsv or native. Native for full log/tree exports.",
    ),
    Spec::new(
        "output",
        "PATH",
        "Destination for x. Existing files cannot be replaced.",
    ),
    Spec::new("threads", "N", "Maximum worker threads, 1..1024."),
    Spec::new(
        "memory-limit",
        "BYTES",
        "Working memory budget in bytes or MiB/GiB.",
    ),
    Spec::new(
        "temp-limit",
        "BYTES",
        "Maximum temporary storage in bytes or MiB/GiB.",
    ),
    Spec::new("temp-dir", "PATH", "Directory for temporary files."),
];
pub const AUX: &[&str] = &[
    "audit",
    "mapping",
    "raw-trace",
    "selected-trace",
    "pdf",
    "svg",
    "panel-data",
    "tree-output",
    "clade-report",
    "tree-summary",
    "metrics",
    "matrix",
    "snapshot-config",
];
pub fn fields(r: &Request) -> Vec<Spec> {
    COMMON
        .iter()
        .chain(sophy_service::specs(r.action))
        .copied()
        .collect()
}
pub fn value(r: &Request, k: &str) -> String {
    match k {
        "inputs" => serde_json::to_string(&r.inputs).unwrap_or_default(),
        "column" => serde_json::to_string(&r.columns).unwrap_or_default(),
        "compat" => r.compat.to_string(),
        "input-format" => r.input_format.to_string(),
        "format" => r.format.to_string(),
        "burnin" => r.burnin.map(|b| b.to_string()).unwrap_or_default(),
        "chain-burnin" => r
            .chain_burnin
            .iter()
            .map(|(i, b)| format!("{i}:{b}"))
            .collect::<Vec<_>>()
            .join(","),
        "thin" => r.thin.to_string(),
        "threads" => r.threads.to_string(),
        "memory-limit" => r.memory_limit.to_string(),
        "temp-limit" => r.temp_limit.to_string(),
        "temp-dir" => r.temp_dir.display().to_string(),
        "output" => r
            .output
            .as_ref()
            .map(|s| s.display().to_string())
            .unwrap_or_default(),
        _ => r.opt(k).unwrap_or_default().into(),
    }
}
pub fn set(r: &mut Request, key: &str, s: &str) -> Result<()> {
    let mut m = r.clone();
    match key {
        "inputs" => {
            m.inputs = if s.is_empty() {
                vec![]
            } else if s.starts_with('[') {
                serde_json::from_str(s)?
            } else {
                vec![s.into()]
            };
            m.chain_burnin.clear()
        }
        "add" => {
            ensure!(!s.is_empty(), "enter a path");
            m.inputs.push(s.into())
        }
        "column" => {
            m.columns = if s.starts_with('[') {
                serde_json::from_str(s)?
            } else {
                s.split(',')
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
                    .collect()
            }
        }
        "compat" => m.compat = s.parse()?,
        "input-format" => m.input_format = s.parse()?,
        "format" => m.format = s.parse()?,
        "burnin" => m.burnin = if s.is_empty() { None } else { Some(s.parse()?) },
        "chain-burnin" => {
            m.chain_burnin.clear();
            for v in s.split(',').filter(|x| !x.is_empty()) {
                let (i, b) = v.split_once(':').context("enter ID:UNIT:N")?;
                ensure!(
                    m.chain_burnin.insert(i.parse()?, b.parse()?).is_none(),
                    "duplicate override"
                );
            }
        }
        "thin" => {
            m.thin = s.parse()?;
            ensure!(m.thin > 0, "thin must be positive")
        }
        "threads" => {
            m.threads = s.parse()?;
            ensure!((1..=1024).contains(&m.threads), "threads outside 1..1024")
        }
        "memory-limit" => m.memory_limit = sophy_model::parse_bytes(s)?,
        "temp-limit" => m.temp_limit = sophy_model::parse_bytes(s)?,
        "temp-dir" => m.temp_dir = s.into(),
        "output" => m.output = (!s.is_empty()).then(|| PathBuf::from(s)),
        _ => {
            if s.is_empty()
                || s == "false"
                    && fields(r)
                        .iter()
                        .any(|spec| spec.name == key && spec.value.is_empty())
            {
                m.options.remove(key);
            } else {
                m.options.insert(key.into(), s.into());
            }
        }
    }
    *r = m;
    Ok(())
}

pub fn shell_path(s: &str) -> String {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
        && !s.starts_with('-')
    {
        return s.into();
    }
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}
pub fn command(r: &Request) -> String {
    let mut a = vec!["sophy".into(), r.action.to_string()];
    let mut add = |k: &str, v: &str| a.push(format!("--{k}={}", shell_path(v)));
    for k in [
        "compat",
        "input-format",
        "format",
        "thin",
        "threads",
        "memory-limit",
        "temp-limit",
        "temp-dir",
    ] {
        add(k, &value(r, k))
    }
    if let Some(b) = r.burnin {
        let text = b.to_string();
        let (k, v) = text.split_once(':').unwrap();
        add(&format!("burnin-{k}"), v)
    }
    for (i, b) in &r.chain_burnin {
        add("chain-burnin", &format!("{i}:{b}"))
    }
    for name in &r.columns {
        add("column", name)
    }
    if let Some(p) = &r.output {
        add("output", &p.to_string_lossy())
    }
    for spec in sophy_service::specs(r.action) {
        if let Some(v) = r.opt(spec.name) {
            if spec.value.is_empty() {
                if v == "true" {
                    a.push(format!("--{}", spec.name))
                }
            } else {
                a.push(format!("--{}={}", spec.name, shell_path(v)))
            }
        }
    }
    a.push("--".into());
    a.extend(r.inputs.iter().map(|s| shell_path(&s.to_string_lossy())));
    a.join(" ")
}
