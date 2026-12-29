//! Deterministic, nonrecursive NEXUS and typed reports.
use crate::clades::{Catalog, Id, NONE};
use crate::collect::Annotations;
use crate::options::{Heights, Settings, Topology};
use crate::selection::{Plan, Source};
use crate::topology::Target;
use crate::traits::{Fields, Summary};
use anyhow::{Result, bail, ensure};
use serde::{Serialize, Serializer, ser::SerializeSeq};
use serde_json::Value;
use sophy_model::{Compat, Format};
use std::io::Write;

fn taxon(w: &mut dyn Write, name: &str) -> Result<()> {
    if !name
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | '|'))
        || name.parse::<u64>().is_ok()
    {
        write!(w, "'{}'", name.replace('\'', "''"))?;
    } else {
        write!(w, "{name}")?;
    }
    Ok(())
}
fn real(w: &mut dyn Write, x: f64) -> Result<()> {
    ensure!(x.is_finite(), "non-finite annotation value");
    if x == 0. {
        w.write_all(b"0.0")?;
    } else if x.fract() == 0. && x.abs() < 1e16 {
        write!(w, "{x:.1}")?;
    } else {
        write!(w, "{x}")?;
    }
    Ok(())
}
fn metadata(w: &mut dyn Write, v: &Value, key: &str, compat: Compat) -> Result<()> {
    match v {
        Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap();
            if key.contains("%HPD_") && !key.ends_with("_modality") && compat != Compat::Sophy {
                if compat == Compat::Beastx {
                    write!(w, "{x:.8}")?;
                } else {
                    write!(w, "{x:5.2}")?;
                }
            } else {
                real(w, x)?;
            }
        }
        Value::Number(n) => write!(w, "{n}")?,
        Value::Bool(b) => write!(w, "{b}")?,
        Value::String(s) => {
            let integral = s.parse::<i64>().is_ok() && !key.ends_with(".set");
            let plain = compat == Compat::Beast2
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'));
            if plain || integral {
                write!(w, "{s}")?;
            } else {
                write!(w, "\"{}\"", s.replace('"', "\"\""))?;
            }
        }
        Value::Array(array) => {
            w.write_all(b"{")?;
            for (i, entry) in array.iter().enumerate() {
                if i != 0 {
                    w.write_all(b",")?;
                }
                metadata(w, entry, key, compat)?;
            }
            w.write_all(b"}")?;
        }
        _ => bail!("unsupported annotation value for {key}"),
    }
    Ok(())
}
fn attributes(w: &mut dyn Write, fields: &Fields, compat: Compat) -> Result<()> {
    if !fields.is_empty() {
        w.write_all(b"[&")?;
        for (i, (k, v)) in fields.iter().enumerate() {
            if i > 0 {
                w.write_all(b",")?;
            }
            write!(w, "{k}=")?;
            metadata(w, v, k, compat)?;
        }
        w.write_all(b"]")?;
    }
    Ok(())
}
pub(crate) fn native_bytes(fields: &Summary, root: bool, compat: Compat) -> Result<Vec<u8>> {
    let mut data = vec![u8::from(
        !root || compat == Compat::Beast2 || !fields.edge_attributes.is_empty(),
    )];
    attributes(&mut data, &fields.attributes, compat)?;
    if data[0] != 0 {
        data.push(b':');
        attributes(&mut data, &fields.edge_attributes, compat)?;
    }
    Ok(data)
}
fn nexus(
    ctx: &sophy_model::Context,
    cat: &Catalog,
    target: &Target,
    annotations: &Annotations,
    opt: &Settings,
    w: &mut dyn Write,
) -> Result<()> {
    writeln!(w, "#NEXUS\n")?;
    if opt.full_header && opt.compat != Compat::Beastx {
        writeln!(
            w,
            "Begin taxa;\n  Dimensions ntax={};\n  Taxlabels",
            cat.names.len()
        )?;
        for (i, name) in cat.names.iter().enumerate() {
            if i.is_multiple_of(1024) {
                ctx.check()?;
            }
            write!(w, "    ")?;
            taxon(w, name)?;
            writeln!(w)?;
        }
        writeln!(w, "  ;\nEnd;")?;
    }
    writeln!(w, "Begin trees;")?;
    if opt.full_header {
        writeln!(w, "  Translate")?;
        for (i, name) in cat.names.iter().enumerate() {
            if i.is_multiple_of(1024) {
                ctx.check()?;
            }
            write!(w, "    {} ", i + 1)?;
            taxon(w, name)?;
            writeln!(w, "{}", if i + 1 < cat.names.len() { "," } else { "" })?;
        }
        writeln!(w, "  ;")?;
    }
    if opt.compat == Compat::Beast2 {
        let topology = match opt.topology {
            Topology::Mcc => "MCC",
            Topology::Mscc => "MSCC",
            _ => "target",
        };
        let heights = match opt.heights {
            Heights::Mean => "mean",
            Heights::Median => "median",
            Heights::Keep => "keep",
            Heights::Ca => "CA",
        };
        write!(w, "tree TREE_{topology}_{heights} = ")?;
    } else {
        write!(w, "tree TREE1 = [&R] ")?;
    }
    let root = target.tree.nodes.len() - 1;
    let mut todo = vec![(root, 0)];
    while let Some((i, k)) = todo.pop() {
        if i.is_multiple_of(1024) {
            ctx.check()?;
        }
        let node = &target.tree.nodes[i];
        if k < node.children.len() {
            if k == 0 {
                w.write_all(b"(")?;
            } else {
                w.write_all(b",")?;
            }
            todo.push((i, k + 1));
            todo.push((node.children[k], 0));
            continue;
        }
        if node.children.is_empty() {
            if opt.full_header {
                write!(w, "{}", target.layout.ids[i] as usize + 1)?;
            } else {
                taxon(w, &node.label)?;
            }
        } else {
            w.write_all(b")")?;
            if !node.label.is_empty() {
                taxon(w, &node.label)?;
            }
        }
        let bytes = if annotations.values.native {
            annotations.values.bytes(i)?
        } else {
            std::borrow::Cow::Owned(native_bytes(
                &annotations.values.summary(i)?,
                i == root,
                opt.compat,
            )?)
        };
        w.write_all(&bytes[1..])?;
        if bytes[0] != 0 {
            real(w, node.length)?;
        }
    }
    writeln!(w, ";\nEnd;")?;
    ctx.check()
}

#[derive(Serialize)]
struct Row<'a> {
    id: Id,
    #[serde(skip_serializing_if = "Option::is_none")]
    clade: Option<Vec<&'a str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    children: Option<Vec<Id>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    taxon: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sampled_ancestor: Option<&'a str>,
    count: usize,
    total: usize,
    support: f64,
    mean: Option<f64>,
    ca: Option<f64>,
    on_target: bool,
    on_mcc: bool,
    height: Option<f64>,
    length: Option<f64>,
    #[serde(flatten)]
    summary: Option<Summary>,
}
#[derive(Serialize)]
pub(crate) struct Comparison {
    pub common: usize,
    pub target: usize,
    pub reference: usize,
}
#[derive(Serialize)]
struct Credibility {
    internal_nodes: usize,
    minimum: f64,
    mean: f64,
    median: f64,
    equal_one: usize,
    strictly_above: std::collections::BTreeMap<&'static str, usize>,
}
impl Credibility {
    fn of(cat: &Catalog, target: &Target, n: usize) -> Result<Self> {
        let mut p = target
            .layout
            .ids
            .iter()
            .filter(|&&id| !cat[id].leaf())
            .map(|&id| cat[id].supports(n))
            .collect::<Vec<_>>();
        let internal_nodes = p.len();
        let d = crate::distribution::Distribution::sort(&mut p)?;
        // The X release labels one line "credibility 1.0", but calls
        // getTopCladeCount with a strict threshold on all four lines.
        // Keep both counts so full-support nodes remain identifiable.
        let strictly_above = [("1.0", 1.), ("0.99", 0.99), ("0.95", 0.95), ("0.5", 0.5)]
            .into_iter()
            .map(|(key, t)| (key, internal_nodes - d.sorted.partition_point(|&v| v <= t)))
            .collect();
        Ok(Self {
            internal_nodes,
            minimum: d.min,
            mean: d.mean,
            median: d.median,
            equal_one: internal_nodes - d.sorted.partition_point(|&v| v < 1.),
            strictly_above,
        })
    }
}
#[derive(Serialize)]
struct Overview<'a> {
    settings: &'a Settings,
    chains: &'a [crate::selection::Chain],
    samples: usize,
    branches: u64,
    branch_scope: &'static str,
    leaves: usize,
    source: Option<Source>,
    score: Option<f64>,
    reference: Option<&'a Comparison>,
    passes: usize,
    batches: usize,
    temp_peak_bytes: u64,
    selection_peak_bytes: u64,
    reduction_peak_bytes: u64,
    partition_cleanup: &'static str,
    index_bytes: u64,
    batch_estimate_bytes: u64,
    negative_edges: &'a [usize],
    weakest_internal_support: f64,
    target_credibility: Credibility,
    taxa: &'a [String],
    warnings: Vec<(usize, &'a [String])>,
}
pub(crate) struct Export<'a> {
    pub plan: &'a Plan<'a>,
    pub cat: &'a Catalog,
    pub target: &'a Target,
    pub annotations: &'a Annotations,
    pub opt: &'a Settings,
    pub comparison: Option<Comparison>,
}
impl Export<'_> {
    fn rows(&self) -> impl Iterator<Item = Result<Row<'_>>> {
        let cat = self.cat;
        let ann = self.annotations;
        let compact = self.opt.compact;
        let n = self.plan.count;
        cat.ids().filter_map(move |id| {
            let item = &cat[id];
            let i = ann.at(id);
            if !compact && item.leaf() || item.count == 0 && i.is_none() {
                return None;
            }
            let summary = match i {
                Some(index) => match ann.values.summary(index) {
                    Ok(mut s) => {
                        if self.target.tree.nodes[index].length < 0. {
                            s.warnings
                                .push("negative branch after height assignment".into());
                        }
                        Some(s)
                    }
                    Err(e) => return Some(Err(e)),
                },
                None => None,
            };
            Some(Ok(Row {
                id,
                clade: (!compact).then(|| cat.labels(id)),
                children: (compact && !item.leaf()).then(|| match i {
                    Some(index) => self.target.tree.nodes[index]
                        .children
                        .iter()
                        .map(|&child| self.target.layout.ids[child])
                        .collect(),
                    None => item.children.to_vec(),
                }),
                taxon: item.leaf().then(|| cat.names[id as usize].as_str()),
                sampled_ancestor: (item.ancestor != NONE)
                    .then(|| cat.names[item.ancestor as usize].as_str()),
                count: item.count,
                total: n,
                support: item.supports(n),
                mean: item.mean(),
                ca: if self.opt.fixed {
                    item.mean()
                } else if self.opt.heights == Heights::Ca && i.is_some() {
                    i.map(|j| self.target.layout.heights[j])
                } else {
                    ann.common.as_ref().map(|s| s[id as usize])
                },
                on_target: i.is_some(),
                on_mcc: self.opt.topology == Topology::Mcc && i.is_some(),
                height: i.map(|k| self.target.layout.heights[k]),
                length: i.map(|k| self.target.tree.nodes[k].length),
                summary,
            }))
        })
    }
    fn tsv(&self, w: &mut dyn Write) -> Result<()> {
        writeln!(
            w,
            "id\tclade\tcount\ttotal\tsupport\tmean\tca\ton_target\theight\tlength\tattributes\tsampled_ancestor"
        )?;
        let show = |v: Option<f64>| v.map_or_else(|| "NA".into(), |x| x.to_string());
        for r in self.rows() {
            self.plan.ctx.check()?;
            let r = r?;
            writeln!(
                w,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                r.id,
                if let Some(name) = r.taxon {
                    serde_json::to_string(name)?
                } else if let Some(names) = r.clade {
                    serde_json::to_string(&names)?
                } else {
                    serde_json::to_string(&r.children)?
                },
                r.count,
                r.total,
                r.support,
                show(r.mean),
                show(r.ca),
                u8::from(r.on_target),
                show(r.height),
                show(r.length),
                serde_json::to_string(&r.summary)?,
                serde_json::to_string(&r.sampled_ancestor)?
            )?;
        }
        Ok(())
    }
    pub fn write(&self, w: &mut dyn Write) -> Result<()> {
        let r = self.plan.req;
        let a = self.annotations;
        let n = self.plan.count;
        let tree = |s: &mut dyn Write| nexus(self.plan.ctx, self.cat, self.target, a, self.opt, s);
        if let Some(path) = r.opt("tree-output") {
            self.plan.ctx.atomic(path.as_ref(), tree)?;
        }
        if let Some(path) = r.opt("clade-report") {
            self.plan.ctx.atomic(path.as_ref(), |s| self.tsv(s))?;
        }
        if let Some(path) = r.opt("tree-summary") {
            let target_credibility = Credibility::of(self.cat, self.target, n)?;
            let warnings = a.warnings.iter().map(|(&k, v)| (k, v.as_slice())).collect();
            let overview = Overview {
                settings: self.opt,
                chains: &self.plan.chains,
                samples: n,
                branches: self.plan.external_clades.unwrap_or_else(|| {
                    self.cat
                        .internal()
                        .filter(|&k| self.cat[k].count > 0)
                        .count() as u64
                }),
                branch_scope: if self.opt.external && self.plan.external_clades.is_none() {
                    "target"
                } else {
                    "posterior"
                },
                leaves: self.cat.names.len(),
                source: self.target.source,
                score: self.target.score,
                reference: self.comparison.as_ref(),
                passes: self.plan.passes,
                batches: a.batches,
                temp_peak_bytes: self.plan.external_peak.max(a.peak),
                selection_peak_bytes: self.plan.external_peak,
                reduction_peak_bytes: a.peak,
                // collect() returns only after the private partition directory
                // has been successfully closed, or if it was never created.
                partition_cleanup: if a.batches > 1 {
                    "removed"
                } else {
                    "not_needed"
                },
                index_bytes: self.cat.bytes(),
                batch_estimate_bytes: a.max_batch_bytes,
                negative_edges: &a.negative,
                weakest_internal_support: target_credibility.minimum,
                target_credibility,
                taxa: &self.cat.names,
                warnings,
            };
            self.plan
                .ctx
                .atomic(path.as_ref(), |s| Ok(serde_json::to_writer(s, &overview)?))?;
        }
        match r.format {
            Format::Json => {
                let mut serializer = serde_json::Serializer::new(&mut *w);
                let mut sequence = serializer.serialize_seq(None)?;
                for row in self.rows() {
                    self.plan.ctx.check()?;
                    sequence.serialize_element(&row?)?;
                }
                sequence.end()?;
                writeln!(w)?;
            }
            Format::Tsv => self.tsv(w)?,
            Format::Native => tree(w)?,
        }
        Ok(())
    }
}
