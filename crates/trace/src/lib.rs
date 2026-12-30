//! Reproducible analysis of posterior parameter traces, independent of any UI.
mod batch;
mod cache;
pub use cache::PreviewCache;
mod data;
mod demography;
mod density;
mod diagnostic;
mod export;
mod fft;
mod numeric;
mod panel;
mod report;
mod stats;
mod workspace;
use anyhow::{Result, ensure};
pub use data::{first_input_path, paths as input_paths};
pub use demography::skygrid_hints;
pub use diagnostic::{Diagnostics, diagnostics};
use sophy_model::*;
pub use stats::{Lag, Marginal, Summary, bootstrap_indices, marginal, summarize};
use std::io::Write;

/// Embedded, versioned colour and stroke defaults used by every renderer.
pub const FIGURE_STYLE: &str = include_str!("../assets/figure-style.json");

pub const SPECS: &[Spec] = &[
    Spec::new(
        "workspace",
        "",
        "Trace JSON for one parameter with exact states, burn-in, density and pooled summary",
    ),
    Spec::new(
        "workspace-index",
        "",
        "Trace JSON with scalar summaries for each chain and the pooled sample",
    ),
    Spec::new(
        "workspace-columns",
        "",
        "With workspace, emit up to eight parameters in column then chain order",
    ),
    Spec::new(
        "workspace-range",
        "START..END",
        "Inclusive integer state window for drawing only, preserving full statistics",
    ),
    Spec::new(
        "pool-marginals",
        "",
        "Plot pooled marginals only without assuming a joint state grid",
    ),
    Spec::new(
        "column-batch",
        "N",
        "Read at most N parameters per pass for exact low-memory reports",
    ),
    Spec::new(
        "recursive",
        "",
        "Discover .log, .txt and gzip logs recursively in lexical order",
    ),
    Spec::new(
        "independent",
        "",
        "Separate reports for inputs with different parameter sets",
    ),
    Spec::new(
        "combined",
        "",
        "Add a traditional concatenated estimate (requires matching steps)",
    ),
    Spec::new(
        "common-prefix",
        "",
        "Use equal length prefixes for modern diagnostics; report discarded counts",
    ),
    Spec::new(
        "diagnostic-step",
        "STATES",
        "ESS and split R-hat by original state, positive interval",
    ),
    Spec::new(
        "until-state",
        "STATE",
        "Include draws up to and including this original state",
    ),
    Spec::new(
        "runtime-seconds",
        "SECONDS,..",
        "Measured active duration of the selected draws, per chain",
    ),
    Spec::new(
        "runtime-source",
        "TEXT",
        "How the active duration and any restarts were measured",
    ),
    Spec::new(
        "types",
        "NAME=TYPE,..",
        "Override auto types with real, integer, categorical, boolean or time",
    ),
    Spec::new(
        "rename",
        "NAME=LABEL,..",
        "Label selected parameters in summaries, exports and plots. Select by original name",
    ),
    Spec::new(
        "filter",
        "RULES",
        "Intersect conditions: x=1..3;group=red|green (inclusive)",
    ),
    Spec::new(
        "missing",
        "POLICY",
        "Missing cells: drop per column (default) or error",
    ),
    Spec::new(
        "tag",
        "NAME,..",
        "BEAST 2 parameter names, alias for repeated --column",
    ),
    Spec::new(
        "fields",
        "FIELD,..",
        "TSV fields in order; nested names e.g. diagnostics.rhat",
    ),
    Spec::new(
        "short",
        "",
        "BEAST X wide short report for native/TSV output",
    ),
    Spec::new(
        "std-err",
        "",
        "Include Monte Carlo standard errors in the X short report",
    ),
    Spec::new("ess", "", "Add per-parameter ESS to the X short report"),
    Spec::new("hpd", "", "Add 95% HPD endpoints to the X short report"),
    Spec::new(
        "marginal",
        "NAME",
        "AICM of a named log likelihood, with 1000 bootstrap replicates",
    ),
    Spec::new("seed", "U64", "SplitMix64 bootstrap seed, default 20261229"),
    Spec::new(
        "oneline",
        "",
        "BEAST 2 wide one-line report for native/TSV output",
    ),
    Spec::new("prefix", "TEXT", "BEAST 2 full native output row prefix"),
    Spec::new("quiet", "", "Suppress status updates"),
    Spec::new(
        "raw-trace",
        "PATH",
        "Export selected columns, including discarded rows, as lexical TSV",
    ),
    Spec::new(
        "selected-trace",
        "PATH",
        "Export post-filter rows with original indices and states",
    ),
    Spec::new(
        "display-burnin",
        "",
        "Show discarded prefix only on the trace plot",
    ),
    Spec::new(
        "model",
        "NAME",
        "Demographic model or comma-separated models, default constant",
    ),
    Spec::new(
        "overlay",
        "MODELS",
        "Shared time axis for --model temporal: comma-separated models or a JSON array of models with independent bindings",
    ),
    Spec::new(
        "map",
        "ROLE=EXPR,..",
        "Parameter bindings to columns, exp(C), log(C), neg(C) or const:N",
    ),
    Spec::new(
        "root-height",
        "NAME",
        "Relative root height column, auto-discovered by default",
    ),
    Spec::new(
        "max-height",
        "VALUE",
        "Root HPD lower, median, mean, upper or numeric, default upper (Tracer lower)",
    ),
    Spec::new(
        "age-of-youngest",
        "TIME",
        "Youngest sample as decimal time or YYYY-MM-DD, default 0",
    ),
    Spec::new(
        "direction",
        "AXIS",
        "auto (positive age selects calendar), calendar or backward",
    ),
    Spec::new(
        "time-range",
        "MIN..MAX",
        "Explicit increasing bounds in display coordinates",
    ),
    Spec::new("bins", "N", "Time grid points, 2..2000, default 100"),
    Spec::new(
        "trees",
        "PATH,..",
        "Identified posterior trees, one per input in chain order",
    ),
    Spec::new(
        "pairing",
        "POLICY",
        "Strict state identity (default) or intersect with audit",
    ),
    Spec::new(
        "populations",
        "COLS",
        "Population columns or numbered prefix",
    ),
    Spec::new(
        "skyline-populations",
        "COLS",
        "Skyline population columns or numbered prefix",
    ),
    Spec::new(
        "skyride-populations",
        "COLS",
        "Skyride log population columns or numbered prefix",
    ),
    Spec::new(
        "skygrid-populations",
        "COLS",
        "SkyGrid log population columns or numbered prefix",
    ),
    Spec::new(
        "groups",
        "COLS",
        "Skyline integer group sizes or numbered prefix",
    ),
    Spec::new(
        "cutoff",
        "EXPR",
        "SkyGrid cutoff column or fixed number, default skygrid.cutOff",
    ),
    Spec::new(
        "change",
        "MODE",
        "Skyline stepwise (default), linear or exponential",
    ),
    Spec::new(
        "growth-rate",
        "",
        "Report log population change per time for interpolated Skyline",
    ),
    Spec::new(
        "density-column",
        "EXPR",
        "Time density observation or transformed column",
    ),
    Spec::new(
        "absolute-dates",
        "",
        "Time density column holds absolute calendar dates",
    ),
    Spec::new(
        "panel-data",
        "PATH",
        "Write the exact panel table as UTF-8 TSV",
    ),
    Spec::new(
        "panel",
        "NAME",
        "estimates, interval, trace, acf, density, kde, histogram, violin, box, bar, joint, scatter, bubble, group, correlation, diagnostics",
    ),
    Spec::new(
        "pdf",
        "PATH",
        "Save the panel as a vector PDF with embedded fonts",
    ),
    Spec::new("svg", "PATH", "Save the panel as editable SVG"),
    Spec::new(
        "plot-font",
        "FILE",
        "Additional TrueType or OpenType font for missing glyphs",
    ),
    Spec::new("title", "TITLE", "Chart title"),
    Spec::new("x-range", "MIN..MAX", "Visible horizontal bounds"),
    Spec::new("y-range", "MIN..MAX", "Visible vertical bounds"),
    Spec::new(
        "plot-layout",
        "LAYOUT",
        "Group compatible layers together (overlay), by parameter (parameter), or individually (layer)",
    ),
    Spec::new(
        "plot-layers",
        "N,...",
        "Show these one-based layer numbers in vector figures without filtering statistical results",
    ),
    Spec::new(
        "plot-x-ranges",
        "MIN..MAX,...",
        "Visible horizontal ranges in vector pane order, one per pane",
    ),
    Spec::new(
        "plot-y-ranges",
        "MIN..MAX,...",
        "Visible vertical ranges in vector pane order, one per pane",
    ),
    Spec::new(
        "style",
        "MARK",
        "Line or points on traces, cross or points on scatter plots",
    ),
    Spec::new(
        "numeric-kde",
        "",
        "Plot integer parameters as numeric curves on density panels",
    ),
    Spec::new(
        "plot-slots",
        "N,...",
        "Persistent chain colours in input order, one positive slot per file",
    ),
    Spec::new(
        "plot-columns",
        "START/TOTAL",
        "Preserve parameter colours on a marginal page, starting at one",
    ),
    Spec::new("group-by", "KEY", "Colour by trace (default), file or both"),
    Spec::new(
        "group-style",
        "STYLE",
        "Interval and grouped distributions as box, violin or interval",
    ),
    Spec::new(
        "legend",
        "POSITION",
        "none, top, top-right, right, bottom-right, bottom, bottom-left, left, top-left",
    ),
    Spec::new("translucent", "", "Translucent scatter markers"),
    Spec::new("show-points", "", "Draw paired points on correlation cells"),
    Spec::new(
        "hide-burnin",
        "",
        "Hide discarded prefix in the Tracer trace panel",
    ),
    Spec::new(
        "sample-only",
        "",
        "Limit preview to at most 500 points per layer",
    ),
    Spec::new(
        "full-points",
        "",
        "Disable ESS-based preview sampling on Tracer scatter plots",
    ),
    Spec::new(
        "sample",
        "N",
        "Maximum points per layer in preview only, at least 4",
    ),
    Spec::new(
        "preview-width",
        "N",
        "Requested preview points per layer, at least 4",
    ),
    Spec::new("relative", "", "Scale density or histogram peak to one"),
    Spec::new(
        "bandwidth",
        "H",
        "Positive Gaussian kernel bandwidth in parameter units",
    ),
    Spec::new(
        "density-grid",
        "N",
        "KDE convolution grid, powers of two in 64..65536, default 512",
    ),
    Spec::new(
        "metric",
        "NAME",
        "Diagnostic panel rhat, rhat_rank, rhat_folded, ess, ess_bulk, ess_tail, ess_mean or mcse_mean",
    ),
    Spec::new(
        "center",
        "STAT",
        "Temporal summary mean or median (default)",
    ),
    Spec::new(
        "solid-interval",
        "",
        "Fill the credible interval for demographic layers",
    ),
    Spec::new(
        "hide-interval",
        "",
        "Hide demographic intervals without changing their estimates",
    ),
    Spec::new(
        "population-scale",
        "SCALE",
        "Population axis (linear or log). SkyGrid defaults to base-10 log for positive values",
    ),
    Spec::new(
        "lags",
        "N",
        "Highest displayed autocovariance lag, default 1999",
    ),
];

fn version(profile: Compat) -> &'static str {
    match profile {
        Compat::Sophy => env!("CARGO_PKG_VERSION"),
        Compat::Beast2 => "2.7.8",
        Compat::Beastx => "10.6.0",
        Compat::Tracer => "1.7.2",
    }
}
pub fn validate_options(r: &Request) -> Result<()> {
    workspace::validate(r)?;
    panel::validate_styles(r)?;
    if r.flag("pool-marginals") {
        ensure!(
            !workspace::enabled(r)
                && r.action == Action::Trace
                && matches!(
                    r.opt("panel"),
                    Some(
                        "density"
                            | "kde"
                            | "histogram"
                            | "box"
                            | "violin"
                            | "interval"
                            | "estimates"
                    )
                )
                && !r.flag("combined")
                && !r.flag("independent")
                && !r.flag("short")
                && !r.flag("oneline"),
            "pool-marginals requires an uncombined marginal chart"
        );
    }
    ensure!(
        r.thin > 0 && r.threads > 0,
        "thin and threads must be positive"
    );
    ensure!(
        matches!(r.opt("missing"), None | Some("drop" | "error")),
        "missing policy must be drop or error"
    );
    ensure!(
        !r.flag("short") || !r.flag("oneline"),
        "choose short or oneline"
    );
    ensure!(
        !r.flag("short") || r.compat != Compat::Beast2,
        "BEAST 2 uses --oneline instead of short"
    );
    ensure!(
        !r.flag("oneline") || r.compat != Compat::Beastx,
        "BEAST X uses --short instead of oneline"
    );
    ensure!(
        !r.flag("independent")
            || (!r.flag("combined")
                && !r.flag("common-prefix")
                && !r.flag("short")
                && !r.flag("oneline")
                && r.opt("raw-trace").is_none()
                && r.opt("selected-trace").is_none()
                && r.opt("diagnostic-step").is_none()),
        "independent reports cannot combine or align unmatched columns"
    );
    ensure!(
        !r.flag("combined")
            || (!r.flag("short") && !r.flag("oneline") && r.format != Format::Native),
        "combined estimates require JSON or long TSV"
    );
    ensure!(
        r.opt("runtime-source").is_some() == r.opt("runtime-seconds").is_some(),
        "specify both runtime-seconds and runtime-source"
    );
    ensure!(
        r.opt("panel").is_none_or(|p| panel::NAMES.contains(&p)),
        "unknown panel"
    );
    ensure!(
        !r.flag("full-points") || !r.flag("sample-only"),
        "choose full-points or sample-only"
    );
    ensure!(
        !r.flag("hide-burnin") || !r.flag("display-burnin"),
        "choose hide-burnin or display-burnin"
    );
    for (k, allowed) in [
        ("style", &["line", "points", "cross"][..]),
        ("group-by", &["trace", "file", "both"]),
        ("group-style", &["box", "violin", "interval"]),
        (
            "legend",
            &[
                "none",
                "top",
                "top-right",
                "right",
                "bottom-right",
                "bottom",
                "bottom-left",
                "left",
                "top-left",
            ],
        ),
        (
            "metric",
            &[
                "rhat",
                "rhat_rank",
                "rhat_folded",
                "ess",
                "ess_bulk",
                "ess_tail",
                "ess_mean",
                "mcse_mean",
            ],
        ),
        ("center", &["median", "mean"]),
        ("population-scale", &["linear", "log"]),
        ("plot-layout", &["overlay", "parameter", "layer"]),
    ] {
        ensure!(r.opt(k).is_none_or(|v| allowed.contains(&v)), "invalid {k}");
    }
    let mut outputs = std::collections::HashSet::new();
    if let Some(o) = &r.output {
        outputs.insert(o.as_path());
    }
    for name in ["raw-trace", "selected-trace", "pdf", "svg", "panel-data"] {
        if let Some(p) = r.opt(name) {
            let p = std::path::Path::new(p);
            ensure!(
                outputs.insert(p) && !p.try_exists()?,
                "duplicate or existing export path for {name}"
            );
        }
    }
    Ok(())
}

pub fn run(r: &Request, ctx: &Context, w: &mut dyn Write) -> Result<()> {
    run_with_cache(r, ctx, w, None)
}

/// Cache scope is deliberately chosen by a client session. Standalone calls
/// and exports use the ordinary decoder and hold nothing after returning.
pub fn run_with_cache(
    r: &Request,
    ctx: &Context,
    w: &mut dyn Write,
    cache: Option<&PreviewCache>,
) -> Result<()> {
    validate_options(r)?;
    ctx.check()?;
    if workspace::enabled(r) {
        return workspace::run(r, ctx, w, cache);
    }
    if batch::run(r, ctx, w)? {
        return Ok(());
    }
    ensure!(
        r.action != Action::Demography || r.opt("rename").is_none(),
        "rename is available for parameter reports"
    );
    let mut frames = match cache {
        Some(pool) => pool.load(r, ctx)?,
        None => data::load(r, ctx)?,
    };
    ctx.mark("input_parsed");
    if r.action == Action::Demography {
        return demography::run(r, ctx, &frames, w);
    }
    if let Some(col) = r.opt("marginal") {
        for f in &frames {
            ensure!(
                !f.column(col)?.categorical(),
                "marginal requires a numeric column"
            )
        }
    }
    if let Some(elapsed) = r.opt("runtime-seconds") {
        ensure!(
            elapsed.split(',').count() == frames.len(),
            "one elapsed time per chain required"
        );
    }
    let mut rows = report::summaries(r, ctx, &frames)?;
    ctx.mark("statistics_ready");
    report::relabel(r, &mut frames, &mut rows)?;
    panel::run(r, ctx, &frames, &mut rows)?;
    ctx.check()?;
    export::traces(r, ctx, &frames)?;
    export::write(r, &frames, &rows, w)
}
