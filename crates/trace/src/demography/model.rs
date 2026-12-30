//! The sixteen parameterisations in the Tracer v1.7.2 model selector.
//! Units of transition times and reciprocal rates must match the time axis.
use crate::data::{Column, Frame};
use anyhow::{Context as _, Result, bail, ensure};
use sophy_model::{Compat, Request};
use std::collections::BTreeMap;

pub const MODELS: &[&str] = &[
    "constant",
    "exponential",
    "exponential-doubling",
    "logistic",
    "logistic-doubling",
    "expansion",
    "expansion-doubling",
    "constant-exponential",
    "constant-logistic",
    "constant-exponential-constant-size",
    "constant-exponential-constant-rate",
    "exponential-exponential",
    "exponential-logistic",
    "boom-bust",
    "two-epoch",
    "three-epoch",
];
const ARGS: &[&[&str]] = &[
    &["n0"],
    &["n0", "rate"],
    &["n0", "doubling"],
    &["n0", "rate", "shape"],
    &["n0", "doubling", "shape"],
    &["n0", "proportion", "rate"],
    &["n0", "proportion", "doubling"],
    &["n0", "transition", "rate"],
    &["n0", "ancestral", "rate", "shape"],
    &["n0", "ancestral", "transition", "duration"],
    &["n0", "rate", "transition", "duration"],
    &["n0", "rate", "transition", "ancestral-rate"],
    &["n0", "rate", "shape", "transition", "logistic-rate"],
    &["n0", "rate", "spike", "spike-time"],
    &["n0", "rate", "n2", "rate2", "transition"],
    &["n0", "rate", "rate2", "rate3", "transition", "transition2"],
];

fn suffixes(role: &str) -> &'static [&'static str] {
    match role {
        "n0" => &[
            "populationSize",
            "population",
            "popSize",
            "n0",
            "ePopSize",
            "size",
        ],
        "proportion" => &[
            "ancestralProportion",
            "proportion",
            "ancestralSize",
            "ancPopSize",
            "n1",
        ],
        "ancestral" => &[
            "ancestralSize",
            "ancPopSize",
            "n1",
            "ancestralProportion",
            "proportion",
        ],
        "rate" => &[
            "exponentialGrowthRate",
            "exponentialRate",
            "growthRate",
            "expGrowth",
            ".r",
            "rate",
        ],
        "doubling" => &["doublingTime", "doubling", ".t"],
        "shape" => &[
            "logisticShape",
            "shape",
            "halfLife",
            "t50",
            "t_50",
            "time50",
            "logT50",
        ],
        "spike" => &["spikeFactor", "spike", "factor", ".f"],
        "spike-time" => &["cataclysmTime", "spikeTime", "cataclysm", "time", ".t"],
        "transition" => &["transitionTime", "time1", "transition", "t1", "time", ".t"],
        "logistic-rate" => &[
            "logisticGrowthRate",
            "logisticGrowth",
            "logGrowth",
            "logR",
            "logisticRate",
        ],
        "n2" => &[
            "populationSize2",
            "population2",
            "popSize2",
            "n02",
            "n2",
            "size2",
            "pop2",
        ],
        "rate2" => &[
            "exponentialGrowthRate2",
            "exponentialRate2",
            "growthRate2",
            "expGrowth2",
            "growth2",
            "rate2",
            "r2",
        ],
        "duration" => &["growthEpoch", "growthTime", "epoch", "duration", "dt"],
        "ancestral-rate" => &[
            "ancestralGrowthRate",
            "ancestralGrowth",
            "ancestralRate",
            "exponentialGrowthRate2",
            "growthRate2",
            "rate2",
            "r2",
        ],
        "rate3" => &[
            "exponentialGrowthRate3",
            "exponentialRate3",
            "growthRate3",
            "expGrowth3",
            "growth3",
            "rate3",
            "r3",
        ],
        "transition2" => &["transitionTime2", "time2", "transition2", "t2"],
        "root" => &[
            "rootHeight",
            "rootAge",
            "treeHeight",
            "tmrca",
            "root",
            "height",
        ],
        _ => &[],
    }
}

pub(super) fn resolve<'a>(role: &str, f: &'a Frame) -> Option<&'a str> {
    resolve_name(
        role,
        f.columns
            .iter()
            .filter(|c| !c.categorical())
            .map(|c| c.name.as_str()),
    )
}

pub(super) fn resolve_name<'a>(
    role: &str,
    names: impl Iterator<Item = &'a str> + Clone,
) -> Option<&'a str> {
    for suffix in suffixes(role) {
        if let Some(name) = names.clone().find(|name| name.eq_ignore_ascii_case(suffix)) {
            return Some(name);
        }
    }
    for suffix in suffixes(role) {
        if let Some(name) = names.clone().find(|name| {
            name.get(name.len().saturating_sub(suffix.len())..)
                .is_some_and(|end| end.eq_ignore_ascii_case(suffix))
        }) {
            return Some(name);
        }
    }
    None
}

#[derive(Clone, Copy)]
pub(super) enum Input<'a> {
    Value(f64),
    Column(&'a Column, fn(f64) -> f64),
}
impl<'a> Input<'a> {
    pub fn bind(spec: &str, f: &'a Frame) -> Result<Self> {
        if let Some(n) = spec.strip_prefix("const:") {
            let x = n.parse::<f64>()?;
            ensure!(x.is_finite(), "non-finite constant in mapping");
            return Ok(Self::Value(x));
        }
        let (name, fun): (&str, fn(f64) -> f64) =
            if let Some(s) = spec.strip_prefix("exp(").and_then(|v| v.strip_suffix(')')) {
                (s, f64::exp)
            } else if let Some(s) = spec.strip_prefix("log(").and_then(|v| v.strip_suffix(')')) {
                (s, f64::ln)
            } else if let Some(s) = spec.strip_prefix("neg(").and_then(|v| v.strip_suffix(')')) {
                (s, |x| -x)
            } else {
                (spec, |x| x)
            };
        let col = f.column(name)?;
        ensure!(!col.categorical(), "numeric parameter required: {name}");
        Ok(Self::Column(col, fun))
    }
    pub fn at(self, i: usize) -> Result<f64> {
        let x = match self {
            Self::Value(x) => x,
            Self::Column(c, transform) => transform(c.data[i]),
        };
        ensure!(
            x.is_finite(),
            "non-finite mapping at selected draw {}",
            i + 1
        );
        Ok(x)
    }
}

pub(super) fn overrides(r: &Request) -> Result<BTreeMap<&str, &str>> {
    let mut map = BTreeMap::new();
    if let Some(text) = r.opt("map") {
        for pair in text.split(',') {
            let (role, expr) = pair
                .split_once('=')
                .context("map requires parameter=column")?;
            ensure!(
                ARGS.iter().any(|roles| roles.contains(&role)),
                "unknown model role {role}"
            );
            ensure!(
                map.insert(role, expr).is_none(),
                "duplicate mapping for {role}"
            );
        }
    }
    Ok(map)
}

pub(super) struct Parameters<'a> {
    id: usize,
    args: Vec<Input<'a>>,
    tracer: bool,
}
impl<'a> Parameters<'a> {
    pub fn bind(
        r: &Request,
        model: &str,
        f: &'a Frame,
        meta: &mut BTreeMap<String, String>,
    ) -> Result<Self> {
        let id = MODELS
            .iter()
            .position(|&name| name == model)
            .with_context(|| format!("unknown demographic model {model}"))?;
        let map = overrides(r)?;
        let mut args = vec![];
        for &role in ARGS[id] {
            // In the scientifically parameterized two-epoch model, a continuous
            // boundary fixes N2. The release selector nevertheless displays it.
            if role == "n2" && r.compat != Compat::Tracer {
                args.push(Input::Value(0.));
                continue;
            }
            let name = map
                .get(role)
                .copied()
                .or_else(|| resolve(role, f))
                .with_context(|| {
                    format!("missing {role} for {model}; supply --map {role}=COLUMN")
                })?;
            meta.insert(role.to_owned(), name.to_owned());
            args.push(Input::bind(name, f)?);
        }
        Ok(Self {
            id,
            args,
            tracer: r.compat == Compat::Tracer,
        })
    }
    pub fn draw(&self, i: usize, first: usize) -> Result<Curve> {
        let mut v = [0.; 6];
        for (slot, source) in v.iter_mut().zip(&self.args) {
            *slot = source.at(i)?
        }
        let [a, b, c, d, e, f] = v;
        ensure!(a > 0., "n0 must be positive at draw {}", i + 1);
        let doubling = |x: f64| -> Result<f64> {
            ensure!(x != 0., "zero doubling time");
            Ok(std::f64::consts::LN_2 / x)
        };
        let logistic = |ancestral: f64,
                        rate: f64,
                        shape: f64,
                        shape_rate: f64,
                        transition: f64,
                        after: f64|
         -> Result<Curve> {
            ensure!(
                shape > 0. && transition >= 0.,
                "logistic shape must be positive and transition nonnegative"
            );
            let scale = 1. / ((shape_rate * shape).exp() - 2.);
            if !self.tracer {
                ensure!(
                    scale >= 0. && scale.is_finite(),
                    "logistic model requires rate × t50 > ln(2)"
                );
            }
            Ok(Curve::Logistic {
                a,
                ancestral,
                rate,
                scale,
                transition,
                after,
            })
        };
        let epochs = |rates: [f64; 3], t1: f64, t2: f64| -> Result<Curve> {
            ensure!(
                t1 >= 0. && t2 >= t1,
                "epoch transitions must be nonnegative and ordered"
            );
            Ok(Curve::Epochs { a, rates, t1, t2 })
        };
        let inf = f64::INFINITY;
        match self.id {
            0 => Ok(Curve::Constant(a)),
            1 | 2 => Ok(Curve::Exponential(
                a,
                if self.id == 2 { doubling(b)? } else { b },
            )),
            3 | 4 => {
                let rate = if self.id == 4 { doubling(b)? } else { b };
                logistic(0., rate, c, rate, inf, 0.)
            }
            5 | 6 => {
                ensure!(
                    (0.0..=1.).contains(&b),
                    "ancestral proportion must be in [0,1]"
                );
                Ok(Curve::Expansion(
                    a,
                    a * b,
                    if self.id == 6 { doubling(c)? } else { c },
                ))
            }
            7 => epochs([c, 0., 0.], b, inf),
            8 => {
                ensure!(b >= 0., "negative ancestral size");
                logistic(b, c, d, c, inf, 0.)
            }
            9 | 10 => {
                ensure!(d > 0., "growth duration must be positive");
                let rate = if self.id == 9 {
                    ensure!(b > 0., "ancestral size must be positive");
                    (a.ln() - b.ln()) / d
                } else {
                    b
                };
                epochs([0., rate, 0.], c, c + d)
            }
            11 => epochs([b, d, 0.], c, inf),
            12 => {
                // v1.7.2 sets t50 before assigning this draw's growth rate.
                let shape_rate = if self.tracer {
                    if i == first {
                        0.
                    } else {
                        self.args[4].at(i - 1)?
                    }
                } else {
                    e
                };
                logistic(0., e, c, shape_rate, d, b)
            }
            13 => {
                ensure!(c > 0. && d > 0., "spike factor and time must be positive");
                epochs([-c.ln() / d, b, 0.], d, inf)
            }
            14 => {
                if self.tracer {
                    epochs([b, c, 0.], d, inf)
                } else {
                    epochs([b, d, 0.], e, inf)
                }
            }
            15 => epochs([b, c, d], e, f),
            _ => bail!("unknown model"),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Curve {
    Constant(f64),
    Exponential(f64, f64),
    Expansion(f64, f64, f64),
    Epochs {
        a: f64,
        rates: [f64; 3],
        t1: f64,
        t2: f64,
    },
    Logistic {
        a: f64,
        ancestral: f64,
        rate: f64,
        scale: f64,
        transition: f64,
        after: f64,
    },
}
impl Curve {
    pub fn at(self, t: f64) -> f64 {
        match self {
            Self::Constant(n) => n,
            Self::Exponential(n, r) => n * (-r * t).exp(),
            Self::Expansion(n, p, r) => p + (n - p) * (-r * t).exp(),
            Self::Epochs { a, rates, t1, t2 } => {
                let mut exponent = -rates[0] * t.min(t1);
                if t > t1 {
                    exponent -= rates[1] * (t.min(t2) - t1)
                }
                if t > t2 {
                    exponent -= rates[2] * (t - t2)
                }
                a * exponent.exp()
            }
            Self::Logistic {
                a,
                ancestral,
                rate,
                scale,
                transition,
                after,
            } => {
                let q = (-rate * t.min(transition)).exp();
                let n = ancestral + (a - ancestral) * (1. + scale) * q / (scale + q);
                if t <= transition {
                    n
                } else {
                    n * (-after * (t - transition)).exp()
                }
            }
        }
    }
}
