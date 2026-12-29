//! Workload v1. Stream one shard to stdout. Args: log|tree chain count [tips [offset [diverse]]].
use std::io::{self, Write};
const SEED: u64 = 20261229;

struct SplitMix(u64);
impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
        x ^ (x >> 31)
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / 9007199254740992.0
    }
}
fn log(w: &mut impl Write, chain: u64, count: usize) -> io::Result<()> {
    let mut rng: [SplitMix; 32] =
        std::array::from_fn(|i| SplitMix(SEED ^ (chain << 32) ^ i as u64));
    let mut xs = [0.0; 32];
    write!(w, "state")?;
    for col in 0..32 {
        write!(
            w,
            "\t{}_{:02}",
            ["independent", "weak", "strong", "skewed"][col / 8],
            col % 8 + 1
        )?;
    }
    writeln!(w)?;
    for i in 0..count {
        write!(w, "{}", i * 1000)?;
        for col in 0..32 {
            let u = rng[col].unit() * 2. - 1.;
            let x = match col / 8 {
                0 => u,
                1 => 0.3 * xs[col] + u,
                2 => 0.98 * xs[col] + u,
                _ => (3. * u).exp(),
            };
            xs[col] = x;
            write!(w, "\t{x:.12}")?;
        }
        writeln!(w)?;
    }
    Ok(())
}
// Depth is logarithmic. Integer micro-years keep all leaves contemporaneous.
fn branch(
    w: &mut impl Write,
    rng: &mut SplitMix,
    ids: &[usize],
    parent: u64,
    root: bool,
    diverse: bool,
) -> io::Result<()> {
    let n = ids.len();
    let h = if n == 1 {
        0
    } else {
        (usize::BITS - (n - 1).leading_zeros()) as u64 * 1_000_000 + rng.next() % 400_000
    };
    if n == 1 {
        write!(w, "{}", ids[0])?
    } else {
        let mut k = n / 2;
        if n >= 4 && (n <= 8 || diverse) && rng.next() % 4 == 0 {
            k = (k + if rng.next() & 1 == 0 { 1 } else { n - 1 }) % n;
        }
        let h = h.min(parent - 1);
        write!(w, "(")?;
        branch(w, rng, &ids[..k], h, false, diverse)?;
        write!(w, ",")?;
        branch(w, rng, &ids[k..], h, false, diverse)?;
        write!(w, ")")?;
    }
    let rate = 500_000 + rng.next() % 1_000_000;
    write!(w, "[&rate={}.{:06}]", rate / 1_000_000, rate % 1_000_000)?;
    if !root {
        let d = parent - h.min(parent - 1);
        write!(w, ":{}.{:06}", d / 1_000_000, d % 1_000_000)?;
    }
    Ok(())
}
fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let chain: u64 = args[2].parse().unwrap();
    let count: usize = args[3].parse().unwrap();
    let mut w = io::BufWriter::with_capacity(1 << 20, io::stdout().lock());
    match args[1].as_str() {
        "log" => log(&mut w, chain, count)?,
        "tree" => {
            let n: usize = args[4].parse().unwrap();
            assert!(n >= 2);
            let offset: usize = args.get(5).map_or(0, |x| x.parse().unwrap());
            let diverse = args.get(6).is_some_and(|s| s == "diverse");
            writeln!(w, "#NEXUS\nBegin taxa;\nDimensions ntax={n};\nTaxlabels")?;
            for i in 1..=n {
                writeln!(w, "T{i}")?
            }
            writeln!(w, ";\nEnd;\nBegin trees;\nTranslate")?;
            for i in 1..=n {
                writeln!(w, " {i} T{i}{}", if i == n { ";" } else { "," })?
            }
            let mut ids = vec![0; n];
            for i in offset..offset + count {
                let mut rng = SplitMix(SEED ^ (chain << 32) ^ i as u64);
                for (j, id) in ids.iter_mut().enumerate() {
                    *id = j + 1
                }
                for chunk in ids.chunks_mut(if diverse { n } else { 8 }) {
                    if diverse || rng.next() % 3 == 0 {
                        for j in (1..chunk.len()).rev() {
                            chunk.swap(j, rng.next() as usize % (j + 1));
                        }
                    }
                }
                write!(w, "tree STATE_{} = [&R] ", i * 1000)?;
                branch(&mut w, &mut rng, &ids, u64::MAX, true, diverse)?;
                writeln!(w, ";")?;
            }
            writeln!(w, "End;")?;
        }
        _ => panic!("expected log or tree"),
    }
    w.flush()
}
