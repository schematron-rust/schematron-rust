//! `sum()`, `avg()`, `min()` and `max()` under XPath 2.0 and later.
//!
//! XPath 1.0 has only `sum()`, over a node-set, where text that is not a number
//! makes the result `NaN`. XPath 2.0 aggregates sequences of any one ordered
//! type, and a value that does not fit is an error. See `spec/xpath2/`.

use std::cmp::Ordering;

use super::ast::BinaryOp;
use super::context::EvalContext;
use super::decimal::{self, Exact};
use super::eval::{compare_atomic_items, scale_duration, temporal_arithmetic, EvalError};
use super::functions::as_f64;
use super::value::{Item, NumericType, Value};

/// Calls the aggregate `name` on `items`.
pub(super) fn aggregate(
    name: &str,
    items: Vec<Item>,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    if items.is_empty() {
        // An aggregate of nothing is nothing, so `exists()` of it is false.
        // `sum()` differs, and is zero.
        return Ok(if name == "sum" {
            Exact {
                value: rust_decimal::Decimal::ZERO,
                integer: true,
            }
            .into_value()
        } else {
            Value::Sequence(Vec::new())
        });
    }
    if let Some(numbers) = decimal::all_exact(&items) {
        return match name {
            "sum" => decimal::sum(&numbers)
                .map(Exact::into_value)
                .ok_or_else(|| out_of_range(name)),
            "avg" => exact_average(name, &numbers),
            _ => Ok(exact_extreme(name, &numbers)),
        };
    }
    let extreme = matches!(name, "min" | "max");
    if extreme && are_text(&items, context) {
        return ordered_extreme(name, &items, context);
    }
    let items = items
        .into_iter()
        .map(|item| untyped_as_number(name, item, context))
        .collect::<Result<Vec<_>, _>>()?;
    let numbers: Option<Vec<f64>> = items
        .iter()
        .map(|item| match item {
            Item::Number(number, _) => Some(*number),
            _ => None,
        })
        .collect();
    match numbers {
        Some(numbers) if extreme => Ok(double(number_extreme(name, &numbers))),
        Some(numbers) => {
            // Folded from `0.0`, not `.sum()`, whose identity is `-0.0`.
            let total = numbers.iter().fold(0.0, |a, b| a + b);
            let divisor = if name == "avg" { items.len() } else { 1 };
            as_f64(divisor).map(|divisor| double(total / divisor))
        }
        None if extreme => ordered_extreme(name, &items, context),
        None => duration_total(name, &items, context),
    }
}

fn double(number: f64) -> Value {
    Value::Number(number, NumericType::Double)
}

/// Whether `min()` and `max()` compare these as text: strings, of which at
/// least one is not a number.
///
/// XPath 2.0 compares strings as text and untyped values as numbers. This crate
/// does not tell `data(@n)`, which is untyped, from a string, so strings that
/// are all numbers are read as numbers.
fn are_text(items: &[Item], context: &EvalContext<'_>) -> bool {
    let is_number = |item: &Item| is_double(&item.to_xpath_string(context.document));
    items.iter().all(|item| matches!(item, Item::String(_))) && !items.iter().all(is_number)
}

fn is_double(text: &str) -> bool {
    super::eval::parse_xsd_double(text).is_some()
}

/// Casts a node or a string to `xs:double`, and leaves a typed value alone.
///
/// Text that is not a number is an error naming it. The `NaN` it would
/// otherwise contribute makes the total useless without saying which value did.
fn untyped_as_number(name: &str, item: Item, context: &EvalContext<'_>) -> Result<Item, EvalError> {
    if !matches!(item, Item::Node(_) | Item::String(_)) {
        return Ok(item);
    }
    let text = item.to_xpath_string(context.document);
    match super::eval::parse_xsd_double(&text) {
        Some(number) => Ok(Item::Number(number, NumericType::Double)),
        None => Err(EvalError::new(format!(
            "FORG0001: {name}() was given {text:?}, which is not a number"
        ))),
    }
}

/// `min()` or `max()` of doubles. One `NaN` makes the result `NaN`.
fn number_extreme(name: &str, numbers: &[f64]) -> f64 {
    let pick = if name == "min" { f64::min } else { f64::max };
    // `f64::min` and `f64::max` ignore a `NaN`.
    if numbers.iter().any(|number| number.is_nan()) {
        return f64::NAN;
    }
    numbers.iter().copied().reduce(pick).unwrap_or(f64::NAN)
}

/// `min()` or `max()` of strings, booleans, dates, times or durations, which
/// must all be of one type.
fn ordered_extreme(
    name: &str,
    items: &[Item],
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let wanted = if name == "min" {
        Ordering::Less
    } else {
        Ordering::Greater
    };
    let mut chosen = &items[0];
    for item in &items[1..] {
        let ordering = compare_atomic_items(item, chosen, context.implicit_timezone);
        let ordering = ordering.map_err(|(one, other)| {
            EvalError::new(format!(
                "FORG0006: {name}() cannot compare a {one} with a {other}"
            ))
        })?;
        if ordering == Some(wanted) {
            chosen = item;
        }
    }
    Ok(Value::Sequence(vec![chosen.clone()]))
}

/// `sum()` or `avg()` of durations, the only values but numbers that add up.
fn duration_total(
    name: &str,
    items: &[Item],
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    if let Some(other) = items.iter().find(|item| item.as_duration().is_none()) {
        return Err(EvalError::new(format!(
            "FORG0006: {name}() cannot add up a {} and these other values",
            other.type_name()
        )));
    }
    let single = |item: &Item| Value::Sequence(vec![item.clone()]);
    let zone = context.implicit_timezone;
    let total = items[1..]
        .iter()
        .try_fold(single(&items[0]), |total, item| {
            temporal_arithmetic(BinaryOp::Add, &total, &single(item), zone)
        })?;
    if name == "sum" {
        return Ok(total);
    }
    as_f64(items.len()).and_then(|count| {
        scale_duration(
            BinaryOp::Divide,
            &total,
            &double(count),
            context.document,
            context.version,
        )
    })
}

/// `avg()` of exact numbers: an `xs:decimal`.
fn exact_average(name: &str, numbers: &[Exact]) -> Result<Value, EvalError> {
    let count = rust_decimal::Decimal::from(numbers.len());
    decimal::sum(numbers)
        .and_then(|total| total.value.checked_div(count))
        .map(|value| Exact {
            value,
            integer: false,
        })
        .ok_or_else(|| out_of_range(name))
        .map(Exact::into_value)
}

fn out_of_range(name: &str) -> EvalError {
    EvalError::new(format!(
        "FOAR0002: {name}() is outside the range of xs:decimal"
    ))
}

/// Preserve the selected item's numeric type, including in a mixed sequence.
fn exact_extreme(name: &str, numbers: &[Exact]) -> Value {
    let wanted = if name == "min" {
        Ordering::Less
    } else {
        Ordering::Greater
    };
    numbers
        .iter()
        .copied()
        .reduce(|a, b| {
            if b.value.cmp(&a.value) == wanted {
                b
            } else {
                a
            }
        })
        .map_or(Value::Sequence(Vec::new()), Exact::into_value)
}
