//! Numeric comparison, rounding, and checked conversions for the XPath engine.
//!
//! XPath 1.0 uses IEEE 754 doubles, while the engine counts in
//! `usize` and `i64`. Every conversion between them goes through here, so a value
//! that does not convert exactly is `None` at the point of conversion instead of
//! a silently truncated, saturated or rounded number.

use std::cmp::Ordering;

use super::ast::BinaryOp;
use super::decimal::{self, Exact};
use super::value::NumericType;

/// Compares two exact operands at decimal precision. A floating-point operand
/// promotes the pair to doubles, where NaN is unordered.
pub(super) fn compare(
    (left, left_type): (f64, NumericType),
    (right, right_type): (f64, NumericType),
) -> Option<Ordering> {
    match (Exact::of(left_type), Exact::of(right_type)) {
        (Some(a), Some(b)) => Some(a.value.cmp(&b.value)),
        _ => left.partial_cmp(&right),
    }
}

/// `a op b` for two doubles. Division by zero is no error: the result is an
/// infinity or `NaN`, as XPath 1.0 requires.
pub(super) fn arithmetic(op: BinaryOp, a: f64, b: f64) -> f64 {
    match op {
        BinaryOp::Add => a + b,
        BinaryOp::Subtract => a - b,
        BinaryOp::Multiply => a * b,
        BinaryOp::Divide => a / b,
        _ => a % b,
    }
}

/// `a op b` for two numbers of seconds, as the decimals they are written as, so
/// that 0.1 and 0.2 make 0.3. XPath 2.0 defines seconds as `xs:decimal`.
///
/// Fallback: [`arithmetic`], for a value too large to be an exact decimal.
pub(super) fn decimal_digits(op: BinaryOp, a: f64, b: f64) -> f64 {
    exact_digits(op, a, b)
        .and_then(|result| result.value.to_string().parse().ok())
        .unwrap_or_else(|| arithmetic(op, a, b))
}

/// The `xs:decimal` behind [`decimal_digits`], if there is one.
pub(super) fn exact_digits(op: BinaryOp, a: f64, b: f64) -> Option<Exact> {
    let exact = |value: f64| {
        let value = decimal::parse_lexical(&value.to_string())?;
        Some(Exact {
            value,
            integer: false,
        })
    };
    exact(a)
        .zip(exact(b))
        .and_then(|(a, b)| decimal::arithmetic(op, a, b).ok())
}

/// 2^53: every integer of at most this magnitude is exactly an `f64`.
const MAX_EXACT_F64: u64 = 1 << 53;

/// 2^63 is exactly representable as an `f64`; `i64::MAX` is not.
const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;

/// XPath rounds negative ties toward positive infinity and preserves signed zero.
pub(super) fn round_half_up(value: f64) -> f64 {
    if value.fract() == -0.5 {
        value.ceil()
    } else {
        value.round()
    }
}

/// An unsigned integer as an `f64`, or `None` above 2^53 where it would round.
pub(crate) fn u64_to_f64(value: u64) -> Option<f64> {
    if value > MAX_EXACT_F64 {
        return None;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "RCA-CONV-3: at most 2^53, checked above, so every such integer is exactly an f64"
    )]
    let converted = value as f64;
    Some(converted)
}

/// A length or count as an `f64`, or `None` above 2^53.
pub(crate) fn usize_to_f64(value: usize) -> Option<f64> {
    // `usize` is never wider than `u64` on a supported target, so the conversion
    // fails only where there is no `u64` to hold it; no fallback is declared.
    u64::try_from(value).ok().and_then(u64_to_f64)
}

/// A signed integer as an `f64`, or `None` when its magnitude exceeds 2^53.
pub(crate) fn i64_to_f64(value: i64) -> Option<f64> {
    let magnitude = u64_to_f64(value.unsigned_abs())?;
    Some(if value < 0 { -magnitude } else { magnitude })
}

/// An integral `f64` as an `i64`, or `None` for `NaN`, infinities, a fractional
/// part, or a value outside the `i64` range. Round or truncate first when the
/// caller wants that.
pub(crate) fn f64_to_i64(value: f64) -> Option<i64> {
    if !(value.is_finite() && value.fract() == 0.0 && (-TWO_POW_63..TWO_POW_63).contains(&value)) {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "RCA-CONV-3: finite, integral and within [-2^63, 2^63), checked above"
    )]
    let converted = value as i64;
    Some(converted)
}

/// An integral `f64` as a `usize`; see [`f64_to_i64`].
pub(crate) fn f64_to_usize(value: f64) -> Option<usize> {
    f64_to_i64(value).and_then(|integer| usize::try_from(integer).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_become_floats_up_to_2_pow_53() {
        assert_eq!(u64_to_f64(0), Some(0.0));
        assert_eq!(u64_to_f64(MAX_EXACT_F64), Some(9_007_199_254_740_992.0));
        // First failing input: 2^53 + 1 would round to 2^53.
        assert_eq!(u64_to_f64(MAX_EXACT_F64 + 1), None);
        assert_eq!(u64_to_f64(u64::MAX), None);
        assert_eq!(usize_to_f64(7), Some(7.0));
        assert_eq!(i64_to_f64(-5), Some(-5.0));
        assert_eq!(
            i64_to_f64(-9_007_199_254_740_992),
            Some(-9_007_199_254_740_992.0)
        );
        assert_eq!(i64_to_f64(-9_007_199_254_740_993), None);
        assert_eq!(i64_to_f64(i64::MIN), None);
        assert_eq!(i64_to_f64(i64::MAX), None);
    }

    #[test]
    fn floats_become_integers_only_when_exact_and_in_range() {
        assert_eq!(f64_to_i64(0.0), Some(0));
        assert_eq!(f64_to_i64(-0.0), Some(0));
        assert_eq!(f64_to_i64(-9_223_372_036_854_775_808.0), Some(i64::MIN));
        // First failing inputs: 2^63, NaN, infinities, a fraction.
        assert_eq!(f64_to_i64(9_223_372_036_854_775_808.0), None);
        assert_eq!(f64_to_i64(f64::NAN), None);
        assert_eq!(f64_to_i64(f64::INFINITY), None);
        assert_eq!(f64_to_i64(f64::NEG_INFINITY), None);
        assert_eq!(f64_to_i64(0.5), None);
        assert_eq!(f64_to_usize(-1.0), None);
        assert_eq!(f64_to_usize(4.0), Some(4));
        // Values that are not integral have no unsigned conversion either.
        assert_eq!(f64_to_usize(f64::NAN), None);
        assert_eq!(f64_to_usize(0.5), None);
    }
}
