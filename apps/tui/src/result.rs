use anyhow::Result;
use serde_json::Value;
use sophy_service::{jobs::Pages, monitor::Frame};
use std::fmt::Write;

pub struct Series {
    pub label: String,
    pub points: Vec<(f64, f64)>,
}
#[derive(Default, Copy, Clone, PartialEq)]
pub enum Metric {
    #[default]
    Trace,
    Ess,
    Rhat,
}
fn field(v: &Value) -> String {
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
    pub scatter: bool,
    pub omitted: usize,
    pub label: String,
    pub rows: Vec<Value>,
}
fn number(v: &Value) -> String {
    v.as_f64()
        .map(|n| format!("{n:.6}"))
        .unwrap_or_else(|| "—".into())
}
fn points(v: &Value) -> Vec<(f64, f64)> {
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
        self.label.clear();
        if let Ok(json) = serde_json::from_slice::<Value>(&data) {
            self.raw = serde_json::to_string_pretty(&json)?;
            if let Some(rows) = json.as_array() {
                self.rows = rows.clone();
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
    pub fn table(&mut self) {
        let Some(first) = self.rows.first() else {
            return;
        };
        if let Some(items) = first["preview"].as_array() {
            self.series = items
                .iter()
                .filter_map(|s| {
                    let coords = points(&s["points"]);
                    (!coords.is_empty()).then(|| Series {
                        label: s["label"].as_str().unwrap_or("preview").into(),
                        points: coords,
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
                "scatter" | "bubble" | "joint" | "correlation" | "estimates" | "interval"
            );
            self.omitted = first["preview_omitted_layers"].as_u64().unwrap_or(0) as usize;
        }
        if first.get("clade").is_some() {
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
    fn live_series(&mut self) {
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
                        points: coords,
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
        for p in &f.parameters {
            let name = p["column"].as_str().unwrap_or("?");
            let d = &p["diagnostics"];
            let _ = writeln!(
                self.text,
                "\n{name}    R-hat {}    Bulk ESS {}    Tail ESS {}",
                number(&d["rhat"]),
                number(&d["ess_bulk"]),
                number(&d["ess_tail"])
            );
            if let Some(reason) = d["reason"].as_str() {
                let _ = writeln!(self.text, "  {reason}");
            }
            for x in p["chains"].as_array().into_iter().flatten() {
                let s = &x["summary"];
                let _ = writeln!(
                    self.text,
                    "  chain {}    mean {}    median {}    ESS {}    ESS/h {}",
                    x["chain"],
                    number(&s["mean"]),
                    number(&s["median"]),
                    number(&s["ess"]),
                    number(&x["ess_per_hour"])
                );
            }
        }
        self.raw = serde_json::to_string_pretty(&f)?;
        self.live = Some(f);
        self.live_series();
        Ok(())
    }
}
