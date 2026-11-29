//! Number formatting for `print`, matching the Python version's output
//! (`str(int(x))` for whole numbers, otherwise C-style `%.6g`).

/// Formats a number for `print`.
pub fn format_number(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value > 0.0 {
            "inf".into()
        } else {
            "-inf".into()
        };
    }
    if value == value.trunc() && value.abs() < 1e15 {
        return format!("{}", value as i64);
    }
    format_g(value, 6)
}

/// C-style `%.{precision}g`: `precision` significant digits, trailing zeros
/// removed, scientific notation for very small / large magnitudes.
pub fn format_g(value: f64, precision: usize) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let p = precision.max(1);
    // Rust rounds correctly; the exponent printed here is the post-rounding one,
    // which is exactly what %g's "use scientific if exp < -4 or exp >= P" needs.
    let sci = format!("{:.*e}", p - 1, value);
    let (mantissa, exp) = sci.split_once('e').expect("{:e} always contains 'e'");
    let exp: i32 = exp.parse().expect("exponent is an integer");
    if exp < -4 || exp >= p as i32 {
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{}e{}{:02}", trim_zeros(mantissa), sign, exp.abs())
    } else {
        let decimals = (p as i32 - 1 - exp).max(0) as usize;
        trim_zeros(&format!("{:.*}", decimals, value))
    }
}

fn trim_zeros(s: &str) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_numbers_have_no_decimals() {
        assert_eq!(format_number(3.0), "3");
        assert_eq!(format_number(-0.0), "0");
        assert_eq!(format_number(100.0), "100");
        assert_eq!(format_number(1e14), "100000000000000");
    }

    #[test]
    fn fractions_use_six_significant_digits() {
        assert_eq!(format_number(0.5), "0.5");
        assert_eq!(format_number(41.40962210927086), "41.4096");
        assert_eq!(format_number(1.0 / 3.0), "0.333333");
        assert_eq!(format_number(-2.5), "-2.5");
        assert_eq!(format_number(123456.7), "123457");
    }

    #[test]
    fn scientific_notation_matches_python() {
        assert_eq!(format_number(1e15), "1e+15");
        assert_eq!(format_number(1.5e20), "1.5e+20");
        assert_eq!(format_number(0.00001234), "1.234e-05");
        assert_eq!(format_number(0.0001234), "0.0001234");
        assert_eq!(format_number(1234567.5), "1.23457e+06");
    }

    #[test]
    fn rounding_can_bump_the_exponent() {
        // 999999.5 rounds to 1.00000e6 at 6 significant digits.
        assert_eq!(format_number(999999.5), "1e+06");
    }
}
