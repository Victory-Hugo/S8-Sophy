//! Per-client, bounded pool of decoded columns. A session may lend this pool
//! to its metadata and analysis workers. No process-global state or UI types.
//! Entries are immutable before axis preparation, categorical alignment or
//! relabelling. A cache hit copies only the requested columns and state axis.
use crate::{
    data::{self, Frame},
    workspace,
};
use anyhow::{Result, ensure};
use sophy_model::{Action, Context, Request};
use std::{
    collections::{HashSet, VecDeque},
    sync::{Arc, Mutex},
    time::SystemTime,
};

#[derive(PartialEq, Eq)]
struct Source {
    size: u64,
    modified: SystemTime,
    identity: sophy_model::InputIdentity,
    #[cfg(not(windows))]
    created: Option<SystemTime>,
    #[cfg(unix)]
    changed: (i64, i64),
}
fn sources(r: &Request) -> Result<Vec<Source>> {
    data::paths(r)?
        .into_iter()
        .map(|p| {
            let (m, identity) = sophy_model::input_metadata(&p)?;
            Ok(Source {
                size: m.len(),
                modified: m.modified()?,
                identity,
                #[cfg(not(windows))]
                created: m.created().ok(),
                #[cfg(unix)]
                changed: {
                    use std::os::unix::fs::MetadataExt;
                    (m.ctime(), m.ctime_nsec())
                },
            })
        })
        .collect()
}

struct Entry {
    spec: Vec<u8>,
    stamp: Vec<Source>,
    frames: Vec<Frame>,
    bytes: u64,
}

#[derive(Default, Clone)]
pub struct PreviewCache(Arc<Mutex<VecDeque<Arc<Entry>>>>);

impl PreviewCache {
    fn spec(r: &Request) -> Result<Vec<u8>> {
        // Keep all inputs that affect decoding, filtering or selection.
        // A new burn-in has its own retained axis, even for the same files.
        let mut key = r.clone();
        key.inputs = data::paths(r)?;
        key.columns.clear();
        key.options.retain(|name, _| {
            matches!(
                name.as_str(),
                "types" | "filter" | "until-state" | "recursive" | "short"
            )
        });
        Ok(serde_json::to_vec(&key)?)
    }
    pub(crate) fn load(&self, r: &Request, ctx: &Context) -> Result<Vec<Frame>> {
        let workspace = workspace::enabled(r);
        if r.action != Action::Trace
            || r.columns.is_empty()
            || r.opt("tag").is_some()
            || r.columns.iter().collect::<HashSet<_>>().len() != r.columns.len()
            || r.inputs.iter().any(|p| !p.is_file())
        {
            return data::load(r, ctx);
        }
        // Cache memory is bounded independently of job concurrency. Under
        // small budgets skip entries instead of changing the exact calculation.
        let limit = (r.memory_limit / 8).min(192 << 20);
        let spec = Self::spec(r)?;
        let stamp = sources(r)?;
        let found = {
            let mut pool = self.0.lock().unwrap();
            pool.retain(|e| e.bytes <= limit && (e.spec != spec || e.stamp == stamp));
            while pool.iter().map(|e| e.bytes).sum::<u64>() > limit {
                pool.pop_front();
            }
            let at = pool.iter().rposition(|e| {
                e.spec == spec
                    && r.columns
                        .iter()
                        .all(|c| e.frames[0].columns.iter().any(|v| v.name == *c))
            });
            at.map(|i| {
                let item = pool.remove(i).unwrap();
                pool.push_back(item.clone());
                item
            })
        };
        if let Some(entry) = found {
            let positions: Vec<_> = r
                .columns
                .iter()
                .map(|name| {
                    entry.frames[0]
                        .columns
                        .iter()
                        .position(|v| &v.name == name)
                        .unwrap()
                })
                .collect();
            // Ordinary reports are stricter than snapshots. Defer ambiguous
            // axes, absent fields or invalid combinations to the normal decoder.
            let regular = || {
                entry.frames.iter().all(|f| {
                    f.rows() != 0
                        && (!f.irregular
                            || (f.delphy && f.original_states.windows(2).all(|p| p[1] > p[0])))
                        && (!r.flag("combined")
                            || (!f.irregular && f.sample_step == entry.frames[0].sample_step))
                        && positions.iter().all(|&i| {
                            let c = &f.columns[i];
                            !c.absent()
                                && (r.flag("independent")
                                    || c.categorical() == entry.frames[0].columns[i].categorical())
                        })
                })
            };
            if workspace || regular() {
                let keep = workspace
                    || r.flag("display-burnin")
                    || (r.compat == sophy_model::Compat::Tracer
                        && r.opt("panel") == Some("trace")
                        && !r.flag("hide-burnin"));
                let mut frames = Vec::with_capacity(entry.frames.len());
                for frame in &entry.frames {
                    ctx.check()?;
                    frames.push(project(frame, &positions, keep));
                }
                ctx.mark("trace_cache_hit");
                return Ok(frames);
            }
        }
        let frames = data::load(r, ctx)?;
        if !workspace {
            return Ok(frames);
        }
        let bytes = frames
            .iter()
            .map(|f| {
                f.memory()
                    + f.columns
                        .iter()
                        .map(|c| 256 + c.name.len() as u64)
                        .sum::<u64>()
                    + 512
            })
            .sum::<u64>()
            + spec.len() as u64
            + stamp.len() as u64 * 128;
        if bytes <= limit {
            ctx.check()?;
            ensure!(sources(r)? == stamp, "input changed during trace read");
            let positions: Vec<_> = (0..r.columns.len()).collect();
            let copied = frames
                .iter()
                .map(|f| project(f, &positions, true))
                .collect();
            let mut pool = self.0.lock().unwrap();
            while pool.len() >= 16 || pool.iter().map(|e| e.bytes).sum::<u64>() + bytes > limit {
                pool.pop_front();
            }
            pool.push_back(Arc::new(Entry {
                spec,
                stamp,
                frames: copied,
                bytes,
            }));
        }
        Ok(frames)
    }
}

/// Columns are indexed by the original header, not by their current position.
/// Retain the codebook even when its earliest occurrence was in burn-in.
pub(crate) fn project(f: &Frame, positions: &[usize], keep: bool) -> Frame {
    let skip = if keep { 0 } else { f.start };
    let columns = positions
        .iter()
        .map(|&i| {
            let mut col = f.columns[i].clone();
            if skip > 0 {
                col.data.drain(..skip);
            }
            col
        })
        .collect();
    Frame {
        chain: f.chain,
        path: f.path.clone(),
        columns,
        states: f.states[skip..].to_vec(),
        indices: f.indices[skip..].to_vec(),
        start: f.start - skip,
        raw_count: f.raw_count,
        burn_count: f.burn_count,
        burn: f.burn,
        step: f.step,
        sample_step: f.sample_step,
        irregular: f.irregular,
        delphy: f.delphy,
        original_states: f.original_states.clone(),
        breaks: vec![],
        first_values: vec![],
        raw_first: f.raw_first,
        raw_last: f.raw_last,
    }
}
