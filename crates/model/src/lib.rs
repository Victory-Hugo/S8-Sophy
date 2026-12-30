//! Stable service boundary. No terminal, process arguments or runtime dependency.
mod budget;
mod identity;
pub use identity::{InputIdentity, input_metadata, opened_metadata};
mod output;
pub mod precision;
pub use output::{OutputBatch, atomic, validate_destinations};
mod size;
mod timing;
use anyhow::{Result, bail, ensure};
pub use budget::{Reservation, TempBudget};
use serde::{Deserialize, Serialize};
pub use size::parse_bytes;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
};
pub use timing::Timeline;
macro_rules! choices {
 ($name:ident,$first:ident $(,$item:ident)*)=>{
 #[derive(Debug,Copy,Clone,PartialEq,Eq,Serialize,Deserialize,Default)]
 #[serde(rename_all="lowercase")]
 pub enum $name {#[default] $first,$($item),*}
 impl $name{
 pub fn as_str(self)->&'static str{match self{Self::$first=>stringify!($first),$(Self::$item=>stringify!($item)),*}}
 pub fn names()->Vec<String>{[Self::$first,$(Self::$item),*].iter().map(|v|v.to_string()).collect()}
 }
 impl std::str::FromStr for $name{type Err=anyhow::Error;fn from_str(x:&str)->Result<Self>{Ok(serde_json::from_value(x.into())?)}}
 impl std::fmt::Display for $name{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{write!(f,"{}",self.as_str().to_ascii_lowercase())}}
 }}
choices!(
    Action, Analyse, Trace, Combine, Annotate, Treetrace, Demography, Monitor
);
choices!(Compat, Sophy, Tracer, Beastx, Beast2);
choices!(InputFormat, Auto, Delphy, Beastx, Beast2);
choices!(Format, Json, Tsv, Native);
#[derive(Debug, Copy, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Burnin {
    Samples(usize),
    Percent(u8),
    States(i128),
}
impl Burnin {
    pub fn removed(self, n: usize, round: bool) -> usize {
        match self {
            Self::Samples(k) => k.min(n),
            Self::Percent(p) => {
                ((n as u128 * p as u128 + if round { 50 } else { 0 }) / 100) as usize
            }
            Self::States(_) => 0,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub action: Action,
    pub inputs: Vec<PathBuf>,
    pub compat: Compat,
    pub input_format: InputFormat,
    pub burnin: Option<Burnin>,
    pub chain_burnin: BTreeMap<usize, Burnin>,
    pub thin: usize,
    pub columns: Vec<String>,
    pub output: Option<PathBuf>,
    pub format: Format,
    pub threads: usize,
    pub memory_limit: u64,
    pub temp_dir: PathBuf,
    pub temp_limit: u64,
    pub options: BTreeMap<String, String>,
}
impl Default for Request {
    fn default() -> Self {
        Self {
            version: 1,
            action: Action::default(),
            inputs: vec![],
            compat: Compat::default(),
            input_format: InputFormat::Auto,
            burnin: None,
            chain_burnin: BTreeMap::new(),
            thin: 1,
            columns: vec![],
            output: None,
            format: Format::Json,
            threads: std::thread::available_parallelism().map_or(1, usize::from),
            memory_limit: 4 << 30,
            temp_dir: std::env::temp_dir(),
            temp_limit: 16 << 30,
            options: BTreeMap::new(),
        }
    }
}
impl Request {
    pub fn opt(&self, k: &str) -> Option<&str> {
        self.options.get(k).map(String::as_str)
    }
    pub fn flag(&self, k: &str) -> bool {
        self.opt(k) == Some("true")
    }
    pub fn burn(&self, chain: usize) -> Burnin {
        self.chain_burnin
            .get(&chain)
            .copied()
            .or(self.burnin)
            .unwrap_or(Burnin::Percent(10))
    }
    pub fn keep(&self, chain: usize, index: usize, n: usize, state: i128) -> bool {
        let burn = self.burn(chain);
        let start = burn.removed(
            n,
            self.compat == Compat::Beastx && self.action == Action::Combine,
        );
        index >= start
            && !matches!(burn,Burnin::States(s) if state<s)
            && (index - start).is_multiple_of(self.thin)
    }
    pub fn validate_chain_count(&self, count: usize) -> Result<()> {
        ensure!(
            self.chain_burnin.keys().all(|&k| (1..=count).contains(&k)),
            "chain numbers start at 1 and must refer to an available input"
        );
        Ok(())
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(self.version == 1, "unsupported request version");
        ensure!(
            !self.inputs.is_empty() || (self.action == Action::Annotate && self.flag("services")),
            "supply one or more inputs"
        );
        ensure!(
            self.thin > 0 && self.threads > 0 && self.threads <= 1024,
            "thin must be positive and threads in 1..=1024"
        );
        // A directory or particle template can expand to several chains.
        // Callers validate the upper bound once discovery is complete.
        let expands = match self.action {
            Action::Combine => self.flag("discover") || self.opt("particle-dir").is_some(),
            Action::Analyse | Action::Trace | Action::Demography => {
                self.flag("recursive")
                    || self.compat == Compat::Beastx && self.inputs.iter().any(|p| p.is_dir())
            }
            _ => false,
        };
        self.validate_chain_count(if expands {
            usize::MAX
        } else {
            self.inputs.len()
        })?;
        for b in self.chain_burnin.values().chain(self.burnin.iter()) {
            ensure!(
                !matches!(b,Burnin::Percent(p) if *p>100),
                "burnin outside 0..100"
            );
        }
        ensure!(
            self.compat != Compat::Tracer
                || matches!(
                    self.action,
                    Action::Trace | Action::Analyse | Action::Demography | Action::Monitor
                ),
            "tracer requires trace, analyse, monitor or demography"
        );
        if let Some(p) = &self.output {
            ensure!(!p.try_exists()?, "output exists, refusing overwrite");
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Spec {
    pub name: &'static str,
    pub value: &'static str,
    pub help: &'static str,
}
impl Spec {
    pub const fn new(name: &'static str, value: &'static str, help: &'static str) -> Self {
        Self { name, value, help }
    }
}
#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub stage: String,
    pub done: u64,
    pub total: Option<u64>,
}
#[derive(Clone, Default)]
pub struct Context {
    pub outputs: Option<OutputBatch>,
    pub timeline: Option<Timeline>,
    pub cancelled: Arc<AtomicBool>,
    pub progress: Option<SyncSender<Progress>>,
    /// A single in-memory SVG using the same geometry and fonts as file export.
    pub vector: Option<SyncSender<String>>,
}
impl Context {
    pub fn mark(&self, event: &'static str) {
        if let Some(t) = &self.timeline {
            t.mark(event)
        }
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed)
    }
    pub fn check(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Relaxed) {
            bail!("cancelled")
        }
        Ok(())
    }
    pub fn update(&self, stage: &str, done: u64, total: Option<u64>) -> Result<()> {
        self.check()?;
        if let Some(tx) = &self.progress {
            let _ = tx.try_send(Progress {
                stage: stage.into(),
                done,
                total,
            });
        }
        Ok(())
    }
}
pub fn reader(path: &Path) -> Result<Box<dyn BufRead + Send>> {
    let mut r = BufReader::with_capacity(131072, std::fs::File::open(path)?);
    Ok(if r.fill_buf()?.starts_with(&[31, 139]) {
        Box::new(BufReader::new(flate2::bufread::MultiGzDecoder::new(r)))
    } else {
        Box::new(r)
    })
}
impl Request {
    /// Version zero originally used a top-level integer percentage. Refuse ambiguous migrations.
    pub fn read_config(input: impl std::io::Read) -> Result<Self> {
        Self::decode_config(serde_json::from_reader(input)?)
    }
    /// Migrate a request received through any JSON transport. JSON object
    /// keys are strings even for chain overrides indexed by positive integers.
    pub fn decode_config(mut json: serde_json::Value) -> Result<Self> {
        let obj = json
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("request JSON must be an object"))?;
        if obj.get("version") == Some(&serde_json::json!(0)) {
            if let Some(v) = obj.remove("burnin_percent") {
                ensure!(
                    !obj.contains_key("burnin"),
                    "conflicting v0 burn-in settings"
                );
                obj.insert("burnin".into(), serde_json::json!({"percent":v}));
            }
            obj.insert("version".into(), 1.into());
        }
        let r: Self = serde_json::from_value(json)?;
        ensure!(r.version == 1, "unsupported request version {}", r.version);
        Ok(r)
    }
}
impl std::str::FromStr for Burnin {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        match s.split_once(':') {
            Some(("samples", n)) => Ok(Self::Samples(n.parse()?)),
            Some(("states", n)) => Ok(Self::States(n.parse()?)),
            Some(("percent", n)) => {
                let p = n.parse()?;
                ensure!(p <= 100, "percentage exceeds 100");
                Ok(Self::Percent(p))
            }
            _ => bail!("use percent:N, samples:N or states:N"),
        }
    }
}
impl std::fmt::Display for Burnin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Percent(n) => write!(f, "percent:{n}"),
            Self::States(n) => write!(f, "states:{n}"),
            Self::Samples(n) => write!(f, "samples:{n}"),
        }
    }
}

#[cfg(test)]
mod request_tests {
    use super::*;

    #[test]
    fn discovered_chain_indices_are_checked_after_expansion() {
        let mut r = Request {
            inputs: vec!["directory".into()],
            action: Action::Combine,
            ..Default::default()
        };
        r.chain_burnin.insert(2, Burnin::Samples(5));
        assert!(r.validate().is_err());
        r.options.insert("discover".into(), "true".into());
        assert!(r.validate().is_ok());
        assert!(r.validate_chain_count(1).is_err());
        assert!(r.validate_chain_count(2).is_ok());
        r.chain_burnin.insert(0, Burnin::Samples(1));
        assert!(r.validate().is_err());
    }
}
