//! Semantics of the frozen Delphy logger. No origin is inferred for an
//! arbitrary BEAST file with a similarly named column.
use anyhow::{Result, ensure};
use serde::Serialize;
use std::collections::BTreeMap;

pub fn is_header(names: &[String]) -> bool {
    names.iter().any(|s| s == "numMuts") && names.iter().any(|s| s == "likelihood_really_logG")
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Meaning {
    State,
    Count,
    LogG,
    DelphyPosterior,
    DelphyPrior,
    RelativeYears,
    CalendarYear,
    DurationYears,
    PerYear,
    PopulationYears,
    LogPopulationYears,
    Unknown,
}
/// Call only for confirmed Delphy columns. In X age(root) is a calendar
/// year but age(tip) is a relative age. In the Sample layout height(tip)
/// is a calendar coordinate despite its name.
pub fn meaning(name: &str) -> Meaning {
    match name {
        "Sample" | "state" => Meaning::State,
        "numMuts" => Meaning::Count,
        "likelihood_really_logG" | "treeLikelihood_really_logG" => Meaning::LogG,
        "posterior_for_Delphy" => Meaning::DelphyPosterior,
        "prior_for_Delphy" => Meaning::DelphyPrior,
        "age(root)" => Meaning::CalendarYear,
        "rootHeight" | "treeModel.rootHeight" | "TreeHeight" => Meaning::RelativeYears,
        "treeLength" | "skygrid.cutOff" => Meaning::DurationYears,
        "clockRate"
        | "clock.rate"
        | "apobec3.clock.rate"
        | "non_apobec3.clock.rate"
        | "meanRate"
        | "growthRate"
        | "exponential.growthRate" => Meaning::PerYear,
        "ePopSize" | "exponential.popSize" => Meaning::PopulationYears,
        _ if name.starts_with("age(") && name.ends_with(')') => Meaning::RelativeYears,
        _ if name.starts_with("height(") && name.ends_with(')') => Meaning::CalendarYear,
        _ if name.starts_with("skygrid.logPopSize") => Meaning::LogPopulationYears,
        _ => Meaning::Unknown,
    }
}
fn january_first(y: i64) -> i64 {
    let years = y - 1;
    years * 365 + years.div_euclid(4) - years.div_euclid(100) + years.div_euclid(400)
}
/// Day zero is 2020-01-01. The reference dates.cpp floors the day before
/// computing the fractional calendar year. This is not an elapsed duration.
pub fn linear_year(day: f64) -> Result<f64> {
    ensure!(
        day.is_finite() && day.floor() >= i32::MIN as f64 && day.floor() <= i32::MAX as f64,
        "day outside logger range"
    );
    let target = january_first(2020) + day.floor() as i64;
    let (mut lo, mut hi) = (-6_000_000i64, 6_000_000i64);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if january_first(mid) > target {
            hi = mid
        } else {
            lo = mid
        }
    }
    let start = january_first(lo);
    Ok(lo as f64 + (target - start) as f64 / (january_first(hi) - start) as f64)
}
/// Use the actual sampled tip times, including the current draw for an
/// uncertain tip. Static upper endpoints are not the reference coordinate.
pub fn root_height(root_day: f64, tip_days: &[f64]) -> Result<f64> {
    ensure!(
        !tip_days.is_empty() && tip_days.iter().all(|v| v.is_finite()),
        "missing or invalid tip times"
    );
    let latest = tip_days.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    ensure!(latest >= root_day, "root later than latest tip");
    Ok(linear_year(latest)? - linear_year(root_day)?)
}
pub fn branch_years(parent_day: f64, child_day: f64) -> Result<f64> {
    let days = child_day - parent_day;
    ensure!(days.is_finite(), "invalid duration");
    Ok(days / 365.0)
}

#[derive(Clone, Copy, Debug, Serialize, Ord, PartialOrd, PartialEq, Eq)]
pub struct Key {
    pub chain: usize,
    pub segment: usize,
    pub state: i128,
}
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Pairing {
    /// (log index, tree index), ordered by original log index.
    pub matches: Vec<(usize, usize)>,
    pub missing_trees: usize,
    pub missing_logs: usize,
    pub first_missing_tree: Option<Key>,
    pub first_missing_log: Option<Key>,
}
/// Match within the original chain and restart segment, never by row number.
pub fn pair(logs: &[Key], trees: &[Key]) -> Result<Pairing> {
    let mut lookup = BTreeMap::new();
    for (index, key) in trees.iter().enumerate() {
        ensure!(
            lookup.insert(*key, index).is_none(),
            "duplicate tree identity at row {index}"
        )
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut matches = Vec::new();
    let mut first_missing_tree = None;
    for (index, key) in logs.iter().enumerate() {
        ensure!(seen.insert(*key), "duplicate log identity at row {index}");
        if let Some(j) = lookup.remove(key) {
            matches.push((index, j))
        } else if first_missing_tree.is_none() {
            first_missing_tree = Some(*key)
        }
    }
    let first_missing_log = lookup.iter().min_by_key(|(_, i)| *i).map(|(key, _)| *key);
    Ok(Pairing {
        missing_trees: logs.len() - matches.len(),
        missing_logs: lookup.len(),
        matches,
        first_missing_log,
        first_missing_tree,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn time_semantics() -> Result<()> {
        assert_eq!(linear_year(0.)?, 2020.);
        assert_eq!(linear_year(-0.01)?, 2019. + 364. / 365.);
        assert_eq!(linear_year(59.75)?, 2020. + 59. / 366.);
        assert_eq!(linear_year(366.)?, 2021.);
        assert_eq!(linear_year(731.)?, 2022.);
        assert_eq!(root_height(0., &[1., 366., 20.])?, 1.);
        assert_eq!(
            root_height(0., &[1., 365.1, 20.])?,
            linear_year(365.)? - 2020.
        );
        assert_eq!(branch_years(0., 366.)?, 366. / 365.);
        assert_eq!(meaning("age(root)"), Meaning::CalendarYear);
        assert_eq!(meaning("age(tip)"), Meaning::RelativeYears);
        assert_eq!(meaning("height(tip)"), Meaning::CalendarYear);
        assert_eq!(meaning("likelihood_really_logG"), Meaning::LogG);
        assert_eq!(meaning("likelihood"), Meaning::Unknown);
        Ok(())
    }
    #[test]
    fn intersection() -> Result<()> {
        for (log_step, tree_step, n) in [(100_000, 10_000_000, 100), (41_700, 250_200, 6)] {
            let key = |state| Key {
                chain: 1,
                segment: 2,
                state,
            };
            let logs: Vec<_> = (0..=2 * n).map(|i| key(i as i128 * log_step)).collect();
            let mut trees: Vec<_> = (0..=2).map(|i| key(i * tree_step)).collect();
            let p = pair(&logs, &trees)?;
            assert_eq!(p.matches, [(0, 0), (n, 1), (2 * n, 2)]);
            assert_eq!(p.missing_trees, 2 * n - 2);
            trees[1].segment = 1;
            let p = pair(&logs, &trees)?;
            assert_eq!(p.first_missing_log, Some(trees[1]));
            trees.push(trees[0]);
            assert!(pair(&logs, &trees).is_err());
        }
        Ok(())
    }
}
