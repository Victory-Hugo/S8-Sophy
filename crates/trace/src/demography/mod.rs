//! Posterior trajectories, independent of plotting and file presentation.
//! Only one bin's posterior is sorted at a time.
mod grid;
mod model;
mod overlay;
mod population;
mod tree;

use crate::{data::Frame, export};
use anyhow::{Context as _, Result, bail, ensure};
use grid::{Grid, Point, Root};
use model::{Input, Parameters};
pub use population::skygrid_hints;
use population::{Mapping, Skygrid, Skyline};
use serde::Serialize;
use sophy_model::{Compat, Context, Format, Request};
use std::{io::Write, path::Path};
use tree::{Audit, Events};

#[derive(Debug, Serialize)]
struct History {
    model: String,
    chain: usize,
    compat: Compat,
    compat_version: &'static str,
    input_format: sophy_model::InputFormat,
    burnin: sophy_model::Burnin,
    thin: usize,
    unit: &'static str,
    mapping: Mapping,
    grid: Grid,
    root: Option<Root>,
    pairing: Option<Audit>,
    raw: usize,
    removed: usize,
    retained: usize,
    first_state: i128,
    last_state: i128,
    filter: Option<String>,
    warnings: Vec<&'static str>,
    points: Vec<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview: Option<serde_json::Value>,
}

fn tsv(histories: &[History], w: &mut dyn Write) -> Result<()> {
    writeln!(
        w,
        "chain\tmodel\tcompat\tunit\ttime\theight\tcount\tmean\tmedian\tlower\tupper\tremoved\tretained\tfirst_state\tlast_state\twarnings"
    )?;
    for h in histories {
        let text = |v: Option<f64>| v.map_or_else(|| "NA".to_owned(), |x| x.to_string());
        for p in &h.points {
            writeln!(
                w,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                h.chain,
                h.model,
                h.compat,
                h.unit,
                p.time,
                p.height,
                p.count,
                text(p.mean),
                text(p.median),
                text(p.lower),
                text(p.upper),
                h.removed,
                h.retained,
                h.first_state,
                h.last_state,
                h.warnings.join(" | ")
            )?
        }
    }
    Ok(())
}

fn density(
    r: &Request,
    ctx: &Context,
    f: &Frame,
    grid: Grid,
    rows: &[usize],
    meta: &mut Mapping,
) -> Result<Vec<Point>> {
    let col = r
        .opt("density-column")
        .context("time-density needs --density-column")?;
    let input = Input::bind(col, f)?;
    meta.insert("density-column".into(), col.into());
    let mut counts = vec![0; grid.bins];
    for (j, &row) in rows.iter().enumerate() {
        if j.is_multiple_of(16384) {
            ctx.check()?;
        }
        let x = input.at(row)?;
        let t = if grid.tracer && !grid.calendar {
            grid.youngest
        } else if !grid.tracer && r.flag("absolute-dates") {
            x
        } else {
            grid.time(x)
        };
        let z = (t - grid.min) / grid.spacing;
        if z >= 0. && z < grid.bins as f64 {
            counts[z.floor() as usize] += 1;
        }
    }
    let mut result = Vec::with_capacity(grid.bins + 2);
    for i in 0..grid.bins + 2 {
        let count = if i > 0 && i <= counts.len() {
            counts[i - 1]
        } else {
            0
        };
        let time = grid.min + (i as f64 - 0.5) * grid.spacing;
        let y = count as f64 / grid.spacing / rows.len() as f64;
        let height = if grid.calendar {
            grid.youngest - time
        } else {
            time + grid.youngest
        };
        result.push(Point {
            time,
            height,
            count,
            mean: Some(y),
            ..Point::default()
        });
    }
    Ok(result)
}

struct Selection<'a> {
    r: &'a Request,
    ctx: &'a Context,
    f: &'a Frame,
    rows: &'a [usize],
    events: &'a [Events],
    pairing: Option<Audit>,
    grid: Grid,
    root: Option<Root>,
    budget: u64,
}

impl Selection<'_> {
    fn reconstruct(&self, name: &str, settings: &Request) -> Result<History> {
        let Self {
            r,
            ctx,
            f,
            rows,
            events,
            grid,
            budget,
            ..
        } = *self;
        let mut meta = Mapping::new();
        let mut warnings = vec![];
        if grid.tracer
            && self
                .root
                .as_ref()
                .is_some_and(|root| root.hpd95 == [0., 0.] && root.mean != 0.)
        {
            warnings.push("Tracer leaves quantiles and HPD at zero for constant root heights");
        }
        if self
            .pairing
            .is_some_and(|p| p.missing_logs + p.missing_trees > 0)
        {
            warnings.push("only matched original states are included");
        }
        if grid.tracer && !grid.calendar && grid.min != 0. {
            warnings.push("Tracer ignores the manual lower bound for backward heights");
        }
        let mut unit = "population";
        let mut curves = vec![];
        let mut skygrid = None;
        let mut skyline = None;
        let mut points = match name {
            "time-density" => {
                unit = "probability/time";
                if grid.tracer && !grid.calendar {
                    warnings
                        .push("Tracer maps every backward density observation to the youngest age");
                }
                density(settings, ctx, f, grid, rows, &mut meta)?
            }
            "lineages" => {
                unit = "lineages";
                if grid.tracer {
                    warnings.push("Tracer counts all sampled tips at the present");
                }
                vec![]
            }
            "skyline" | "skyride" => {
                let skyride = name == "skyride";
                skyline = Some(Skyline::bind(
                    settings, f, events, skyride, &mut meta, budget,
                )?);
                if !skyride {
                    let change = settings.opt("change").unwrap_or("stepwise");
                    meta.insert("change".into(), change.into());
                    if settings.flag("growth-rate") {
                        unit = "1/time"
                    }
                    if grid.tracer && change == "exponential" {
                        warnings.push("Tracer exponential Skyline emits empty bins");
                    }
                    if grid.tracer && change == "linear" {
                        warnings.push("Tracer omits the final linear Skyline interval");
                    }
                }
                vec![]
            }
            "skygrid" => {
                let model = Skygrid::bind(r, f, &mut meta)?;
                if grid.tracer {
                    if model.varying_cutoff(rows) {
                        warnings.push("SkyGrid cutoff varies. Tracer uses the first raw cutoff for all samples.");
                    }
                    let points = model.tracer(grid, rows, budget)?;
                    if points.windows(2).any(|pair| pair[0].time == pair[1].time) {
                        warnings.push("Tracer repeats the final knot when extending the curve beyond the SkyGrid cutoff");
                    }
                    points
                } else {
                    skygrid = Some(model);
                    vec![]
                }
            }
            _ => {
                let params = Parameters::bind(settings, name, f, &mut meta)?;
                ensure!(
                    rows.len() as u64 * size_of::<model::Curve>() as u64 <= budget,
                    "trajectory workspace exceeds memory limit"
                );
                curves.reserve_exact(rows.len());
                for (j, &i) in rows.iter().enumerate() {
                    if j.is_multiple_of(16384) {
                        ctx.check()?;
                    }
                    curves.push(params.draw(i, rows[0])?);
                }
                if grid.tracer && name == "two-epoch" {
                    warnings.push(
                        "Tracer uses n2 as the second growth rate and rate2 as the transition",
                    );
                }
                if grid.tracer && name == "exponential-logistic" {
                    warnings
                        .push("Tracer computes the logistic shape using the previous draw's rate");
                }
                vec![]
            }
        };
        let show = !r.flag("quiet");
        if name != "time-density" && !(grid.tracer && name == "skygrid") {
            points.reserve_exact(grid.bins);
            let mut values = Vec::with_capacity(rows.len());
            for (k, (time, height)) in grid.points().into_iter().enumerate() {
                ctx.check()?;
                values.clear();
                if height >= 0. && height <= grid.max_height {
                    for (j, &row) in rows.iter().enumerate() {
                        if j.is_multiple_of(16384) {
                            ctx.check()?
                        }
                        let x = if let Some(model) = &skyline {
                            let Some(x) = model.at(height, j, &events[j]) else {
                                continue;
                            };
                            x
                        } else if let Some(model) = &skygrid {
                            model.at(height, row)?
                        } else if name == "lineages" {
                            events[j].lineages(height, grid.tracer)
                        } else {
                            curves[j].at(height)
                        };
                        ensure!(
                            grid.tracer || x.is_finite() && (unit != "population" || x > 0.),
                            "invalid {name} result at state {}, height {height}",
                            f.states[row]
                        );
                        values.push(x);
                    }
                }
                points.push(Point::sample(time, height, &mut values, r.compat));
                if show {
                    ctx.update("demography bins", (k + 1) as u64, Some(grid.bins as u64))?
                }
            }
        } else if show {
            ctx.update(
                "demography bins",
                points.len() as u64,
                Some(points.len() as u64),
            )?;
        }
        Ok(History {
            model: name.to_owned(),
            chain: f.chain,
            compat: r.compat,
            compat_version: crate::version(r.compat),
            input_format: r.input_format,
            burnin: f.burn,
            thin: r.thin,
            unit,
            mapping: meta,
            grid,
            root: self.root.clone(),
            pairing: self.pairing,
            raw: f.raw_count,
            removed: f.burn_count,
            retained: rows.len(),
            first_state: f.states[rows[0]],
            last_state: f.states[*rows.last().unwrap()],
            filter: r.opt("filter").map(str::to_owned),
            warnings,
            points,
            preview: None,
        })
    }
}

pub(super) fn run(r: &Request, ctx: &Context, frames: &[Frame], w: &mut dyn Write) -> Result<()> {
    ensure!(
        matches!(r.compat, Compat::Tracer | Compat::Sophy),
        "demography supports sophy and tracer profiles"
    );
    let model = r.opt("model").unwrap_or("constant");
    let mut budget = r
        .memory_limit
        .saturating_sub(frames.iter().map(Frame::memory).sum::<u64>());
    let listing = if model == "temporal" {
        r.opt("overlay")
            .context("temporal analysis requires --overlay MODEL,...")?
    } else {
        ensure!(
            r.opt("overlay").is_none(),
            "--overlay requires --model temporal"
        );
        model
    };
    let curves = if model == "temporal" && listing.trim_start().starts_with('[') {
        Some(overlay::parse(listing, r, ctx, &mut budget)?)
    } else {
        None
    };
    let names: Vec<_> = match &curves {
        Some(items) => items.iter().map(|curve| curve.name.as_str()).collect(),
        None => listing.split(',').collect(),
    };
    for (i, &name) in names.iter().enumerate() {
        ensure!(
            model::MODELS.contains(&name)
                || matches!(
                    name,
                    "skyline" | "skyride" | "skygrid" | "lineages" | "time-density"
                ),
            "unknown demographic model {name}"
        );
        ensure!(
            curves.is_some() || !names[..i].contains(&name),
            "duplicate model {name}"
        );
    }
    ensure!(
        names.contains(&"skyline")
            || (!r.flag("growth-rate") && r.opt("change").is_none() && r.opt("groups").is_none()),
        "change, growth-rate and groups apply only to skyline"
    );
    ensure!(
        names.contains(&"time-density") || r.opt("density-column").is_none(),
        "density-column requires time-density"
    );
    ensure!(
        !r.flag("absolute-dates") || (r.compat == Compat::Sophy && names.contains(&"time-density")),
        "absolute-dates applies only to Sophy time-density"
    );
    let paired = names
        .iter()
        .any(|n| matches!(*n, "skyline" | "skyride" | "lineages"));
    let trees: Vec<_> = r
        .opt("trees")
        .map_or_else(Vec::new, |s| s.split(',').map(Path::new).collect());
    if paired {
        ensure!(
            trees.len() == frames.len(),
            "one --trees file per input chain required"
        );
    } else if !trees.is_empty() || r.opt("pairing").is_some() {
        bail!("tree pairing is only for skyline, skyride or lineages");
    }
    let mut histories = vec![];
    let mut shared = None;
    for f in frames {
        let (events, pairing) = if paired {
            let (v, p) = tree::events(r, ctx, f, trees[f.chain - 1], budget)?;
            (v, Some(p))
        } else {
            (vec![], None)
        };
        let rows: Vec<usize> = if paired {
            events.iter().map(|v| v.row).collect()
        } else {
            (f.start..f.states.len()).collect()
        };
        let event_bytes = events
            .iter()
            .map(|e| size_of::<Events>() + (e.tips.capacity() + e.joins.capacity()) * 8)
            .sum::<usize>();
        let workspace = (event_bytes + rows.len() * 24) as u64;
        ensure!(
            workspace <= budget,
            "demographic workspaces exceed memory limit"
        );
        let heights: Vec<f64> = events.iter().map(|e| *e.joins.last().unwrap()).collect();
        let root = Root::summary(r, f, &rows, &heights)?;
        let grid = if let Some(g) = shared {
            g
        } else {
            Grid::new(r, root.as_ref())?
        };
        if model == "temporal" {
            shared = Some(grid);
        }
        for (index, name) in names.iter().enumerate() {
            ctx.check()?;
            let curve = curves.as_ref().map(|items| &items[index]);
            let settings = curve.map_or(r, |item| &item.settings);
            // Hold space for every retained output, but only one live
            // trajectory calculation. Shared tree events stay resident for
            // the remaining curves of this chain.
            let mut remaining = budget
                .checked_sub(workspace)
                .context("demographic workspaces exceed memory limit")?;
            if curve.is_some() {
                let bins = grid.bins + if *name == "time-density" { 2 } else { 0 };
                let required = size_of::<History>()
                    + bins * size_of::<Point>()
                    + grid.bins * size_of::<(f64, f64)>()
                    + r.opt("filter").map_or(0, str::len);
                remaining = remaining
                    .checked_sub(required as u64)
                    .context("temporal output exceeds memory limit")?;
            }
            let result = Selection {
                r,
                ctx,
                f,
                rows: &rows,
                events: &events,
                pairing,
                grid,
                root: root.clone(),
                budget: remaining,
            }
            .reconstruct(name, settings);
            let history = if let Some(item) = curve {
                let mut h = result
                    .with_context(|| format!("chain {}, curve {} ({name})", f.chain, index + 1))?;
                if item.number > 1 {
                    h.model = format!("{name} #{}", item.number);
                }
                h
            } else {
                result?
            };
            let mut bytes = (history.points.capacity() * size_of::<Point>()) as u64;
            if curve.is_some() {
                bytes += (size_of::<History>()
                    + history.model.capacity()
                    + history.filter.as_ref().map_or(0, String::capacity)
                    + history.root.as_ref().map_or(0, |v| v.column.capacity())
                    + history
                        .mapping
                        .iter()
                        .map(|(k, v)| k.capacity() + v.capacity() + 128)
                        .sum::<usize>()) as u64;
            }
            budget = budget
                .checked_sub(bytes)
                .context("demographic output exceeds memory limit")?;
            histories.push(history);
        }
    }
    ctx.check()?;
    if ctx.vector.is_some()
        || ["preview-width", "svg", "pdf"]
            .iter()
            .any(|key| r.opt(key).is_some())
    {
        use crate::panel::{Datum, Layer};
        if curves.is_some() {
            let bytes = histories
                .iter()
                .map(|h| {
                    size_of::<Layer>() as u128 + h.points.len() as u128 * size_of::<Datum>() as u128
                })
                .sum::<u128>();
            ensure!(
                bytes <= budget as u128,
                "temporal plot exceeds memory limit"
            );
        }
        let mean = r.opt("center") == Some("mean");
        let layers = histories
            .iter()
            .map(|h| {
                let dots = h
                    .points
                    .iter()
                    .map(|p| Datum {
                        x: p.time,
                        y: (if mean { p.mean } else { p.median.or(p.mean) }).unwrap_or(f64::NAN),
                        count: Some(p.count),
                        lower: p.lower,
                        upper: p.upper,
                        ..Datum::default()
                    })
                    .collect();
                let mut l = Layer::new(h.chain, &h.model, "demography", dots);
                l.unit = h.unit.into();
                l.root = h.root.as_ref().map(|v| {
                    let mut marks =
                        [v.hpd95[0], v.median, v.mean, v.hpd95[1]].map(|z| h.grid.time(z));
                    if h.grid.tracer && h.model == "skygrid" {
                        // SkyGridDialog omits marks at the far time boundary
                        // and only draws a centre when both centres qualify.
                        for t in &mut marks {
                            if *t <= 0.
                                || (h.grid.calendar && *t <= h.grid.min)
                                || (!h.grid.calendar && *t >= h.grid.max)
                            {
                                *t = f64::NAN;
                            }
                        }
                        if !marks[1].is_finite() || !marks[2].is_finite() {
                            marks[1..=2].fill(f64::NAN);
                        }
                    }
                    marks
                });
                l
            })
            .collect::<Vec<_>>();
        crate::panel::draw(r, ctx, "demography", &layers)?;
        histories[0].preview = Some(crate::panel::preview(r, &layers)?);
    }
    export::traces(r, ctx, frames)?;
    if let Some(path) = r.opt("panel-data") {
        ctx.atomic(Path::new(path), |o| tsv(&histories, o))?;
    }
    match r.format {
        Format::Json => {
            serde_json::to_writer(&mut *w, &histories)?;
            writeln!(w)?;
            Ok(())
        }
        Format::Tsv | Format::Native => tsv(&histories, w),
    }
}
