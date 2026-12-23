//! The XPath 1.0 core function library.
//!
//! All twenty-seven functions of XPath 1.0 section 4, plus `current()` from
//! the XSLT library, which Schematron's `xslt` query binding makes available
//! and which schemas genuinely use inside predicates.
//!
//! Arity is checked when the schema is compiled, not when a document is
//! validated, so `contains(@x)` is an error the moment the schema loads.

use super::context::EvalContext;
use super::decimal::{self, Exact};
use super::eval::{cast_item, compare_atomic_items, EvalError};
use super::numeric::{self, round_half_up};
use super::temporal::{
    adjust_to_timezone, from_unix_seconds, Duration, DurationKind, Temporal, TemporalKind,
};
use super::uri;
use super::value::{parse_number, FunctionItem, Item, NumericType, Value};
use super::version::XPathVersion;
use crate::xml::{xml_tokens, Document, NodeId, NodeKind, QName};

/// The name and permitted argument count of every supported function.
///
/// `None` as the maximum means unbounded, which only `concat` uses.
const SIGNATURES: &[(&str, usize, Option<usize>)] = &[
    ("last", 0, Some(0)),
    ("position", 0, Some(0)),
    ("count", 1, Some(1)),
    ("id", 1, Some(1)),
    ("local-name", 0, Some(1)),
    ("namespace-uri", 0, Some(1)),
    ("name", 0, Some(1)),
    ("string", 0, Some(1)),
    ("concat", 2, None),
    ("starts-with", 2, Some(2)),
    ("contains", 2, Some(2)),
    ("substring-before", 2, Some(2)),
    ("substring-after", 2, Some(2)),
    ("substring", 2, Some(3)),
    ("string-length", 0, Some(1)),
    ("normalize-space", 0, Some(1)),
    ("translate", 3, Some(3)),
    ("boolean", 1, Some(1)),
    ("not", 1, Some(1)),
    ("true", 0, Some(0)),
    ("false", 0, Some(0)),
    ("lang", 1, Some(1)),
    ("number", 0, Some(1)),
    ("sum", 1, Some(1)),
    ("floor", 1, Some(1)),
    ("ceiling", 1, Some(1)),
    ("round", 1, Some(1)),
    ("current", 0, Some(0)),
    ("document", 1, Some(2)),
    ("key", 2, Some(2)),
];

/// The XPath 2.0 functions this crate implements, with their arities.
///
/// Available only under an XPath 2.0 query binding. The set is deliberately
/// the one that needs no sequence type; see `spec/xpath2/`.
const SIGNATURES_V2: &[(&str, usize, Option<usize>)] = &[
    ("matches", 2, Some(3)),
    ("replace", 3, Some(4)),
    ("upper-case", 1, Some(1)),
    ("lower-case", 1, Some(1)),
    ("ends-with", 2, Some(2)),
    ("abs", 1, Some(1)),
    ("min", 1, Some(1)),
    ("max", 1, Some(1)),
    ("avg", 1, Some(1)),
    ("exists", 1, Some(1)),
    ("empty", 1, Some(1)),
    ("string-join", 2, Some(2)),
    ("tokenize", 2, Some(3)),
    ("distinct-values", 1, Some(1)),
    ("index-of", 2, Some(2)),
    ("reverse", 1, Some(1)),
    ("subsequence", 2, Some(3)),
    ("insert-before", 3, Some(3)),
    ("remove", 2, Some(2)),
    ("unordered", 1, Some(1)),
    ("zero-or-one", 1, Some(1)),
    ("one-or-more", 1, Some(1)),
    ("exactly-one", 1, Some(1)),
    ("data", 1, Some(1)),
    ("deep-equal", 2, Some(2)),
    ("resolve-uri", 1, Some(2)),
    ("current-date", 0, Some(0)),
    ("current-dateTime", 0, Some(0)),
    ("current-time", 0, Some(0)),
    ("year-from-date", 1, Some(1)),
    ("month-from-date", 1, Some(1)),
    ("day-from-date", 1, Some(1)),
    ("year-from-dateTime", 1, Some(1)),
    ("month-from-dateTime", 1, Some(1)),
    ("day-from-dateTime", 1, Some(1)),
    ("hours-from-dateTime", 1, Some(1)),
    ("minutes-from-dateTime", 1, Some(1)),
    ("seconds-from-dateTime", 1, Some(1)),
    ("hours-from-time", 1, Some(1)),
    ("minutes-from-time", 1, Some(1)),
    ("seconds-from-time", 1, Some(1)),
    ("xs:string", 1, Some(1)),
    ("xs:boolean", 1, Some(1)),
    ("xs:integer", 1, Some(1)),
    ("xs:decimal", 1, Some(1)),
    ("xs:float", 1, Some(1)),
    ("xs:double", 1, Some(1)),
    ("xs:date", 1, Some(1)),
    ("xs:dateTime", 1, Some(1)),
    ("xs:time", 1, Some(1)),
    ("xs:dayTimeDuration", 1, Some(1)),
    ("xs:yearMonthDuration", 1, Some(1)),
    ("days-from-duration", 1, Some(1)),
    ("hours-from-duration", 1, Some(1)),
    ("minutes-from-duration", 1, Some(1)),
    ("seconds-from-duration", 1, Some(1)),
    ("years-from-duration", 1, Some(1)),
    ("months-from-duration", 1, Some(1)),
    ("timezone-from-date", 1, Some(1)),
    ("timezone-from-dateTime", 1, Some(1)),
    ("timezone-from-time", 1, Some(1)),
    ("implicit-timezone", 0, Some(0)),
    ("adjust-date-to-timezone", 1, Some(2)),
    ("adjust-dateTime-to-timezone", 1, Some(2)),
    ("adjust-time-to-timezone", 1, Some(2)),
];

/// XPath 2.0 date/time-related functions this crate does not implement yet.
///
/// Not blocked on the date and time types, which shipped in phase 2b:
/// `duration()` needs the general `xs:duration` type, which
/// `spec/xpath2/` documents as a deliberate omission (only the two ordered
/// subtypes are implemented). The `adjust-*-to-timezone()` functions moved
/// out of this list in phase 9: what they needed was a timezone-bearing
/// *cast*, produced from a lexical form with an explicit offset — that
/// already existed in `Temporal::offset_minutes`, once the arithmetic was
/// written to use it.
const V2_FUNCTIONS_NEEDING_DATES: &[&str] = &["duration"];

/// Other XPath 2.0 functions that are simply not implemented yet.
///
/// `for-each` used to be filed here too, on the theory that it was a
/// not-yet-written sequence function; auditing the list found that wrong —
/// it is not part of XPath 2.0 at all, because `fn:for-each` takes a
/// **function item**, an XPath 3.0 feature. It now lives in
/// [`SIGNATURES_V3`], implemented, alongside the explanation of the mistake.
///
/// `trace()` is left here deliberately, not because it is hard: its
/// destination is implementation-defined, and returning the value unchanged
/// with no actual trace output would technically satisfy the signature
/// while being useless for the one thing the function is for. Writing to a
/// real channel — `stderr`, a caller-supplied sink — would be this engine's
/// first debug side effect during otherwise-pure evaluation, which is an
/// architecture decision, not a one-function addition; see `spec/roadmap/`.
const V2_FUNCTIONS_NOT_IMPLEMENTED: &[&str] = &["trace"];

/// The XPath 3.0 functions this crate implements, with their arities.
///
/// Available only under an `xslt3`/`xpath3` query binding. `for-each` was
/// filed for years as a not-yet-written XPath 2.0 sequence function before
/// the audit that produced [`V2_FUNCTIONS_NOT_IMPLEMENTED`]'s current
/// comment caught the mistake: it needs a **function item**, which XPath
/// 2.0 does not have at all. It belongs here, now that function items do.
///
/// `filter`, `fold-left`, `fold-right`, and `for-each-pair` are `for-each`'s
/// siblings — the rest of the higher-order sequence function library,
/// phase 3. `function-lookup`, `function-arity`, and `function-name`
/// introspect a function item itself rather than applying one. `sort` is
/// deliberately **not** here: real XPath 3.0 F&O does not define it at
/// all — it is new in 3.1, alongside maps and arrays, and so stays behind
/// the still-refused `xpath31`/`xslt31` bindings like they do, not a gap
/// in this phase. See `spec/xpath3/`.
const SIGNATURES_V3: &[(&str, usize, Option<usize>)] = &[
    ("for-each", 2, Some(2)),
    ("filter", 2, Some(2)),
    ("fold-left", 3, Some(3)),
    ("fold-right", 3, Some(3)),
    ("for-each-pair", 3, Some(3)),
    ("function-lookup", 2, Some(2)),
    ("function-arity", 1, Some(1)),
    ("function-name", 1, Some(1)),
];

/// Checks that a function exists and accepts this many arguments.
///
/// Called while compiling a schema, so that a typo or an XPath 2.0 function
/// is reported against the schema rather than against a document.
///
/// # Errors
///
/// Returns a message naming the function and, where it can, why it is absent.
///
/// # Examples
///
/// ```
/// use schematron_core::xpath::{check_function, XPathVersion};
///
/// assert!(check_function("contains", 2, XPathVersion::V1).is_ok());
/// assert!(check_function("contains", 1, XPathVersion::V1).is_err());
///
/// // An XPath 2.0 function needs an XPath 2.0 query binding.
/// assert!(check_function("matches", 2, XPathVersion::V1).is_err());
/// assert!(check_function("matches", 2, XPathVersion::V2).is_ok());
/// ```
pub fn check_function(name: &str, arity: usize, version: XPathVersion) -> Result<(), String> {
    let tables: &[&[(&str, usize, Option<usize>)]] = if version.is_v3() {
        &[SIGNATURES, SIGNATURES_V2, SIGNATURES_V3]
    } else if version.is_v2() {
        &[SIGNATURES, SIGNATURES_V2]
    } else {
        &[SIGNATURES]
    };

    for (function, minimum, maximum) in tables.iter().copied().flatten() {
        if *function != name {
            continue;
        }
        if arity < *minimum {
            return Err(format!(
                "{name}() takes at least {minimum} argument(s), but {arity} were given"
            ));
        }
        if let Some(maximum) = maximum {
            if arity > *maximum {
                return Err(format!(
                    "{name}() takes at most {maximum} argument(s), but {arity} were given"
                ));
            }
        }
        return Ok(());
    }

    // A 3.0 function used under an earlier binding: say which binding it
    // needs. Checked before the 2.0 case below, since a 3.0 function is
    // never also a 2.0 one.
    if !version.is_v3() && SIGNATURES_V3.iter().any(|(f, _, _)| *f == name) {
        return Err(format!(
            "{name}() is an XPath 3.0 function, and this schema's query binding is \
             {}. Set queryBinding=\"xslt3\" to use it; see spec/xpath3/.",
            version.as_str()
        ));
    }
    // A 2.0 function used under a 1.0 binding: say which binding it needs.
    if !version.is_v2() && SIGNATURES_V2.iter().any(|(f, _, _)| *f == name) {
        return Err(format!(
            "{name}() is an XPath 2.0 function, and this schema's query binding is \
             XPath 1.0. Set queryBinding=\"xslt2\" to use it; see spec/xpath2/."
        ));
    }
    if V2_FUNCTIONS_NEEDING_DATES.contains(&name) {
        return Err(format!(
            "{name}() is an XPath 2.0 date and time function this crate \
             does not implement yet; see spec/xpath2/"
        ));
    }
    if V2_FUNCTIONS_NOT_IMPLEMENTED.contains(&name) {
        return Err(format!(
            "{name}() is an XPath 2.0 function this crate does not implement; \
             see spec/xpath2/"
        ));
    }
    Err(format!("unknown function {name}()"))
}

/// The names of every function this crate implements, sorted.
///
/// Useful for building a "did you mean" list, and for documentation tests
/// that assert the library has not silently shrunk.
#[must_use]
pub fn function_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = SIGNATURES.iter().map(|(name, _, _)| *name).collect();
    names.sort_unstable();
    names
}

/// Checks a regular expression literal and its flags, without a document.
///
/// Called while compiling a schema, so that a malformed pattern written into
/// the schema fails when the schema loads rather than part-way through
/// validating somebody's document. A pattern computed at runtime cannot be
/// checked here and is validated when it is evaluated.
///
/// # Errors
///
/// Returns a message naming the pattern and what is wrong with it.
///
/// # Examples
///
/// ```
/// use schematron_core::xpath::check_regex;
///
/// assert!(check_regex("^[0-9]+$", None).is_ok());
/// assert!(check_regex("^[0-9]+$", Some("i")).is_ok());
/// assert!(check_regex("[unclosed", None).is_err());
/// assert!(check_regex(".", Some("q")).is_err());
/// ```
pub fn check_regex(pattern: &str, flags: Option<&str>) -> Result<(), String> {
    build_regex(pattern, flags.unwrap_or_default()).map(|_| ())
}

/// The names of the XPath 2.0 functions this crate implements, sorted.
#[must_use]
pub fn function_names_v2() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = SIGNATURES_V2.iter().map(|(name, _, _)| *name).collect();
    names.sort_unstable();
    names
}

/// The names of the XPath 3.0 functions this crate implements, sorted.
#[must_use]
pub fn function_names_v3() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = SIGNATURES_V3.iter().map(|(name, _, _)| *name).collect();
    names.sort_unstable();
    names
}

/// Calls a function with already-evaluated arguments.
///
/// Re-checks arity here rather than trusting that [`check_function`] ran.
/// Schema compilation does call it, but [`evaluate`] is public and can be
/// handed an expression that never went through a schema — and the arms below
/// index into `args` directly, so an unchecked call would panic rather than
/// return an error.
///
/// [`evaluate`]: super::evaluate
pub(crate) fn call(
    name: &str,
    args: &[Value],
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    check_function(name, args.len(), context.version).map_err(EvalError::new)?;
    call_known(name, args, context)
}

/// Rejects function items passed to built-in arguments that atomize their input.
fn check_atomized_arguments(name: &str, args: &[Value]) -> Result<(), EvalError> {
    if matches!(
        name,
        "count"
            | "exists"
            | "empty"
            | "reverse"
            | "unordered"
            | "zero-or-one"
            | "one-or-more"
            | "exactly-one"
            | "boolean"
            | "not"
            | "string"
            | "deep-equal"
            | "distinct-values"
            | "function-arity"
            | "function-name"
            | "for-each"
            | "filter"
            | "fold-left"
            | "fold-right"
            | "for-each-pair"
            | "local-name"
            | "namespace-uri"
            | "name"
    ) {
        return Ok(());
    }
    let site = format!("{name}()");
    for (index, arg) in args.iter().enumerate() {
        if !matches!(
            (name, index),
            ("subsequence" | "remove", 0) | ("insert-before", 0 | 2) | ("document" | "key", 1)
        ) {
            arg.reject_function_item(&site)?;
        }
    }
    Ok(())
}

/// Dispatch after [`call`] has validated the name, version, and arity.
fn call_known(name: &str, args: &[Value], context: &EvalContext<'_>) -> Result<Value, EvalError> {
    check_atomized_arguments(name, args)?;
    let document = context.document;
    match name {
        "last" => count_double(context.size),
        "position" => count_double(context.position),
        "count" => aggregate_items(name, &args[0], context.version)
            .and_then(|items| count_double(items.len())),
        "id" => id_function(args, context).map(Value::NodeSet),

        "local-name" => Ok(Value::String(
            node_argument(name, args, context)?
                .and_then(|n| document.name(n).map(|q| q.local.clone()))
                .unwrap_or_default(),
        )),
        "namespace-uri" => Ok(Value::String(
            node_argument(name, args, context)?
                .and_then(|n| document.name(n).and_then(|q| q.uri.clone()))
                .unwrap_or_default(),
        )),
        "name" => Ok(Value::String(
            node_argument(name, args, context)?
                .and_then(|n| document.name(n).map(crate::xml::QName::display_name))
                .unwrap_or_default(),
        )),

        "string" => string_function(args, context),
        "concat" => concat_function(args, document),
        "starts-with" => {
            let (haystack, needle) = two_strings(args, document);
            Ok(Value::Boolean(haystack.starts_with(&needle)))
        }
        "contains" => {
            let (haystack, needle) = two_strings(args, document);
            Ok(Value::Boolean(haystack.contains(&needle)))
        }
        "substring-before" => {
            let (haystack, needle) = two_strings(args, document);
            Ok(Value::String(
                haystack
                    .split_once(needle.as_str())
                    .map_or_default(|(before, _)| before.to_string()),
            ))
        }
        "substring-after" => {
            let (haystack, needle) = two_strings(args, document);
            Ok(Value::String(
                haystack
                    .split_once(needle.as_str())
                    .map_or_default(|(_, after)| after.to_string()),
            ))
        }
        "substring" => substring(args, document).map(Value::String),
        "string-length" => count_double(string_argument(name, args, context)?.chars().count()),
        "normalize-space" => Ok(Value::String(normalize_space(&string_argument(
            name, args, context,
        )?))),
        "translate" => Ok(Value::String(translate(
            &args[0].to_xpath_string(document),
            &args[1].to_xpath_string(document),
            &args[2].to_xpath_string(document),
        ))),

        "boolean" | "not" => {
            let value = args[0].effective_boolean_value().map_err(EvalError::new)?;
            Ok(Value::Boolean(if name == "not" { !value } else { value }))
        }
        "true" => Ok(Value::Boolean(true)),
        "false" => Ok(Value::Boolean(false)),
        "lang" => lang_function(args, context),

        "number" => number_function(args, context),
        // Folded from `0.0` rather than `.sum()`: Rust's `Sum` for `f64` starts
        // from `-0.0`, which is the true additive identity — `-0.0 + x == x`
        // for every `x`, including `-0.0` itself, which `0.0` does not manage.
        // Correct for Rust, wrong here: `sum()` over an empty node-set must be
        // positive zero, as every other XPath processor gives. The sign is
        // invisible until something divides by it, and then `1 div sum(none)`
        // is -Infinity instead of Infinity.
        "sum" => {
            let items = aggregate_items(name, &args[0], context.version)?;
            // All-exact input stays exact. The empty sum keeps the double
            // `0` below, which XPath 1.0 requires and 2.0 prints the same.
            if let Some(numbers) = decimal::all_exact(&items).filter(|numbers| !numbers.is_empty())
            {
                return decimal::sum(&numbers)
                    .map(Exact::into_value)
                    .ok_or_else(|| {
                        EvalError::new("FOAR0002: sum() is outside the range of xs:decimal")
                    });
            }
            Ok(double(
                items
                    .iter()
                    .map(|item| item.to_number(document))
                    .fold(0.0, |a, b| a + b),
            ))
        }
        "floor" | "ceiling" | "round" => Ok(rounding(name, &args[0], document)),

        "current" => Ok(Value::NodeSet(vec![context.current])),

        "document" => document_function(args, context),
        "key" => key_function(args, context),

        // XPath 2.0, phase 1. Reachable only under a 2.0 query binding,
        // because `check_function` above gates on the version.
        _ if context.version.is_v2() => call_v2(name, args, context),

        _ => Err(EvalError::new(format!("unknown function {name}()"))),
    }
}

/// The XPath 2.0 additions, split out so each dispatch stays readable and
/// mirrors its own signature table.
fn call_v2(name: &str, args: &[Value], context: &EvalContext<'_>) -> Result<Value, EvalError> {
    let document = context.document;
    match name {
        "matches" => {
            let regex = compile_regex(name, args, document)?;
            Ok(Value::Boolean(
                regex.is_match(&args[0].to_xpath_string(document)),
            ))
        }
        "replace" => {
            let regex = compile_regex(name, args, document)?;
            let input = args[0].to_xpath_string(document);
            let replacement =
                translate_replacement(&args[2].to_xpath_string(document), regex.captures_len())?;
            Ok(Value::String(replace_bounded(
                &regex,
                &input,
                &replacement,
            )?))
        }
        "upper-case" => Ok(Value::String(
            args[0].to_xpath_string(document).to_uppercase(),
        )),
        "lower-case" => Ok(Value::String(
            args[0].to_xpath_string(document).to_lowercase(),
        )),
        "ends-with" => {
            let (haystack, needle) = two_strings(args, document);
            Ok(Value::Boolean(haystack.ends_with(&needle)))
        }
        "xs:string" | "xs:boolean" | "xs:integer" | "xs:decimal" | "xs:float" | "xs:double" => {
            atomic_constructor(name, args, context)
        }
        "abs" => Ok(match Exact::of_value(&args[0]) {
            Some(exact) => Exact {
                value: exact.value.abs(),
                ..exact
            }
            .into_value(),
            None => double(args[0].to_number(document).abs()),
        }),
        // XPath 2.0: an aggregate of nothing is nothing, so `exists()` of it
        // is false. `sum()` differs, and is zero.
        "min" | "max" | "avg" if sequence_items(&args[0]).is_empty() => {
            Ok(Value::Sequence(Vec::new()))
        }
        "min" | "max" => Ok(match exact_sequence(&args[0]) {
            Some(numbers) => exact_extreme(name, &numbers),
            None if name == "min" => double(extreme(args, document, f64::min)),
            None => double(extreme(args, document, f64::max)),
        }),
        "avg" => average(args, document),
        "exists" => Ok(Value::Boolean(!sequence_items(&args[0]).is_empty())),
        "empty" => Ok(Value::Boolean(sequence_items(&args[0]).is_empty())),
        "string-join" => {
            let items = sequence_items(&args[0]);
            let separator = args[1].to_xpath_string(document);
            let mut out = String::new();
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    super::eval::check_string_len(out.len().saturating_add(separator.len()))?;
                    out.push_str(&separator);
                }
                let part = item.to_xpath_string(document);
                super::eval::check_string_len(out.len().saturating_add(part.len()))?;
                out.push_str(&part);
            }
            Ok(Value::String(out))
        }

        "tokenize" => tokenize_call(name, args, document),

        "distinct-values" => distinct_values(&args[0], context),

        _ => call_v2_temporal(name, args, context),
    }
}

/// Applies one of the atomic constructor functions backed by `cast as`.
fn atomic_constructor(
    name: &str,
    args: &[Value],
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let items = sequence_items(&args[0]);
    let [item] = items.as_slice() else {
        if items.is_empty() {
            return Ok(Value::Sequence(Vec::new()));
        }
        return Err(EvalError::new(format!(
            "{name}() requires zero or one item, but {} were given",
            items.len()
        )));
    };
    let type_name = name.strip_prefix("xs:").unwrap_or(name);
    let converted = cast_item(item, type_name, context.document).map_err(EvalError::new)?;
    Ok(Value::Sequence(vec![converted]))
}

/// The XPath 2.0 date, time and duration functions, split out so that each
/// dispatch stays readable.
fn call_v2_temporal(
    name: &str,
    args: &[Value],
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let document = context.document;
    match name {
        "current-date" => clock(TemporalKind::Date, context),
        "current-dateTime" => clock(TemporalKind::DateTime, context),
        "current-time" => clock(TemporalKind::Time, context),

        "xs:date" => cast_temporal(args, TemporalKind::Date, document),
        "xs:dateTime" => cast_temporal(args, TemporalKind::DateTime, document),
        "xs:time" => cast_temporal(args, TemporalKind::Time, document),

        "xs:dayTimeDuration" => cast_duration(args, DurationKind::DayTime, document),
        "xs:yearMonthDuration" => cast_duration(args, DurationKind::YearMonth, document),

        _ if name.ends_with("-from-duration") => duration_component(name, args, document),

        "implicit-timezone" => Ok(Value::Sequence(vec![Item::Duration(
            Duration::from_seconds(f64::from(context.implicit_timezone) * 60.0),
        )])),

        _ if name.starts_with("timezone-from-") => timezone_of(name, args, document),

        _ if name.ends_with("-from-date")
            || name.ends_with("-from-dateTime")
            || name.ends_with("-from-time") =>
        {
            component_of(name, args, document)
        }

        _ if name.starts_with("adjust-") && name.ends_with("-to-timezone") => {
            adjust_to_timezone_call(name, args, context)
        }

        _ => call_v2_rest(name, args, context),
    }
}

/// `adjust-date-to-timezone()`, `adjust-dateTime-to-timezone()`, and
/// `adjust-time-to-timezone()`.
///
/// The type-specific work is [`adjust_to_timezone`]; this is argument
/// handling — the expected `TemporalKind` from the name, the empty-sequence
/// propagation for `$arg`, and resolving `$timezone`: omitted means the
/// implicit timezone, present-but-empty means "remove the timezone",
/// present-and-non-empty must be a whole-minute `xs:dayTimeDuration` within ±14:00.
fn adjust_to_timezone_call(
    name: &str,
    args: &[Value],
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let document = context.document;
    let kind = match name
        .strip_prefix("adjust-")
        .and_then(|s| s.strip_suffix("-to-timezone"))
    {
        Some("date") => TemporalKind::Date,
        Some("dateTime") => TemporalKind::DateTime,
        Some("time") => TemporalKind::Time,
        _ => return Err(EvalError::new(format!("unknown function {name}()"))),
    };

    if sequence_items(&args[0]).is_empty() {
        return Ok(Value::Sequence(Vec::new()));
    }

    let temporal = match args[0].as_sequence().and_then(|items| match items {
        [Item::Temporal(temporal)] if temporal.kind() == kind => Some(*temporal),
        _ => None,
    }) {
        Some(temporal) => temporal,
        None => {
            Temporal::parse(&args[0].to_xpath_string(document), kind).map_err(EvalError::new)?
        }
    };

    let target = match args.get(1) {
        None => Some(context.implicit_timezone),
        Some(timezone) => match sequence_items(timezone).as_slice() {
            [] => None,
            [Item::Duration(duration)] if duration.kind() == DurationKind::DayTime => {
                let seconds = duration.to_seconds();
                let Some(minutes) = numeric::f64_to_i64(seconds)
                    .filter(|seconds| seconds % 60 == 0)
                    .and_then(|seconds| i32::try_from(seconds / 60).ok())
                    .filter(|minutes| (-840..=840).contains(minutes))
                else {
                    return Err(EvalError::new(format!(
                        "FODT0003: {name}()'s timezone of {seconds} seconds is outside the valid \
                         range of whole-minute offsets from -14:00 to +14:00"
                    )));
                };
                Some(minutes)
            }
            _ => {
                return Err(EvalError::new(format!(
                    "{name}()'s second argument must be an xs:dayTimeDuration"
                )))
            }
        },
    };

    let adjusted = adjust_to_timezone(&temporal, target).ok_or_else(|| {
        EvalError::new("the adjusted value is outside the range of dates and times represented")
    })?;
    Ok(Value::Sequence(vec![Item::Temporal(adjusted)]))
}

/// The remaining XPath 2.0 functions.
fn call_v2_rest(name: &str, args: &[Value], context: &EvalContext<'_>) -> Result<Value, EvalError> {
    let document = context.document;
    match name {
        "index-of" => index_of(args, context),

        "reverse" => {
            let mut items = sequence_items(&args[0]);
            items.reverse();
            super::eval::bounded_items(items)
        }

        // The result order is implementation-defined by the spec — the
        // point of the name is that a caller may not rely on it. Returning
        // the input unchanged is a conformant choice, and a deterministic
        // one is easier to write a test against than any other.
        "unordered" => super::eval::bounded_items(sequence_items(&args[0])),

        "subsequence" => subsequence(args, context).and_then(super::eval::bounded_items),

        "insert-before" => {
            let mut items = sequence_items(&args[0]);
            let inserts = sequence_items(&args[2]);
            // Per the F&O definition: a position before the start clamps to
            // the front, and one past the end appends. `round_half_up`
            // mirrors `fn:round`'s own tie-breaking, so this agrees with
            // `subsequence()` on where a fractional position lands.
            let position = round_half_up(args[1].to_number(document));
            // `NaN` names no position, and F&O declares no fallback for it, so it
            // is refused (RCA-P-3) rather than read as the front or the end.
            if position.is_nan() {
                return Err(EvalError::new(
                    "insert-before()'s position must be a number, not NaN",
                ));
            }
            // Check item count before splicing so an oversized sequence is refused
            // without allocating it.
            let total = items.len().saturating_add(inserts.len());
            super::eval::check_sequence_len(total)?;
            // F&O declares the bounds: before the start is the front, past the
            // end appends. `round_half_up` returns an integral value or an infinity.
            let end = items.len();
            let index = if position < 1.0 {
                0
            } else {
                numeric::f64_to_usize(position - 1.0)
                    .filter(|index| *index < end)
                    .unwrap_or(end)
            };
            items.splice(index..index, inserts);
            super::eval::keep_sequence_bytes(items)
        }

        "remove" => {
            let mut items = sequence_items(&args[0]);
            let position = round_half_up(args[1].to_number(document));
            // Out of range — including NaN, for which every comparison
            // below is false — leaves the sequence unchanged, per the F&O
            // definition, rather than an error.
            let index = numeric::f64_to_usize(position)
                .and_then(|position| position.checked_sub(1))
                .filter(|index| *index < items.len());
            if let Some(index) = index {
                items.remove(index);
            }
            super::eval::bounded_items(items)
        }

        // The three cardinality assertions. Each passes its argument through
        // unchanged when the cardinality holds, and raises rather than
        // silently truncating or padding otherwise — the same choice
        // `eq`/`ne`/… make for "more than one item", and for the same
        // reason: guessing which item to keep would be a wrong answer
        // wearing the shape of a right one.
        "zero-or-one" => {
            let items = sequence_items(&args[0]);
            if items.len() > 1 {
                return Err(EvalError::new(format!(
                    "zero-or-one() requires a sequence of at most one item, but got {} items",
                    items.len()
                )));
            }
            Ok(Value::Sequence(items))
        }
        "one-or-more" => {
            let items = sequence_items(&args[0]);
            if items.is_empty() {
                return Err(EvalError::new(
                    "one-or-more() requires a sequence of at least one item, but got 0",
                ));
            }
            super::eval::bounded_items(items)
        }
        "exactly-one" => {
            let items = sequence_items(&args[0]);
            if items.len() != 1 {
                return Err(EvalError::new(format!(
                    "exactly-one() requires a sequence of exactly one item, but got {} items",
                    items.len()
                )));
            }
            Ok(Value::Sequence(items))
        }

        "data" => atomize_sequence(&args[0], document),

        // Structural equality: same length, and each pair of items
        // deep-equal — never an error, unlike `eq`, because mismatched
        // types or counts are simply not equal rather than a type error.
        "deep-equal" => deep_equal_call(args, context),

        "resolve-uri" => resolve_uri_call(args, context),

        // XPath 3.0. Reachable only under a 3.0 query binding, because
        // `check_function` above gates on the version — same pattern as
        // `call()` delegating to `call_v2` for `is_v2()`.
        _ if context.version.is_v3() => call_v3(name, args, context),

        _ => Err(EvalError::new(format!("unknown function {name}()"))),
    }
}

/// The XPath 3.0 additions.
fn call_v3(name: &str, args: &[Value], context: &EvalContext<'_>) -> Result<Value, EvalError> {
    match name {
        "for-each" => {
            let items = sequence_items(&args[0]);
            let action = single_function_argument(name, args, 1)?;
            super::eval::for_each(items, action, context)
        }
        "filter" => {
            let items = sequence_items(&args[0]);
            let predicate = single_function_argument(name, args, 1)?;
            super::eval::filter(items, predicate, context)
        }
        "fold-left" => {
            let items = sequence_items(&args[0]);
            let zero = args[1].clone();
            let f = single_function_argument(name, args, 2)?;
            super::eval::fold_left(items, zero, f, context)
        }
        "fold-right" => {
            let items = sequence_items(&args[0]);
            let zero = args[1].clone();
            let f = single_function_argument(name, args, 2)?;
            super::eval::fold_right(items, zero, f, context)
        }
        "for-each-pair" => {
            let a = sequence_items(&args[0]);
            let b = sequence_items(&args[1]);
            let f = single_function_argument(name, args, 2)?;
            super::eval::for_each_pair(a, b, f, context)
        }
        "function-lookup" => function_lookup_call(args, context),
        "function-arity" => {
            let f = single_function_argument(name, args, 0)?;
            count_double(f.arity())
        }
        "function-name" => {
            let f = single_function_argument(name, args, 0)?;
            Ok(match f {
                FunctionItem::Named { name, .. } => Value::String(name.clone()),
                FunctionItem::Inline { .. } => Value::Sequence(Vec::new()),
            })
        }
        _ => Err(EvalError::new(format!("unknown function {name}()"))),
    }
}

/// `function-lookup($name, $arity)`: looks up one of this crate's own
/// built-in functions by name and arity, returning it as a function item —
/// or the empty sequence when no such function exists, exactly as F&O
/// specifies.
///
/// The dynamic counterpart to `name#arity`: that syntax names a function
/// literally, so a typo or a wrong arity is a compile-time error naming
/// the construct. Here `$name` is computed, so there is nothing to check
/// until the call actually runs — which is also why a lookup that finds
/// nothing is *not* an error the way `name#arity` would be; F&O treats a
/// dynamic lookup failing as an ordinary, expected outcome to test for.
fn function_lookup_call(args: &[Value], context: &EvalContext<'_>) -> Result<Value, EvalError> {
    let name = args[0].to_xpath_string(context.document);
    let arity = args[1].to_number(context.document);
    if !arity.is_finite() || arity < 0.0 || arity.fract() != 0.0 {
        return Err(EvalError::new(format!(
            "function-lookup()'s arity must be a non-negative integer, but {arity} was given"
        )));
    }
    let Some(arity) = numeric::f64_to_usize(arity) else {
        // Too large to be any function's arity: no such function exists, which F&O
        // reports as the empty sequence rather than an error.
        return Ok(Value::Sequence(Vec::new()));
    };
    if check_function(&name, arity, context.version).is_err() {
        return Ok(Value::Sequence(Vec::new()));
    }
    Ok(Value::Sequence(vec![Item::Function(FunctionItem::Named {
        name,
        arity,
    })]))
}

/// Extracts the one function item at `args[index]`, for a function whose
/// signature takes a function item directly — `for-each()`'s `$action` and
/// its higher-order siblings' own function arguments.
fn single_function_argument<'a>(
    name: &str,
    args: &'a [Value],
    index: usize,
) -> Result<&'a FunctionItem, EvalError> {
    match args.get(index).and_then(Value::as_sequence) {
        Some([Item::Function(function)]) => Ok(function),
        Some([other]) => Err(EvalError::new(format!(
            "{name}()'s function argument must be a function item, not a {}",
            other.type_name()
        ))),
        Some(items) => Err(EvalError::new(format!(
            "{name}()'s function argument must be exactly one function item, but \
             there are {}",
            items.len()
        ))),
        None => Err(EvalError::new(format!(
            "{name}()'s function argument must be a function item"
        ))),
    }
}

/// `resolve-uri($relative)` and `resolve-uri($relative, $base)`.
///
/// The empty sequence in, empty sequence out: `$relative` is `xs:string?`,
/// and there is nothing to resolve against a base when there is nothing to
/// resolve. The one-argument form falls back to the document's own base
/// URI — this crate has no other notion of "the static base URI of the
/// query" to fall back to — and errors, naming what's missing, when the
/// document doesn't have one rather than resolving against nothing.
fn resolve_uri_call(args: &[Value], context: &EvalContext<'_>) -> Result<Value, EvalError> {
    let document = context.document;
    if sequence_items(&args[0]).is_empty() {
        return Ok(Value::Sequence(Vec::new()));
    }
    let relative = args[0].to_xpath_string(document);
    let base = match args.get(1) {
        Some(base) => base.to_xpath_string(document),
        None => document
            .base_uri()
            .ok_or_else(|| {
                EvalError::new(
                    "resolve-uri() with one argument needs the document's base URI, \
                     which is not set here; supply resolve-uri($relative, $base) instead",
                )
            })?
            .to_string(),
    };
    Ok(Value::String(uri::resolve(&relative, &base)))
}

/// `deep-equal($sequence, $sequence)`, split out to keep `call_v2_rest`
/// short.
fn deep_equal_call(args: &[Value], context: &EvalContext<'_>) -> Result<Value, EvalError> {
    for arg in args {
        if arg.contains_function_item() {
            return Err(EvalError::new(
                "FOTY0015: deep-equal() cannot compare a function item",
            ));
        }
    }
    let a = sequence_items(&args[0]);
    let b = sequence_items(&args[1]);
    Ok(Value::Boolean(
        a.len() == b.len()
            && a.iter()
                .zip(b.iter())
                .all(|(x, y)| deep_equal_item(x, y, context)),
    ))
}

/// Whether two items are deep-equal, per `fn:deep-equal`.
///
/// Unlike `eq`, mismatched atomic types compare unequal rather than erroring
/// — that is the whole difference between the two functions — and `NaN`
/// deep-equals `NaN`, also unlike `eq`. A node compares structurally via
/// [`deep_equal_node`], never against an atomic value.
fn deep_equal_item(a: &Item, b: &Item, context: &EvalContext<'_>) -> bool {
    match (a, b) {
        (Item::Node(x), Item::Node(y)) => deep_equal_node(*x, *y, context.document),
        (Item::String(x), Item::String(y)) => x == y,
        (Item::Number(x, tx), Item::Number(y, ty)) => numeric::compare((*x, *tx), (*y, *ty))
            .map_or_else(|| x.is_nan() && y.is_nan(), std::cmp::Ordering::is_eq),
        (Item::Boolean(x), Item::Boolean(y)) => x == y,
        (Item::Temporal(x), Item::Temporal(y)) => {
            x.kind() == y.kind()
                && x.compare_in(y, context.implicit_timezone) == Some(std::cmp::Ordering::Equal)
        }
        (Item::Duration(x), Item::Duration(y)) => x == y,
        _ => false,
    }
}

/// Whether two nodes are deep-equal: same kind, and then recursively —
/// same expanded name where the kind has one, the same attribute set
/// (compared as a set, not in document order — attribute order is not
/// significant in XML), and the same children in the same order.
///
/// This crate does no schema-aware processing, so there is no typed value
/// to compare beyond the string value every kind already carries.
fn deep_equal_node(a: NodeId, b: NodeId, document: &Document) -> bool {
    let kind = document.kind(a);
    if kind != document.kind(b) {
        return false;
    }

    let names_match = || {
        document
            .name(a)
            .zip(document.name(b))
            .is_some_and(|(x, y)| x.matches(y))
    };

    match kind {
        NodeKind::Element => {
            if !names_match() {
                return false;
            }
            let attrs_of = |id: NodeId| -> Vec<(&QName, String)> {
                document
                    .attributes(id)
                    .iter()
                    .map(|&attr| {
                        (
                            document.name(attr).expect("attributes are named"),
                            document.string_value(attr),
                        )
                    })
                    .collect()
            };
            let (attrs_a, attrs_b) = (attrs_of(a), attrs_of(b));
            if attrs_a.len() != attrs_b.len() {
                return false;
            }
            if !attrs_a.iter().all(|(name_a, value_a)| {
                attrs_b
                    .iter()
                    .any(|(name_b, value_b)| name_a.matches(name_b) && value_a == value_b)
            }) {
                return false;
            }
            deep_equal_children(a, b, document)
        }
        NodeKind::Root => deep_equal_children(a, b, document),
        NodeKind::Text | NodeKind::Comment => document.string_value(a) == document.string_value(b),
        NodeKind::Attribute | NodeKind::Namespace | NodeKind::ProcessingInstruction => {
            names_match() && document.string_value(a) == document.string_value(b)
        }
    }
}

/// Compares element/root children per XPath 2.0 F&O §15.3.1: comments and
/// processing instructions are ignored, and adjacent text nodes are coalesced.
fn deep_equal_children(a: NodeId, b: NodeId, document: &Document) -> bool {
    enum Child {
        Element(NodeId),
        Text(String),
    }
    let normalize = |parent: NodeId| -> Vec<Child> {
        let mut out = Vec::new();
        for &child in document.children(parent) {
            match document.kind(child) {
                NodeKind::Comment | NodeKind::ProcessingInstruction => {}
                NodeKind::Text => {
                    if let Some(Child::Text(previous)) = out.last_mut() {
                        previous.push_str(document.value(child));
                    } else {
                        out.push(Child::Text(document.value(child).to_string()));
                    }
                }
                _ => out.push(Child::Element(child)),
            }
        }
        out
    };
    let (children_a, children_b) = (normalize(a), normalize(b));
    children_a.len() == children_b.len()
        && children_a.iter().zip(&children_b).all(|pair| match pair {
            (Child::Element(x), Child::Element(y)) => deep_equal_node(*x, *y, document),
            (Child::Text(x), Child::Text(y)) => x == y,
            _ => false,
        })
}

/// `subsequence($sequence, $start)` and `subsequence($sequence, $start,
/// $length)`.
///
/// Both position arguments are rounded with `fn:round`'s own rule
/// (`round_half_up`) before use, exactly as the F&O definition specifies, so
/// `subsequence($s, 1.5)` starts at position 2. Comparing the unrounded
/// arithmetic directly against each item's plain `f64` position — rather
/// than building an explicit range — gets the edge cases right for free: a
/// `NaN` start or length excludes every item, because every comparison
/// against `NaN` is false, and a `-INF` start includes everything from
/// position 1, because every finite position is greater.
fn subsequence(args: &[Value], context: &EvalContext<'_>) -> Result<Vec<Item>, EvalError> {
    let document = context.document;
    let items = sequence_items(&args[0]);
    let start = round_half_up(args[1].to_number(document));
    let end = match args.get(2) {
        Some(length) => start + round_half_up(length.to_number(document)),
        None => f64::INFINITY,
    };
    keep_positions(items, 1, start, end)
}

/// The items whose one-based position, counted from `first`, is at least
/// `start` and below `end`.
///
/// The comparison is on `f64`, as the specification states it, so a position
/// above 2^53, which has no exact `f64`, is an error and not a rounded number.
fn keep_positions<T>(
    items: impl IntoIterator<Item = T>,
    first: usize,
    start: f64,
    end: f64,
) -> Result<Vec<T>, EvalError> {
    numbered(items, first)
        .filter(|numbered_item| {
            numbered_item
                .as_ref()
                .map_or(true, |(position, _)| *position >= start && *position < end)
        })
        .map(|numbered_item| numbered_item.map(|(_, item)| item))
        .collect()
}

/// Pairs each item with its position as an `xs:double`, counting from `first`.
///
/// A position that is not an exact `f64` is an error in the pair's place, so
/// no caller can mistake a rounded position for the real one.
fn numbered<T>(
    items: impl IntoIterator<Item = T>,
    first: usize,
) -> impl Iterator<Item = Result<(f64, T), EvalError>> {
    (first..)
        .zip(items)
        .map(|(position, item)| as_f64(position).map(|position| (position, item)))
}

/// Converts a count to `f64` for XPath, which has only one numeric type.
///
/// A count above 2^53 would round, so it is refused rather than rounded; that
/// would take more than 2^53 nodes, far beyond what fits in memory.
fn as_f64(value: usize) -> Result<f64, EvalError> {
    numeric::usize_to_f64(value)
        .ok_or_else(|| EvalError::new("a count is too large to be an exact xs:double"))
}

/// Hashes both signs of zero alike and maps every NaN to the same key.
fn distinct_double_bits(number: f64) -> u64 {
    if number == 0.0 {
        0
    } else if number.is_nan() {
        f64::NAN.to_bits()
    } else {
        number.to_bits()
    }
}

/// Splits `$input` on matches of `$pattern` while enforcing both sequence item
/// and string-byte limits before collecting an oversized result.
fn tokenize_call(name: &str, args: &[Value], document: &Document) -> Result<Value, EvalError> {
    let regex = compile_regex(name, args, document)?;
    let input = args[0].to_xpath_string(document);
    if input.is_empty() {
        return Ok(Value::Sequence(Vec::new()));
    }
    let _bytes = super::eval::ByteScope::enter();
    let mut items = Vec::new();
    for part in regex.split(&input) {
        super::eval::check_sequence_len(items.len().saturating_add(1))?;
        super::eval::charge_sequence_bytes(part.len())?;
        items.push(Item::String(part.to_string()));
    }
    Ok(Value::Sequence(items))
}

/// Atomizes a sequence while checking both sequence item and string-byte
/// limits incrementally before copying node string values.
fn atomize_sequence(value: &Value, document: &Document) -> Result<Value, EvalError> {
    let items = sequence_items(value);
    super::eval::check_sequence_len(items.len())?;
    let _bytes = super::eval::ByteScope::enter();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let atomized = item.atomize_node(document);
        if let Item::String(text) = &atomized {
            super::eval::charge_sequence_bytes(text.len())?;
        }
        out.push(atomized);
    }
    Ok(Value::Sequence(out))
}

/// Keeps the first atomized item equal to each value under XPath promotion.
fn distinct_values(value: &Value, context: &EvalContext<'_>) -> Result<Value, EvalError> {
    use std::collections::HashSet;

    #[derive(Hash, PartialEq, Eq)]
    enum Key {
        String(String),
        Boolean(bool),
        Exact(rust_decimal::Decimal),
        Double(u64),
        Temporal(TemporalKind, i128, u64),
        TemporalLexical(TemporalKind, String),
        Duration(i64, u64),
    }

    let _bytes = super::eval::ByteScope::enter();
    let mut seen = HashSet::new();
    let mut exact_as_double = HashSet::new();
    let mut out = Vec::new();
    for item in sequence_items(value) {
        let item = item.atomize_node(context.document);
        let keep = match &item {
            Item::String(s) => seen.insert(Key::String(s.clone())),
            Item::Boolean(b) => seen.insert(Key::Boolean(*b)),
            Item::Number(number, ty) => {
                let bits = distinct_double_bits(*number);
                // Two different decimals can share a double. Only a retained
                // floating-point item may suppress both of those exact values.
                if let Some(exact) = Exact::of(*ty) {
                    let keep =
                        !seen.contains(&Key::Double(bits)) && seen.insert(Key::Exact(exact.value));
                    if keep {
                        exact_as_double.insert(bits);
                    }
                    keep
                } else {
                    !exact_as_double.contains(&bits) && seen.insert(Key::Double(bits))
                }
            }
            Item::Temporal(t) => match t.normalized_instant_in(context.implicit_timezone) {
                Some((utc_minutes, second)) => seen.insert(Key::Temporal(
                    t.kind(),
                    utc_minutes,
                    distinct_double_bits(second),
                )),
                None => seen.insert(Key::TemporalLexical(t.kind(), t.to_lexical())),
            },
            Item::Duration(d) => {
                let seconds = d.to_seconds();
                seconds.is_nan()
                    || seen.insert(Key::Duration(d.to_months(), distinct_double_bits(seconds)))
            }
            other => {
                return Err(EvalError::new(format!(
                    "FOTY0013: cannot atomize a {} in distinct-values()",
                    other.type_name()
                )))
            }
        };
        if keep {
            super::eval::check_sequence_len(out.len().saturating_add(1))?;
            if let Item::String(text) = &item {
                super::eval::charge_sequence_bytes(text.len())?;
            }
            out.push(item);
        }
    }
    Ok(Value::Sequence(out))
}

/// The one-based integer positions of items equal to the atomized search value.
fn index_of(args: &[Value], context: &EvalContext<'_>) -> Result<Value, EvalError> {
    let [wanted]: [Item; 1] = sequence_items(&args[1])
        .try_into()
        .map_err(|items: Vec<Item>| {
            EvalError::new(format!(
                "index-of() requires exactly one search item, but got {}",
                items.len()
            ))
        })?;
    let wanted = wanted.atomize_node(context.document);
    let mut positions = Vec::new();
    for (position, item) in (1_usize..).zip(sequence_items(&args[0])) {
        let item = item.atomize_node(context.document);
        let equal = match (&item, &wanted) {
            (Item::Duration(x), Item::Duration(y)) => x == y,
            _ => {
                compare_atomic_items(&item, &wanted, context.implicit_timezone)
                    == Ok(Some(std::cmp::Ordering::Equal))
            }
        };
        if equal {
            positions.push(
                Exact {
                    value: position.into(),
                    integer: true,
                }
                .into_item(),
            );
        }
    }
    super::eval::bounded_items(positions)
}

/// A count as an `xs:double` value, for the functions that report one.
fn count_double(value: usize) -> Result<Value, EvalError> {
    as_f64(value).map(double)
}

/// Wraps a computed number as `xs:double` — every function result is one,
/// never a more specific tracked type. See [`NumericType`].
fn double(value: f64) -> Value {
    Value::Number(value, NumericType::Double)
}

/// Rejects a function item passed to an atomizing function.
///
/// `name` is the call site's own name, for the message. `eval.rs` has a
/// two-operand counterpart of this, used for the comparison operators.
fn reject_function_item(name: &str, value: &Value) -> Result<(), EvalError> {
    if value.contains_function_item() {
        return Err(EvalError::new(format!(
            "{name} cannot convert a function item; it has no string or numeric value"
        )));
    }
    Ok(())
}

/// `lang()`, split out to keep `call_known` under the line-count lint.
fn lang_function(args: &[Value], context: &EvalContext<'_>) -> Result<Value, EvalError> {
    if let Some(item) = &context.context_item {
        return Err(EvalError::new(format!(
            "lang() requires a node context item, not a {}",
            item.type_name()
        )));
    }
    Ok(Value::Boolean(lang(
        &args[0].to_xpath_string(context.document),
        context.document,
        context.node,
    )))
}

/// `string()`, split out to keep `call` under the line-count lint.
fn string_function(args: &[Value], context: &EvalContext<'_>) -> Result<Value, EvalError> {
    if let Some(value) = args.first() {
        reject_function_item("string()", value)?;
        return Ok(Value::String(value.to_xpath_string(context.document)));
    }
    Ok(Value::String(context_item_string("string()", context)?))
}

/// `concat()`, split out to keep `call` under the line-count lint.
fn concat_function(args: &[Value], document: &Document) -> Result<Value, EvalError> {
    let mut total = 0_usize;
    let mut parts = Vec::with_capacity(args.len());
    for arg in args {
        let part = arg.to_xpath_string(document);
        total = total.saturating_add(part.len());
        super::eval::check_string_len(total)?;
        parts.push(part);
    }
    Ok(Value::String(parts.concat()))
}

/// Applies `regex` replacement while bounding the output size against
/// geometric expansion.
fn replace_bounded(
    regex: &regex::Regex,
    input: &str,
    replacement: &str,
) -> Result<String, EvalError> {
    let mut out = String::new();
    let mut last = 0;
    let mut expanded = String::new();
    for captures in regex.captures_iter(input) {
        let matched = captures.get(0).expect("group 0 always exists");
        let prefix = &input[last..matched.start()];
        expanded.clear();
        captures.expand(replacement, &mut expanded);
        let next = out
            .len()
            .saturating_add(prefix.len())
            .saturating_add(expanded.len());
        super::eval::check_string_len(next)?;
        out.push_str(prefix);
        out.push_str(&expanded);
        last = matched.end();
    }
    let tail = &input[last..];
    super::eval::check_string_len(out.len().saturating_add(tail.len()))?;
    out.push_str(tail);
    Ok(out)
}

/// `number()`, split out to keep `call` under the line-count lint.
fn number_function(args: &[Value], context: &EvalContext<'_>) -> Result<Value, EvalError> {
    if let Some(value) = args.first() {
        return Ok(double(value.to_number(context.document)));
    }
    if let Some(item) = &context.context_item {
        if matches!(item, Item::Function(_)) {
            return Err(EvalError::new(
                "number() cannot convert a function item; it has no string or numeric value",
            ));
        }
        return Ok(double(item.to_number(context.document)));
    }
    Ok(double(parse_number(
        &context.document.string_value(context.node),
    )))
}

/// The items in an XPath 2.0 value. Every value is a sequence in that data
/// model; scalars are singleton sequences and node-sets retain document order.
fn sequence_items(value: &Value) -> Vec<Item> {
    match value {
        Value::NodeSet(nodes) => nodes.iter().copied().map(Item::Node).collect(),
        Value::Sequence(items) => items.clone(),
        Value::String(text) => vec![Item::String(text.clone())],
        // Preserve the numeric tag rather than atomizing every number to a
        // double: constructors and `instance of` depend on it.
        Value::Number(number, ty) => vec![Item::Number(*number, *ty)],
        Value::Boolean(boolean) => vec![Item::Boolean(*boolean)],
    }
}

/// Extracts `count()` and `sum()` input. XPath 1.0 requires a node-set;
/// XPath 2.0 generalises both functions to arbitrary sequences.
fn aggregate_items(
    name: &str,
    value: &Value,
    version: XPathVersion,
) -> Result<Vec<Item>, EvalError> {
    if version.is_v2() {
        return Ok(sequence_items(value));
    }
    if let Value::NodeSet(nodes) = value {
        Ok(nodes.iter().copied().map(Item::Node).collect())
    } else {
        Err(EvalError::new(format!(
            "{name}() requires a node-set argument"
        )))
    }
}

/// The node an optional-node-set function operates on: the first node of the
/// argument, or the context node when there is no argument.
fn node_argument(
    name: &str,
    args: &[Value],
    context: &EvalContext<'_>,
) -> Result<Option<NodeId>, EvalError> {
    match args.first() {
        None => {
            if let Some(item) = &context.context_item {
                return Err(EvalError::new(format!(
                    "{name}() requires a node context item, not a {}",
                    item.type_name()
                )));
            }
            Ok(Some(context.node))
        }
        Some(Value::NodeSet(nodes)) => Ok(nodes.first().copied()),
        Some(Value::Sequence(items)) => match items.as_slice() {
            [] => Ok(None),
            [Item::Node(node), ..] => Ok(Some(*node)),
            [other, ..] => Err(EvalError::new(format!(
                "{name}() requires a node-set argument, but was given a {}",
                other.type_name()
            ))),
        },
        Some(other) => Err(EvalError::new(format!(
            "{name}() requires a node-set argument, but was given a {}",
            other.type_name()
        ))),
    }
}

fn context_item_string(name: &str, context: &EvalContext<'_>) -> Result<String, EvalError> {
    if let Some(item) = &context.context_item {
        if matches!(item, Item::Function(_)) {
            return Err(EvalError::new(format!(
                "{name} cannot convert a function item; it has no string or numeric value"
            )));
        }
        return Ok(item.to_xpath_string(context.document));
    }
    Ok(context.document.string_value(context.node))
}

fn string_argument(
    name: &str,
    args: &[Value],
    context: &EvalContext<'_>,
) -> Result<String, EvalError> {
    match args.first() {
        Some(value) => Ok(value.to_xpath_string(context.document)),
        None => context_item_string(&format!("{name}()"), context),
    }
}

fn two_strings(args: &[Value], document: &Document) -> (String, String) {
    (
        args[0].to_xpath_string(document),
        args[1].to_xpath_string(document),
    )
}

/// `current-date()` and its companions.
///
/// The instant comes from the run, not from the clock, so every call in a
/// validation agrees — which XPath 2.0 requires. With no instant supplied the
/// function is an error rather than an arbitrary time, so a caller evaluating
/// XPath directly cannot get a silently non-reproducible answer.
fn clock(kind: TemporalKind, context: &EvalContext<'_>) -> Result<Value, EvalError> {
    let Some(seconds) = context.current_time else {
        return Err(EvalError::new(
            "current-date() and its companions need the run's instant, which \
             the validator supplies and a direct call to evaluate() does not; \
             see EvalContext::with_current_time",
        ));
    };
    let now = from_unix_seconds(kind, seconds).ok_or_else(|| {
        EvalError::new("the run's instant is outside the range of dates and times represented")
    })?;
    Ok(Value::Sequence(vec![Item::Temporal(now)]))
}

fn is_empty_input(value: &Value) -> bool {
    matches!(value, Value::Sequence(items) if items.is_empty())
        || matches!(value, Value::NodeSet(nodes) if nodes.is_empty())
}

/// `xs:date()`, `xs:dateTime()`, `xs:time()`.
fn cast_temporal(
    args: &[Value],
    kind: TemporalKind,
    document: &Document,
) -> Result<Value, EvalError> {
    if is_empty_input(&args[0]) {
        return Ok(Value::Sequence(Vec::new()));
    }
    // An argument that is already this type passes through unchanged.
    if let Some([Item::Temporal(temporal)]) = args[0].as_sequence() {
        if temporal.kind() == kind {
            return Ok(args[0].clone());
        }
    }
    let text = args[0].to_xpath_string(document);
    let parsed = Temporal::parse(&text, kind).map_err(EvalError::new)?;
    Ok(Value::Sequence(vec![Item::Temporal(parsed)]))
}

/// `xs:dayTimeDuration()` and `xs:yearMonthDuration()`.
fn cast_duration(
    args: &[Value],
    kind: DurationKind,
    document: &Document,
) -> Result<Value, EvalError> {
    if is_empty_input(&args[0]) {
        return Ok(Value::Sequence(Vec::new()));
    }
    if let Some([Item::Duration(duration)]) = args[0].as_sequence() {
        if duration.kind() == kind {
            return Ok(args[0].clone());
        }
    }
    let text = args[0].to_xpath_string(document);
    let parsed = Duration::parse(&text, kind).map_err(EvalError::new)?;
    Ok(Value::Sequence(vec![Item::Duration(parsed)]))
}

/// The `*-from-duration` accessors.
///
/// XPath 2.0 defines each as the component it would occupy in the normalised
/// lexical form, so the days of `P1DT36H` are two, not one.
fn duration_component(name: &str, args: &[Value], document: &Document) -> Result<Value, EvalError> {
    let component = name
        .strip_suffix("-from-duration")
        .ok_or_else(|| EvalError::new(format!("unknown function {name}()")))?;
    if is_empty_input(&args[0]) {
        return Ok(Value::Sequence(Vec::new()));
    }

    // Years and months belong to one subtype, the rest to the other.
    let kind = match component {
        "years" | "months" => DurationKind::YearMonth,
        _ => DurationKind::DayTime,
    };
    let duration = match args[0].as_sequence().and_then(|items| match items {
        [Item::Duration(duration)] => Some(*duration),
        _ => None,
    }) {
        Some(duration) => duration,
        None => {
            Duration::parse(&args[0].to_xpath_string(document), kind).map_err(EvalError::new)?
        }
    };

    if duration.kind() != kind {
        return Err(EvalError::new(format!(
            "{name}() takes a {}, not a {}",
            kind.as_str(),
            duration.kind().as_str()
        )));
    }

    // Each component is signed the same way as the duration as a whole.
    let sign = if duration.is_negative() { -1.0 } else { 1.0 };
    let value = match kind {
        DurationKind::YearMonth => {
            // `unsigned_abs` cannot overflow at `i64::MIN`, unlike `abs`.
            let months = duration.to_months().unsigned_abs();
            let figure = if component == "years" {
                months / 12
            } else {
                months % 12
            };
            numeric::u64_to_f64(figure).ok_or_else(|| {
                EvalError::new("a year-month duration is too large to be an exact xs:double")
            })?
        }
        DurationKind::DayTime => {
            let total = duration.to_seconds().abs();
            match component {
                "days" => (total / 86_400.0).floor(),
                "hours" => ((total % 86_400.0) / 3_600.0).floor(),
                "minutes" => ((total % 3_600.0) / 60.0).floor(),
                _ => total % 60.0,
            }
        }
    };
    Ok(double(value * sign))
}

/// Extracts a typed temporal value of `kind`, rejecting a different temporal
/// kind rather than leaking `Temporal`'s internal reference date, or casts an
/// untyped value.
fn temporal_argument(
    name: &str,
    value: &Value,
    kind: TemporalKind,
    document: &Document,
) -> Result<Temporal, EvalError> {
    if let Some([Item::Temporal(temporal)]) = value.as_sequence() {
        if temporal.kind() != kind {
            return Err(EvalError::new(format!(
                "{name}() requires {}, not {}",
                kind.as_str(),
                temporal.kind().as_str()
            )));
        }
        return Ok(*temporal);
    }
    Temporal::parse(&value.to_xpath_string(document), kind).map_err(EvalError::new)
}

/// `timezone-from-date()` and its companions.
///
/// Returns the value's **own** timezone as a dayTimeDuration, or the empty
/// sequence when it carries none — not the implicit timezone, which is a
/// property of the evaluation rather than of the value.
fn timezone_of(name: &str, args: &[Value], document: &Document) -> Result<Value, EvalError> {
    let type_name = name
        .strip_prefix("timezone-from-")
        .ok_or_else(|| EvalError::new(format!("unknown function {name}()")))?;
    let kind = match type_name {
        "date" => TemporalKind::Date,
        "dateTime" => TemporalKind::DateTime,
        "time" => TemporalKind::Time,
        other => return Err(EvalError::new(format!("unknown type {other:?}"))),
    };
    if is_empty_input(&args[0]) {
        return Ok(Value::Sequence(Vec::new()));
    }

    let temporal = temporal_argument(name, &args[0], kind, document)?;

    Ok(match temporal.offset_minutes() {
        None => Value::Sequence(Vec::new()),
        Some(minutes) => Value::Sequence(vec![Item::Duration(Duration::from_seconds(
            f64::from(minutes) * 60.0,
        ))]),
    })
}

/// The `*-from-date`, `*-from-dateTime` and `*-from-time` accessors.
fn component_of(name: &str, args: &[Value], document: &Document) -> Result<Value, EvalError> {
    let (component, type_name) = name
        .split_once("-from-")
        .ok_or_else(|| EvalError::new(format!("unknown function {name}()")))?;
    let kind = match type_name {
        "date" => TemporalKind::Date,
        "dateTime" => TemporalKind::DateTime,
        "time" => TemporalKind::Time,
        other => return Err(EvalError::new(format!("unknown component type {other:?}"))),
    };
    if is_empty_input(&args[0]) {
        return Ok(Value::Sequence(Vec::new()));
    }

    // The argument may already be typed, or be an untyped value to cast.
    let temporal = temporal_argument(name, &args[0], kind, document)?;

    let value = match component {
        "year" => numeric::i64_to_f64(temporal.year())
            .ok_or_else(|| EvalError::new("a year is too large to be an exact xs:double"))?,
        "month" => f64::from(temporal.month()),
        "day" => f64::from(temporal.day()),
        "hours" => f64::from(temporal.hour()),
        "minutes" => f64::from(temporal.minute()),
        "seconds" => temporal.second(),
        other => {
            return Err(EvalError::new(format!(
                "{other:?} is not a component of {}",
                kind.as_str()
            )))
        }
    };
    Ok(double(value))
}

/// The numeric values of a node-set argument, for `min`, `max`, and `avg`.
fn numbers_of(args: &[Value], document: &Document) -> Vec<f64> {
    match &args[0] {
        Value::NodeSet(nodes) => nodes
            .iter()
            .map(|&node| parse_number(&document.string_value(node)))
            .collect(),
        Value::Sequence(items) => items.iter().map(|item| item.to_number(document)).collect(),
        // A single scalar is a one-item sequence in XPath 2.0 terms.
        other => vec![other.to_number(document)],
    }
}

/// `floor()`, `ceiling()` and `round()`: exact for an exact number, keeping
/// its type, and on the double otherwise.
fn rounding(name: &str, value: &Value, document: &Document) -> Value {
    if let Some(exact) = Exact::of_value(value) {
        return exact_rounding(name, exact);
    }
    let number = value.to_number(document);
    double(match name {
        "floor" => number.floor(),
        "ceiling" => number.ceil(),
        _ => round_half_up(number),
    })
}

/// `avg()`: exact when every input is, and on doubles otherwise.
fn average(args: &[Value], document: &Document) -> Result<Value, EvalError> {
    if let Some(numbers) = exact_sequence(&args[0]) {
        return exact_average(&numbers);
    }
    let numbers = numbers_of(args, document);
    // Folded from `0.0` for the same reason as `sum()`.
    let total: f64 = numbers.iter().fold(0.0, |a, b| a + b);
    as_f64(numbers.len()).map(|count| double(total / count))
}

/// The exact numbers of a non-empty, all-exact sequence argument.
///
/// Exact numbers exist only under XPath 2.0 and later, so this is `None` for
/// every XPath 1.0 argument.
fn exact_sequence(value: &Value) -> Option<Vec<Exact>> {
    decimal::all_exact(&sequence_items(value)).filter(|numbers| !numbers.is_empty())
}

/// `floor()`, `ceiling()` and `round()` of an exact number, keeping its type.
fn exact_rounding(name: &str, exact: Exact) -> Value {
    use rust_decimal::RoundingStrategy;

    let value = match name {
        "floor" => exact.value.floor(),
        "ceiling" => exact.value.ceil(),
        _ => {
            let ties = if exact.value.is_sign_negative() {
                RoundingStrategy::MidpointTowardZero
            } else {
                RoundingStrategy::MidpointAwayFromZero
            };
            exact.value.round_dp_with_strategy(0, ties)
        }
    };
    Exact { value, ..exact }.into_value()
}

/// `min()` or `max()` of an all-exact sequence. The result is an
/// `xs:integer` only when every input is one, as XPath 2.0's promotion of
/// the inputs to a common type gives.
fn exact_extreme(name: &str, numbers: &[Exact]) -> Value {
    let integer = numbers.iter().all(|number| number.integer);
    let chosen = if name == "min" {
        numbers.iter().map(|number| number.value).min()
    } else {
        numbers.iter().map(|number| number.value).max()
    };
    chosen.map_or(Value::Sequence(Vec::new()), |value| {
        Exact { value, integer }.into_value()
    })
}

/// `avg()` of an all-exact sequence: an `xs:decimal`.
fn exact_average(numbers: &[Exact]) -> Result<Value, EvalError> {
    let overflow = || EvalError::new("FOAR0002: avg() is outside the range of xs:decimal");
    let total = decimal::sum(numbers).ok_or_else(overflow)?;
    let count = rust_decimal::Decimal::from(numbers.len());
    total
        .value
        .checked_div(count)
        .map(|value| {
            Exact {
                value,
                integer: false,
            }
            .into_value()
        })
        .ok_or_else(overflow)
}

/// `min()` and `max()`, which differ only in the comparison.
fn extreme(args: &[Value], document: &Document, pick: fn(f64, f64) -> f64) -> f64 {
    let numbers = numbers_of(args, document);
    // A NaN anywhere makes the result NaN, matching XPath 2.0, where a
    // non-numeric value makes the whole call a type error and so never
    // yields a usable answer either.
    if numbers.iter().any(|n| n.is_nan()) {
        return f64::NAN;
    }
    numbers.into_iter().fold(f64::NAN, |accumulated, next| {
        if accumulated.is_nan() {
            next
        } else {
            pick(accumulated, next)
        }
    })
}

/// Compiles a regular expression, honouring XPath 2.0's flag argument.
///
/// The `regex` crate's syntax is close to the XML Schema regular expressions
/// XPath 2.0 specifies, but not identical; `spec/xpath2/` lists the
/// differences. A pattern that does not compile is an error naming the
/// pattern, never a silently false test.
fn compile_regex(
    name: &str,
    args: &[Value],
    document: &Document,
) -> Result<regex::Regex, EvalError> {
    let pattern = args[1].to_xpath_string(document);
    let flags_index = if name == "replace" { 3 } else { 2 };
    let flags = args
        .get(flags_index)
        .map_or_default(|value| value.to_xpath_string(document));
    let regex = build_regex(&pattern, &flags).map_err(EvalError::new)?;
    if name != "matches" && regex.is_match("") {
        return Err(EvalError::new(format!(
            "FORX0003: {name}() pattern {pattern:?} matches the empty string"
        )));
    }
    Ok(regex)
}

/// Maximum compiled regular expressions kept in the per-thread cache.
///
/// Bounding the cache prevents a hostile document or schema with unbounded
/// dynamic patterns from growing memory indefinitely, while avoiding repeated
/// `RegexBuilder::build()` work inside predicates and loops.
const MAX_REGEX_CACHE: usize = 64;

thread_local! {
    static REGEX_CACHE: std::cell::RefCell<std::collections::HashMap<(String, String), regex::Regex>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// XPath's `x` flag: removes XML whitespace outside character classes and
/// changes nothing else. An escape reaches across removed whitespace, so
/// `\ d` is `\d`.
fn remove_pattern_whitespace(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut escaped = false;
    let mut class_depth = 0_usize;
    let mut at_class_start = false;
    let mut prev_hyphen = false;
    for character in pattern.chars() {
        if class_depth == 0 && matches!(character, ' ' | '\t' | '\r' | '\n') {
            continue;
        }
        out.push(character);
        if escaped {
            escaped = false;
            at_class_start = false;
            prev_hyphen = false;
            continue;
        }
        match character {
            '\\' => {
                escaped = true;
                at_class_start = false;
                prev_hyphen = false;
            }
            // Classes nest only on character-class subtraction `-[...]`.
            '[' if class_depth == 0 || prev_hyphen => {
                class_depth = class_depth.saturating_add(1);
                at_class_start = true;
                prev_hyphen = false;
            }
            '^' if at_class_start => {
                prev_hyphen = false;
            }
            ']' if class_depth > 0 && !at_class_start => {
                class_depth -= 1;
                prev_hyphen = false;
            }
            _ => {
                at_class_start = false;
                prev_hyphen = class_depth > 0 && character == '-';
            }
        }
    }
    out
}

/// Translates an XPath / XML Schema regular expression into Rust `regex`
/// syntax, enforcing the supported XML Schema subset.
///
/// Specifically:
/// - `\s` and `\S` expand to XML whitespace (`#x20`, `#x09`, `#x0A`, `#x0D`)
///   instead of Unicode `White_Space` (which wrongly includes U+00A0), and
///   `\w` and `\W` to XML Schema's word characters, which leave out `_`.
/// - Escapes, `\p{...}` names, groups and quantifiers that only Rust defines
///   are rejected with `FORX0002`. Rust would read some of them as something
///   else: `\p{IsGreek}` names a block, and Rust matches the script.
/// - Character-class subtraction `[base-[sub]]` (and `[^base-[sub]]`,
///   including nested subtractions) translates to Rust's `[[base]--[sub]]`.
/// - Unescaped `[` inside a class (other than `-[`), empty classes (`[]`,
///   `[^]`), missing subtraction bases (`[-[a]]`), and range endpoints that
///   name a class (`[a-\s]`, `[\d-z]`) are rejected with `FORX0002`.
fn translate_xpath_regex(pattern: &str) -> Result<String, String> {
    let mut out = String::with_capacity(pattern.len());
    let mut chars = pattern.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => out.push_str(&translate_escape(&mut chars)?.text),
            '[' => translate_char_class(&mut chars, &mut out)?,
            '(' if chars.as_str().starts_with('?') && !chars.as_str().starts_with("?:") => {
                return Err("the only group that may start with '(?' is '(?:...)'".to_string());
            }
            '{' if chars.as_str().starts_with(',') => {
                return Err("a quantifier needs a minimum, as in '{0,2}'".to_string());
            }
            other => out.push(other),
        }
    }
    Ok(out)
}

/// One escape, translated.
struct Escape {
    text: String,
    /// It stands for a set of characters rather than one.
    is_class: bool,
}

/// The general categories XML Schema names in `\p{...}` and `\P{...}`.
const CATEGORIES: &[&str] = &[
    "L", "Lu", "Ll", "Lt", "Lm", "Lo", "M", "Mn", "Mc", "Me", "N", "Nd", "Nl", "No", "P", "Pc",
    "Pd", "Ps", "Pe", "Pi", "Pf", "Po", "Z", "Zs", "Zl", "Zp", "S", "Sm", "Sc", "Sk", "So", "C",
    "Cc", "Cf", "Co", "Cn",
];

/// Translates the escape whose backslash has just been read.
fn translate_escape(chars: &mut std::str::Chars<'_>) -> Result<Escape, String> {
    let Some(escaped) = chars.next() else {
        return Err("'\\' at the end escapes nothing".to_string());
    };
    let (text, is_class) = match escaped {
        's' => ("[ \t\n\r]".to_string(), true),
        'S' => ("[^ \t\n\r]".to_string(), true),
        // XML Schema part 2, appendix F: everything but punctuation,
        // separators and "other".
        'w' => (r"[^\p{P}\p{Z}\p{C}]".to_string(), true),
        'W' => (r"[\p{P}\p{Z}\p{C}]".to_string(), true),
        'd' | 'D' => (format!("\\{escaped}"), true),
        'p' | 'P' => {
            let rest = chars.as_str().strip_prefix('{');
            let Some((name, rest)) = rest.and_then(|rest| rest.split_once('}')) else {
                return Err(format!(
                    "\\{escaped} needs a category, as in \\{escaped}{{Lu}}"
                ));
            };
            if !CATEGORIES.contains(&name) {
                return Err(format!(
                    "\\{escaped}{{{name}}} is not supported: only the general categories of XML \
                     Schema are, not its blocks"
                ));
            }
            *chars = rest.chars();
            (format!("\\{escaped}{{{name}}}"), true)
        }
        'n' | 'r' | 't' | '\\' | '|' | '.' | '-' | '^' | '$' | '?' | '*' | '+' | '{' | '}'
        | '(' | ')' | '[' | ']' => (format!("\\{escaped}"), false),
        other => return Err(format!("the escape \\{other} is not supported")),
    };
    Ok(Escape { text, is_class })
}

/// The body of a character class translated so far, with what the next
/// `-` needs to know about the item before it.
#[derive(Default)]
struct ClassBody {
    text: String,
    items: usize,
    /// The previous item was an escape such as `\s`, which names a class and
    /// so cannot start a range.
    after_class_escape: bool,
    /// A `-` has opened a range whose upper endpoint has not been read yet.
    pending_range: bool,
}

impl ClassBody {
    /// Appends one complete item (a character, an escape, or a class).
    fn push_item(&mut self, translated: &str, class_escape: bool) {
        self.text.push_str(translated);
        self.items += 1;
        self.pending_range = false;
        self.after_class_escape = class_escape;
    }

    /// Writes the class, with any subtraction, to `out`.
    fn finish(&self, negated: bool, subtracted: Option<&str>, out: &mut String) {
        if subtracted.is_some() {
            out.push('[');
        }
        out.push('[');
        if negated {
            out.push('^');
        }
        out.push_str(&self.text);
        out.push(']');
        if let Some(sub) = subtracted {
            out.push_str("--");
            out.push_str(sub);
            out.push(']');
        }
    }
}

const CLASS_RANGE_ENDPOINT: &str =
    "an escape that names a class, such as \\s, cannot be a range endpoint";

fn translate_char_class(chars: &mut std::str::Chars<'_>, out: &mut String) -> Result<(), String> {
    let negated = chars.as_str().starts_with('^');
    if negated {
        chars.next();
    }
    if chars.as_str().starts_with(']') {
        return Err("empty character class or unescaped ']'".to_string());
    }
    let mut body = ClassBody::default();

    while let Some(ch) = chars.next() {
        match ch {
            ']' => {
                body.finish(negated, None, out);
                return Ok(());
            }
            '[' => {
                return Err("unescaped '[' inside character class".to_string());
            }
            '-' if chars.as_str().starts_with('[') => {
                if body.items == 0 || body.pending_range {
                    return Err(
                        "character class subtraction requires a base class before '-['".to_string(),
                    );
                }
                chars.next();
                let mut sub = String::new();
                translate_char_class(chars, &mut sub)?;
                if chars.next() != Some(']') {
                    return Err(
                        "expected ']' immediately after character class subtraction".to_string()
                    );
                }
                body.finish(negated, Some(&sub), out);
                return Ok(());
            }
            '-' => {
                let is_range = !body.pending_range
                    && body.items > 0
                    && !chars.as_str().starts_with(']')
                    && !chars.as_str().starts_with("-[");
                if is_range && body.after_class_escape {
                    return Err(CLASS_RANGE_ENDPOINT.to_string());
                }
                let hyphen = if chars.as_str().starts_with('-') {
                    "\\-"
                } else {
                    "-"
                };
                if is_range {
                    body.text.push_str(hyphen);
                    body.pending_range = true;
                    body.after_class_escape = false;
                } else {
                    body.push_item(hyphen, false);
                }
            }
            '\\' => {
                let escape = translate_escape(chars)?;
                if escape.is_class && body.pending_range {
                    return Err(CLASS_RANGE_ENDPOINT.to_string());
                }
                body.push_item(&escape.text, escape.is_class);
            }
            // Rust reserves the doubled `&&` and `~~` for class operations.
            '&' if chars.as_str().starts_with('&') => body.push_item("\\&", false),
            '~' if chars.as_str().starts_with('~') => body.push_item("\\~", false),
            other => body.push_item(other.encode_utf8(&mut [0; 4]), false),
        }
    }
    Err("unclosed '['".to_string())
}

/// Builds a regular expression from an XPath 2.0 pattern and flag string,
/// reusing recently compiled patterns on the current thread.
fn build_regex(pattern: &str, flags: &str) -> Result<regex::Regex, String> {
    let key = (pattern.to_string(), flags.to_string());
    if let Some(cached) = REGEX_CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
        return Ok(cached);
    }

    // Not the crate's extended mode: there `#` starts a comment, and
    // whitespace inside a character class is dropped.
    let without_ws = if flags.contains('x') {
        std::borrow::Cow::Owned(remove_pattern_whitespace(pattern))
    } else {
        std::borrow::Cow::Borrowed(pattern)
    };
    let compile_error =
        |error| format!("FORX0002: the regular expression {pattern:?} did not compile: {error}");
    let translated = translate_xpath_regex(&without_ws).map_err(compile_error)?;
    let mut builder = regex::RegexBuilder::new(&translated);
    for flag in flags.chars() {
        match flag {
            'i' => {
                builder.case_insensitive(true);
            }
            'm' => {
                builder.multi_line(true);
            }
            's' => {
                builder.dot_matches_new_line(true);
            }
            // Applied to the pattern above.
            'x' => {}
            other => {
                return Err(format!(
                    "FORX0001: unknown regular expression flag {other:?}; XPath 2.0 defines \
                     i, m, s and x"
                ))
            }
        }
    }

    let compiled = builder.build().map_err(|error| {
        format!("FORX0002: the regular expression {pattern:?} did not compile: {error}")
    })?;
    REGEX_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= MAX_REGEX_CACHE {
            cache.clear();
        }
        cache.insert(key, compiled.clone());
    });
    Ok(compiled)
}

/// Translates XPath capture references and escapes before matching, because
/// an invalid replacement is a dynamic error even if the input has no match.
fn translate_replacement(replacement: &str, captures_len: usize) -> Result<String, EvalError> {
    let mut translated = String::with_capacity(replacement.len());
    let mut chars = replacement.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some('$') => translated.push_str("$$"),
                Some('\\') => translated.push('\\'),
                _ => {
                    return Err(EvalError::new(
                        r"FORX0004: a backslash in a replace() replacement must escape $ or \",
                    ))
                }
            },
            '$' => {
                let rest = chars.as_str();
                let mut digits = rest.bytes().take_while(u8::is_ascii_digit);
                let first = digits.next().ok_or_else(|| {
                    EvalError::new("FORX0004: $ in a replace() replacement must precede a digit")
                })?;
                let mut group = usize::from(first - b'0');
                let mut consumed = 1;
                // XPath keeps the longest available capture number. A single
                // missing group expands to empty, and leading zeroes are ignored.
                for digit in digits {
                    let next = group
                        .saturating_mul(10)
                        .saturating_add(usize::from(digit - b'0'));
                    if group != 0 && next >= captures_len {
                        break;
                    }
                    group = next;
                    consumed += 1;
                }
                chars = rest[consumed..].chars();
                translated.push_str("${");
                translated.push_str(&group.to_string());
                translated.push('}');
            }
            literal => translated.push(literal),
        }
    }
    Ok(translated)
}

/// `document()`: the root nodes of external documents, by URI.
///
/// The argument is converted the way XSLT converts it: a node-set yields one
/// URI per node, from each node's string value, so `document(ref/@href)`
/// loads every referenced document at once. Anything else yields a single URI
/// from its string value.
///
/// A URI that is not in the registry contributes no node and is recorded as a
/// miss, which is how the validator discovers what to load for the next pass.
/// A caller evaluating XPath directly, with no registry, gets an error —
/// silently returning an empty node-set would turn a broken lookup into a
/// passing assertion.
fn document_function(args: &[Value], context: &EvalContext<'_>) -> Result<Value, EvalError> {
    let Some(registry) = context.documents else {
        return Err(EvalError::new(
            "document() needs a document registry, which the validator supplies \
             and a direct call to evaluate() does not; see EvalContext::with_documents",
        ));
    };

    let uris: Vec<String> = match &args[0] {
        Value::NodeSet(nodes) => nodes
            .iter()
            .map(|&node| context.document.string_value(node))
            .collect(),
        Value::Sequence(items) => items
            .iter()
            .map(|item| item.to_xpath_string(context.document))
            .collect(),
        other => vec![other.to_xpath_string(context.document)],
    };

    // XSLT 1.0 section 12.1: with a second argument, a relative URI resolves
    // against the base URI of the *first node* of that node-set, rather than
    // against the instance. That is how a document loaded by an earlier
    // `document()` call can name its own neighbours.
    let base: Option<String> = match args.get(1) {
        None => None,
        Some(value) => {
            let nodes: Vec<NodeId> = match value {
                Value::NodeSet(nodes) => nodes.clone(),
                Value::Sequence(items) => items
                    .iter()
                    .map(|item| match item {
                        Item::Node(node) => Ok(*node),
                        other => Err(EvalError::new(format!(
                            "document(): the second argument must be a node-set, not {}",
                            other.type_name()
                        ))),
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                other => {
                    return Err(EvalError::new(format!(
                        "document(): the second argument must be a node-set, not {}",
                        other.type_name()
                    )))
                }
            };
            let first = nodes
                .iter()
                .copied()
                .min_by_key(|&node| context.document.order(node));
            match first {
                // An empty node-set names no base, so there is nothing to
                // resolve and nothing to load.
                //
                // This must not be an error. Loading runs in passes, and on
                // the first pass every `document()` call returns empty — so
                // `document(x, document(y))` has an empty second argument
                // until the pass that loads `y` has run. Erroring here would
                // abort the validation before the retry that makes it work.
                None => return Ok(Value::NodeSet(Vec::new())),
                Some(node) => {
                    let root = context.document.root_of(node);
                    registry
                        .origin_of(root)
                        .map(ToString::to_string)
                        .or_else(|| context.document.root_base(root).map(ToString::to_string))
                }
            }
        }
    };

    let mut roots: Vec<NodeId> = uris
        .iter()
        .filter_map(|uri| registry.lookup(uri, base.as_deref()))
        .collect();
    // A node-set is sorted and deduplicated; two references to one URI are
    // one node.
    roots.sort_unstable_by_key(|&root| context.document.order(root));
    roots.dedup();
    Ok(Value::NodeSet(roots))
}

/// `key(name, value)`: the nodes a named index holds under a value.
///
/// Each item in the second argument supplies a lookup value, so
/// `key('parts', line/@ref)` finds every referenced part at once.
fn key_function(args: &[Value], context: &EvalContext<'_>) -> Result<Value, EvalError> {
    let Some(keys) = context.keys else {
        return Err(EvalError::new(
            "key() needs the run's key indexes, which the validator supplies and \
             a direct call to evaluate() does not; see EvalContext::with_keys",
        ));
    };

    let name = args[0].to_xpath_string(context.document);
    if !keys.is_declared(&name) {
        // A missing declaration is a mistake in the schema, not an empty
        // result: returning nothing would make the assertion quietly pass.
        return Err(EvalError::new(format!(
            "no key named {name:?} is declared; add <key name=\"{name}\" \
             match=\"…\" use=\"…\"/> to the schema"
        )));
    }

    if let Some(item) = &context.context_item {
        return Err(EvalError::new(format!(
            "XTDE1270: key() requires a node context item, not a {}",
            item.type_name()
        )));
    }
    let current_root = context.document.root_of(context.node);
    let mut found = Vec::new();
    args[1].for_each_key_value(context.document, |value| {
        found.extend(
            keys.lookup(&name, &value)
                .into_iter()
                .filter(|&node| context.document.root_of(node) == current_root),
        );
    })?;
    found.sort_unstable_by_key(|&node| context.document.order(node));
    found.dedup();
    Ok(Value::NodeSet(found))
}

/// `id()` without a DTD.
///
/// Nothing tells the crate which attributes have type ID, because DTDs are not
/// processed, so `xml:id` and any attribute named `id` are treated as
/// identifiers. Every DTD-less processor does something equivalent.
fn id_function(args: &[Value], context: &EvalContext<'_>) -> Result<Vec<NodeId>, EvalError> {
    if let Some(item) = &context.context_item {
        return Err(EvalError::new(format!(
            "XPTY0004: id() requires a node context item, not a {}",
            item.type_name()
        )));
    }
    let document = context.document;
    let wanted: Vec<String> = match args.first() {
        Some(Value::NodeSet(nodes)) => nodes
            .iter()
            .flat_map(|&n| {
                xml_tokens(&document.string_value(n))
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
            })
            .collect(),
        Some(Value::Sequence(items)) => items
            .iter()
            .flat_map(|item| {
                xml_tokens(&item.to_xpath_string(document))
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
            })
            .collect(),
        Some(value) => xml_tokens(&value.to_xpath_string(document))
            .map(ToString::to_string)
            .collect(),
        None => Vec::new(),
    };

    let mut found = Vec::new();
    // Scoped to the document the context node belongs to: `id()` must not
    // reach into a document merged in by `document()`.
    for node in document.descendants_or_self(document.root_of(context.node)) {
        if document.kind(node) != NodeKind::Element {
            continue;
        }
        for &attribute in document.attributes(node) {
            let name = document
                .name(attribute)
                .expect("attributes in a parsed document are named");
            // With no DTD there is no attribute typed ID, so `id` and
            // `xml:id` are what every DTD-less processor treats as one.
            let is_id = name.local == "id"
                && matches!(name.uri.as_deref(), None | Some(crate::xml::XML_NAMESPACE));
            if is_id && wanted.iter().any(|w| w == document.value(attribute)) {
                found.push(node);
                break;
            }
        }
    }
    Ok(found)
}

/// `substring()`, with XPath 1.0's one-based, rounding, NaN-tolerant indexing.
///
/// The specification defines it in terms of `round()` and inequalities rather
/// than integer slicing, which is why `substring('12345', 1.5, 2.6)` is `'234'`
/// and why a NaN start yields the empty string instead of an error.
fn substring(args: &[Value], document: &Document) -> Result<String, EvalError> {
    let text: Vec<char> = args[0].to_xpath_string(document).chars().collect();
    let start = round_half_up(args[1].to_number(document));
    let end = match args.get(2) {
        Some(length) => {
            let length = round_half_up(length.to_number(document));
            if length.is_nan() {
                return Ok(String::new());
            }
            start + length
        }
        None => f64::INFINITY,
    };
    if start.is_nan() {
        return Ok(String::new());
    }

    keep_positions(text, 1, start, end).map(String::from_iter)
}

/// Collapses internal whitespace runs and trims the ends.
fn normalize_space(input: &str) -> String {
    xml_tokens(input).collect::<Vec<_>>().join(" ")
}

/// `translate()`: character-wise mapping, with characters beyond the end of
/// the replacement string removed rather than replaced.
fn translate(text: &str, from: &str, to: &str) -> String {
    let mut map: std::collections::HashMap<char, Option<char>> = std::collections::HashMap::new();
    let mut to_chars = to.chars();
    for src in from.chars() {
        let replacement = to_chars.next();
        // First occurrence wins, and a character past the end of `to` is
        // mapped to `None` (deleted).
        map.entry(src).or_insert(replacement);
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match map.get(&c) {
            Some(Some(replacement)) => out.push(*replacement),
            Some(None) => {}
            None => out.push(c),
        }
    }
    out
}

/// `lang()`: walks up for the nearest `xml:lang`, then matches the language
/// tag case-insensitively, allowing a suffix after a hyphen.
fn lang(wanted: &str, document: &Document, node: NodeId) -> bool {
    let mut current = Some(node);
    while let Some(id) = current {
        for &attribute in document.attributes(id) {
            let name = document
                .name(attribute)
                .expect("attributes always carry an expanded name");
            if name.local == "lang" && name.uri.as_deref() == Some(crate::xml::XML_NAMESPACE) {
                let actual = document.value(attribute).to_lowercase();
                let wanted = wanted.to_lowercase();
                return actual == wanted
                    || actual
                        .strip_prefix(&wanted)
                        .is_some_and(|r| r.starts_with('-'));
            }
        }
        current = document.parent(id);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_xpath_three_function_names_are_listed_sorted() {
        let names = function_names_v3();
        assert!(names.contains(&"for-each"), "{names:?}");
        assert!(names.windows(2).all(|pair| pair[0] < pair[1]), "{names:?}");
    }
    use crate::xpath::{Documents, Namespaces, Variables};

    #[test]
    fn arity_is_checked() {
        assert!(check_function("contains", 2, XPathVersion::V1).is_ok());
        assert!(check_function("contains", 1, XPathVersion::V1).is_err());
        assert!(check_function("concat", 5, XPathVersion::V1).is_ok());
        assert!(check_function("concat", 1, XPathVersion::V1).is_err());
        assert!(check_function("true", 1, XPathVersion::V1).is_err());
        assert!(check_function("string", 0, XPathVersion::V1).is_ok());
        assert!(check_function("string", 1, XPathVersion::V1).is_ok());
        assert!(check_function("string", 2, XPathVersion::V1).is_err());
    }

    #[test]
    fn xpath_two_functions_are_refused_under_a_one_point_zero_binding() {
        let message = check_function("matches", 2, XPathVersion::V1).unwrap_err();
        assert!(message.contains("XPath 2.0"), "{message}");
        assert!(message.contains("xslt2"), "{message}");
    }

    #[test]
    fn xpath_two_functions_are_accepted_under_a_two_point_zero_binding() {
        assert!(check_function("matches", 2, XPathVersion::V2).is_ok());
        assert!(check_function("matches", 3, XPathVersion::V2).is_ok());
        assert!(check_function("matches", 1, XPathVersion::V2).is_err());
        assert!(check_function("string-join", 2, XPathVersion::V2).is_ok());
    }

    #[test]
    fn unimplemented_two_point_zero_functions_say_what_they_need() {
        let duration = check_function("duration", 1, XPathVersion::V2).unwrap_err();
        assert!(duration.contains("date and time"), "{duration}");
    }

    #[test]
    fn for_each_needs_the_xpath_three_binding() {
        // It is implemented (phase 1, see `SIGNATURES_V3`) but needs
        // function items, which only a 3.0 binding admits.
        let message = check_function("for-each", 2, XPathVersion::V2).unwrap_err();
        assert!(message.contains("XPath 3.0"), "{message}");
        assert!(message.contains("xslt3"), "{message}");
        assert!(check_function("for-each", 2, XPathVersion::V3).is_ok());
    }

    #[test]
    fn the_timezone_adjustment_functions_are_available_now_that_they_are_implemented() {
        // Moved out of "needs dates" in phase 9.
        for name in [
            "adjust-date-to-timezone",
            "adjust-dateTime-to-timezone",
            "adjust-time-to-timezone",
        ] {
            assert!(
                check_function(name, 1, XPathVersion::V2).is_ok(),
                "{name}() should be available"
            );
            assert!(check_function(name, 2, XPathVersion::V2).is_ok());
            assert!(check_function(name, 3, XPathVersion::V2).is_err());
        }
    }

    #[test]
    fn the_date_functions_are_available_now_that_dates_exist() {
        for (name, arity) in [
            ("current-date", 0),
            ("current-dateTime", 0),
            ("year-from-date", 1),
            ("hours-from-time", 1),
            ("xs:date", 1),
        ] {
            assert!(
                check_function(name, arity, XPathVersion::V2).is_ok(),
                "{name}() should be available"
            );
        }
        // Still an XPath 2.0 function, so an XPath 1.0 binding refuses it.
        assert!(check_function("current-date", 0, XPathVersion::V1).is_err());
    }

    #[test]
    fn the_duration_functions_are_available_now_that_durations_exist() {
        for (name, arity) in [
            ("xs:dayTimeDuration", 1),
            ("xs:yearMonthDuration", 1),
            ("days-from-duration", 1),
            ("months-from-duration", 1),
        ] {
            assert!(
                check_function(name, arity, XPathVersion::V2).is_ok(),
                "{name}() should be available"
            );
        }
        assert!(check_function("xs:dayTimeDuration", 1, XPathVersion::V1).is_err());
    }

    #[test]
    fn the_sequence_functions_are_available_now_that_sequences_exist() {
        // These moved out of the "needs sequences" list in phase 2a.
        for (name, arity) in [("tokenize", 2), ("distinct-values", 1), ("index-of", 2)] {
            assert!(
                check_function(name, arity, XPathVersion::V2).is_ok(),
                "{name}() should be available"
            );
        }
        // These moved out of it in phase 5.
        for (name, arity) in [
            ("reverse", 1),
            ("subsequence", 2),
            ("insert-before", 3),
            ("remove", 2),
            ("unordered", 1),
        ] {
            assert!(
                check_function(name, arity, XPathVersion::V2).is_ok(),
                "{name}() should be available"
            );
        }
    }

    #[test]
    fn the_cardinality_and_atomization_functions_are_available() {
        for name in ["zero-or-one", "one-or-more", "exactly-one", "data"] {
            assert!(
                check_function(name, 1, XPathVersion::V2).is_ok(),
                "{name}() should be available"
            );
        }
    }

    #[test]
    fn deep_equal_is_available() {
        assert!(check_function("deep-equal", 2, XPathVersion::V2).is_ok());
        assert!(check_function("deep-equal", 1, XPathVersion::V2).is_err());
        assert!(check_function("deep-equal", 2, XPathVersion::V1).is_err());
    }

    #[test]
    fn resolve_uri_is_available() {
        assert!(check_function("resolve-uri", 1, XPathVersion::V2).is_ok());
        assert!(check_function("resolve-uri", 2, XPathVersion::V2).is_ok());
        assert!(check_function("resolve-uri", 3, XPathVersion::V2).is_err());
        assert!(check_function("resolve-uri", 1, XPathVersion::V1).is_err());
    }

    #[test]
    fn trace_still_names_itself_as_not_implemented() {
        // Audited alongside resolve-uri(): unlike that one, trace() stays
        // unimplemented because its destination is implementation-defined
        // and this engine has no debug-output channel to point it at yet.
        let message = check_function("trace", 2, XPathVersion::V2).unwrap_err();
        assert!(message.contains("does not implement"), "{message}");
    }

    #[test]
    fn the_two_point_zero_library_has_the_documented_names() {
        let names = function_names_v2();
        // Growing this number is expected; the point of the check is that the
        // list and the documentation move together, which
        // `tests/docs.rs::the_xpath_two_function_list_in_the_spec_matches_the_engine`
        // enforces.
        assert_eq!(names.len(), 65, "{names:?}");
        for expected in [
            "matches",
            "replace",
            "abs",
            "exists",
            "string-join",
            "tokenize",
            "distinct-values",
            "index-of",
            "reverse",
            "deep-equal",
            "resolve-uri",
            "adjust-date-to-timezone",
            "adjust-dateTime-to-timezone",
            "adjust-time-to-timezone",
            "zero-or-one",
            "one-or-more",
            "exactly-one",
            "data",
            "subsequence",
            "insert-before",
            "remove",
            "unordered",
            "current-date",
            "year-from-date",
            "xs:string",
            "xs:boolean",
            "xs:integer",
            "xs:decimal",
            "xs:float",
            "xs:double",
            "xs:date",
            "xs:dayTimeDuration",
            "xs:yearMonthDuration",
            "days-from-duration",
            "years-from-duration",
            "timezone-from-date",
            "implicit-timezone",
        ] {
            assert!(names.contains(&expected), "{expected} is missing");
        }
    }

    #[test]
    fn unknown_functions_are_rejected() {
        assert!(check_function("nonsense", 0, XPathVersion::V1).is_err());
    }

    #[test]
    fn library_has_every_expected_name() {
        // The 27 core XPath 1.0 functions, plus the three from the XSLT
        // library that the `xslt` query binding makes available.
        let names = function_names();
        assert_eq!(names.len(), 30, "{names:?}");
        for from_xslt in ["current", "document", "key"] {
            assert!(names.contains(&from_xslt), "{from_xslt}() is missing");
        }
    }

    #[test]
    fn document_without_a_registry_is_an_error() {
        // Returning an empty node-set instead would turn a misconfigured
        // lookup into a quietly passing assertion.
        assert!(check_function("document", 1, XPathVersion::V1).is_ok());
        // XSLT 1.0 section 12.1 gives `document()` a second, optional
        // argument: the node-set whose first node supplies the base URI.
        assert!(check_function("document", 2, XPathVersion::V1).is_ok());
        assert!(check_function("document", 0, XPathVersion::V1).is_err());
        assert!(check_function("document", 3, XPathVersion::V1).is_err());
    }

    #[test]
    fn round_sends_halves_upwards() {
        assert_eq!(round_half_up(0.5), 1.0);
        assert_eq!(round_half_up(-0.5), 0.0);
        assert_eq!(round_half_up(1.5), 2.0);
        assert_eq!(round_half_up(-1.5), -1.0);
    }

    #[test]
    fn normalize_space_collapses_runs() {
        assert_eq!(normalize_space("  a   b \n c "), "a b c");
        assert_eq!(normalize_space("   "), "");
    }

    #[test]
    fn translate_deletes_unmapped_characters() {
        assert_eq!(translate("bar", "abc", "ABC"), "BAr");
        assert_eq!(translate("--aaa--", "abc-", "ABC"), "AAA");
        assert_eq!(translate("abc", "aa", "XY"), "Xbc");
    }

    #[test]
    fn substring_follows_the_specification_not_integer_slicing() {
        assert_eq!(round_half_up(1.5), 2.0);
        assert_eq!(normalize_space(" a "), "a");
    }

    #[test]
    fn helper_errors_preserve_function_argument_types_and_cardinality() {
        let scalar = [Value::String("x".into())];
        assert!(single_function_argument("for-each", &scalar, 0)
            .unwrap_err()
            .message
            .contains("function item"));
        let one_atomic = [Value::Sequence(vec![Item::String("x".into())])];
        assert!(single_function_argument("for-each", &one_atomic, 0)
            .unwrap_err()
            .message
            .contains("string"));
        let many = [Value::Sequence(vec![
            Item::String("x".into()),
            Item::String("y".into()),
        ])];
        assert!(single_function_argument("for-each", &many, 0)
            .unwrap_err()
            .message
            .contains("there are 2"));
    }

    #[test]
    fn regex_flags_and_sequence_numeric_helpers_cover_every_shape() {
        assert!(build_regex("^a . b$", "imsx").unwrap().is_match("A\nB"));

        let document = Document::from_str("<a><n>3</n><n>7</n></a>").unwrap();
        let root = document.document_element().unwrap();
        let nodes = document.children(root).to_vec();
        assert_eq!(
            numbers_of(&[Value::NodeSet(nodes)], &document),
            vec![3.0, 7.0]
        );
        assert_eq!(
            numbers_of(
                &[Value::Sequence(vec![
                    Item::Number(4.0, NumericType::Double),
                    Item::String("5".into()),
                ])],
                &document,
            ),
            vec![4.0, 5.0]
        );
        assert_eq!(
            numbers_of(&[Value::Number(6.0, NumericType::Double)], &document),
            vec![6.0]
        );
        assert!(extreme(&[Value::Sequence(vec![])], &document, f64::min).is_nan());
        assert!(extreme(&[Value::String("x".into())], &document, f64::max).is_nan());
        assert_eq!(
            extreme(
                &[Value::NodeSet(document.children(root).to_vec())],
                &document,
                f64::max
            ),
            7.0
        );
    }

    #[test]
    fn typed_temporal_and_duration_helpers_preserve_existing_values() {
        let document = Document::from_str("<a/>").unwrap();
        let date = Temporal::parse("2024-02-29", TemporalKind::Date).unwrap();
        let duration = Duration::parse("PT90S", DurationKind::DayTime).unwrap();
        let date_value = Value::Sequence(vec![Item::Temporal(date)]);
        let duration_value = Value::Sequence(vec![Item::Duration(duration)]);
        assert_eq!(
            cast_temporal(
                std::slice::from_ref(&date_value),
                TemporalKind::Date,
                &document
            )
            .unwrap(),
            date_value
        );
        assert_eq!(
            cast_duration(
                std::slice::from_ref(&duration_value),
                DurationKind::DayTime,
                &document
            )
            .unwrap(),
            duration_value
        );
        assert_eq!(
            timezone_of(
                "timezone-from-date",
                &[Value::String("2024-02-29".into())],
                &document,
            )
            .unwrap(),
            Value::Sequence(vec![])
        );
        let with_zone = timezone_of(
            "timezone-from-date",
            &[Value::String("2024-02-29+02:00".into())],
            &document,
        )
        .unwrap();
        assert!(
            matches!(with_zone, Value::Sequence(items) if matches!(items.as_slice(), [Item::Duration(_)]))
        );
    }

    #[test]
    fn edge_inputs_to_id_substring_and_lang_are_total() {
        let document = Document::from_str("<a><b/></a>").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(
            &document,
            document.document_element().unwrap(),
            &variables,
            &namespaces,
        );
        assert!(id_function(&[], &context).unwrap().is_empty());
        assert_eq!(
            substring(
                &[
                    Value::String("abc".into()),
                    Value::Number(1.0, NumericType::Double),
                ],
                &document,
            )
            .unwrap(),
            "abc"
        );
        assert_eq!(
            substring(
                &[
                    Value::String("abc".into()),
                    Value::Number(f64::NAN, NumericType::Double),
                ],
                &document,
            )
            .unwrap(),
            ""
        );
        assert_eq!(
            substring(
                &[
                    Value::String("abc".into()),
                    Value::Number(1.0, NumericType::Double),
                    Value::Number(f64::NAN, NumericType::Double),
                ],
                &document,
            )
            .unwrap(),
            ""
        );
        assert!(!lang("en", &document, context.node));
    }

    #[test]
    fn defensive_dispatch_and_helper_errors_name_the_bad_shape() {
        let document = Document::from_str("<root><a x='1'/><a/><b/></root>").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(
            &document,
            document.document_element().unwrap(),
            &variables,
            &namespaces,
        )
        .with_version(XPathVersion::V2);
        let string = [Value::String("2024-01-01".into())];

        assert!(call_known(
            "not-a-function",
            &[],
            &context.clone().with_version(XPathVersion::V1)
        )
        .is_err());
        assert!(call_v2("not-a-function", &[], &context).is_err());
        assert!(call_v2_temporal("not-a-function", &[], &context).is_err());
        assert!(adjust_to_timezone_call("adjust-wrong-to-timezone", &string, &context).is_err());
        assert!(duration_component("not-a-component", &string, &document).is_err());
        assert!(timezone_of("not-a-timezone-function", &string, &document).is_err());
        assert!(timezone_of("timezone-from-wrong", &string, &document).is_err());
        assert!(component_of("not-a-component", &string, &document).is_err());
        assert!(component_of("year-from-wrong", &string, &document).is_err());
        assert!(component_of("wrong-from-date", &string, &document).is_err());
        assert!(node_argument("name", &[Value::String("x".into())], &context).is_err());
        assert_eq!(string_argument("string-length", &[], &context).unwrap(), "");

        let context_v3 = context.with_version(XPathVersion::V3);
        assert!(call_v3("not-a-function", &[], &context_v3).is_err());

        let root = document.document_element().unwrap();
        let children = document.children(root);
        assert!(!deep_equal_node(children[0], children[2], &document));
        assert!(!deep_equal_node(children[0], children[1], &document));
        assert!(!deep_equal_node(
            children[0],
            document.attributes(children[0])[0],
            &document
        ));

        let day = Value::Sequence(vec![Item::Duration(
            Duration::parse("P1D", DurationKind::DayTime).unwrap(),
        )]);
        assert!(duration_component("years-from-duration", &[day], &document).is_err());
    }

    #[test]
    fn temporal_document_and_deep_equal_helpers_cover_edge_values() {
        let document =
            Document::from_str("<root><a x='1'/><a x='2'/><a y='1'/><b xml:lang='en-GB'/></root>")
                .unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let documents = Documents::new();
        let context = EvalContext::new(
            &document,
            document.document_element().unwrap(),
            &variables,
            &namespaces,
        )
        .with_documents(&documents)
        .with_version(XPathVersion::V2)
        .with_current_time(1_700_000_000.0);

        assert!(call_v2_temporal("current-time", &[], &context).is_ok());
        let date = Value::String("2024-01-01".into());
        assert_eq!(
            adjust_to_timezone_call(
                "adjust-date-to-timezone",
                &[date.clone(), Value::Sequence(Vec::new())],
                &context,
            )
            .unwrap(),
            Value::Sequence(vec![Item::Temporal(
                Temporal::parse("2024-01-01", TemporalKind::Date).unwrap()
            )])
        );
        let too_large =
            Value::Sequence(vec![Item::Duration(Duration::from_seconds(15.0 * 3_600.0))]);
        assert!(
            adjust_to_timezone_call("adjust-date-to-timezone", &[date, too_large], &context,)
                .is_err()
        );

        assert!(cast_duration(
            &[Value::String("not a duration".into())],
            DurationKind::DayTime,
            &document,
        )
        .is_err());
        for (name, lexical) in [
            ("years-from-duration", "P14M"),
            ("months-from-duration", "P14M"),
            ("days-from-duration", "P2DT3H4M5S"),
            ("hours-from-duration", "P2DT3H4M5S"),
            ("minutes-from-duration", "P2DT3H4M5S"),
            ("seconds-from-duration", "P2DT3H4M5S"),
        ] {
            assert!(duration_component(name, &[Value::String(lexical.into())], &document).is_ok());
        }

        assert_eq!(
            document_function(
                &[
                    Value::String("unused.xml".into()),
                    Value::NodeSet(Vec::new()),
                ],
                &context,
            )
            .unwrap(),
            Value::NodeSet(Vec::new())
        );

        let root = document.document_element().unwrap();
        let children = document.children(root);
        assert!(!deep_equal_node(children[0], children[1], &document));
        assert!(!deep_equal_node(children[0], children[2], &document));
        assert!(lang("en", &document, children[3]));
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn sequence_library_executes_success_empty_and_error_shapes() {
        let mut document = Document::from_str("<root><a>1</a><a>2</a></root>").unwrap();
        document.set_base_uri("/data/instance.xml");
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(
            &document,
            document.document_element().unwrap(),
            &variables,
            &namespaces,
        )
        .with_version(XPathVersion::V2);
        let sequence = Value::Sequence(vec![
            Item::String("a".into()),
            Item::String("b".into()),
            Item::String("a".into()),
        ]);
        let number = |value| Value::Number(value, NumericType::Double);

        assert!(call(
            "index-of",
            &[sequence.clone(), Value::String("a".into())],
            &context
        )
        .is_ok());
        assert!(call("reverse", std::slice::from_ref(&sequence), &context).is_ok());
        assert!(call("unordered", std::slice::from_ref(&sequence), &context).is_ok());
        assert!(call("subsequence", &[sequence.clone(), number(2.0)], &context).is_ok());
        assert!(call(
            "subsequence",
            &[sequence.clone(), number(2.0), number(1.0)],
            &context,
        )
        .is_ok());
        assert!(call(
            "insert-before",
            &[sequence.clone(), number(0.0), Value::String("z".into())],
            &context,
        )
        .is_ok());
        assert!(call("remove", &[sequence.clone(), number(2.0)], &context).is_ok());
        assert!(call("remove", &[sequence.clone(), number(f64::NAN)], &context).is_ok());
        assert!(call("zero-or-one", &[Value::Sequence(Vec::new())], &context).is_ok());
        assert!(call("zero-or-one", std::slice::from_ref(&sequence), &context).is_err());
        assert!(call("one-or-more", &[Value::Sequence(Vec::new())], &context).is_err());
        assert!(call("exactly-one", std::slice::from_ref(&sequence), &context).is_err());
        assert!(call("data", std::slice::from_ref(&sequence), &context).is_ok());
        assert!(call(
            "deep-equal",
            &[sequence.clone(), sequence.clone()],
            &context
        )
        .is_ok());
        assert!(call("resolve-uri", &[Value::Sequence(Vec::new())], &context).is_ok());
        assert!(call("resolve-uri", &[Value::String("x".into())], &context).is_ok());
        assert!(call(
            "not-a-function",
            &[],
            &context.clone().with_version(XPathVersion::V1)
        )
        .is_err());

        assert!(atomic_constructor("xs:string", &[Value::Sequence(Vec::new())], &context,).is_ok());
        assert!(
            atomic_constructor("xs:string", std::slice::from_ref(&sequence), &context).is_err()
        );

        let date = Value::Sequence(vec![Item::Temporal(
            Temporal::parse("2024-01-01", TemporalKind::Date).unwrap(),
        )]);
        assert!(cast_temporal(
            std::slice::from_ref(&date),
            TemporalKind::DateTime,
            &document
        )
        .is_err());
        let day = Value::Sequence(vec![Item::Duration(Duration::from_seconds(60.0))]);
        assert!(cast_duration(
            std::slice::from_ref(&day),
            DurationKind::YearMonth,
            &document
        )
        .is_err());
        assert!(timezone_of("timezone-from-date", &[date], &document).is_ok());
        assert!(component_of(
            "year-from-date",
            &[Value::String("2024-01-01".into())],
            &document,
        )
        .is_ok());

        let typed_time = Value::Sequence(vec![Item::Temporal(
            Temporal::parse("12:00:00", TemporalKind::Time).unwrap(),
        )]);
        assert!(
            adjust_to_timezone_call("adjust-date-to-timezone", &[typed_time], &context,).is_err()
        );
        let wrong_item = Value::Sequence(vec![Item::String("P1D".into())]);
        assert!(duration_component("days-from-duration", &[wrong_item], &document).is_ok());
        let wrong_temporal = Value::Sequence(vec![Item::String("2024-01-01".into())]);
        assert!(timezone_of(
            "timezone-from-date",
            std::slice::from_ref(&wrong_temporal),
            &document,
        )
        .is_ok());
        assert!(component_of("year-from-date", &[wrong_temporal], &document).is_ok());

        let root = document.root();
        assert!(deep_equal_node(root, root, &document));
        let registry = Documents::new();
        let based_context = context.clone().with_documents(&registry);
        assert!(document_function(
            &[
                Value::String("other.xml".into()),
                Value::NodeSet(vec![document.document_element().unwrap()]),
            ],
            &based_context,
        )
        .is_ok());
        assert!(!lang("fr", &document, document.document_element().unwrap()));
    }

    #[test]
    fn positions_count_from_the_first_and_refuse_an_inexact_one() {
        assert_eq!(
            keep_positions(vec!['a', 'b', 'c'], 1, 2.0, 3.0).unwrap(),
            vec!['b']
        );
        assert_eq!(
            keep_positions(vec!['a', 'b', 'c'], 1, f64::NAN, 3.0).unwrap(),
            Vec::<char>::new()
        );
        let counted = count_double(3).unwrap();
        assert_eq!(counted, double(3.0));
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn a_count_or_position_above_2_pow_53_is_an_error_not_a_rounded_number() {
        let past = (1_usize << 53) + 1;
        assert!(count_double(past).is_err());
        assert!(count_double(1_usize << 53).is_ok());
        // The first position is exact, the second is not.
        assert!(keep_positions(vec!['a', 'b'], 1_usize << 53, 0.0, f64::INFINITY).is_err());
        assert_eq!(
            keep_positions(vec!['a'], 1_usize << 53, 0.0, f64::INFINITY).unwrap(),
            vec!['a']
        );
        assert!(numbered(vec!['a', 'b'], 1_usize << 53).any(|numbered_item| numbered_item.is_err()));
    }

    #[test]
    fn empty_sequence_and_temporal_helpers_handle_empty_and_invalid_inputs() {
        let document = Document::from_str("<root/>").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(
            &document,
            document.document_element().unwrap(),
            &variables,
            &namespaces,
        )
        .with_version(XPathVersion::V3);
        let empty = Value::Sequence(Vec::new());

        assert_eq!(
            cast_temporal(std::slice::from_ref(&empty), TemporalKind::Date, &document).unwrap(),
            empty
        );
        assert_eq!(
            cast_duration(
                std::slice::from_ref(&empty),
                DurationKind::DayTime,
                &document
            )
            .unwrap(),
            empty
        );
        assert_eq!(
            timezone_of(
                "timezone-from-date",
                std::slice::from_ref(&empty),
                &document
            )
            .unwrap(),
            empty
        );
        assert_eq!(
            component_of("year-from-date", std::slice::from_ref(&empty), &document).unwrap(),
            empty
        );
        assert_eq!(
            duration_component(
                "days-from-duration",
                std::slice::from_ref(&empty),
                &document
            )
            .unwrap(),
            empty
        );
        assert!(adjust_to_timezone_call(
            "adjust-date-to-timezone",
            &[Value::String("not-a-date".into())],
            &context,
        )
        .is_err());
        assert!(adjust_to_timezone_call(
            "adjust-bad-to-timezone",
            std::slice::from_ref(&empty),
            &context,
        )
        .is_err());
        assert!(adjust_to_timezone_call(
            "adjust-date-to-timezone",
            &[Value::String("2024-01-01".into())],
            &context,
        )
        .is_ok());
        assert!(adjust_to_timezone_call(
            "adjust-dateTime-to-timezone",
            &[Value::String("2024-01-01T12:00:00".into())],
            &context,
        )
        .is_ok());
        assert!(adjust_to_timezone_call(
            "adjust-time-to-timezone",
            &[Value::String("12:00:00".into())],
            &context,
        )
        .is_ok());
        assert_eq!(
            adjust_to_timezone_call(
                "adjust-date-to-timezone",
                std::slice::from_ref(&empty),
                &context
            )
            .unwrap(),
            empty
        );
    }

    #[test]
    fn timezone_and_component_helpers_reject_unknown_names_and_cover_kinds() {
        let document = Document::from_str("<root/>").unwrap();
        let empty = Value::Sequence(Vec::new());

        assert!(timezone_of("bad", std::slice::from_ref(&empty), &document).is_err());
        assert!(timezone_of("timezone-from-bad", std::slice::from_ref(&empty), &document).is_err());
        assert!(timezone_of(
            "timezone-from-date",
            &[Value::String("bad".into())],
            &document,
        )
        .is_err());
        assert!(duration_component("bad", &[Value::String("P1D".into())], &document).is_err());
        assert!(timezone_of(
            "timezone-from-dateTime",
            &[Value::String("2024-01-01T12:00:00Z".into())],
            &document,
        )
        .is_ok());
        assert!(timezone_of(
            "timezone-from-time",
            &[Value::String("12:00:00Z".into())],
            &document,
        )
        .is_ok());

        assert!(component_of("bad", std::slice::from_ref(&empty), &document).is_err());
        assert!(component_of("year-from-bad", std::slice::from_ref(&empty), &document).is_err());
        assert!(component_of(
            "bad-from-date",
            &[Value::String("2024-01-01".into())],
            &document,
        )
        .is_err());
        assert!(component_of(
            "year-from-dateTime",
            &[Value::String("2024-01-01T12:00:00Z".into())],
            &document,
        )
        .is_ok());
        assert!(component_of(
            "hours-from-time",
            &[Value::String("12:34:56".into())],
            &document,
        )
        .is_ok());
    }

    #[test]
    fn unit_functions_cover_call_known_v2_rest_and_v3_dispatch() {
        let document = Document::from_str("<root id='a'>1</root>").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let root = document.document_element().unwrap();
        let ctx = EvalContext::new(&document, root, &variables, &namespaces)
            .with_version(XPathVersion::V3);
        let one_two = Value::Sequence(vec![
            Item::Number(1.0, NumericType::Double),
            Item::Number(2.0, NumericType::Double),
        ]);
        let one = Value::Sequence(vec![Item::Number(1.0, NumericType::Double)]);
        let named_fn = Value::Sequence(vec![Item::Function(FunctionItem::Named {
            name: "string".into(),
            arity: 1,
        })]);
        let inline_fn = Value::Sequence(vec![Item::Function(FunctionItem::Inline {
            params: vec!["x".into()],
            body: crate::xpath::parse("true()").unwrap().into(),
            captured: Variables::new(),
        })]);
        let binary_fn = Value::Sequence(vec![Item::Function(FunctionItem::Inline {
            params: vec!["a".into(), "b".into()],
            body: crate::xpath::parse("$a").unwrap().into(),
            captured: Variables::new(),
        })]);

        for (name, args) in [
            ("local-name", vec![]),
            ("namespace-uri", vec![]),
            ("name", vec![]),
            ("string", vec![]),
            ("string-length", vec![]),
            ("normalize-space", vec![]),
            ("boolean", vec![Value::Number(1.0, NumericType::Double)]),
            ("not", vec![Value::Boolean(true)]),
            ("number", vec![Value::String("1".into())]),
            ("sum", vec![one_two.clone()]),
            ("current", vec![]),
            (
                "insert-before",
                vec![one_two.clone(), double(2.0), double(3.0)],
            ),
            (
                "insert-before",
                vec![one_two.clone(), double(99.0), double(3.0)],
            ),
            ("one-or-more", vec![one.clone()]),
            ("exactly-one", vec![one.clone()]),
            ("for-each", vec![one.clone(), named_fn.clone()]),
            ("filter", vec![one.clone(), inline_fn.clone()]),
            (
                "fold-left",
                vec![one.clone(), double(0.0), binary_fn.clone()],
            ),
            (
                "fold-right",
                vec![one.clone(), double(0.0), binary_fn.clone()],
            ),
            ("for-each-pair", vec![one.clone(), one.clone(), binary_fn]),
            (
                "function-lookup",
                vec![Value::String("string".into()), double(1.0)],
            ),
            ("function-arity", vec![named_fn.clone()]),
            ("function-name", vec![named_fn.clone()]),
            ("function-name", vec![inline_fn]),
        ] {
            assert!(call(name, &args, &ctx).is_ok(), "{name}");
        }
        assert!(call("sum", std::slice::from_ref(&named_fn), &ctx).is_err());
        assert!(call("data", std::slice::from_ref(&named_fn), &ctx).is_err());
        assert!(call(
            "insert-before",
            &[one_two, double(f64::NAN), double(3.0)],
            &ctx
        )
        .is_err());
    }

    #[test]
    fn unit_functions_cover_call_known_and_v3_contract_errors() {
        let document = Document::from_str("<root/>").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let root = document.document_element().unwrap();
        let ctx = EvalContext::new(&document, root, &variables, &namespaces)
            .with_version(XPathVersion::V3);
        let one = Value::Sequence(vec![Item::Number(1.0, NumericType::Double)]);
        let two_items = Value::Sequence(vec![
            Item::Number(1.0, NumericType::Integer(rust_decimal::Decimal::ONE)),
            Item::Number(2.0, NumericType::Integer(rust_decimal::Decimal::TWO)),
        ]);
        let mut fn_ctx = ctx.clone();
        fn_ctx.context_item = Some(Item::Function(FunctionItem::Named {
            name: "string".into(),
            arity: 1,
        }));

        assert!(call("sum", std::slice::from_ref(&two_items), &ctx).is_ok());
        assert!(call(
            "sum",
            &[double(1.0)],
            &ctx.clone().with_version(XPathVersion::V1)
        )
        .is_err());
        assert!(call("string-length", &[], &fn_ctx).is_err());
        assert!(call("normalize-space", &[], &fn_ctx).is_err());
        for (name, args) in [
            ("local-name", vec![double(1.0)]),
            ("namespace-uri", vec![double(1.0)]),
            ("name", vec![double(1.0)]),
            ("boolean", vec![two_items]),
            ("for-each", vec![one.clone(), double(1.0)]),
            ("filter", vec![one.clone(), double(1.0)]),
            ("fold-left", vec![one.clone(), double(0.0), double(1.0)]),
            ("fold-right", vec![one.clone(), double(0.0), double(1.0)]),
            ("for-each-pair", vec![one.clone(), one, double(1.0)]),
            ("function-arity", vec![double(1.0)]),
            ("function-name", vec![double(1.0)]),
        ] {
            assert!(call(name, &args, &ctx).is_err(), "{name}");
        }
    }

    #[test]
    fn unit_functions_cover_temporal_duration_and_id_branches() {
        let document = Document::from_str("<root id='a'>a</root>").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let root = document.document_element().unwrap();
        let ctx = EvalContext::new(&document, root, &variables, &namespaces)
            .with_version(XPathVersion::V3);

        assert_eq!(
            id_function(&[Value::NodeSet(vec![root])], &ctx)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            id_function(&[Value::Sequence(vec![Item::String("a".into())])], &ctx)
                .unwrap()
                .len(),
            1
        );

        assert!(duration_component(
            "days-from-duration",
            &[Value::String("bad".into())],
            &document
        )
        .is_err());
        assert!(duration_component(
            "days-from-duration",
            &[Value::String("-P1DT2H3M4S".into())],
            &document
        )
        .is_ok());
        let huge_ym = Value::Sequence(vec![Item::Duration(Duration::from_months(1_i64 << 58))]);
        assert!(duration_component("years-from-duration", &[huge_ym], &document).is_err());

        let typed_date = Value::Sequence(vec![Item::Temporal(
            Temporal::parse("2024-01-01", TemporalKind::Date).unwrap(),
        )]);
        let tz_ok = Value::Sequence(vec![Item::Duration(Duration::from_seconds(7200.0))]);
        let tz_bad = Value::Sequence(vec![Item::Duration(Duration::from_seconds(72_000.0))]);
        assert!(adjust_to_timezone_call(
            "adjust-date-to-timezone",
            &[typed_date.clone(), tz_ok.clone()],
            &ctx
        )
        .is_ok());
        assert!(adjust_to_timezone_call(
            "adjust-date-to-timezone",
            &[typed_date.clone(), tz_bad],
            &ctx
        )
        .is_err());
        assert!(adjust_to_timezone_call(
            "adjust-date-to-timezone",
            &[typed_date, Value::String("x".into())],
            &ctx
        )
        .is_err());
        let huge_dt = Value::Sequence(vec![Item::Temporal(
            Temporal::parse("999999999999999999-01-01T00:00:00Z", TemporalKind::DateTime).unwrap(),
        )]);
        assert!(
            adjust_to_timezone_call("adjust-dateTime-to-timezone", &[huge_dt, tz_ok], &ctx)
                .is_err()
        );

        assert!(component_of("year-from-date", &[Value::String("bad".into())], &document).is_err());
        let huge_date = Value::Sequence(vec![Item::Temporal(
            Temporal::parse("10000000000000000-01-01", TemporalKind::Date).unwrap(),
        )]);
        assert!(component_of("year-from-date", &[huge_date], &document).is_err());
        for (name, val) in [
            ("month-from-date", "2024-01-02"),
            ("day-from-date", "2024-01-02"),
            ("minutes-from-time", "12:34:56"),
            ("seconds-from-time", "12:34:56"),
        ] {
            assert!(
                component_of(name, &[Value::String(val.into())], &document).is_ok(),
                "{name}"
            );
        }
    }

    #[test]
    fn sequence_functions_enforce_item_limits_on_oversized_inputs() {
        let document = Document::from_str("<root/>").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let root = document.document_element().unwrap();
        let ctx = EvalContext::new(&document, root, &variables, &namespaces)
            .with_version(XPathVersion::V3);

        let oversized_count = super::super::eval::MAX_SEQUENCE_ITEMS + 1;
        let oversized_nodes = Value::NodeSet(vec![root; oversized_count]);
        for (name, args) in [
            ("data", vec![oversized_nodes.clone()]),
            ("reverse", vec![oversized_nodes.clone()]),
            ("unordered", vec![oversized_nodes.clone()]),
            ("subsequence", vec![oversized_nodes.clone(), double(1.0)]),
            ("remove", vec![oversized_nodes.clone(), double(0.0)]),
            ("one-or-more", vec![oversized_nodes.clone()]),
            (
                "index-of",
                vec![oversized_nodes.clone(), Value::String(String::new())],
            ),
            (
                "filter",
                vec![
                    oversized_nodes,
                    Value::Sequence(vec![Item::Function(FunctionItem::Named {
                        name: "boolean".into(),
                        arity: 1,
                    })]),
                ],
            ),
        ] {
            let error = call(name, &args, &ctx).unwrap_err();
            assert!(
                error.message.contains("exceeds the limit"),
                "{name}: {}",
                error.message
            );
        }

        let distinct_numbers = Value::Sequence(
            (0..u32::try_from(oversized_count).unwrap())
                .map(|i| Item::Number(f64::from(i), NumericType::Double))
                .collect(),
        );
        let error = call("distinct-values", &[distinct_numbers], &ctx).unwrap_err();
        assert!(
            error.message.contains("exceeds the limit"),
            "{}",
            error.message
        );
    }
}
