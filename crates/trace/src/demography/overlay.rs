//! Independent bindings for the additive Temporal Analysis commands.
//! The log frames, row selection, tree events and grid belong to the parent.
use super::model;
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Deserializer, de};
use sophy_model::{Action, Compat, Context, Request};
use std::{collections::BTreeMap, fmt};

const SKYLINE: &[&str] = &["groups", "skyline-populations", "change", "growth-rate"];
const DENSITY: &[&str] = &["density-column", "absolute-dates"];

pub(super) struct Curve {
    pub name: String,
    pub number: usize,
    // Only the model-specific options and compatibility profile are read by
    // the binders. Do not copy the input list or overlay document per curve.
    pub settings: Request,
}

// serde_json::Value and BTreeMap normally accept the last of two identical
// keys. A repeated binding must fail instead of silently changing a curve.
struct Fields(BTreeMap<String, String>);
impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Object;
        impl<'de> de::Visitor<'de> for Object {
            type Value = Fields;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object containing a model and string bindings")
            }
            fn visit_map<M: de::MapAccess<'de>>(self, mut map: M) -> Result<Fields, M::Error> {
                let mut fields = BTreeMap::new();
                while let Some((key, value)) = map.next_entry::<String, String>()? {
                    if fields.insert(key, value).is_some() {
                        return Err(de::Error::custom("duplicate temporal curve field"));
                    }
                }
                Ok(Fields(fields))
            }
        }
        deserializer.deserialize_map(Object)
    }
}

pub(super) fn parse(
    text: &str,
    r: &Request,
    ctx: &Context,
    budget: &mut u64,
) -> Result<Vec<Curve>> {
    for key in [
        "map",
        "populations",
        "skyride-populations",
        "skygrid-populations",
        "cutoff",
    ]
    .iter()
    .chain(SKYLINE)
    .chain(DENSITY)
    {
        ensure!(
            r.opt(key).is_none(),
            "global --{key} conflicts with per-curve bindings"
        );
    }
    // Charge a conservative allowance for map nodes, strings, requests and
    // indexing even for densely packed objects, before allocating the array.
    *budget = budget
        .checked_sub((text.len() as u64).saturating_mul(64))
        .context("temporal bindings exceed memory limit")?;
    let entries: Vec<Fields> =
        serde_json::from_str(text).context("invalid temporal overlay array")?;
    ensure!(
        !entries.is_empty(),
        "temporal overlay needs at least one curve"
    );
    let base = Request {
        action: Action::Demography,
        compat: r.compat,
        ..Request::default()
    };
    let mut counts = BTreeMap::new();
    let mut curves = Vec::with_capacity(entries.len());
    for (i, Fields(mut options)) in entries.into_iter().enumerate() {
        ctx.check()?;
        let id = i + 1;
        let name = options
            .remove("model")
            .with_context(|| format!("missing model on temporal curve {id}"))?;
        let allowed = match name.as_str() {
            "skyline" => SKYLINE,
            "time-density" => {
                ensure!(
                    options.contains_key("density-column"),
                    "time-density curve {id} needs density-column"
                );
                DENSITY
            }
            model if model::MODELS.contains(&model) => &["map"],
            _ => anyhow::bail!("unknown model {name} on temporal curve {id}"),
        };
        for (key, value) in &options {
            ensure!(
                allowed.contains(&key.as_str()),
                "invalid {key} for {name} curve {id}"
            );
            ensure!(
                !value.trim().is_empty(),
                "empty {key} on temporal curve {id}"
            );
            if matches!(key.as_str(), "growth-rate" | "absolute-dates") {
                ensure!(
                    matches!(value.as_str(), "true" | "false"),
                    "{key} must be true or false on curve {id}"
                );
            }
        }
        let settings = Request {
            options,
            ..base.clone()
        };
        ensure!(
            !settings.flag("absolute-dates") || r.compat == Compat::Sophy,
            "absolute-dates applies only to Sophy time-density (curve {id})"
        );
        let number = counts.entry(name.clone()).or_insert(0);
        *number += 1;
        curves.push(Curve {
            name,
            number: *number,
            settings,
        });
    }
    Ok(curves)
}
