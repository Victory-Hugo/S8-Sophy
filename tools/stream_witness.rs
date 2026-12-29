//! Independently validate the frozen workload-v1 dialect, one tree line at a time.
//! This is not the general-purpose production NEXUS parser.
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::File,
    io::{self, BufRead, BufReader, Read},
};

struct Witness {
    input: BufReader<File>,
    line: Vec<u8>,
    bytes: u64,
    checksum: Sha256,
}

impl Witness {
    fn next(&mut self) -> io::Result<&[u8]> {
        self.line.clear();
        let n = (&mut self.input)
            .take(64 << 20)
            .read_until(b'\n', &mut self.line)?;
        self.bytes += n as u64;
        self.checksum.update(&self.line);
        Ok(&self.line)
    }
    fn expect(&mut self, text: &str) -> io::Result<()> {
        assert_eq!(
            self.next()?,
            text.as_bytes(),
            "unexpected workload header or trailer"
        );
        Ok(())
    }
}

// The workload has bounded, near-logarithmic tree depth. The parser still
// uses an explicit stack. All times are integer millionths, never floats.
fn integer(s: &mut &[u8]) -> u64 {
    let mut n = 0;
    let mut value = 0u64;
    while let Some(c @ b'0'..=b'9') = s.first().copied() {
        n += 1;
        assert!(n <= 16);
        value = value * 10 + u64::from(c - b'0');
        *s = &s[1..];
    }
    assert!(n > 0);
    value
}

fn micros(s: &mut &[u8]) -> u64 {
    let whole = integer(s);
    assert!(whole < 1000);
    assert_eq!(s[0], b'.');
    let mut v = whole;
    for &c in &s[1..7] {
        assert!(c.is_ascii_digit());
        v = v * 10 + u64::from(c - b'0');
    }
    *s = &s[7..];
    v
}

fn verify_line(
    mut input: &[u8],
    index: usize,
    tips: usize,
    seen: &mut [usize],
    stack: &mut Vec<Option<u64>>,
) -> (u64, u64) {
    input = input.strip_prefix(b"tree STATE_").unwrap();
    assert_eq!(integer(&mut input), index as u64 * 1000);
    input = input.strip_prefix(b" = [&R] ").unwrap();
    let mut tips_read = 0;
    let mut rates = 0;
    let mut edges = 0;
    let mut rate_sum = 0;
    stack.clear();
    loop {
        while input[0] == b'(' {
            stack.push(None);
            input = &input[1..];
        }
        let id = integer(&mut input) as usize;
        assert!((1..=tips).contains(&id));
        assert_ne!(seen[id], index);
        seen[id] = index;
        tips_read += 1;
        let mut h = 0;
        loop {
            input = input.strip_prefix(b"[&rate=").unwrap();
            let rate = micros(&mut input);
            assert!((500000..1500000).contains(&rate));
            rate_sum += rate;
            rates += 1;
            input = input.strip_prefix(b"]").unwrap();
            let Some(top) = stack.last_mut() else {
                assert_eq!(input, b";\n");
                assert_eq!(tips_read, tips);
                assert_eq!(rates, 2 * tips - 1);
                assert_eq!(edges, rates - 1);
                return (h, rate_sum);
            };
            input = input.strip_prefix(b":").unwrap();
            let length = micros(&mut input);
            assert!(length > 0);
            edges += 1;
            h += length;
            if let Some(first) = *top {
                assert_eq!(first, h, "inconsistent child heights");
                stack.pop();
                input = input.strip_prefix(b")").unwrap();
            } else {
                *top = Some(h);
                input = input.strip_prefix(b",").unwrap();
                break;
            }
        }
    }
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().collect();
    assert_eq!(
        args.len(),
        5,
        "usage: stream_witness PATH TIPS OFFSET COUNT"
    );
    let tips: usize = args[2].parse().unwrap();
    let start: usize = args[3].parse().unwrap();
    let count: usize = args[4].parse().unwrap();
    assert!(tips > 1 && count > 0);
    let mut source = Witness {
        input: BufReader::with_capacity(1 << 20, File::open(&args[1])?),
        line: Vec::new(),
        bytes: 0,
        checksum: Sha256::new(),
    };
    source.expect("#NEXUS\n")?;
    source.expect("Begin taxa;\n")?;
    source.expect(&format!("Dimensions ntax={tips};\n"))?;
    source.expect("Taxlabels\n")?;
    for i in 1..=tips {
        source.expect(&format!("T{i}\n"))?;
    }
    for line in [";\n", "End;\n", "Begin trees;\n", "Translate\n"] {
        source.expect(line)?;
    }
    for i in 1..=tips {
        let term = if i == tips { ';' } else { ',' };
        source.expect(&format!(" {i} T{i}{term}\n"))?;
    }
    let mut seen = vec![usize::MAX; tips + 1];
    let mut stack = Vec::new();
    let mut min = u64::MAX;
    let mut max = 0;
    let mut total = 0u128;
    for index in start..start + count {
        let (height, sum) = verify_line(source.next()?, index, tips, &mut seen, &mut stack);
        min = min.min(height);
        max = max.max(height);
        total += u128::from(sum);
    }
    source.expect("End;\n")?;
    source.expect("")?;
    println!(
        "{}",
        serde_json::json!({
            "sha256":format!("{:x}",source.checksum.finalize()),
            "bytes":source.bytes,"trees":count,"tips":tips,"leaves":tips*count,
            "rate_fields":(tips*2-1)*count,"edges":(tips*2-2)*count,
            "first_state":start*1000,"last_state":(start+count-1)*1000,
            "min_height_micro":min,"max_height_micro":max,"rate_total_micro":total
        })
    );
    Ok(())
}
