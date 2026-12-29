use super::options::Options;
use anyhow::{Result, ensure};
use sophy_model::Compat;
use std::borrow::Cow;

fn trim(mut s: String) -> String {
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    s
}
/// Java #.############ and #.############E0, using ties-to-even formatting.
pub(super) fn formatted(value: f64, decimal: bool) -> String {
    if decimal {
        return trim(format!("{value:.12}"));
    }
    let s = format!("{value:.12E}");
    if let Some((mantissa, power)) = s.split_once('E') {
        return format!("{}E{power}", trim(mantissa.to_owned()));
    }
    s
}
#[derive(Debug, Copy, Clone)]
pub(super) enum Transform {
    Keep,
    Factor(f64),
}
impl Transform {
    pub fn column(name: &str, opt: &Options<'_>) -> Self {
        if let Some(scale) = opt.scale {
            if name == "clock.rate" || name.starts_with("skyline.popSize") {
                return Self::Factor(1. / scale);
            }
            if name == "treeModel.rootHeight" {
                return Self::Factor(scale);
            }
            if opt.r.compat == Compat::Beastx {
                return Self::Keep;
            }
            if matches!(name, "rootHeight" | "TreeHeight" | "treeLength") {
                return Self::Factor(scale);
            }
            if matches!(name, "clockRate" | "meanRate") {
                return Self::Factor(1. / scale);
            }
        }
        if opt.decimal {
            Self::Factor(1.)
        } else {
            Self::Keep
        }
    }
    pub fn apply<'a>(self, s: &'a str, opt: &Options<'_>) -> Result<Cow<'a, str>> {
        let Self::Factor(scale) = self else {
            return Ok(s.into());
        };
        if opt.r.compat == Compat::Beastx {
            if !s.contains('.') {
                return Ok(s.into());
            }
            return x_text(s, scale, opt.decimal);
        }
        if opt.r.compat == Compat::Beast2 && !s.find('.').is_some_and(|i| i > 0) {
            return Ok(s.into());
        }
        let Ok(v) = s.parse::<f64>() else {
            return Ok(s.into());
        };
        if !v.is_finite() {
            return Ok(s.into());
        }
        let value = v * scale;
        ensure!(value.is_finite(), "numeric scaling overflow");
        if opt.r.compat == Compat::Sophy {
            if scale == 1. {
                return Ok(plain_decimal(s)?.into());
            }
            return Ok(value.to_string().into());
        }
        Ok(formatted(value, opt.decimal).into())
    }
}
/// Preserve decimal significant digits in the scientific profile without
/// passing the original decimal mantissa through binary floating point.
fn plain_decimal(s: &str) -> Result<String> {
    let Some((mantissa, power)) = s.split_once(['e', 'E']) else {
        return Ok(s.into());
    };
    let power = power.parse::<i32>()?;
    ensure!(
        (-1_000_000..=1_000_000).contains(&power),
        "decimal expansion too large"
    );
    let base = mantissa.trim_start_matches(['-', '+']);
    let point = base.find('.').unwrap_or(base.len()) as i64 + i64::from(power);
    let digits = base.replace('.', "");
    let mut out = mantissa[..mantissa.len() - base.len()].to_owned();
    if point <= 0 {
        out.push_str("0.");
        out.extend(std::iter::repeat_n('0', (-point) as usize));
        out.push_str(&digits);
    } else {
        let pos = point as usize;
        out.push_str(&digits[..pos.min(digits.len())]);
        if pos < digits.len() {
            out.push('.');
            out.push_str(&digits[pos..])
        } else {
            out.extend(std::iter::repeat_n('0', pos - digits.len()))
        }
    }
    Ok(out)
}

/// X only rewrites dotted decimal spans, including inside brace-valued cells.
/// Reject malformed adjacent exponents instead of writing a corrupted value.
fn x_text(s: &str, scale: f64, decimal: bool) -> Result<Cow<'_, str>> {
    let mut out = String::new();
    let mut copied = 0;
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1
        }
        if b.get(i) != Some(&b'.') || !b.get(i + 1).is_some_and(u8::is_ascii_digit) {
            continue;
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1
        }
        if b.get(i) == Some(&b'E')
            && b.get(i + 1)
                .is_some_and(|c| c.is_ascii_digit() || *c == b'-')
        {
            i += 1;
            if b.get(i) == Some(&b'-') {
                i += 1
            }
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1
            }
        }
        ensure!(
            decimal || !matches!(b.get(i), Some(b'e' | b'E')),
            "X scaling would produce a second exponent; use --decimal or the Sophy profile"
        );
        let value = s[start..i].parse::<f64>()? * scale;
        ensure!(value.is_finite(), "numeric scaling overflow");
        out.push_str(&s[copied..start]);
        out.push_str(&formatted(value, decimal));
        copied = i;
    }
    if copied == 0 {
        return Ok(s.into());
    }
    out.push_str(&s[copied..]);
    Ok(out.into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decimal_precision() -> Result<()> {
        assert_eq!(
            plain_decimal("-1.234567890123456789E-2")?,
            "-0.01234567890123456789"
        );
        assert_eq!(plain_decimal("+2.0e3")?, "+2000");
        assert_eq!(x_text("{-1.00E-3,5.0}", 2., false)?, "{-2E-3,1E1}");
        assert_eq!(formatted(0.0001, true), "0.0001");
        assert!(x_text("1.0e-3", 2., false).is_err());
        assert!(x_text("1.0E+3", 2., false).is_err());
        assert_eq!(x_text("1.0e-3", 2., true)?, "2e-3");
        Ok(())
    }
}
