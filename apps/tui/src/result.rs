use anyhow::Result;
use serde_json::Value;
use sophy_service::{jobs::Pages, monitor::Frame};
use std::fmt::Write;

pub const PAGE: u64 = 128 * 1024;
#[derive(Default)]
pub struct View {
    pub pages: Option<Pages>,
    pub offset: u64,
    pub live: Option<Frame>,
    pub text: String,
    pub raw: String,
    pub points: Vec<(f64, f64)>,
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
    pub fn page(&mut self, offset: u64) -> Result<()> {
        let Some(source) = self.pages.as_mut() else {
            return Ok(());
        };
        if offset >= source.len_bytes() {
            return Ok(());
        }
        let data = source.read_range(offset, PAGE as usize)?;
        self.offset = offset;
        self.raw = String::from_utf8_lossy(&data).into_owned();
        self.text.clear();
        self.points.clear();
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
                    item["count"],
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
                    row["chain"],
                    row["column"].as_str().unwrap_or("?"),
                    row["count"],
                    number(&row["mean"]),
                    number(&row["median"]),
                    number(&row["ess"]),
                    number(&row["diagnostics"]["rhat"])
                );
            }
            let preview = &first["preview"];
            if let Some(series) = preview.as_array().and_then(|x| x.first()) {
                self.points = points(&series["points"]);
                self.label = series["label"].as_str().unwrap_or("preview").into();
            }
        } else {
            self.text = self.raw.clone()
        }
    }
    pub fn frame(&mut self, f: Frame) -> Result<()> {
        self.text="chain  status         complete   retained       latest       cutoff     trees   matched\n".into();
        for v in &f.chains {
            let _ = writeln!(
                self.text,
                "{:>4}   {:12} {:>10} {:>10} {:>12} {:>12} {:>9} {:>9}",
                v["chain"],
                v["status"].as_str().unwrap_or("?"),
                v["complete"],
                v["retained"],
                v["latest"],
                v["cutoff"],
                v["tree_count"],
                v["pairing"]["matched"]
            );
            if let Some(e) = v["error"].as_str() {
                let _ = writeln!(self.text, "  {e}");
            }
        }
        self.points.clear();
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
                if self.points.is_empty() {
                    self.points = points(&x["preview"]);
                    self.label = format!("{name} · chain {}", x["chain"]);
                }
            }
        }
        self.raw = serde_json::to_string_pretty(&f)?;
        self.live = Some(f);
        Ok(())
    }
}
