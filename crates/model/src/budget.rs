//! Budget temporary runs, including their overlap during merge passes. This is
//! an application reservation; writes still propagate filesystem quota errors.
use super::Request;
use anyhow::{Context as _, Result, ensure};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[derive(Debug)]
struct Ledger {
    used: AtomicU64,
    peak: AtomicU64,
    limit: u64,
}
#[derive(Debug, Clone)]
pub struct TempBudget(Arc<Ledger>);
#[derive(Debug)]
pub struct Reservation {
    ledger: TempBudget,
    bytes: u64,
}
impl TempBudget {
    pub fn new(r: &Request) -> Result<Self> {
        let disk = fs2::available_space(&r.temp_dir).context("cannot query temp-dir capacity")?;
        // Leave space for concurrent users and unrelated operating system writes.
        let headroom = (disk / 20).min(1 << 30);
        Ok(Self(Arc::new(Ledger {
            used: 0.into(),
            peak: 0.into(),
            limit: r.temp_limit.min(disk - headroom),
        })))
    }
    pub fn reserve(&self, bytes: u64) -> Result<Reservation> {
        let mut reservation = Reservation {
            ledger: self.clone(),
            bytes: 0,
        };
        reservation.grow(bytes)?;
        Ok(reservation)
    }
    pub fn peak(&self) -> u64 {
        self.0.peak.load(Ordering::Relaxed)
    }
    pub fn used(&self) -> u64 {
        self.0.used.load(Ordering::Relaxed)
    }
    pub fn limit(&self) -> u64 {
        self.0.limit
    }
}
impl Reservation {
    pub fn grow(&mut self, bytes: u64) -> Result<()> {
        let ledger = &self.ledger.0;
        let old = ledger
            .used
            .fetch_update(Ordering::AcqRel, Ordering::Relaxed, |u| {
                u.checked_add(bytes).filter(|&n| n <= ledger.limit)
            });
        let used=old.map_err(|current|anyhow::anyhow!("temporary space limit {} bytes, {current} reserved, {bytes} additional bytes requested",ledger.limit))?+bytes;
        ledger.peak.fetch_max(used, Ordering::Relaxed);
        self.bytes += bytes;
        Ok(())
    }
    pub fn release(&mut self, bytes: u64) -> Result<()> {
        ensure!(bytes <= self.bytes, "temporary reservation underflow");
        self.ledger.0.used.fetch_sub(bytes, Ordering::AcqRel);
        self.bytes -= bytes;
        Ok(())
    }
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}
impl Drop for Reservation {
    fn drop(&mut self) {
        self.ledger.0.used.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_peak_and_cleanup() -> Result<()> {
        let budget = TempBudget::new(&Request {
            temp_limit: 1000,
            ..Default::default()
        })?;
        let mut a = budget.reserve(400)?;
        let clone = budget.clone();
        let b = std::thread::spawn(move || clone.reserve(600))
            .join()
            .unwrap()?;
        assert!(a.grow(1).is_err());
        assert!(a.grow(u64::MAX).is_err());
        assert_eq!(budget.used(), 1000);
        drop(b);
        a.grow(20)?;
        a.release(30)?;
        assert_eq!(budget.used(), 390);
        drop(a);
        assert_eq!(budget.used(), 0);
        assert_eq!(budget.peak(), 1000);
        Ok(())
    }
}
