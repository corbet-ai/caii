//! Exact decimal-string scaling for JSON prices (no IEEE-754 rounding drift).

const MAX_ABS_EXPONENT: i32 = 1000;

/// Converts a non-negative finite JSON number into a canonical decimal string
/// scaled by `10^scale_pow10`.
///
/// Returns `None` for negative numbers, non-numeric text, or extreme exponents.
pub(crate) fn scale_json_number(num: &serde_json::Number, scale_pow10: i32) -> Option<String> {
    let raw = num.to_string();
    scale_decimal_str(&raw, scale_pow10)
}

pub(crate) fn scale_decimal_str(raw: &str, scale_pow10: i32) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }

    let (negative, rest) = if let Some(stripped) = s.strip_prefix('-') {
        (true, stripped)
    } else if let Some(stripped) = s.strip_prefix('+') {
        (false, stripped)
    } else {
        (false, s)
    };

    let (mantissa, exp_part) = match rest.find(['e', 'E']) {
        Some(idx) => (&rest[..idx], Some(&rest[idx + 1..])),
        None => (rest, None),
    };

    let parsed_exp: i32 = match exp_part {
        Some(ep) => ep.parse::<i32>().ok()?,
        None => 0,
    };

    let (int_part, frac_part) = match mantissa.find('.') {
        Some(idx) => (&mantissa[..idx], &mantissa[idx + 1..]),
        None => (mantissa, ""),
    };

    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    if !int_part.bytes().all(|b| b.is_ascii_digit())
        || !frac_part.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }

    let mut digits = String::with_capacity(int_part.len() + frac_part.len());
    digits.push_str(int_part);
    digits.push_str(frac_part);

    let trimmed_leading = digits.trim_start_matches('0');
    if trimmed_leading.is_empty() {
        // Zero (including -0 / -0.0) is canonicalized to "0".
        return Some("0".to_string());
    }

    if negative {
        return None;
    }

    let frac_len = i32::try_from(frac_part.len()).ok()?;
    let total_exp = parsed_exp.checked_sub(frac_len)?.checked_add(scale_pow10)?;

    if total_exp.abs() > MAX_ABS_EXPONENT {
        return None;
    }

    let sig = trimmed_leading;
    let sig_len = i32::try_from(sig.len()).ok()?;
    let decimal_pos = sig_len.checked_add(total_exp)?;

    if decimal_pos <= 0 {
        let leading_zeros = usize::try_from(-decimal_pos).ok()?;
        let sig_no_trailing = sig.trim_end_matches('0');
        let mut out = String::with_capacity(2 + leading_zeros + sig_no_trailing.len());
        out.push_str("0.");
        for _ in 0..leading_zeros {
            out.push('0');
        }
        out.push_str(sig_no_trailing);
        Some(out)
    } else if decimal_pos >= sig_len {
        let trailing_zeros = usize::try_from(decimal_pos - sig_len).ok()?;
        let mut out = String::with_capacity(sig.len() + trailing_zeros);
        out.push_str(sig);
        for _ in 0..trailing_zeros {
            out.push('0');
        }
        Some(out)
    } else {
        let split_at = usize::try_from(decimal_pos).ok()?;
        let whole = &sig[..split_at];
        let frac = sig[split_at..].trim_end_matches('0');
        if frac.is_empty() {
            Some(whole.to_string())
        } else {
            let mut out = String::with_capacity(whole.len() + 1 + frac.len());
            out.push_str(whole);
            out.push('.');
            out.push_str(frac);
            Some(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_litellm_per_token_exactly() {
        assert_eq!(scale_decimal_str("3e-06", 6).as_deref(), Some("3"));
        assert_eq!(scale_decimal_str("3.75e-06", 6).as_deref(), Some("3.75"));
        assert_eq!(scale_decimal_str("2.5e-07", 6).as_deref(), Some("0.25"));
        assert_eq!(scale_decimal_str("2e-08", 6).as_deref(), Some("0.02"));
        assert_eq!(scale_decimal_str("0.0000003", 6).as_deref(), Some("0.3"));
        assert_eq!(scale_decimal_str("1.5e-05", 6).as_deref(), Some("15"));
        assert_eq!(scale_decimal_str("0.0", 6).as_deref(), Some("0"));
        assert_eq!(scale_decimal_str("0", 6).as_deref(), Some("0"));
    }

    #[test]
    fn normalizes_models_dev_per_million() {
        assert_eq!(scale_decimal_str("4", 0).as_deref(), Some("4"));
        assert_eq!(scale_decimal_str("1.500", 0).as_deref(), Some("1.5"));
        assert_eq!(scale_decimal_str("0.40", 0).as_deref(), Some("0.4"));
        assert_eq!(scale_decimal_str("0.0", 0).as_deref(), Some("0"));
    }

    #[test]
    fn rejects_negative_and_invalid() {
        assert_eq!(scale_decimal_str("-0.00001", 6), None);
        assert_eq!(scale_decimal_str("-1", 0), None);
        assert_eq!(scale_decimal_str("abc", 0), None);
        assert_eq!(scale_decimal_str("1e5000", 0), None);
    }
}
