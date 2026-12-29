//! CLI/TUI size literals. Requests and replay files always store exact bytes.
use anyhow::{Context as _, Result, bail};

/// Accept a whole number of bytes, or an explicit SI or IEC multiplier.
/// Ambiguous single-letter suffixes and fractional bytes are rejected.
pub fn parse_bytes(value: &str) -> Result<u64> {
    let value = value.trim();
    let split = value.bytes().take_while(u8::is_ascii_digit).count();
    let (digits, unit) = value.split_at(split);
    let n = digits
        .parse::<u64>()
        .context("expected a non-negative integer size")?;
    let factor = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "kb" => 1000,
        "mb" => 1_000_000,
        "gb" => 1_000_000_000,
        "tb" => 1_000_000_000_000,
        "kib" => 1 << 10,
        "mib" => 1 << 20,
        "gib" => 1 << 30,
        "tib" => 1 << 40,
        _ => bail!("invalid size unit, use bytes or e.g. 256MiB or 4GiB"),
    };
    n.checked_mul(factor).context("size exceeds u64 bytes")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unambiguous_size_literals() {
        for (literal, bytes) in [
            ("1024", 1024),
            ("1 kiB", 1024),
            ("1MB", 1_000_000),
            ("4GiB", 4294967296),
            ("0", 0),
        ] {
            assert_eq!(parse_bytes(literal).unwrap(), bytes);
        }
        for literal in ["", "-1", "1.2MiB", "GB", "5g", "18446744073709551615TiB"] {
            assert!(parse_bytes(literal).is_err());
        }
    }
}
