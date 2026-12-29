//! Bounded value hints for XPath matches(). The validator decides whether
//! a suggestion actually works, including when several tests share a slot.

use crate::rng::Rng;
use regex_syntax::hir::{Class, ClassUnicode, Hir, HirKind};
use schematron_core::xpath::build_regex;

const MAX_BYTES: usize = 1024;

pub(crate) fn examples(pattern: &str, flags: &str) -> Vec<String> {
    if pattern.len() > 4096 {
        return Vec::new();
    }
    let Ok(regex) = build_regex(pattern, flags) else {
        return Vec::new();
    };
    // XPath whitespace, class subtraction and escapes have already been
    // translated. The other flags were applied to the builder, not the text.
    let Ok(hir) = regex_syntax::ParserBuilder::new()
        .nest_limit(48)
        .case_insensitive(flags.contains('i'))
        .multi_line(flags.contains('m'))
        .dot_matches_new_line(flags.contains('s'))
        .build()
        .parse(regex.as_str())
    else {
        return Vec::new();
    };
    // Collect a small stable pool like the other value hints. The search's
    // own seed chooses among them independently of the order of analysis.
    let mut rng = Rng::new(0);
    let mut values = Vec::new();
    for _ in 0..8 {
        let mut value = String::new();
        let mut budget = 4096;
        if sample(&hir, &mut rng, &mut value, &mut budget).is_some() && regex.is_match(&value) {
            values.push(value);
        }
    }
    values
}

fn sample(hir: &Hir, rng: &mut Rng, out: &mut String, budget: &mut usize) -> Option<()> {
    // Empty subexpressions can repeat without consuming any output space.
    *budget = budget.checked_sub(1)?;
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => {}
        HirKind::Literal(text) => out.push_str(std::str::from_utf8(&text.0).ok()?),
        HirKind::Class(Class::Unicode(class)) => out.push(character(class, rng)?),
        HirKind::Class(Class::Bytes(_)) => return None,
        HirKind::Capture(group) => sample(&group.sub, rng, out, budget)?,
        HirKind::Concat(parts) => {
            for part in parts {
                sample(part, rng, out, budget)?;
            }
        }
        HirKind::Alternation(parts) => sample(rng.pick(parts)?, rng, out, budget)?,
        HirKind::Repetition(rep) => {
            let min = usize::try_from(rep.min).ok()?;
            let extra = usize::try_from(rep.max.map_or(4, |max| (max - rep.min).min(4))).ok()?;
            let count = min.checked_add(rng.below(extra.checked_add(1)?))?;
            if count > *budget {
                return None;
            }
            for _ in 0..count {
                sample(&rep.sub, rng, out, budget)?;
            }
        }
    }
    (out.len() <= MAX_BYTES).then_some(())
}

/// Prefer printable ASCII for broad classes such as dot and digits. Intersect
/// with the XML 1.0 character ranges before sampling any other class.
fn character(class: &ClassUnicode, rng: &mut Rng) -> Option<char> {
    let ranges = class.ranges();
    for (lo, hi) in [
        (' ', '~'),
        ('\u{7f}', '\u{d7ff}'),
        ('\u{e000}', '\u{fffd}'),
        ('\u{10000}', char::MAX),
        ('\t', '\n'),
        ('\r', '\r'),
    ] {
        let start = ranges.partition_point(|r| r.end() < lo);
        let end = ranges.partition_point(|r| r.start() <= hi);
        if let Some(range) = rng.pick(&ranges[start..end]) {
            let first = u32::from(range.start().max(lo));
            let last = u32::from(range.end().min(hi));
            let span = usize::try_from(last - first + 1).ok()?;
            let offset = u32::try_from(rng.below(span)).ok()?;
            return char::from_u32(first + offset);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_bound_both_output_and_work_including_empty_groups() {
        for pattern in [
            &"x".repeat(4097),
            &format!("{}x{}", "(".repeat(50), ")".repeat(50)),
            "a{4097}",
            "é{513}",
            // The output fits, but visiting all the captures costs too much.
            "(()()()a?){1024}",
        ] {
            assert_eq!(examples(pattern, ""), Vec::<String>::new(), "{pattern}");
        }
        assert!(examples("é{512}", "").iter().any(|s| s.len() == MAX_BYTES));
        // The parser can simplify purely empty repeats before sampling.
        assert!(examples("((){100}){100}", "").iter().any(String::is_empty));
    }

    #[test]
    fn suggestions_obey_xml_and_the_compiled_pattern() {
        // A nonempty character class with no legal XML character.
        let controls = ClassUnicode::new([regex_syntax::hir::ClassUnicodeRange::new('\0', '\x08')]);
        assert_eq!(character(&controls, &mut Rng::new(1)), None);
        for pattern in ["[unclosed", "^x$y", "[a-[a]]"] {
            assert_eq!(examples(pattern, ""), Vec::<String>::new(), "{pattern}");
        }
        for pattern in [
            r"^[\t\n\r]$",
            r"^\p{L}\p{Nd}$",
            "^[😀-🙏]$",
            "^[\u{d7ff}-\u{e000}]$",
            "^[^\t\n\r -~]$",
            "^.$",
        ] {
            let values = examples(pattern, "ms");
            assert!(!values.is_empty(), "{pattern}");
            for value in values {
                let xml = format!("<a>{}</a>", schematron_core::xml::escape_text(&value));
                schematron_core::Document::from_str(&xml).unwrap();
            }
        }
    }
}
