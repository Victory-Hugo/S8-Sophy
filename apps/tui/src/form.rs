use anyhow::{Context as _, Result, ensure};
use sophy_model::*;
use std::path::PathBuf;
pub const COMMON: &[Spec] = &[
    Spec::new(
        "inputs",
        "PATHS",
        "Enter opens Files. Space selects several. Use i to paste paths, one per line.",
    ),
    Spec::new(
        "column",
        "NAMES",
        "Enter to select parameters. A restores all columns. Live Monitor uses numeric columns.",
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
pub use sophy_service::AUX_OUTPUTS as AUX;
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
            m.inputs = paths(s)?;
            // Keep overrides attached to the same path, including duplicate
            // occurrences. Dropping or moving a file must not shift burn-in.
            let mut used = vec![false; r.inputs.len()];
            m.chain_burnin.clear();
            for (i, path) in m.inputs.iter().enumerate() {
                if let Some(j) = r
                    .inputs
                    .iter()
                    .enumerate()
                    .position(|(n, x)| *path == *x && !used[n])
                {
                    used[j] = true;
                    if let Some(b) = r.chain_burnin.get(&(j + 1)) {
                        m.chain_burnin.insert(i + 1, *b);
                    }
                }
            }
        }
        "add" => {
            ensure!(!s.is_empty(), "enter a path");
            let extra = paths(s)?;
            ensure!(!extra.is_empty(), "Choose at least one file");
            m.inputs.extend(extra);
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
                ensure!(!m.chain_burnin.contains_key(&0), "Chain numbers start at 1");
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

/// Desktop file managers and shell terminals paste quoted/escaped paths
/// differently. Preserve bare paths with spaces and Windows backslashes.
/// JSON remains an explicit lossless representation for unusual file names.
pub fn paths(text: &str) -> Result<Vec<PathBuf>> {
    let text = text.trim_end_matches(['\r', '\n']);
    let result: Vec<PathBuf> = if text.trim_start().starts_with('[') {
        let mut result = vec![];
        // Consecutive arrays occur when pasting after a previous selection.
        for list in serde_json::Deserializer::from_str(text).into_iter::<Vec<PathBuf>>() {
            result.extend(list.context("Enter paths one per line or use the file picker")?);
        }
        result
    } else {
        let mut paths = vec![];
        for line in text.split(['\r', '\n']).filter(|x| !x.trim().is_empty()) {
            let line = line.trim();
            let windows = line.as_bytes().get(1..3) == Some(b":\\") || line.starts_with(r"\\");
            let mut it = line.chars().peekable();
            let mut tokens = vec![];
            let mut field = String::new();
            let mut quote = None;
            let mut formatted = false;
            while let Some(c) = it.next() {
                if let Some(q) = quote {
                    if c == q {
                        quote = None
                    } else if q == '"' && c == '\\' && it.peek() == Some(&'"') {
                        field.push(it.next().unwrap());
                    } else {
                        field.push(c)
                    }
                } else if field.is_empty() && matches!(c, '\'' | '"') {
                    quote = Some(c);
                    formatted = true;
                } else if c == '\\'
                    && !windows
                    && it
                        .peek()
                        .is_some_and(|c| matches!(c, ' ' | '\'' | '"' | '(' | ')'))
                {
                    field.push(it.next().unwrap());
                    formatted = true;
                } else if c.is_whitespace() {
                    if !field.is_empty() {
                        tokens.push(std::mem::take(&mut field));
                    }
                } else {
                    field.push(c)
                }
            }
            ensure!(
                quote.is_none(),
                "Unclosed path quote · paste one path per line"
            );
            if !field.is_empty() {
                tokens.push(field)
            }
            let separate = tokens.len() > 1
                && tokens.iter().all(|s| {
                    let s = s.to_ascii_lowercase();
                    [
                        ".log", ".txt", ".tree", ".trees", ".tsv", ".nex", ".nexus", ".tre",
                        ".nwk", ".gz",
                    ]
                    .iter()
                    .any(|ext| s.ends_with(ext))
                });
            if formatted || separate {
                paths.extend(tokens.into_iter().map(PathBuf::from))
            } else {
                paths.push(PathBuf::from(line));
            }
        }
        paths
    };
    ensure!(
        result.iter().all(
            |p| !p.as_os_str().is_empty() && !p.to_string_lossy().chars().any(char::is_control)
        ),
        "Enter one path per line"
    );
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_lists_accept_paste_from_shell_and_file_managers() {
        let inputs = |s: &str| {
            paths(s)
                .unwrap()
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(inputs(r#"["a.log"]["b.log"]"#), ["a.log", "b.log"]);
        assert_eq!(inputs("a.log\r\nb.log\r\n"), ["a.log", "b.log"]);
        assert_eq!(inputs("a.log b.log"), ["a.log", "b.log"]);
        assert_eq!(inputs("   one path.log  "), ["one path.log"]);
        assert_eq!(inputs("a b.log"), ["a b.log"]);
        assert_eq!(inputs(r#"'a b.log' "c d.log""#), ["a b.log", "c d.log"]);
        assert_eq!(inputs(r"C:\Data\chain A.log"), [r"C:\Data\chain A.log"]);
        assert_eq!(inputs(r"C:\Data\(new)\a.log"), [r"C:\Data\(new)\a.log"]);
        assert_eq!(
            inputs(r"\\host\share\(new)\a.log"),
            [r"\\host\share\(new)\a.log"]
        );
        assert_eq!(
            inputs(r#"["C:\\Data\\A.log"]["C:\\Data\\B.log"]"#),
            [r"C:\Data\A.log", r"C:\Data\B.log"]
        );
        assert_eq!(
            inputs(r"chain\ A.log chain\ B.log"),
            ["chain A.log", "chain B.log"]
        );
        assert!(paths(r#"["a"]invalid"#).is_err());
    }
    #[test]
    fn reordered_chain_overrides_stay_with_their_source() {
        let mut r = Request::default();
        set(&mut r, "inputs", "a.log b.log c.log").unwrap();
        set(&mut r, "chain-burnin", "1:percent:5,3:samples:7").unwrap();
        set(&mut r, "inputs", r#"["c.log","a.log"]"#).unwrap();
        assert_eq!(r.burn(1), Burnin::Samples(7));
        assert_eq!(r.burn(2), Burnin::Percent(5));
        set(&mut r, "add", "other.log\nlast.log").unwrap();
        assert_eq!(r.inputs.len(), 4);
    }
}
