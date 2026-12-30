//! Headless vector graphics. All dimensions are in points. Text remains
//! selectable in PDF and is checked against the available fonts before export.
use super::{Context, Layer, Request, layout};
use anyhow::{Context as _, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::Path,
};
use svg2pdf::usvg;
const FONT: &[u8] = include_bytes!("../../assets/NotoSans-Regular.ttf");
// tidyplots 0.4.0, see specs/tidyplots.tsv. The first six keys are
// colors_discrete_friendly, followed by colors_discrete_seaside.
// Both executables and the WebView compile the same immutable palette.
// It is never loaded from a user path or selected according to the UI theme.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Style<'a> {
    #[serde(borrow)]
    discrete: [&'a str; 11],
    mako: [&'a str; 11],
    spectral: [&'a str; 17],
    chain_order: [usize; 6],
    chain_dash: [&'a str; 6],
    density_fill: f64,
    violin_fill: f64,
    box_fill: f64,
    bar_fill: f64,
    bar_edge: f64,
    scatter_alpha: f64,
    translucent_alpha: f64,
    burn_alpha: f64,
    marker_fill: &'a str,
    missing: &'a str,
    burn_area: f64,
    stroke: f64,
}
static STYLE: std::sync::LazyLock<Style<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(crate::FIGURE_STYLE).expect("embedded figure style")
});
fn ramp(colors: &[&str], fraction: f64) -> String {
    let x = fraction.clamp(0., 1.) * (colors.len() - 1) as f64;
    let i = (x as usize).min(colors.len() - 2);
    let mut rgb = String::from("#");
    for k in [1, 3, 5] {
        let channel =
            |index: usize| u8::from_str_radix(&colors[index][k..k + 2], 16).unwrap() as f64;
        let value = channel(i) + (channel(i + 1) - channel(i)) * (x - i as f64);
        write!(rgb, "{:02x}", value.round() as u8).unwrap();
    }
    rgb
}
fn discrete(i: usize, count: usize) -> String {
    if (2..6).contains(&count) {
        // tidyplots' default "evenly" samples the two endpoints, and
        // floors each intermediate palette index.
        STYLE.discrete[i * 5 / (count - 1)].into()
    } else if count <= STYLE.discrete.len() {
        STYLE.discrete[i].into()
    } else {
        ramp(&STYLE.discrete, i as f64 / (count - 1) as f64)
    }
}
/// Choose the higher contrast of black and white in linear-light sRGB.
/// The background always comes from our six-digit palettes above.
fn contrast_ink(background: &str) -> &'static str {
    let linear = |offset: usize| {
        let n = u8::from_str_radix(&background[offset..offset + 2], 16).unwrap() as f64 / 255.;
        if n <= 0.04045 {
            n / 12.92
        } else {
            libm::pow((n + 0.055) / 1.055, 2.4)
        }
    };
    let light = 0.2126 * linear(1) + 0.7152 * linear(3) + 0.0722 * linear(5);
    if (light + 0.05).powi(2) >= 1.05 * 0.05 {
        "#000000"
    } else {
        "#ffffff"
    }
}
fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
        .replace(['\r', '\n', '\t'], " ")
}
fn fonts(r: &Request, labels: &str) -> Result<usvg::Options<'static>> {
    let mut options = usvg::Options {
        font_family: "Noto Sans".into(),
        ..Default::default()
    };
    let db = options.fontdb_mut();
    db.load_font_data(FONT.to_vec());
    let primary = ttf_parser::Face::parse(FONT, 0)
        .map_err(|_| anyhow::anyhow!("invalid bundled chart font"))?;
    // A single face gives stable font object allocation as well as consistent
    // line metrics. Fall back by individual glyph only for mixed scripts that
    // no one installed face covers.
    let glyphs: BTreeSet<_> = labels
        .chars()
        .filter(|c| !c.is_whitespace())
        .chain('!'..='~')
        .collect();
    let mut missing: BTreeSet<_> = glyphs
        .iter()
        .copied()
        .filter(|c| primary.glyph_index(*c).is_none())
        .collect();
    if missing.is_empty() {
        return Ok(options);
    }
    for path in r.opt("plot-font").into_iter().chain([
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
    ]) {
        if Some(path) != r.opt("plot-font") && !Path::new(path).is_file() {
            continue;
        }
        ensure!(
            std::fs::metadata(path)
                .context("cannot open chart font")?
                .len()
                <= r.memory_limit,
            "chart font exceeds memory budget"
        );
        let data = std::fs::read(path).context("cannot open chart font")?;
        let face =
            ttf_parser::Face::parse(&data, 0).map_err(|_| anyhow::anyhow!("invalid chart font"))?;
        if !missing.iter().any(|&c| face.glyph_index(c).is_some()) {
            continue;
        }
        missing.retain(|&ch| face.glyph_index(ch).is_none());
        let single = glyphs.iter().all(|&c| face.glyph_index(c).is_some());
        let index = db.faces().count();
        db.load_font_data(data);
        if single {
            let family = db
                .faces()
                .nth(index)
                .and_then(|font| font.families.first())
                .context("chart font has no family name")?
                .0
                .clone();
            options.font_family = family;
            return Ok(options);
        }
        if missing.is_empty() {
            break;
        }
    }
    if let Some(&ch) = missing.first() {
        anyhow::bail!(
            "no chart glyph for U+{:04X}, supply a compatible --plot-font",
            ch as u32
        )
    }
    Ok(options)
}

/// Reserve the widest advance of each glyph across the loaded faces. SVG
/// viewers can select a different fallback face from the embedded PDF.
struct Widths(BTreeMap<char, f64>);
impl Widths {
    fn new(options: &usvg::Options<'_>, labels: &str) -> Self {
        let mut widths: BTreeMap<char, f64> =
            labels.chars().chain(' '..='~').map(|c| (c, 0.0)).collect();
        for info in options.fontdb.faces() {
            options.fontdb.with_face_data(info.id, |bytes, index| {
                if let Ok(font) = ttf_parser::Face::parse(bytes, index) {
                    let em = f64::from(font.units_per_em());
                    for (&ch, width) in &mut widths {
                        if let Some(advance) = font
                            .glyph_index(ch)
                            .and_then(|id| font.glyph_hor_advance(id))
                        {
                            *width = width.max(1.07 * f64::from(advance) / em);
                        }
                    }
                }
            });
        }
        // Use the advance of the actual fonts for narrow repeated letters.
        // A blanket lower bound per glyph pushed e.g. skygrid.logPopSize
        // labels into a vertical layout even when a horizontal row fit.
        for width in widths.values_mut() {
            if *width == 0. {
                *width = 1.1;
            }
        }
        Self(widths)
    }
    fn text(&self, s: &str, size: f64) -> f64 {
        s.chars()
            .map(|c| self.0.get(&c).copied().unwrap_or(1.1))
            .sum::<f64>()
            * size
    }
}
fn number(x: f64) -> String {
    if x == 0. {
        return "0".into();
    }
    if !(0.001..1e6).contains(&x.abs()) {
        let sci = format!("{x:.4e}");
        let (mantissa, exponent) = sci.split_once('e').unwrap();
        format!(
            "{}e{exponent}",
            mantissa.trim_end_matches('0').trim_end_matches('.')
        )
    } else {
        format!("{x:.5}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}
// A narrow range at a large offset can round all six labels to one value.
// Increase the displayed precision only where that actually happens.
fn ticks(lo: f64, hi: f64, automatic: bool) -> Vec<(f64, String)> {
    // Choose short, memorable tick labels without rounding the plotted values
    // or shifting the data limits. Keep exact endpoints for explicit ranges,
    // extreme magnitudes and tiny spans at a large offset.
    let span = hi - lo;
    if automatic && span > 1e-5 * lo.abs().max(hi.abs()) {
        let decade = libm::pow(10., libm::floor(libm::log10(span / 5.)));
        for unit in [1., 2., 2.5, 5., 10., 20.] {
            let step = unit * decade;
            let first = (lo / step).ceil();
            let n = (hi / step).floor() - first + 1.;
            if (4. ..=7.).contains(&n) {
                let ticks = (0..n as usize)
                    .map(|i| (first + i as f64) * step)
                    .map(|x| (x, number(x)))
                    .collect::<Vec<_>>();
                if !ticks.windows(2).any(|w| w[0].1 == w[1].1) {
                    return ticks;
                }
            }
        }
    }
    let mut values = (0..=5)
        .map(|i| lo + (hi - lo) * (i as f64 / 5.))
        .collect::<Vec<_>>();
    values.dedup();
    let mut labels = values.iter().copied().map(number).collect::<Vec<_>>();
    for precision in 5..=16 {
        if !labels.windows(2).any(|x| x[0] == x[1]) {
            break;
        }
        labels = values.iter().map(|x| format!("{x:.precision$e}")).collect();
    }
    values.into_iter().zip(labels).collect()
}
fn log_ticks(lo: f64, hi: f64) -> Vec<(f64, String)> {
    let first = lo.log10().ceil() as i32;
    let last = hi.log10().floor() as i32;
    let step = ((last - first + 1).max(1) as usize).div_ceil(10);
    let mut result: Vec<_> = (first..=last)
        .step_by(step)
        .map(|n| 10f64.powi(n))
        .filter(|x| *x >= lo && *x <= hi)
        .map(|x| (x, number(x)))
        .collect();
    if result.len() < 2 {
        result = vec![(lo, number(lo)), (hi, number(hi))];
    }
    result
}
fn title_case(name: &str) -> String {
    match name {
        "acf" => "Autocorrelation".into(),
        "kde" => "Kernel density".into(),
        "joint" => "Joint marginal".into(),
        "demography" => "Population history".into(),
        _ => {
            let mut s = name.replace('-', " ");
            s[0..1].make_ascii_uppercase();
            s
        }
    }
}
fn text(s: &mut String, x: f64, y: f64, anchor: &str, size: f64, value: &str) {
    write!(
        s,
        r#"<text x="{x:.3}" y="{y:.3}" text-anchor="{anchor}" font-size="{size}">{}</text>"#,
        xml(value)
    )
    .unwrap();
}
#[derive(Clone, Copy)]
struct View {
    left: f64,
    top: f64,
    w: f64,
    h: f64,
    lo: f64,
    hi: f64,
    bottom: f64,
    upper: f64,
    log: bool,
}
impl View {
    fn x(self, x: f64) -> f64 {
        self.left + (x - self.lo) / (self.hi - self.lo) * self.w
    }
    fn y(self, y: f64) -> f64 {
        let scaled = if self.log {
            (self.upper.log10() - y.log10()) / (self.upper.log10() - self.bottom.log10())
        } else {
            (self.upper - y) / (self.upper - self.bottom)
        };
        self.top + scaled * self.h
    }
    // Intersect the visible parameter intervals on the two axes. A segment
    // can cross the viewport even when both of its endpoints are outside.
    fn intersects(self, a: (f64, f64), b: (f64, f64)) -> bool {
        let (mut start, mut end) = (0f64, 1f64);
        let f = |x: f64| if self.log { x.log10() } else { x };
        for (p, q, lo, hi) in [
            (a.0, b.0, self.lo, self.hi),
            (f(a.1), f(b.1), f(self.bottom), f(self.upper)),
        ] {
            if p == q {
                if p < lo || p > hi {
                    return false;
                }
            } else {
                let x = (lo - p) / (q - p);
                let y = (hi - p) / (q - p);
                start = start.max(x.min(y));
                end = end.min(x.max(y));
            }
        }
        start <= end
    }
    fn visible(self, l: &Layer<'_>, r: &Request) -> bool {
        if family(l) == "distribution" {
            let b = l.bounds.unwrap();
            return b.min <= self.upper && b.max >= self.bottom;
        }
        let line = matches!(l.kind, "kde" | "demography" | "diagnostics")
            || l.kind == "trace" && r.opt("style").unwrap_or("line") == "line";
        let mut previous = None;
        for d in l.data.iter() {
            if !d.x.is_finite() || !d.y.is_finite() {
                previous = None;
                continue;
            }
            let half = if l.kind == "histogram" {
                l.width.unwrap_or_default() / 2.
            } else {
                0.
            };
            let (low, high) = match l.kind {
                "bar" | "histogram" | "acf" => (d.y.min(0.), d.y.max(0.)),
                "demography" if !r.flag("hide-interval") => (
                    d.lower.unwrap_or(d.y).min(d.y),
                    d.upper.unwrap_or(d.y).max(d.y),
                ),
                _ => (d.y, d.y),
            };
            if d.x + half >= self.lo
                && d.x - half <= self.hi
                && low <= self.upper
                && high >= self.bottom
            {
                return true;
            }
            if line {
                if let Some((point, burn)) = previous
                    && burn == d.burn
                    && self.intersects(point, (d.x, d.y))
                {
                    return true;
                }
                previous = Some(((d.x, d.y), d.burn));
            }
        }
        false
    }
}
pub(super) fn range(
    spec: Option<&str>,
    mut lo: f64,
    mut hi: f64,
    margin: f64,
) -> Result<(f64, f64)> {
    if let Some(value) = spec {
        let (a, b) = value
            .split_once("..")
            .context("plot range must be MIN..MAX")?;
        lo = crate::data::calendar(a)?;
        hi = crate::data::calendar(b)?;
    } else {
        if !lo.is_finite() || !hi.is_finite() {
            lo = 0.;
            hi = 1.;
        }
        if lo == hi {
            let h = (lo.abs() * 0.1).max(0.5);
            lo -= h;
            hi += h;
        }
        let delta = (hi - lo) * margin;
        lo -= delta;
        hi += delta;
    }
    ensure!(lo < hi && (hi - lo).is_finite(), "invalid plot range");
    Ok((lo, hi))
}

fn family(layer: &Layer<'_>) -> &'static str {
    match layer.kind {
        "interval" | "box" | "violin" => "distribution",
        "histogram" | "kde" => "density",
        v => v,
    }
}
pub(super) fn groups(
    r: &Request,
    layers: &[Layer<'_>],
    visible: impl IntoIterator<Item = usize>,
) -> Vec<Vec<usize>> {
    let mut panels = Vec::<Vec<usize>>::new();
    for i in visible {
        let l = &layers[i];
        let same = |other: &Layer<'_>| {
            r.opt("plot-layout") != Some("layer")
                && (r.opt("plot-layout") != Some("parameter") || l.parameter == other.parameter)
                && family(l) == family(other)
                && l.unit == other.unit
                && !matches!(l.kind, "bubble" | "correlation")
                && (l.x_labels == other.x_labels
                    || (r.opt("plot-layout") == Some("overlay")
                        && l.kind == "bar"
                        && l.parameter == other.parameter))
                && l.y_labels == other.y_labels
        };
        if let Some(indices) = panels.iter_mut().find(|indices| same(&layers[indices[0]])) {
            indices.push(i);
        } else {
            panels.push(vec![i]);
        }
    }
    if r.opt("plot-layout") == Some("layer") && layers.first().is_some_and(|l| l.kind == "trace") {
        // The interactive trace grid lists the chains of one parameter
        // together. Input frames themselves are stored in chain order.
        let mut order = BTreeMap::new();
        for l in layers {
            let next = order.len();
            order.entry(&l.parameter).or_insert(next);
        }
        panels.sort_by_key(|panel| order[&layers[panel[0]].parameter]);
    }
    panels
}
pub(super) fn slots(r: &Request) -> Result<Vec<usize>> {
    let Some(value) = r.opt("plot-slots") else {
        return Ok(vec![]);
    };
    let mut slots = Vec::with_capacity(r.inputs.len());
    let mut seen = BTreeSet::new();
    for v in value.split(',') {
        let slot = v
            .parse::<usize>()
            .context("plot-slots must be positive integer chain identifiers")?;
        ensure!(
            slot > 0 && seen.insert(slot),
            "plot-slots must be unique positive integers"
        );
        slots.push(slot);
        ensure!(
            slots.len() <= r.inputs.len(),
            "plot-slots needs one identifier per input"
        );
    }
    ensure!(
        slots.len() == r.inputs.len(),
        "plot-slots needs one identifier per input"
    );
    Ok(slots)
}

/// Count the full selection even when only a few columns are requested for
/// an interactive plot. This affects ink only, never the input projection.
pub(super) fn column_span(r: &Request) -> Result<Option<(usize, usize)>> {
    let Some(value) = r.opt("plot-columns") else {
        return Ok(None);
    };
    let (start, total) = value
        .split_once('/')
        .context("plot-columns requires START/TOTAL")?;
    let offset = start
        .parse::<usize>()?
        .checked_sub(1)
        .context("plot-columns starts at one")?;
    let total = total.parse::<usize>()?;
    ensure!(
        r.action == sophy_model::Action::Trace
            && !r.columns.is_empty()
            && offset
                .checked_add(r.columns.len())
                .is_some_and(|n| n <= total)
            && total.checked_mul(r.inputs.len().max(1)).is_some()
            && matches!(
                r.opt("panel"),
                Some("density" | "histogram" | "box" | "violin" | "kde" | "estimates" | "interval")
            )
            && !r.flag("combined")
            && !r.flag("workspace")
            && !r.flag("workspace-index"),
        "plot-columns requires a marginal page within the full selection"
    );
    Ok(Some((offset, total)))
}

#[derive(serde::Serialize)]
pub(super) struct Paint {
    color: String,
    dash: &'static str,
    alpha: f64,
}

fn alpha(kind: &str, translucent: bool) -> f64 {
    match kind {
        "kde" => STYLE.density_fill,
        "violin" => STYLE.violin_fill,
        "interval" | "box" => STYLE.box_fill,
        "bar" | "histogram" => STYLE.bar_fill,
        "scatter" if translucent => STYLE.translucent_alpha,
        "scatter" => STYLE.scatter_alpha,
        _ => 1.,
    }
}

// Preserve the identity of chains when a user disables, removes or
// re-enables other files. Ordinary scientific grouping remains available.
pub(super) fn palette(r: &Request, layers: &[Layer<'_>]) -> Result<(Vec<Paint>, usize)> {
    let slots = slots(r)?;
    let stable = !r.flag("pool-marginals") && (!slots.is_empty() || r.flag("workspace"));
    let by = r.opt("group-by").unwrap_or("trace");
    let span = column_span(r)?;
    let files = if r.flag("pool-marginals") {
        1
    } else {
        r.inputs.len().max(1)
    };
    let mut positions = BTreeMap::new();
    if let Some((offset, _)) = span {
        let labels = r
            .opt("rename")
            .unwrap_or("")
            .split(',')
            .filter_map(|pair| pair.split_once('='))
            .collect::<BTreeMap<_, _>>();
        for (i, name) in r.columns.iter().enumerate() {
            let label = labels.get(name.as_str()).copied().unwrap_or(name);
            positions.insert(label, offset + i);
        }
    }
    let mut names = BTreeMap::new();
    let indexes: Vec<_> = layers
        .iter()
        .map(|l| {
            let key = match by {
                "file" => l.chain.to_string(),
                "both" => l.label.clone(),
                _ => l.group.clone().unwrap_or_else(|| l.parameter.clone()),
            };
            let next = names.len();
            *names.entry(key).or_insert(next)
        })
        .collect();
    let count = if stable {
        r.inputs.len()
    } else if let Some((_, total)) = span {
        match by {
            "file" => files,
            "both" => files * total,
            _ => total,
        }
    } else {
        names.len()
    };
    let paints = indexes
        .into_iter()
        .zip(layers)
        .enumerate()
        .map(|(i, (key, l))| {
            let (color, dash) = if stable && l.chain > 0 {
                let slot = slots.get(l.chain - 1).copied().unwrap_or(l.chain) - 1;
                let order = &STYLE.chain_order;
                let color = STYLE.discrete[order[slot % order.len()]];
                let line = STYLE.chain_dash[slot / order.len() % STYLE.chain_dash.len()];
                (color.to_string(), line)
            } else if let Some((_, total)) = span
                && let Some(&position) = positions.get(l.parameter.as_str())
            {
                let file = l.chain.saturating_sub(1).min(files - 1);
                let index = file * total + position;
                let group = match by {
                    "file" => file,
                    "both" => index,
                    _ => position,
                };
                (discrete(group, count), dash(index))
            } else {
                (discrete(key, names.len()), dash(i))
            };
            Paint {
                color,
                dash,
                alpha: alpha(l.kind, r.flag("translucent")),
            }
        })
        .collect::<Vec<_>>();
    Ok((paints, count))
}

struct Pane<'a> {
    indices: Vec<usize>,
    layers: &'a [Layer<'a>],
    xlabel: String,
    ylabel: String,
    x: Vec<String>,
    y: Vec<String>,
    xticks: Vec<(f64, String)>,
    yticks: Vec<(f64, String)>,
    view: View,
    extra: f64,
    right_margin: f64,
}
impl<'a> Pane<'a> {
    fn plan(
        r: &Request,
        layers: &'a [Layer<'a>],
        indices: Vec<usize>,
        x_range: Option<&str>,
        y_range: Option<&str>,
        widths: &Widths,
    ) -> Result<Self> {
        let first = &layers[indices[0]];
        let set = family(first);
        let unit = first.unit.as_str();
        let mut x = first.x_labels.clone();
        if set == "bar" && r.opt("plot-layout") == Some("overlay") {
            // Match alignedFrequencies even when a hidden file contributes
            // the only observation of a level, or files disagree on order.
            let mut seen = BTreeSet::new();
            x = layers
                .iter()
                .filter(|l| l.kind == "bar" && l.parameter == first.parameter)
                .flat_map(|l| &l.x_labels)
                .filter(|label| seen.insert(label.as_str()))
                .cloned()
                .collect();
        }
        let y = first.y_labels.clone();
        let mut xlo = f64::INFINITY;
        let mut xhi = f64::NEG_INFINITY;
        let mut ylo = f64::INFINITY;
        let mut yhi = f64::NEG_INFINITY;

        let history = if set == "demography" {
            Some(layout::history(r, layers, &indices, x_range, y_range)?)
        } else {
            None
        };
        let log = history.is_some_and(|axes| axes.log);
        for &index in &indices {
            if history.is_some() {
                break;
            }
            let l = &layers[index];
            if set == "distribution" {
                let b = l.bounds.unwrap();
                ylo = ylo.min(b.min).min(b.low);
                yhi = yhi.max(b.max).max(b.high);
                x.push(l.group.clone().unwrap_or_else(|| l.label.clone()));
                if l.kind != "violin" {
                    continue;
                }
            }
            for d in l.data.iter() {
                if !d.x.is_finite() || !d.y.is_finite() {
                    continue;
                }
                let (u, v) = if l.kind == "violin" {
                    (d.y, d.x)
                } else {
                    (d.x, d.y)
                };
                let half = if l.kind == "histogram" {
                    l.width.unwrap_or(0.) / 2.
                } else {
                    0.
                };
                xlo = xlo.min(u - half);
                xhi = xhi.max(u + half);
                ylo = ylo.min(d.lower.unwrap_or(v)).min(v);
                yhi = yhi.max(d.upper.unwrap_or(v)).max(v);
            }
        }
        if matches!(set, "bar" | "density" | "acf") {
            ylo = ylo.min(0.);
            yhi = yhi.max(0.);
        }
        let (lo, hi) = if let Some(axes) = history {
            axes.x.into()
        } else if !x.is_empty() {
            (-0.5, x.len() as f64 - 0.5)
        } else if let super::Data::Trace { origin, .. } = first.data
            && origin != 0
            && r.opt("plot-layout").is_some()
            && let Some((a, b)) = x_range.and_then(|v| v.split_once(".."))
        {
            // The Tracer brush returns decimal state identifiers. Subtract
            // the origin as integers before projecting large states to f64.
            let lo = super::state_delta(a.parse()?, origin);
            let hi = super::state_delta(b.parse()?, origin);
            ensure!(lo < hi, "invalid trace state range");
            (lo, hi)
        } else {
            range(x_range, xlo, xhi, 0.02)?
        };
        let (bottom, upper) = if let Some(axes) = history {
            axes.y.into()
        } else if !y.is_empty() {
            (-0.5, y.len() as f64 - 0.5)
        } else if y_range.is_none() && matches!(set, "bar" | "density") && ylo == 0. && yhi > 0. {
            // Frequencies/densities have a natural baseline at the x axis.
            range(None, 0., yhi * 1.06, 0.)?
        } else {
            range(y_range, ylo, yhi, 0.06)?
        };
        let labels = first
            .parameter
            .split_once(" × ")
            .unwrap_or(("Value 1", "Value 2"));
        let (xlabel, ylabel): (String, String) = match set {
            "trace" => {
                let origin = if let super::Data::Trace { origin, .. } = first.data {
                    origin
                } else {
                    0
                };
                (
                    if origin == 0 {
                        "Original state".into()
                    } else {
                        format!("Original state - {origin}")
                    },
                    match r.opt("plot-layout") {
                        Some("layer") => first.label.clone(),
                        Some("parameter") => first.parameter.clone(),
                        _ => "Value".into(),
                    },
                )
            }
            "diagnostics" => (
                "Original state".into(),
                r.opt("metric").unwrap_or("rhat").into(),
            ),
            "acf" => ("Lag in retained draws".into(), "Correlation".into()),
            "density" => (
                if r.opt("plot-layout") == Some("parameter") {
                    first.parameter.clone()
                } else if unit.is_empty() {
                    "Value".into()
                } else {
                    unit.into()
                },
                if first.relative {
                    "Relative density".into()
                } else {
                    "Density".into()
                },
            ),
            "distribution" => (
                "Parameter or group".into(),
                if unit.is_empty() {
                    "Value".into()
                } else {
                    unit.into()
                },
            ),
            "demography" => (
                "Time".into(),
                if log {
                    format!("{unit} (log10)")
                } else {
                    unit.into()
                },
            ),
            "correlation" => ("Pearson correlation".into(), "".into()),
            "bar" => (first.parameter.clone(), "Probability".into()),
            "scatter" | "bubble" => (labels.0.into(), labels.1.into()),
            _ => ("".into(), "".into()),
        };
        let xticks = if x.is_empty() {
            // The desktop supplies the actual viewport, even at full zoom.
            // Keep the data limits exact and label the axis in readable steps.
            ticks(
                lo,
                hi,
                x_range.is_none() || r.opt("plot-x-ranges").is_some(),
            )
        } else {
            vec![]
        };
        let yticks = if log {
            log_ticks(bottom, upper)
        } else if y.is_empty() {
            ticks(
                bottom,
                upper,
                y_range.is_none() || r.opt("plot-y-ranges").is_some(),
            )
        } else {
            vec![]
        };
        let widest_tick = xticks
            .iter()
            .map(|(_, s)| widths.text(s, 11.))
            .fold(0., f64::max);
        let margin = y
            .iter()
            .chain(yticks.iter().map(|(_, s)| s))
            .map(|v| widths.text(v, 11.))
            .fold(18., f64::max)
            + if ylabel.is_empty() { 31. } else { 51. };
        let widest_label = x.iter().map(|v| widths.text(v, 11.)).fold(0., f64::max);
        let right_margin = (widest_tick / 2. + 14.).max(27.);
        let w = (x.len() as f64 * if set == "correlation" { 60. } else { 52. })
            .max(648.)
            .max(y.len() as f64 * 38.)
            .max(widths.text(&ylabel, 13.) + 24.)
            .max(widths.text(&xlabel, 13.) + 24.)
            .max(xticks.len().saturating_sub(1) as f64 * (widest_tick + 12.))
            .ceil();
        // Leave one full tick-width of breathing room between neighboring
        // labels. Never rotate by a diagonal angle or shorten a parameter ID.
        let extra = if (widest_label + 12.) * x.len() as f64 > w {
            widest_label
        } else {
            0.
        };
        // Square data rectangle in physical points, independently of
        // labels, legend placement, number of panels and numerical ranges.
        // A unit on the state axis need not equal one on the value axis.
        let h = w;
        let view = View {
            left: margin.max(right_margin),
            top: 0.,
            w,
            h,
            lo,
            hi,
            bottom,
            upper,
            log,
        };

        Ok(Self {
            layers,
            indices,
            xlabel,
            ylabel,
            x,
            y,
            xticks,
            yticks,
            view,
            extra,
            right_margin,
        })
    }
    fn axes(&self, out: &mut String, chart_x: f64) {
        let v = self.view;
        let right = v.left + v.w;
        let bottom = v.top + v.h;
        // The L-shaped frame and short, outward ticks are 0.25 mm.
        // Draw a single unfilled path per axis set, never a panel grid.
        write!(
            out,
            r##"<g class="tidy-axes"><path d="M{} {}V{bottom}H{right}" stroke="#000000" stroke-width=".709" fill="none"/>"##,
            v.left, v.top
        ).unwrap();
        let mut xtick = |at: f64, label: &str| {
            write!(
                out,
                r##"<path d="M{at:.3} {bottom}v4" stroke="#000000" stroke-width=".709"/>"##
            )
            .unwrap();
            if self.extra == 0. {
                text(out, at, bottom + 19., "middle", 11., label);
            } else {
                let (x, y) = (at + 4., bottom + 10.);
                write!(out, r#"<g transform="rotate(-90,{x:.3},{y:.3})">"#).unwrap();
                text(out, x, y, "end", 11., label);
                out.push_str("</g>");
            }
        };
        for (x, label) in &self.xticks {
            xtick(v.x(*x), label);
        }
        for (i, label) in self.x.iter().enumerate() {
            xtick(v.x(i as f64), label);
        }
        let mut ytick = |at: f64, label: &str| {
            write!(
                out,
                r##"<path d="M{} {at:.3}h-4" stroke="#000000" stroke-width=".709"/>"##,
                v.left
            )
            .unwrap();
            text(out, v.left - 10., at + 4., "end", 11., label);
        };
        for (y, label) in &self.yticks {
            ytick(v.y(*y), label);
        }
        for (i, label) in self.y.iter().enumerate() {
            ytick(v.y(i as f64), label);
        }
        out.push_str("</g>");
        text(
            out,
            v.left + v.w / 2.,
            bottom
                + if self.extra == 0. {
                    44.
                } else {
                    35. + self.extra
                },
            "middle",
            13.,
            &self.xlabel,
        );
        let y = v.top + v.h / 2.;
        let x = chart_x + 23.;
        write!(out, r#"<g transform="rotate(-90,{x},{y})">"#).unwrap();
        text(out, x, y, "middle", 13., &self.ylabel);
        out.push_str("</g>");
    }
}

fn dash(i: usize) -> &'static str {
    match i % 4 {
        1 => "7 3",
        2 => "2 3",
        3 => "9 3 2 3",
        _ => "none",
    }
}
fn paths(
    out: &mut String,
    v: View,
    l: &Layer<'_>,
    color: &str,
    pattern: &str,
    ctx: &Context,
) -> Result<()> {
    let mut last = None;
    let mut pen = false;
    let mut burn = false;
    let mut isolated = false;
    let mut current = String::new();
    // A one-sample run otherwise contains only an SVG moveto and has no ink.
    let dot = |out: &mut String, last: Option<(f64, f64)>, burn: bool| {
        if let Some((x, y)) = last {
            let opacity = if burn { STYLE.burn_alpha } else { 1. };
            write!(out,r#"<circle cx="{x:.3}" cy="{y:.3}" r="2.5" fill="{color}" fill-opacity="{opacity}"/>"#).unwrap();
        }
    };
    let flush = |out: &mut String, path: &mut String, burn: bool| {
        if !path.is_empty() {
            let opacity = if burn { STYLE.burn_alpha } else { 1. };
            let pattern = if burn { "3 3" } else { pattern };
            write!(out,r#"<path d="{path}" stroke="{color}" stroke-opacity="{opacity}" fill="none" stroke-dasharray="{pattern}" stroke-width="{}" stroke-linejoin="round"/>"#, STYLE.stroke).unwrap();
            path.clear();
        }
    };
    if l.kind == "kde" {
        // Fill down to density zero. Close long paths in bounded fragments
        // sharing a knot so PDF writers never join separate runs.
        let mut area = String::new();
        let base = v.y(0.);
        let mut prev = None;
        let finish = |out: &mut String, area: &mut String, prev: Option<(f64, f64)>| {
            if let Some((x, _)) = prev {
                write!(out, r#"<path d="{area}L{x:.3} {base:.3}Z" fill="{color}" fill-opacity="{}" stroke="none"/>"#,STYLE.density_fill).unwrap();
                area.clear();
            }
        };
        for (i, d) in l.data.iter().enumerate() {
            if i.is_multiple_of(8192) {
                ctx.check()?;
            }
            if d.break_before || !d.x.is_finite() || !d.y.is_finite() {
                finish(out, &mut area, prev.take());
                if !d.x.is_finite() || !d.y.is_finite() {
                    continue;
                }
            }
            let (x, y) = (v.x(d.x), v.y(d.y));
            if area.len() >= 32000 {
                finish(out, &mut area, prev);
                if let Some((px, py)) = prev {
                    write!(area, "M{px:.3} {base:.3}L{px:.3} {py:.3}").unwrap();
                }
            }
            if area.is_empty() {
                write!(area, "M{x:.3} {base:.3}").unwrap();
            }
            write!(area, "L{x:.3} {y:.3}").unwrap();
            prev = Some((x, y));
        }
        finish(out, &mut area, prev);
    }
    for (i, d) in l.data.iter().enumerate() {
        if i.is_multiple_of(8192) {
            ctx.check()?;
        }
        if d.break_before || !d.x.is_finite() || !d.y.is_finite() {
            if isolated {
                dot(out, last, burn);
                isolated = false;
            }
            pen = false;
            last = None;
            if !d.x.is_finite() || !d.y.is_finite() {
                continue;
            }
        }
        let x = v.x(d.x);
        let y = v.y(d.y);
        if isolated && burn != d.burn {
            dot(out, last, burn);
        }
        isolated = last.is_none() || burn != d.burn;
        if burn != d.burn || current.len() >= 32000 {
            flush(out, &mut current, burn);
            pen = false;
            if let Some((px, py)) = last
                && burn == d.burn
            {
                write!(current, "M{px:.3} {py:.3}").unwrap();
                pen = true;
            }
        }
        burn = d.burn;
        write!(current, "{}{x:.3} {y:.3}", if pen { 'L' } else { 'M' }).unwrap();
        pen = true;
        last = Some((x, y));
    }
    flush(out, &mut current, burn);
    if isolated {
        dot(out, last, burn);
    }
    Ok(())
}

fn credible(out: &mut String, v: View, l: &Layer<'_>, r: &Request, color: &str) {
    let points: Vec<_> = if r.flag("hide-interval") {
        vec![]
    } else {
        l.data.iter().collect()
    };
    for band in points.split(|p| p.lower.is_none() || p.upper.is_none()) {
        if band.is_empty() {
            continue;
        }
        let mut path = String::new();
        for (i, p) in band.iter().enumerate() {
            let x = v.x(p.x);
            let y = v.y(p.upper.unwrap());
            write!(path, "{}{x:.3} {y:.3}", if i == 0 { 'M' } else { 'L' }).unwrap();
        }
        for (i, p) in band.iter().rev().enumerate() {
            let x = v.x(p.x);
            let y = v.y(p.lower.unwrap());
            write!(
                path,
                "{}{x:.3} {y:.3}",
                if i == 0 && !r.flag("solid-interval") {
                    'M'
                } else {
                    'L'
                }
            )
            .unwrap();
        }
        if r.flag("solid-interval") {
            write!(
                out,
                r#"<path class="credible-band" d="{path}Z" fill="{color}" fill-opacity="{}"/>"#,
                layout::BAND_ALPHA
            )
            .unwrap();
        } else {
            write!(out,r#"<path d="{path}" stroke="{color}" stroke-opacity=".52" stroke-dasharray="5 3" stroke-width="1" fill="none"/>"#).unwrap();
        }
    }
    for (t, label) in layout::root_lines(r, l) {
        if t < v.lo || t > v.hi {
            continue;
        }
        let x = v.x(t);
        let width = if layout::major_root(label) { 1.8 } else { 1. };
        write!(out,r#"<path class="root-guide" d="M{x:.3} {}v{}" stroke="{color}" stroke-dasharray="1 3" stroke-width="{width}" opacity=".85"><title>Root {label} · {t}</title></path>"#,v.top,v.h).unwrap();
    }
}
fn interval(out: &mut String, v: View, l: &Layer<'_>, index: usize, color: &str) {
    let center = v.x(index as f64);
    let width = (v.x(0.3) - v.x(-0.3)).min(84.);
    let a = center - width / 2.;
    let b = a + width;
    let summary = l.bounds.unwrap();
    let top = v.y(summary.max);
    let bottom = v.y(summary.min);
    let hi = v.y(summary.high);
    let lo = v.y(summary.low);
    let mid = v.y(summary.median);
    let mean = v.y(summary.mean);
    write!(
        out,
        r#"<g stroke="{color}" stroke-width="1.4" fill="none">"#
    )
    .unwrap();
    if l.kind == "violin" {
        out.push_str("<path d=\"");
        for (i, d) in l.data.iter().enumerate() {
            let x = v.x(index as f64 + d.y);
            let y = v.y(d.x);
            write!(out, "{}{x:.3} {y:.3}", if i == 0 { 'M' } else { 'L' }).unwrap();
        }
        write!(out,r#"Z" fill="{color}" fill-opacity="{}"/><path d="M{center} {hi}V{lo}" stroke-width="3"/>"#,STYLE.violin_fill).unwrap();
    } else {
        write!(out,r#"<path d="M{center} {top}V{hi}M{center} {lo}V{bottom}M{a} {top}H{b}M{a} {bottom}H{b}"/>"#).unwrap();
        write!(out,r#"<rect x="{a}" y="{hi}" width="{width}" height="{}" fill="{color}" fill-opacity="{}"/><path d="M{a} {mid}H{b}" stroke-width="2.6"/>"#,(lo-hi).max(0.5),STYLE.box_fill).unwrap();
    }
    write!(
        out,
        r#"<circle cx="{center}" cy="{mean}" r="3.3" fill="{}"/></g>"#,
        STYLE.marker_fill
    )
    .unwrap();
}

fn bubble_color(weight: f64, maximum: f64) -> String {
    ramp(
        &STYLE.mako,
        if maximum > 0. { weight / maximum } else { 0. },
    )
}
fn correlation_color(weight: Option<f64>) -> String {
    weight.map_or_else(
        || STYLE.missing.into(),
        |z| ramp(&STYLE.spectral, (z + 1.) / 2.),
    )
}
/// Use the same colour scale as vector output, even for a subset of sampled cells.
pub(super) fn cell_colors(
    layer: &Layer<'_>,
    values: impl Iterator<Item = Option<f64>>,
) -> Option<Vec<(String, &'static str)>> {
    if !matches!(layer.kind, "correlation" | "bubble") {
        return None;
    }
    let max_weight = if layer.kind == "bubble" {
        layer
            .data
            .iter()
            .filter_map(|d| d.weight)
            .fold(0., f64::max)
    } else {
        1.
    };
    Some(
        values
            .map(|value| {
                let fill = if layer.kind == "bubble" {
                    bubble_color(value.unwrap_or(0.), max_weight)
                } else {
                    correlation_color(value)
                };
                let ink = contrast_ink(&fill);
                (fill, ink)
            })
            .collect(),
    )
}

fn marks(
    out: &mut String,
    pane: &Pane<'_>,
    l: &Layer<'_>,
    r: &Request,
    ctx: &Context,
    (offset, count): (usize, usize),
    color: &str,
) -> Result<()> {
    let v = pane.view;
    let labels = (l.kind == "bar" && pane.x != l.x_labels).then(|| {
        pane.x
            .iter()
            .enumerate()
            .map(|(i, s)| (s, i))
            .collect::<BTreeMap<_, _>>()
    });
    let size = (v.x(0.5) - v.x(-0.5)).min((v.y(-0.5) - v.y(0.5)).abs());
    let max_weight = if l.kind == "bubble" {
        l.data.iter().filter_map(|d| d.weight).fold(0., f64::max)
    } else {
        1.
    };
    let cell_w = v.x(0.5) - v.x(-0.5);
    let cell_h = v.y(-0.5) - v.y(0.5);
    let alpha = if l.kind == "scatter" {
        alpha(l.kind, r.flag("translucent"))
    } else if r.flag("translucent") {
        STYLE.translucent_alpha
    } else {
        0.88
    };
    for (i, d) in l.data.iter().enumerate() {
        if i.is_multiple_of(8192) {
            ctx.check()?;
        }
        if !d.x.is_finite() || !d.y.is_finite() {
            continue;
        }
        let x = v.x(if let Some(ref labels) = labels {
            labels[&l.x_labels[i]] as f64
        } else {
            d.x
        });
        let y = v.y(d.y);
        match l.kind {
            "bubble" => {
                let p = d.weight.unwrap_or(0.);
                let radius = 0.37 * size * (p / max_weight).sqrt();
                let fill = bubble_color(p, max_weight);
                if p > 0. {
                    write!(out,r#"<circle cx="{x:.2}" cy="{y:.2}" r="{radius:.2}" fill="{fill}" stroke="{color}" stroke-width="1.3"/>"#).unwrap();
                }
                if size > 29. {
                    let label = d.count.unwrap_or(0).to_string();
                    let mut font = 11f64.min(1.2 * cell_w / label.len() as f64);
                    let half = font * 0.34 * label.len() as f64;
                    let (mut tx, mut ty, mut ink) = (x, y, "#000000");
                    // Leave room for the 1.3 pt outline and a visible gap
                    // between ink and contour at publication scale.
                    if radius >= half.hypot(font / 2.) + 3. {
                        ink = contrast_ink(&fill);
                    } else if p > 0. {
                        // The label would straddle a tiny bubble. Keep the
                        // bubble centred and put its count in the free space.
                        if radius + 2. * half + 5. < cell_w / 2. {
                            tx += radius + half + 3.;
                        } else {
                            let room = cell_h / 2. - radius;
                            ty += radius + room / 2.;
                            font = font.min(room * 0.7);
                        }
                    }
                    write!(out, r#"<g fill="{ink}">"#).unwrap();
                    text(out, tx, ty + font * 0.36, "middle", font, &label);
                    out.push_str("</g>");
                }
            }
            "correlation" => {
                let fill = correlation_color(d.weight);
                write!(out,r#"<rect x="{}" y="{}" width="{cell_w}" height="{cell_h}" fill="{fill}" stroke="white"/>"#,x-cell_w/2.,y-cell_h/2.).unwrap();
                let label = d.weight.map_or_else(|| "NA".into(), |z| format!("{z:.2}"));
                let ink = contrast_ink(&fill);
                write!(out, r#"<g fill="{ink}">"#).unwrap();
                if r.flag("show-points") && d.x != d.y {
                    let cx = l.source[d.x as usize];
                    let cy = l.source[d.y as usize];
                    let extent = |s: super::Series<'_>| {
                        s.c.data[s.f.start..]
                            .iter()
                            .copied()
                            .filter(|z| z.is_finite())
                            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                                (a.min(v), b.max(v))
                            })
                    };
                    let (x1, x2) = extent(cx);
                    let (y1, y2) = extent(cy);
                    for (_, _, a, b) in cx.pairs(cy) {
                        if x2 > x1 && y2 > y1 {
                            let u = x + ((a - x1) / (x2 - x1) - 0.5) * cell_w * 0.8;
                            let t = y - 7. - ((b - y1) / (y2 - y1) - 0.5) * cell_h * 0.55;
                            write!(
                                out,
                                r#"<circle cx="{u:.2}" cy="{t:.2}" r="1" opacity=".5"/>"#
                            )
                            .unwrap();
                        }
                    }
                    text(out, x, y + cell_h * 0.36, "middle", 11., &label);
                } else {
                    text(out, x, y + 4., "middle", 12., &label);
                }
                out.push_str("</g>");
            }
            "bar" | "histogram" => {
                // The interactive density view overlays complete bins at
                // their own centres. Retain grouped bars in the CLI's
                // original automatic mode unless a display layout was sent.
                let (offset, count) = if r.opt("plot-layout").is_some() {
                    (0, 1)
                } else {
                    (offset, count)
                };
                let span = if l.kind == "bar" {
                    if r.opt("plot-layout").is_some() {
                        0.86
                    } else {
                        0.78
                    }
                } else {
                    l.width.unwrap_or(1.)
                };
                let width = cell_w * span / count as f64;
                let x = x - span * cell_w / 2. + offset as f64 * width;
                let h = v.y(0.) - y;
                write!(out,r#"<rect x="{x:.3}" y="{y:.3}" width="{width:.3}" height="{h:.3}" fill="{color}" fill-opacity="{}" stroke="{color}" stroke-width="{}"/>"#,STYLE.bar_fill,STYLE.bar_edge).unwrap();
            }
            "acf" => {
                let zero = v.y(0.);
                write!(
                    out,
                    r#"<path d="M{x:.3} {zero}V{y:.3}" stroke="{color}" stroke-width="1.2"/>"#
                )
                .unwrap();
            }
            _ => {
                let opacity = if d.burn { STYLE.burn_alpha } else { alpha };
                if r.opt("style") == Some("cross")
                    || (l.kind == "scatter" && r.opt("style").is_none())
                {
                    write!(out,r#"<path d="M{x:.3} {y:.3}m-2 0h4m-2 -2v4" fill="none" stroke="{color}" stroke-opacity="{opacity}"/>"#).unwrap();
                } else {
                    write!(out,r#"<circle cx="{x:.3}" cy="{y:.3}" r="1.9" fill="{color}" fill-opacity="{opacity}"/>"#).unwrap();
                }
            }
        }
    }
    if let Some(cutoff) = l.cutoff {
        write!(
            out,
            r##"<path d="M{} {}v{}" stroke="#a20643" stroke-width="1.7" stroke-dasharray="4 3"/>"##,
            v.x(cutoff as f64),
            v.top,
            v.h
        )
        .unwrap();
    }
    Ok(())
}

pub(super) fn write(r: &Request, ctx: &Context, panel: &str, layers: &[Layer<'_>]) -> Result<()> {
    ensure!(!layers.is_empty(), "cannot render an empty panel");
    let title = r
        .opt("title")
        .map(str::to_owned)
        .unwrap_or_else(|| title_case(panel));
    let mut all = title.clone();
    all.push_str(" · ×");
    for l in layers {
        all.push_str(&l.label);
        for name in l.x_labels.iter().chain(&l.y_labels) {
            all.push_str(name);
        }
    }
    let options = fonts(r, &all)?;
    let widths = Widths::new(&options, &all);
    let selected = layout::selection(r, layers.len())?;
    let groups = groups(r, layers, selected.iter().copied());
    let ranges = layout::ranges(r, groups.len(), false)?;
    let yranges = layout::ranges(r, groups.len(), true)?;
    let mut panes = groups
        .into_iter()
        .zip(ranges)
        .zip(yranges)
        .map(|((indices, x_range), y_range)| {
            Pane::plan(r, layers, indices, x_range, y_range, &widths)
        })
        .collect::<Result<Vec<_>>>()?;
    let (paints, n) = palette(r, layers)?;
    let warning = n > 11;
    let legend = r
        .opt("legend")
        .unwrap_or(if r.compat == sophy_model::Compat::Tracer {
            "none"
        } else {
            "right"
        });
    let item_width = if legend == "none" {
        0.
    } else {
        selected
            .iter()
            .map(|&i| widths.text(&layers[i].label, 12.))
            .fold(56., f64::max)
            + 72.
    };
    let columns = if legend.starts_with("top") || legend.starts_with("bottom") {
        ((648. / item_width).floor() as usize).clamp(1, selected.len())
    } else {
        1
    };
    let legend_w = item_width * columns as f64;
    let legend_h = if legend == "none" {
        0.
    } else {
        22. * selected.len().div_ceil(columns) as f64 + 16.
    };
    let top = if warning { 84. } else { 60. };
    let chart_x = if legend == "left" { legend_w } else { 0. };
    let mut y = top
        + if legend.starts_with("top") {
            legend_h
        } else {
            0.
        };
    let mut chart_w = 0f64;
    for pane in &mut panes {
        let v = &mut pane.view;
        // Integral pane coordinates keep the PDF backend from rounding the
        // two ends of an axis differently when converting to f32 points.
        v.top = f64::ceil(y);
        v.left = (v.left + chart_x).ceil();
        chart_w = chart_w.max(v.left + v.w + pane.right_margin);
        y = v.top + v.h + pane.extra + 61.;
    }
    let width = (chart_w + if legend == "right" { legend_w } else { 0. })
        .max(legend_w + 40.)
        .max(widths.text(&title, 19.) + 54.);
    let height = (y + if legend.starts_with("bottom") {
        legend_h
    } else {
        0.
    })
    .max(top + legend_h)
        + 8.;
    ensure!(
        width <= 14400. && height <= 14400.,
        "plot exceeds a 14,400-point page, select fewer parameters or use shorter labels"
    );
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}"><title>{}</title><rect width="100%" height="100%" fill="white"/><g font-family="{}" fill="#000000">"##,
        xml(&title),
        xml(&options.font_family)
    );
    text(&mut svg, 24., 33., "start", 19., &title);
    if warning {
        text(
            &mut svg,
            24.,
            56.,
            "start",
            11.,
            "Over 11 groups. Similar colours may be difficult to distinguish. Use separate panels or line patterns.",
        );
    }
    if legend != "none" {
        let left = if legend.ends_with("left") {
            24.
        } else if legend.ends_with("right") {
            width - legend_w
        } else {
            (width - legend_w) / 2.
        };
        let at = if legend.starts_with("bottom") { y } else { top };
        for (i, &index) in selected.iter().enumerate() {
            let l = &layers[index];
            let paint = &paints[index];
            let color = &paint.color;
            let u = at + 14. + (i / columns) as f64 * 22.;
            let left = left + (i % columns) as f64 * item_width;
            if matches!(l.kind, "bar" | "histogram") {
                write!(svg,r#"<rect x="{left}" y="{}" width="24" height="10" fill="{color}" fill-opacity="{}" stroke="{color}" stroke-width="{}"/>"#,u-5.,STYLE.bar_fill,STYLE.bar_edge).unwrap();
            } else {
                write!(svg,r#"<path d="M{left} {u}h24" stroke="{color}" stroke-width="3" stroke-dasharray="{}"/>"#,paint.dash).unwrap();
            }
            let label = if r.opt("plot-layout").is_some()
                && (l.chain == 0 || r.inputs.len() == 1)
                && matches!(l.kind, "bar" | "histogram" | "kde")
                && l.group.is_none()
            {
                &l.parameter
            } else {
                &l.label
            };
            text(&mut svg, left + 33., u + 4., "start", 12., label);
        }
    }
    for (page, pane) in panes.iter().enumerate() {
        ctx.check()?;
        pane.axes(&mut svg, chart_x);
        let v = pane.view;
        write!(svg,r##"<clipPath id="pane{page}"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath><g clip-path="url(#pane{page})">"##,v.left,v.top,v.w,v.h).unwrap();
        let mut visible = false;
        for &i in &pane.indices {
            let l = &pane.layers[i];
            if let super::Data::Trace {
                f, origin, skip, ..
            } = l.data
                && f.start > skip
                && !r.flag("hide-burnin")
                && let (Some(first), Some(stop)) = (
                    f.states.get(skip),
                    f.states.get(f.start).or(f.states.last()),
                )
            {
                let x = v.x(super::state_delta(*first, origin));
                let w = v.x(super::state_delta(*stop, origin)) - x;
                if w > 0. {
                    write!(svg, r#"<rect x="{x}" y="{}" width="{w}" height="{}" fill="{}" fill-opacity="{}"/>"#,
                        v.top, v.h, paints[i].color, STYLE.burn_area/pane.indices.len() as f64).unwrap();
                }
            }
        }
        for (k, &i) in pane.indices.iter().enumerate() {
            let l = &pane.layers[i];
            let color = &paints[i].color;
            let pattern = paints[i].dash;
            let mut estimated = l.data.len() as u64;
            if r.flag("show-points") && l.kind == "correlation" {
                estimated = estimated
                    .saturating_mul(l.source.iter().map(|v| v.f.rows()).max().unwrap_or(1) as u64);
            }
            ensure!(
                (svg.len() as u64).saturating_add(estimated.saturating_mul(36))
                    < r.memory_limit / 2,
                "vector graphic exceeds memory budget"
            );
            visible = visible || v.visible(l, r);
            match l.kind {
                "box" | "interval" | "violin" => interval(&mut svg, v, l, k, color),
                "demography" => {
                    credible(&mut svg, v, l, r, color);
                    paths(&mut svg, v, l, color, pattern, ctx)?;
                }
                "trace" if r.opt("style").unwrap_or("line") == "line" => {
                    paths(&mut svg, v, l, color, pattern, ctx)?
                }
                "kde" | "diagnostics" => paths(&mut svg, v, l, color, pattern, ctx)?,
                _ => marks(&mut svg, pane, l, r, ctx, (k, pane.indices.len()), color)?,
            }
        }
        if !visible {
            text(
                &mut svg,
                v.left + v.w / 2.,
                v.top + v.h / 2.,
                "middle",
                15.,
                "No finite observations in this interval",
            );
        }
        svg.push_str("</g>");
    }
    svg.push_str("</g></svg>");
    ctx.check()?;
    let pdf = if r.opt("pdf").is_some() {
        let tree = usvg::Tree::from_str(&svg, &options).context("parse chart SVG")?;
        let conversion = svg2pdf::ConversionOptions {
            pdfa: true,
            ..Default::default()
        };
        let mut pdf = svg2pdf::to_pdf(&tree, conversion, svg2pdf::PageOptions::default())
            .map_err(|e| anyhow::anyhow!("vector PDF export failed: {e:?}"))?;
        super::pdf::stable_resources(&mut pdf)?;
        Some(pdf)
    } else {
        None
    };
    ctx.check()?;
    if let Some(path) = r.opt("svg") {
        ctx.atomic(Path::new(path), |w| Ok(w.write_all(svg.as_bytes())?))?;
    }
    if let Some(tx) = &ctx.vector {
        ensure!(
            svg.len() <= 2 << 20,
            "SVG exceeds the 2 MiB inline limit, export the vector file instead"
        );
        tx.try_send(svg)
            .map_err(|_| anyhow::anyhow!("vector receiver unavailable"))?;
    }
    if let (Some(path), Some(data)) = (r.opt("pdf"), pdf) {
        ctx.atomic(Path::new(path), |w| Ok(w.write_all(&data)?))?;
    }
    Ok(())
}
