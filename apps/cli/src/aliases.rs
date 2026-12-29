//! Adapt upstream spelling within an explicitly selected compatibility profile.
//! Never turn a path after "--" into an option or invoke an external program.
use std::ffi::OsString;
pub fn normalize(raw: Vec<OsString>) -> anyhow::Result<Vec<OsString>> {
    let mut at = 1;
    while let Some(option) = raw.get(at).and_then(|v| v.to_str()) {
        match option {
            "--color" => at += 2,
            s if s.starts_with("--color=") => at += 1,
            _ => break,
        }
    }
    let Some(action) = raw.get(at).and_then(|x| x.to_str()) else {
        return Ok(raw);
    };
    let mut mode = "";
    for (i, x) in raw.iter().enumerate().take_while(|(_, x)| *x != "--") {
        if x == "--compat" {
            mode = raw.get(i + 1).and_then(|s| s.to_str()).unwrap_or_default()
        }
        if let Some(v) = x.to_str().and_then(|s| s.strip_prefix("--compat=")) {
            mode = v
        }
    }
    if !matches!(mode, "beastx" | "beast2" | "tracer") {
        return Ok(raw);
    }
    let fx = mode == "beast2";
    let mut out = Vec::new();
    let mut tail = false;
    let mut skip = false;
    for (i, token) in raw.iter().enumerate() {
        if skip {
            skip = false;
            continue;
        }
        let s = token.to_str().unwrap_or_default();
        tail |= s == "--";
        if tail || !s.starts_with('-') || s == "-" {
            out.push(token.clone());
            continue;
        }
        if action == "analyse" && mode == "beastx" && s == "-s" {
            let short = raw
                .iter()
                .take_while(|x| *x != "--")
                .any(|x| x == "-short" || x == "--short");
            anyhow::ensure!(short, "ambiguous BEAST X -s, choose --short or --std-err");
            out.push("--std-err".into());
            continue;
        }
        if action == "analyse" && fx && s == "-threads" && raw.get(i + 1).is_some_and(|v| v == "0")
        {
            out.push("--threads=1".into());
            skip = true;
            continue;
        }
        let k = s.trim_start_matches('-');
        let name = match (action, k) {
            (_, "b" | "burnin") => {
                if fx {
                    "burnin-percent"
                } else {
                    "burnin-states"
                }
            }
            ("annotate", "bt" | "burninTrees") if mode == "beastx" => "burnin-trees",
            (_, "bt" | "burninTrees") => "burnin-samples",
            ("analyse" | "trace", "s" | "short") => "short",
            ("analyse" | "trace", "e" | "ess") => "ess",
            ("analyse" | "trace", "stdErr") => "std-err",
            ("analyse" | "trace", "m" | "marginal") => "marginal",
            ("analyse" | "trace", "t" | "tag") => "tag",
            ("combine", "log") if fx => continue,
            ("combine", "n") if fx => "particles",
            ("combine", "n") => "renumber",
            ("combine", "dir") => "particle-dir",
            ("combine", "includeEvery") => "include-every",
            ("combine", "bp" | "burninPercent") => "x-burnin-percent",
            ("combine", "d") => "decimal",
            ("combine", "r") => "resample",
            ("combine", "s") => "scale",
            ("combine", "t") => "trees",
            ("annotate", "type" | "t") => "topology",
            ("annotate", "nh" | "height") => "heights",
            ("annotate", "ca" | "mrcaHeights") => {
                out.push("--heights=ca".into());
                continue;
            }
            ("annotate", "hi" | "hpdIntervals") => "hpd-intervals",
            ("annotate", "hl" | "hpdLimit") => "hpd-limit",
            ("annotate", "k") => "kde",
            ("annotate", "kc" | "kdeCount") => "kde-count",
            ("annotate", "kl" | "kdeLimit") => "kde-limit",
            ("annotate", "lf" | "limitFrequency" | "limit") => "limit-frequency",
            ("annotate", "lc" | "limitCount") => "limit-count",
            ("annotate", "tt") => "target",
            ("annotate", "rt") => "reference",
            ("annotate", "tm") => "metrics",
            ("annotate", "nt") => "threads",
            ("annotate", "nx" | "nexusHeader") => "nexus-header",
            ("annotate", "hpd2D") => "hpd2d",
            ("annotate", "lowMem") => "low-memory",
            ("annotate", "forceDiscrete") => "force-discrete",
            ("annotate", "nohpd2D") => "no-hpd2d",
            ("annotate", "noSA") => "no-sa",
            ("annotate", "version_file") => "version-file",
            ("annotate", "file") if fx => continue,
            (_, "o" | "h" | "V") => {
                out.push(token.clone());
                continue;
            }
            _ if !s.starts_with("--")
                && k.len() > 1
                && k.starts_with(|c: char| c.is_ascii_alphabetic()) =>
            {
                k
            }
            _ => {
                out.push(token.clone());
                continue;
            }
        };
        if fx
            && matches!(k, "lowMem" | "noSA" | "nohpd2D" | "forceDiscrete")
            && let Some(v @ ("true" | "false")) = raw.get(i + 1).and_then(|x| x.to_str())
        {
            skip = true;
            if v == "false" {
                continue;
            }
        }
        out.push(format!("--{name}").into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disambiguate_version_specific_spellings() {
        let alias = |args: &str| normalize(args.split_ascii_whitespace().map(Into::into).collect());
        assert!(alias("sophy analyse --compat beastx -s").is_err());
        assert_eq!(
            alias("sophy analyse --compat beastx -short -s")
                .unwrap()
                .last()
                .unwrap(),
            "--std-err"
        );
        assert_eq!(
            alias("sophy analyse --compat beast2 -threads 0")
                .unwrap()
                .last()
                .unwrap(),
            "--threads=1"
        );
        assert_eq!(
            alias("sophy analyse --compat beast2 --threads 0")
                .unwrap()
                .last()
                .unwrap(),
            "0"
        );
    }

    #[test]
    fn two_x_annotation_thresholds_are_distinct_from_the_combiner_flags() {
        let args = |command: &str| {
            normalize(command.split_whitespace().map(Into::into).collect()).unwrap()
        };
        for spelling in ["-bt", "-burninTrees"] {
            let command =
                format!("sophy annotate --compat beastx -burnin 1000 {spelling} 3 a.trees");
            let tree = args(&command);
            assert_eq!(tree[4], "--burnin-states");
            assert_eq!(tree[6], "--burnin-trees");
            assert_eq!(
                args(&command.replace("annotate", "combine"))[6],
                "--burnin-samples"
            );
        }
    }

    #[test]
    fn global_options_and_verbatim_paths() {
        for prefix in [
            vec!["sophy"],
            vec!["sophy", "--color", "never"],
            vec!["sophy", "--color=auto"],
        ] {
            let raw = prefix
                .into_iter()
                .chain(["combine", "--compat", "beastx", "-n", "--", "-n"])
                .map(OsString::from)
                .collect();
            let rewritten = normalize(raw).unwrap();
            assert_eq!(rewritten[rewritten.len() - 3], "--renumber");
            assert_eq!(rewritten.last().unwrap(), "-n");
        }
    }
}
