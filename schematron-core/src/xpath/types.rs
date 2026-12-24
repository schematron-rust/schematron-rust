//! The atomic type names a `cast as`, `castable as`, `instance of` or
//! `treat as` may use.
//!
//! One list, read both when a schema compiles and when a value is cast, so a
//! name accepted by the first cannot be unknown to the second.

/// The XML Schema namespace, which a type name's prefix must be bound to.
pub(crate) const XML_SCHEMA_NAMESPACE: &str = "http://www.w3.org/2001/XMLSchema";

/// The namespace of the XPath function library, conventionally `fn`.
pub(crate) const XPATH_FUNCTIONS_NAMESPACE: &str = "http://www.w3.org/2005/xpath-functions";

/// The types a value can be cast to, apart from the restrictions of
/// `xs:integer` in [`integer_type_range`].
const CAST_TARGETS: &[&str] = &[
    "string",
    "untypedAtomic",
    "anyAtomicType",
    "boolean",
    "double",
    "float",
    "decimal",
    "integer",
    "date",
    "dateTime",
    "time",
    "dayTimeDuration",
    "yearMonthDuration",
];

/// The least and greatest value of a type derived from `xs:integer` by
/// restriction, or `None` when `local` is not one. An absent bound is one
/// XML Schema leaves open.
pub(super) fn integer_type_range(local: &str) -> Option<(Option<i128>, Option<i128>)> {
    Some(match local {
        "long" => (Some(i64::MIN.into()), Some(i64::MAX.into())),
        "int" => (Some(i32::MIN.into()), Some(i32::MAX.into())),
        "short" => (Some(i16::MIN.into()), Some(i16::MAX.into())),
        "byte" => (Some(i8::MIN.into()), Some(i8::MAX.into())),
        "unsignedLong" => (Some(0), Some(u64::MAX.into())),
        "unsignedInt" => (Some(0), Some(u32::MAX.into())),
        "unsignedShort" => (Some(0), Some(u16::MAX.into())),
        "unsignedByte" => (Some(0), Some(u8::MAX.into())),
        "nonNegativeInteger" => (Some(0), None),
        "positiveInteger" => (Some(1), None),
        "nonPositiveInteger" => (None, Some(0)),
        "negativeInteger" => (None, Some(-1)),
        _ => return None,
    })
}

/// Checks a type name, without its prefix, against what this crate can answer
/// for. `casting` is true for `cast as` and `castable as`.
///
/// An unknown target used to make `castable as` quietly false, and an integer
/// restriction used to match every integer. Neither can be told from a real
/// answer, so both are refused before a document is read.
pub(crate) fn check_atomic_type(local: &str, casting: bool) -> Result<(), String> {
    let derived = integer_type_range(local).is_some();
    if CAST_TARGETS.contains(&local) || (casting && derived) || (!casting && local == "duration") {
        return Ok(());
    }
    if derived {
        return Err(format!(
            "xs:{local} cannot be tested with `instance of` or `treat as`: this crate \
             does not record which restriction of xs:integer a value was cast to. Use \
             `castable as xs:{local}` to check the range"
        ));
    }
    Err(format!(
        "{local:?} is not an atomic type this crate supports here; it supports {}{}",
        CAST_TARGETS.join(", "),
        if casting {
            ", and the types derived from integer such as int and nonNegativeInteger"
        } else {
            ", and duration"
        }
    ))
}
