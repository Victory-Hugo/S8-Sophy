use anyhow::{Context as _, Result, bail, ensure};
use serde::Serialize;
use sophy_model::{Action, Compat, Request, Spec};
use std::path::Path;

pub const SPECS: &[Spec] = &[
    Spec::new(
        "topology",
        "METHOD",
        "mcc (default, X hipstr), mscc, hipstr, mrhipstr, majority or target",
    ),
    Spec::new(
        "heights",
        "METHOD",
        "mean (default, FX ca), median, keep or ca (all-tree MRCA)",
    ),
    Spec::new(
        "target",
        "TREE",
        "Use this single target tree instead of searching the posterior",
    ),
    Spec::new(
        "reference",
        "TREE",
        "Compare to one reference tree, excluded from posterior counts",
    ),
    Spec::new(
        "metrics",
        "TSV",
        "Export eight X tree distances to the final annotated target",
    ),
    Spec::new(
        "burnin-trees",
        "N",
        "X annotate only. Skip the first N trees per chain in addition to a state threshold",
    ),
    Spec::new(
        "limit-frequency",
        "PROB",
        "Minimum posterior probability for trait summaries in [0,1], default 0",
    ),
    Spec::new(
        "limit-count",
        "N",
        "Minimum observations for trait summaries, default 1 (X 0)",
    ),
    Spec::new(
        "hpd-intervals",
        "PROBS",
        "Comma-separated height probability masses in (0,1], default 0.95",
    ),
    Spec::new(
        "hpd-limit",
        "N",
        "Minimum observations for height intervals, default 1 (X 10)",
    ),
    Spec::new(
        "kde",
        "",
        "Estimate node height densities using a Gaussian kernel",
    ),
    Spec::new(
        "kde-count",
        "N",
        "KDE subdivisions, minimum 3, default 100. X uses N as the sample threshold",
    ),
    Spec::new(
        "kde-limit",
        "N",
        "KDE minimum samples, default 200 (X reserves this for interval queries)",
    ),
    Spec::new(
        "hpd2d",
        "PROBS",
        "Bivariate HPD masses in (0,1), default 0.80 except X CLI (use 0.80 explicitly)",
    ),
    Spec::new(
        "no-hpd2d",
        "",
        "Only compute marginal intervals for two-dimensional traits",
    ),
    Spec::new(
        "no-sa",
        "",
        "Treat zero-length tip branches as ordinary edges",
    ),
    Spec::new(
        "force-discrete",
        "",
        "Summarize integer traits as categorical",
    ),
    Spec::new(
        "external",
        "",
        "Use disk-backed exact MCC/MSCC selection and report only the target clades",
    ),
    Spec::new(
        "fixed-topology",
        "",
        "Verify every retained topology against the first tree (or target) and stream its samples",
    ),
    Spec::new(
        "low-memory",
        "",
        "Partition exact node samples under the memory and temporary space limits",
    ),
    Spec::new(
        "nexus-header",
        "",
        "Write TRANSLATE plus TAXA except in X; automatic in FX",
    ),
    Spec::new(
        "tree-output",
        "PATH",
        "Also export the annotated NEXUS tree",
    ),
    Spec::new(
        "clade-report",
        "TSV",
        "Export observed clade counts and support, including minority clades",
    ),
    Spec::new(
        "tree-summary",
        "JSON",
        "Export effective settings, retained ranges, warnings and resource counters",
    ),
    Spec::new(
        "compact-clades",
        "",
        "Emit clade IDs and children instead of expanding descendant sets",
    ),
    Spec::new(
        "services",
        "",
        "List tree topology and height services with no analysis",
    ),
    Spec::new(
        "include-plugins",
        "",
        "With --services, identify registered but unavailable CCD 1.1.0 providers",
    ),
    Spec::new(
        "version-file",
        "XML",
        "Read a BEAST.app 2.7.8 service allowlist; external plugins are not loaded",
    ),
    Spec::new(
        "matrix",
        "TSV",
        "Treetrace only. Export the ordered symmetric RF matrix",
    ),
    Spec::new(
        "block-size",
        "N",
        "Treetrace only. Pairwise distance tile width, default 64",
    ),
    Spec::new(
        "clade-sources",
        "TSV",
        "Treetrace only. Export exact chain, sample and original state for clade occurrences",
    ),
];
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Topology {
    Mcc,
    Mscc,
    Hipstr,
    Mrhipstr,
    Majority,
    Target,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Heights {
    Mean,
    Median,
    Keep,
    Ca,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Settings {
    pub compat: Compat,
    pub topology: Topology,
    pub heights: Heights,
    pub min_frequency: f64,
    pub min_count: usize,
    pub hpd: Vec<f64>,
    pub min_hpd: usize,
    pub kde: bool,
    pub kde_steps: usize,
    pub min_kde: usize,
    pub bivariate: Vec<f64>,
    pub x_default_2d_omitted: bool,
    pub sampled_ancestors: bool,
    pub discrete: bool,
    pub external: bool,
    pub fixed: bool,
    pub low_memory: bool,
    pub full_header: bool,
    pub compact: bool,
    pub block: usize,
}
const SERVICES: &[(&str, &str, &str)] = &[
    ("topology", "MCC", "MCCTopologyService"),
    ("topology", "MSCC", "MaxSumCladeCrediblityTopologyService"),
    ("topology", "target", "UserTargetTreeTopologyService"),
    ("height", "mean", "MeanNodeHeightService"),
    ("height", "median", "MedianNodeHeightService"),
    ("height", "keep", "KeepHeightsNodeHeightsService"),
    ("height", "CA", "CommonAncestorNodeHeigtService"),
];

// Names and provider identities from the CCD 1.1.0 service registry.
// These IDs are discoverable but never dispatch to any built-in algorithm.
const PLUGINS: &[(&str, &str, &str)] = &[
    ("CCD0", "MAP (CCD0)", "ccd.tools.CCD0PointEstimate"),
    ("CCD1", "MAP (CCD1)", "ccd.tools.CCD1PointEstimate"),
    ("CCD2", "MAP (CCD2)", "ccd.tools.CCD2PointEstimate"),
    (
        "CCD0Approx",
        "MAP (Approximate CCD0)",
        "ccd.tools.CCD0ApproxPointEstimate",
    ),
    (
        "HIPSTR",
        "HIPSTR (CCD0 without expansion)",
        "ccd.tools.HIPSTR",
    ),
];
const DISABLED: &str = "external-unavailable";

pub(crate) fn services(r: &Request) -> Result<Vec<(&'static str, &'static str, &'static str)>> {
    let mut listed = SERVICES.to_vec();
    if r.flag("include-plugins") {
        listed.extend(
            PLUGINS
                .iter()
                .map(|&(name, _, class)| (DISABLED, name, class)),
        );
    }
    if let Some(file) = r.opt("version-file") {
        let data = std::fs::read_to_string(file).context("read tree service allowlist")?;
        let xml =
            roxmltree::Document::parse(&data).context("invalid XML in tree service allowlist")?;
        let package = xml.root_element();
        ensure!(
            package.has_tag_name("package"),
            "expected a BEAST package version file"
        );
        let mut providers = std::collections::BTreeSet::new();
        for service in package.children().filter(|n| n.has_tag_name("service")) {
            let kind = match service.attribute("type") {
                Some("beastfx.app.treeannotator.services.TopologySettingService") => "topology",
                Some("beastfx.app.treeannotator.services.NodeHeightSettingService") => "height",
                _ => continue,
            };
            for provider in service.children().filter(|n| n.has_tag_name("provider")) {
                if let Some(class) = provider.attribute("classname") {
                    if let Some(local) = class.strip_prefix("beastfx.app.treeannotator.services.") {
                        providers.insert((kind, local));
                    } else if kind == "topology" && class.starts_with("ccd.tools.") {
                        providers.insert((DISABLED, class));
                    }
                }
            }
        }
        listed.retain(|&(kind, _, class)| providers.contains(&(kind, class)));
        ensure!(
            !listed.is_empty(),
            "no recognized BEAST.app topology or height service in version file"
        );
    }
    Ok(listed)
}

impl Settings {
    pub(crate) fn read(r: &Request) -> Result<Self> {
        let x = r.compat == Compat::Beastx;
        let fx = r.compat == Compat::Beast2;
        ensure!(
            r.compat != Compat::Tracer,
            "tree summaries require sophy, beastx or beast2"
        );
        let trace = r.action == Action::Treetrace;
        for s in SPECS.iter().filter(|s| r.opt(s.name).is_some()) {
            let key = s.name;
            let trace_only = matches!(key, "matrix" | "block-size" | "clade-sources");
            let shared = matches!(
                key,
                "reference"
                    | "tree-summary"
                    | "compact-clades"
                    | "low-memory"
                    | "fixed-topology"
                    | "no-sa"
                    | "clade-report"
                    | "services"
                    | "version-file"
            );
            ensure!(
                shared || trace == trace_only,
                "--{key} is not available for {}",
                r.action
            );
            if s.value.is_empty() {
                ensure!(
                    matches!(r.opt(key), Some("true" | "false")),
                    "--{key} expects true or false"
                );
            }
        }
        let target = r.opt("target").is_some();
        let method = r.opt("topology").unwrap_or(if target {
            "target"
        } else if x {
            "hipstr"
        } else {
            "mcc"
        });
        if let Some(&(id, _, class)) = PLUGINS.iter().find(|&&(id, description, class)| {
            ((id != "HIPSTR" || fx) && method.eq_ignore_ascii_case(id))
                || method.eq_ignore_ascii_case(description)
                || method.eq_ignore_ascii_case(class)
        }) {
            bail!(
                "external topology service {id} ({class}, CCD 1.1.0) is registered but unavailable; use --services --include-plugins for provider status"
            );
        }
        let topology = match method.to_ascii_lowercase().as_str() {
            "mcc" | "maximum clade credibility tree" => Topology::Mcc,
            "mscc" | "maximum sum of clade credibilities" => Topology::Mscc,
            "hipstr" => Topology::Hipstr,
            "mrhipstr" => Topology::Mrhipstr,
            "majority" | "consensus" => Topology::Majority,
            "target" | "user target tree" => Topology::Target,
            _ => bail!(
                "unknown or external topology service '{method}'; use --services to list supported methods"
            ),
        };
        ensure!(
            target == (topology == Topology::Target),
            "--topology target requires --target FILE and cannot be combined with a search method"
        );
        ensure!(
            !fx || matches!(topology, Topology::Mcc | Topology::Mscc | Topology::Target),
            "BEAST.app supports mcc, mscc and target; choose --compat sophy for other methods"
        );
        ensure!(
            !x || !matches!(topology, Topology::Mscc),
            "BEAST X has no MSCC service; choose --compat sophy or beast2"
        );
        if r.flag("external") {
            ensure!(
                !r.flag("fixed-topology"),
                "--fixed-topology already skips candidate selection; remove --external"
            );
            ensure!(
                matches!(topology, Topology::Mcc | Topology::Mscc | Topology::Target),
                "--external supports mcc, mscc or a supplied --target"
            );
            ensure!(
                r.opt("metrics").is_none() && r.opt("clade-report").is_none(),
                "--external indexes only target clades and cannot produce --clade-report or --metrics"
            );
        }
        let set = r.opt("heights").unwrap_or(if fx { "ca" } else { "mean" });
        let heights = match set.to_ascii_lowercase().as_str() {
            "mean" | "mean heights" => Heights::Mean,
            "median" | "median heights" => Heights::Median,
            "keep" | "keep target heights" => Heights::Keep,
            "ca" | "mrca" | "common ancestor heights" => Heights::Ca,
            _ => bail!("unknown height service '{set}'; choose mean, median, keep or ca"),
        };
        ensure!(
            heights != Heights::Keep
                || matches!(topology, Topology::Mcc | Topology::Mscc | Topology::Target),
            "a reconstructed topology has no heights to keep"
        );
        if r.opt("version-file").is_some() {
            let allowed = services(r)?;
            let has = |key: &str| allowed.iter().any(|(_, s, _)| s.eq_ignore_ascii_case(key));
            ensure!(
                has(&format!("{topology:?}")) && has(&format!("{heights:?}")),
                "requested topology or height service absent from --version-file"
            );
        }
        let number = |key: &str, default: usize, min: usize| -> Result<usize> {
            let v = r
                .opt(key)
                .map(str::parse)
                .transpose()
                .with_context(|| format!("invalid --{key}"))?
                .unwrap_or(default);
            ensure!(v >= min, "--{key} must be at least {min}");
            Ok(v)
        };
        let levels = |key: &str, default: &str, allow_one: bool| -> Result<Vec<f64>> {
            let mut result = vec![];
            for s in r.opt(key).unwrap_or(default).split(',') {
                let p = s
                    .trim()
                    .parse::<f64>()
                    .with_context(|| format!("invalid probability for --{key}"))?;
                ensure!(
                    p > 0. && (p < 1. || (p == 1. && allow_one)),
                    "invalid probability {p} for --{key}"
                );
                ensure!(!result.contains(&p), "duplicate probability for --{key}");
                result.push(p);
            }
            Ok(result)
        };
        let min_frequency = r
            .opt("limit-frequency")
            .unwrap_or("0")
            .parse::<f64>()
            .context("invalid --limit-frequency")?;
        ensure!(
            (0.0..=1.0).contains(&min_frequency),
            "--limit-frequency must be in [0,1]"
        );
        ensure!(
            !r.flag("no-hpd2d") || r.opt("hpd2d").is_none(),
            "--no-hpd2d conflicts with --hpd2d"
        );
        let kde_count = number("kde-count", 100, 3)?;
        let kde_limit = number("kde-limit", 200, 1)?;
        let mut paths = vec![];
        if let Some(p) = &r.output {
            paths.push(p.as_path());
        }
        for key in [
            "matrix",
            "metrics",
            "tree-output",
            "clade-report",
            "tree-summary",
            "clade-sources",
        ] {
            if let Some(p) = r.opt(key).map(Path::new) {
                ensure!(!p.try_exists()?, "--{key} destination exists");
                ensure!(
                    !paths.contains(&p),
                    "--{key} duplicates another output path"
                );
                paths.push(p);
            }
        }
        // X 10.6.0 CLI passes 80 as a fraction. The joint branch is
        // selected but the invalid level is skipped, so neither the
        // 2D contours nor the 1D substitute HPDs are emitted. X GUI uses 0.80.
        let x_default_2d_omitted = x && !r.flag("no-hpd2d") && r.opt("hpd2d").is_none();
        Ok(Self {
            compat: r.compat,
            topology,
            heights,
            min_frequency,
            min_count: number("limit-count", if x { 0 } else { 1 }, 0)?,
            hpd: levels("hpd-intervals", "0.95", true)?,
            min_hpd: number("hpd-limit", if x { 10 } else { 1 }, 1)?,
            kde: r.flag("kde") || r.opt("kde-count").is_some() || r.opt("kde-limit").is_some(),
            kde_steps: if x { 100 } else { kde_count },
            min_kde: if x { kde_count } else { kde_limit },
            x_default_2d_omitted,
            bivariate: if r.flag("no-hpd2d") || x_default_2d_omitted {
                vec![]
            } else {
                levels("hpd2d", "0.8", false)?
            },
            sampled_ancestors: fx && !r.flag("no-sa"),
            discrete: r.flag("force-discrete"),
            external: r.flag("external"),
            fixed: r.flag("fixed-topology"),
            low_memory: r.flag("low-memory"),
            full_header: fx || r.flag("nexus-header"),
            compact: r.flag("compact-clades"),
            block: number("block-size", 64, 1)?,
        })
    }
}
