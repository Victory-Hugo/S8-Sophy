//! Independent fixed-topology stress input with varying sibling order, heights and rates.
//! Run: fixed_workload TIPS DRAWS [--conflict]. Last retained sample may be deliberately invalid.
use std::io::{self, Write};
fn emit(
    w: &mut impl Write,
    lo: u32,
    len: u32,
    tips: u32,
    t: u64,
    parent: Option<u64>,
    conflict: bool,
) -> io::Result<()> {
    let id = lo as u64 * 97 + len as u64 * 31;
    let height = if len == 1 {
        0
    } else {
        (32 - (len - 1).leading_zeros()) as u64 * 1000000 + (t * 17777 + id * 137) % 400000
    };
    if len == 1 {
        let lab = if conflict && lo == 1 {
            tips
        } else if conflict && lo == tips {
            1
        } else {
            lo
        };
        write!(w, "{lab}")?;
    } else {
        let n = len / 2;
        let (left, right) = if (id + t * 29) % 7 < 3 {
            ((lo + n, len - n), (lo, n))
        } else {
            ((lo, n), (lo + n, len - n))
        };
        w.write_all(b"(")?;
        emit(w, left.0, left.1, tips, t, Some(height), conflict)?;
        w.write_all(b",")?;
        emit(w, right.0, right.1, tips, t, Some(height), conflict)?;
        w.write_all(b")")?;
    }
    let rate = 500000 + (id * 101 + t * 7907) % 1000000;
    write!(w, "[&rate={}.{:06}]", rate / 1000000, rate % 1000000)?;
    if let Some(p) = parent {
        let d = p.checked_sub(height).unwrap();
        write!(w, ":{}.{:06}", d / 1000000, d % 1000000)?;
    }
    Ok(())
}
fn main() -> io::Result<()> {
    let args = std::env::args().collect::<Vec<_>>();
    let tips = args[1].parse::<u32>().unwrap();
    let n = args[2].parse::<u64>().unwrap();
    assert!(tips > 3 && n > 1);
    let mut w = io::BufWriter::with_capacity(1 << 20, io::stdout().lock());
    writeln!(w, "#NEXUS\nBegin trees;\nTranslate")?;
    // Every draw is the same rooted hierarchy. Swapping sisters is harmless,
    // so inject a change by relabelling taxa in disjoint root subtrees.
    for j in 1..=tips {
        let label = if j == 2 {
            tips
        } else if j == tips {
            2
        } else {
            j
        };
        writeln!(w, " {j} T{label}{}", if j == tips { ";" } else { "," })?;
    }
    for t in 0..n {
        write!(w, "tree STATE_{} = [&R] ", t * 1000)?;
        emit(
            &mut w,
            1,
            tips,
            tips,
            t,
            None,
            t == n - 1 && args.get(3).is_some_and(|v| v == "--conflict"),
        )?;
        writeln!(w, ";")?;
    }
    writeln!(w, "End;")?;
    w.flush()
}
