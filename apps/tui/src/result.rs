use anyhow::Result;
use serde_json::Value;
use sophy_service::{jobs::Pages, monitor::Frame};
use std::fmt::Write;

#[derive(Default)]
pub struct Series {
    pub label: String,
    pub points: Vec<(f64, f64)>,
    pub slot: usize,
    pub color: Option<u32>,
    pub burn: bool,
    pub kind: String,
    pub interval: Option<[f64; 6]>,
    pub axes: [Vec<String>; 2],
}
#[derive(Default, Copy, Clone, PartialEq)]
pub enum Metric {
    #[default]
    Trace,
    Ess,
    Rhat,
}
pub fn field(v: &Value) -> String {
    match v {
        Value::Null => "—".to_owned(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}
fn updated(v: &Value) -> String {
    v.as_u64()
        .map(|t| format!("{:02}:{:02}:{:02}", t / 3600 % 24, t / 60 % 60, t % 60))
        .unwrap_or_else(|| "—".to_owned())
}
#[derive(Default)]
pub struct View {
    pub pages: Option<Pages>,
    pub offset: u64,
    pub live: Option<Frame>,
    pub text: String,
    pub raw: String,
    pub series: Vec<Series>,
    pub page_index: usize,
    pub parameter: usize,
    pub metric: Metric,
    pub live_chain: usize,
    pub received: Option<std::time::Instant>,
    pub scatter: bool,
    pub omitted: usize,
    pub label: String,
    pub rows: Vec<Value>,
    pub matrix: Vec<(Value, Value)>,
    pub summary: String,
}
fn number(v: &Value) -> String {
    v.as_f64()
        .map(|n| format!("{n:.6}"))
        .unwrap_or_else(|| "—".into())
}
pub fn points(v: &Value) -> Vec<(f64, f64)> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p[0].as_f64()?, p[1].as_f64()?)))
        .collect()
}
impl View {
    pub fn page(&mut self, index: usize) -> Result<()> {
        let Some(source) = self.pages.as_mut() else {
            return Ok(());
        };
        if index >= source.page_count() {
            return Ok(());
        }
        let (offset, data) = source.page(index)?;
        self.page_index = index;
        self.offset = offset;
        self.raw = String::from_utf8_lossy(&data).into_owned();
        self.text.clear();
        self.series.clear();
        self.rows.clear();
        self.summary.clear();
        self.matrix.clear();
        self.label.clear();
        self.scatter = false;
        self.omitted = 0;
        if let Ok(json) = serde_json::from_slice::<Value>(&data) {
            self.raw = serde_json::to_string_pretty(&json)?;
            if let Some(rows) = json.as_array() {
                self.rows = rows.clone();
            } else if let Some(chains) = json.get("chains").and_then(Value::as_array) {
                if let Some(clades) = json["clades"].as_array() {
                    self.tree_trace(&json, chains, clades);
                } else if json["total"].is_number() && json["kind"].is_string() {
                    self.combine_plan(&json, chains);
                }
            } else {
                self.text = self.raw.clone();
            }
            self.table();
        }
        if self.text.is_empty() {
            self.text = self.raw.clone();
        }
        Ok(())
    }
    fn combine_plan(&mut self, plan: &Value, chains: &[Value]) {
        let _ = writeln!(
            self.text,
            "Merge preview · {} · {} chains · {} records retained",
            field(&plan["kind"]),
            chains.len(),
            field(&plan["total"])
        );
        self.text.push_str("chain      input   burn-in   thinned  retained   original states      → output states\n");
        for row in chains {
            let range = |a: &str, b: &str| format!("{}..{}", field(&row[a]), field(&row[b]));
            let _ = writeln!(
                self.text,
                "{:>5} {:>10} {:>9} {:>9} {:>9}   {:20} → {}",
                field(&row["chain"]),
                field(&row["input"]),
                field(&row["burned"]),
                field(&row["thinned"]),
                field(&row["retained"]),
                range("first_state", "last_state"),
                range("first_output", "last_output")
            );
        }
        self.text
            .push_str("\nMappings · t for complete column or taxon order\n");
        for row in chains {
            let source = row["source_width"]
                .as_u64()
                .or_else(|| row["width"].as_u64());
            let order = row["order"].as_array().map_or("unavailable", |values| {
                if source != row["width"].as_u64() {
                    "subset"
                } else if values
                    .iter()
                    .enumerate()
                    .all(|(i, n)| n.as_u64() == Some(i as u64))
                {
                    "unchanged"
                } else {
                    "remapped"
                }
            });
            let _ = writeln!(
                self.text,
                "chain {}   width {} → {} · {} · {} segment(s) · {} step change(s)",
                field(&row["chain"]),
                source.unwrap_or_default(),
                field(&row["width"]),
                order,
                field(&row["segments"]),
                field(&row["interval_changes"])
            );
            if let Some(roles) = row["delphy_columns"].as_array().filter(|v| !v.is_empty()) {
                let shown = roles
                    .iter()
                    .take(8)
                    .map(field)
                    .collect::<Vec<_>>()
                    .join(", ");
                let _ = writeln!(
                    self.text,
                    "  Delphy · {shown}{}",
                    if roles.len() > 8 { " …" } else { "" }
                );
            }
            for warning in row["warnings"].as_array().into_iter().flatten() {
                let _ = writeln!(self.text, "  warning · {}", field(warning));
            }
        }
    }
    fn tree_trace(&mut self, report: &Value, chains: &[Value], clades: &[Value]) {
        self.label = field(&report["metric"]);
        self.summary.push_str(
            "chain     trees       pairs           ACT           ESS     original states\n",
        );
        for row in chains {
            let _ = writeln!(
                self.summary,
                "{:>5} {:>9} {:>11} {:>13} {:>13}     {}..{}",
                field(&row["chain"]),
                field(&row["samples"]),
                field(&row["pairs"]),
                number(&row["act"]),
                number(&row["ess"]),
                field(&row["first"]["state"]),
                field(&row["last"]["state"])
            );
            if let Some(reason) = row["reason"].as_str() {
                let _ = writeln!(self.summary, "  {reason}");
            }
            let values = row["distance_trace"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| Some((p["source"]["state"].as_f64()?, p["symmetric_rf"].as_f64()?)))
                .collect::<Vec<_>>();
            if !values.is_empty() {
                self.series.push(Series {
                    label: format!("chain {}", field(&row["chain"])),
                    points: values,
                    ..Default::default()
                });
            }
        }
        self.summary
            .push_str("\nclade                       max difference    frequencies by chain\n");
        self.text = self.summary.clone();
        self.rows = clades.to_vec();
    }
    pub fn table(&mut self) {
        let Some(first) = self.rows.first() else {
            return;
        };
        if let Some(items) = first["preview"].as_array() {
            self.matrix.clear();
            self.series = items
                .iter()
                .enumerate()
                .filter_map(|(i, s)| {
                    let layer = &first["layers"][i];
                    let kind = layer["kind"].as_str().unwrap_or_default();
                    if kind == "correlation" {
                        self.matrix.push((layer.clone(), s.clone()));
                        return None;
                    }
                    let mut coords = points(&s["points"]);
                    if kind == "violin" {
                        for (value, spread) in &mut coords {
                            (*value, *spread) = (i as f64 + *spread, *value);
                        }
                    }
                    let summary = &layer["summary"];
                    let interval = (|| {
                        Some([
                            summary["min"].as_f64()?,
                            summary["low"].as_f64()?,
                            summary["median"].as_f64()?,
                            summary["high"].as_f64()?,
                            summary["max"].as_f64()?,
                            summary["mean"].as_f64()?,
                        ])
                    })();
                    (!coords.is_empty()).then(|| Series {
                        label: s["label"].as_str().unwrap_or("preview").into(),
                        points: coords,
                        color: s["paint"]["color"]
                            .as_str()
                            .and_then(|v| u32::from_str_radix(v.trim_start_matches('#'), 16).ok()),
                        kind: kind.into(),
                        interval,
                        axes: ["x_labels", "y_labels"].map(|key| {
                            layer[key]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(field)
                                .collect()
                        }),
                        ..Default::default()
                    })
                })
                .collect();
            self.label = first["panel"]
                .as_str()
                .or_else(|| first["model"].as_str())
                .unwrap_or("preview")
                .into();
            self.scatter = matches!(
                self.label.as_str(),
                "scatter" | "bubble" | "joint" | "correlation"
            );
            self.omitted = first["preview_omitted_layers"].as_u64().unwrap_or(0) as usize;
        }
        if first.get("max_difference").is_some() {
            self.text.clone_from(&self.summary);
            for item in &self.rows {
                let label = item["clade"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(",");
                let frequencies = item["frequency"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(number)
                    .collect::<Vec<_>>()
                    .join("  ");
                let _ = writeln!(
                    self.text,
                    "{label:24} {:>18}    {frequencies}",
                    number(&item["max_difference"])
                );
            }
        } else if first.get("clade").is_some() {
            self.text="clade                     count     support          mean            ca   target\n".into();
            for item in &self.rows {
                let name = item["clade"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(",");
                let _ = writeln!(
                    self.text,
                    "{name:24} {:>7} {:>11} {:>13} {:>13}    {}",
                    field(&item["count"]),
                    number(&item["support"]),
                    number(&item["mean"]),
                    number(&item["ca"]),
                    if item["on_target"] == true {
                        "●"
                    } else {
                        "·"
                    }
                );
            }
        } else if first.get("column").is_some() {
            self.text="chain  column                     n           mean         median            ESS        R-hat\n".into();
            for row in &self.rows {
                let _ = writeln!(
                    self.text,
                    "{:>4}   {:22} {:>6} {:>14} {:>14} {:>14} {:>12}",
                    field(&row["chain"]),
                    row["column"].as_str().unwrap_or("?"),
                    field(&row["count"]),
                    number(&row["mean"]),
                    number(&row["median"]),
                    number(&row["ess"]),
                    number(&row["diagnostics"]["rhat"])
                );
            }
        } else if first.get("model").is_some() && first.get("points").is_some() {
            self.text="chain    model                  time            mean          median          lower           upper\n".into();
            for row in &self.rows {
                for pt in row["points"].as_array().into_iter().flatten() {
                    let _ = writeln!(
                        self.text,
                        "{:>5}    {:16} {:>12} {:>15} {:>15} {:>14} {:>15}",
                        field(&row["chain"]),
                        field(&row["model"]),
                        number(&pt["time"]),
                        number(&pt["mean"]),
                        number(&pt["median"]),
                        number(&pt["lower"]),
                        number(&pt["upper"])
                    );
                }
            }
        } else {
            self.text = self.raw.clone()
        }
    }
    pub fn cycle_metric(&mut self) {
        self.metric = match self.metric {
            Metric::Trace => Metric::Ess,
            Metric::Ess => Metric::Rhat,
            Metric::Rhat => Metric::Trace,
        };
        self.live_series();
    }
    pub fn next_parameter(&mut self) {
        self.parameter += 1;
        self.live_series();
    }
    pub fn live_series(&mut self) {
        self.series.clear();
        let Some(f) = self.live.as_ref() else { return };
        if f.parameters.is_empty() {
            return;
        }
        self.parameter %= f.parameters.len();
        let data = &f.parameters[self.parameter];
        let name = field(&data["column"]);
        let history = data["history"].as_array().map_or(&[][..], |v| v.as_slice());
        self.label = format!(
            "{name} · {}",
            match self.metric {
                Metric::Trace => "trace",
                Metric::Ess => "ESS",
                Metric::Rhat => "R-hat",
            }
        );
        if self.metric == Metric::Rhat {
            let coords: Vec<_> = history
                .iter()
                .filter_map(|x| Some((x["state"].as_f64()?, x["diagnostics"]["rhat"].as_f64()?)))
                .collect();
            if !coords.is_empty() {
                self.series.push(Series {
                    label: "R-hat".into(),
                    points: coords,
                    ..Default::default()
                });
            }
        } else {
            for (i, chain) in data["chains"].as_array().into_iter().flatten().enumerate() {
                let coords = if self.metric == Metric::Trace {
                    points(&chain["preview"])
                } else {
                    history
                        .iter()
                        .filter_map(|x| Some((x["state"].as_f64()?, x["ess"][i].as_f64()?)))
                        .collect()
                };
                if !coords.is_empty() {
                    self.series.push(Series {
                        label: format!("chain {}", field(&chain["chain"])),
                        slot: chain["chain"].as_u64().unwrap_or(0) as usize,
                        points: coords,
                        ..Default::default()
                    });
                }
            }
        }
    }
    pub fn frame(&mut self, f: Frame) -> Result<()> {
        self.text="chain  status         complete   retained       latest       cutoff     trees   matched     log UTC   tree UTC\n".into();
        for v in &f.chains {
            let _ = writeln!(
                self.text,
                "{:>4}   {:12} {:>10} {:>10} {:>12} {:>12} {:>9} {:>9}    {:>8}   {:>8}",
                field(&v["chain"]),
                v["status"].as_str().unwrap_or("?"),
                field(&v["complete"]),
                field(&v["retained"]),
                field(&v["latest"]),
                field(&v["cutoff"]),
                field(&v["tree_count"]),
                field(&v["pairing"]["matched"]),
                updated(&v["log_updated"]),
                updated(&v["tree_updated"])
            );
            if let Some(e) = v["error"].as_str() {
                let _ = writeln!(self.text, "  {e}");
            }
        }
        self.series.clear();
        self.received = Some(std::time::Instant::now());
        self.raw.clear();
        self.live = Some(f);
        self.live_table();
        self.live_series();
        Ok(())
    }

    // Display a projection of the same committed frame. Selecting a chain
    // does not re-read files, change diagnostics, or copy chart data.
    pub fn live_table(&mut self) {
        let Some(frame) = &self.live else { return };
        let chain = self.live_chain;
        self.rows = frame
            .parameters
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let record = if chain == 0 {
                    &p["chains"][0]
                } else {
                    p["chains"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|c| c["chain"] == chain)
                        .unwrap_or(&Value::Null)
                };
                let s = &record["summary"];
                serde_json::json!({"column":p["column"],"chain":record["chain"],"index":i,
                "mean":s["mean"],"median":s["median"],"ess":s["ess"]})
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merge_preview_distinguishes_input_from_output_state_and_mapping() {
        let mut v = View::default();
        v.combine_plan(
            &json!({"total":8,"kind":"tree"}),
            &[json!({
            "chain":2,"input":10,"burned":1,"thinned":1,"retained":8,
            "first_state":20,"last_state":90,"first_output":0,"last_output":7,
            "width":3,"order":[1,0,2],"segments":1,"interval_changes":0,
            "warnings":["interval change"]})],
        );
        for expected in [
            "8 records retained",
            "20..90",
            "0..7",
            "remapped",
            "interval change",
        ] {
            assert!(v.text.contains(expected));
        }
    }

    #[test]
    fn topology_summary_preserves_chain_context_when_sorting() {
        let mut v = View::default();
        v.tree_trace(&json!({"metric":"rooted symmetric RF"}),
            &[json!({"chain":1,"samples":2,"pairs":1,"ess":2,"act":1,"first":{"state":20},"last":{"state":50},
            "distance_trace":[{"source":{"state":20},"symmetric_rf":0},{"source":{"state":50},"symmetric_rf":2}]})],
            &[json!({"clade":["A","B"],"max_difference":0.25,"frequency":[0.5,0.75]})]);
        v.table();
        for expected in ["20..50", "A,B", "0.250000", "0.750000", "ESS"] {
            assert_eq!(v.text.matches(expected).count(), 1);
        }
        assert_eq!(v.series[0].points, vec![(20., 0.), (50., 2.)]);
    }
}
