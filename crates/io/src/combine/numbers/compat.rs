//! Decimal serialization for the two frozen Java releases. The general
//! (Sophy) profile keeps the original decimal significand instead.
//!
//! DecimalFormat first selects significant decimal digits for binary64,
//! then applies the pattern's fractional limit. Simply
//! printing twelve fractional digits can expose binary conversion noise,
//! especially for large whole numbers.
use super::trim;

pub(super) fn decimal(value: f64) -> String {
    let magnitude = value.abs();
    let exponent = (magnitude.to_bits() >> 52) as i32 - 1023;
    if exponent < 52 {
        let shortest = value.to_string();
        let Some((_, fraction)) = shortest.split_once('.') else {
            return shortest;
        };
        // Round directly from the binary value. Rounding a second time
        // from the shortest decimal would give the wrong result near ties.
        return trim(format!("{:.*}", fraction.len().min(12), value));
    }
    let exponent = exponent as u32;
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if exponent < 63 {
        let integer = long_digits(magnitude, exponent);
        return format!("{sign}{integer}");
    }
    wide_integer(magnitude, exponent, sign)
}

// For integral values in signed-long range the observed precision
// drops only whole decimal places smaller than a quarter of an ULP.
fn long_digits(magnitude: f64, exponent: u32) -> u64 {
    let bound = 1_u64 << exponent.saturating_sub(f64::MANTISSA_DIGITS + 1);
    let unit = 10_u64.pow(bound.ilog10());
    (magnitude as u64 + unit / 2) / unit * unit
}

/// Compare the unsigned decimal suffix with an exact positive radius.
/// Both can have over 300 digits, but only their leading nonzero portions
/// are needed and neither must be converted back through binary64.
fn inside(suffix: &[u8], radius: &[u8]) -> bool {
    let start = suffix
        .iter()
        .position(|&x| x != b'0')
        .unwrap_or(suffix.len());
    let digits = &suffix[start..];
    digits.len() < radius.len() || digits.len() == radius.len() && digits < radius
}

fn wide_integer(magnitude: f64, exponent: u32, sign: &str) -> String {
    // The original accepts a decimal strictly inside a symmetric interval
    // bounded by the nearer midpoint. A power of two has a closer lower
    // neighbor. Above 2^63 all endpoints are themselves whole numbers.
    let power = magnitude.to_bits().trailing_zeros() >= 52;
    let half = exponent - f64::MANTISSA_DIGITS - u32::from(power);
    let radius = format!("{:.0}", 2_f64.powi(half as i32));
    let exact = format!("{magnitude:.0}");
    // Each suffix is the distance to the lower multiple of 10^k. Its
    // ten's complement gives the distance to the next higher multiple.
    let mut upward = exact.as_bytes().to_vec();
    let mut carry = 1;
    for digit in upward.iter_mut().rev() {
        let inverted = b'9' - *digit + carry;
        *digit = b'0' + inverted % 10;
        carry = inverted / 10;
    }
    let mut prefix = 0_u64;
    for n in 1..=17 {
        prefix = prefix * 10 + u64::from(exact.as_bytes()[n - 1] - b'0');
        let suffix = &exact.as_bytes()[n..];
        let low = inside(suffix, radius.as_bytes());
        let high = inside(&upward[n..], radius.as_bytes());
        if !(low || high) {
            continue;
        }
        let above_half = suffix[0] > b'5'
            || suffix[0] == b'5' && (prefix % 2 == 1 || suffix[1..].iter().any(|&v| v != b'0'));
        let round_up = !low
            || (high && above_half && !signed_carry(magnitude, exact.len(), suffix.len(), half));
        let zeros = "0".repeat(suffix.len());
        return format!("{sign}{}{zeros}", prefix + u64::from(round_up));
    }
    // Seventeen significant digits suffice for every finite binary64.
    format!("{sign}{exact}")
}

/// In a narrow range the original's upper-bound check wraps a signed
/// 64-bit sum. Reproduce this with exact, nonwrapping u128 arithmetic.
/// Let k be the decimal exponent. Normalizing by 10^k cancels powers of
/// two and leaves denominator 5^k, plus any uncancelled powers of two.
/// The residual and radius are compared in units of 10 times that
/// denominator. This only applies when both roundings are in range.
fn signed_carry(magnitude: f64, width: usize, trailing: usize, half: u32) -> bool {
    let k = width as u32 - 1;
    let Some(base) = 5_u64.checked_pow(k).and_then(|v| v.checked_mul(10)) else {
        return false;
    };
    let denominator = u128::from(base) << k.saturating_sub(half);
    const BOUND: u128 = 1 << 63;
    if denominator >= BOUND {
        return false;
    }
    // Here k <= 25, the radius is at most 2^33, and the remainder is
    // smaller still. All intermediate products fit in 96 bits.
    let quantum = 10_u128.pow(trailing as u32);
    let radius = (1_u128 << half) * denominator / quantum;
    let residual = (magnitude as u128 % quantum) * denominator / quantum;
    radius < BOUND && radius + residual >= BOUND
}

pub(super) fn scientific(value: f64) -> String {
    // A discarded five after the thirteenth significant digit rounds
    // upward on the original's signed-integer path, including when its
    // discarded digits made the apparent midpoint. Other ties are even.
    let magnitude = value.abs();
    let value = if (1e13..(1_u64 << 63) as f64).contains(&magnitude) && value.fract() == 0. {
        let integer = long_digits(magnitude, (magnitude.to_bits() >> 52) as u32 - 1023);
        let unit = 10_u64.pow(integer.ilog10() - 12);
        if integer % unit == unit / 2 {
            ((integer + unit / 2) as f64).copysign(value)
        } else {
            value
        }
    } else {
        value
    };
    let precision = if value.is_subnormal() {
        let short = format!("{value:E}");
        if short.trim_start_matches('-').starts_with("1E") {
            return short;
        }
        subnormal_places(value.abs())
    } else {
        12
    };
    let text = format!("{value:.precision$E}");
    if let Some((mantissa, power)) = text.split_once('E') {
        return format!("{}E{power}", trim(mantissa.to_owned()));
    }
    text
}

/// Subnormals can have fewer than thirteen significant digits. Test
/// candidate decimal round trips in increasing order of precision. At a
/// power of two the narrower original interval can be checked by doubling
/// the exact decimal coefficient before the round trip.
fn subnormal_places(magnitude: f64) -> usize {
    for places in 1..12 {
        let text = format!("{magnitude:.places$E}");
        let fits = if magnitude.to_bits().is_power_of_two() {
            let Some((base, power)) = text.split_once('E') else {
                continue;
            };
            let (Ok(coefficient), Ok(power)) =
                (base.replace('.', "").parse::<u64>(), power.parse::<i32>())
            else {
                continue;
            };
            let doubled = format!("{}E{}", coefficient * 2, power - places as i32);
            doubled.parse::<f64>() == Ok(magnitude * 2.)
        } else {
            text.parse::<f64>() == Ok(magnitude)
        };
        if fits {
            return places;
        }
    }
    12
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn official_decimal_boundaries() {
        // Confirmed by both release executables. The extended sweep lives
        // in tools/io_decimal.py and verifies complete exported records.
        for (source, expected) in [
            ("-0.0", "-0"),
            ("2.700582186213237989E8", "270058218.6213238"),
            ("6.405001653939598219E16", "64050016539395984"),
            ("3.817910368181116403E17", "381791036818111620"),
            ("1.2345678901234567E20", "123456789012345670000"),
            ("5.902958103587056517E20", "590295810358705650000"),
            ("1.0E23", "99999999999999990000000"),
            ("3.4628620480328935E25", "34628620480328934000000000"),
        ] {
            assert_eq!(decimal(source.parse().unwrap()), expected, "{source}");
        }
        for (bits, expected) in [(1, "4.9E-324"), (2, "1E-323"), (32, "1.58E-322")] {
            assert_eq!(scientific(f64::from_bits(bits)), expected);
        }
        assert_eq!(scientific(5_911_864_826_672_500.), "5.911864826673E15");
        assert_eq!(scientific(8.2784264580125E18), "8.278426458013E18");
    }
}
