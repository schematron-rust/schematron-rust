//! Regression tests for the XPath findings of the 31 December 2026 audit.
//! Test names carry the finding's number in `docs/audits/2026-12-31.md`.
//! Expected values were compared with Saxon-HE 12.7.

use schematron_core::xpath::{
    check_function, check_regex, evaluate, parse, EvalContext, Namespaces, Variables, XPathVersion,
};
use schematron_core::{Document, Schema, ValidateOptions};

fn schema(binding: &str, test: &str) -> Schema {
    // Not escaped, so that a test can write `&#10;` for a newline.
    Schema::from_str(&format!(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="{binding}">
             <pattern><rule context="r"><assert test="{test}">failed</assert></rule></pattern>
           </schema>"#
    ))
    .unwrap_or_else(|error| panic!("{test}: {error}"))
}

/// Whether the assertion holds, or the evaluation error.
fn outcome_on(binding: &str, test: &str, xml: &str) -> Result<bool, String> {
    schema(binding, test)
        .validate(&Document::from_str(xml).unwrap())
        .map(|report| report.is_valid())
        .map_err(|error| error.to_string())
}

#[track_caller]
fn all_hold(tests: &[&str]) {
    for binding in ["xslt2", "xslt3"] {
        for test in tests {
            assert_eq!(
                outcome_on(binding, test, "<r/>"),
                Ok(true),
                "{binding}: {test}"
            );
        }
    }
}

#[track_caller]
fn all_fail_with(tests: &[&str], xml: &str, code: &str) {
    for binding in ["xslt2", "xslt3"] {
        for test in tests {
            let error = outcome_on(binding, test, xml).expect_err(test);
            assert!(error.contains(code), "{binding}: {test}: {error}");
        }
    }
}

// --- B03 ---

#[test]
fn b03_a_missing_pattern_or_flags_argument_is_a_type_error_not_an_empty_string() {
    all_fail_with(
        &[
            "matches(@v, @pattern)",
            "matches(@v, ())",
            "matches(@v, 'x', @flags)",
            "replace(@v, @pattern, 'x') = 'junk'",
            "replace(@v, 'j', @with) = 'unk'",
            "replace(@v, 'j', 'x', @flags) = 'xunk'",
            "count(tokenize(@v, @pattern)) = 1",
            "count(tokenize(@v, 'j', ())) = 2",
        ],
        r#"<r v="junk"/>"#,
        "XPTY0004",
    );
}

#[test]
fn b03_an_empty_input_and_an_empty_pattern_string_are_still_allowed() {
    all_hold(&[
        "not(matches(@missing, 'x'))",
        "matches(@missing, '^$')",
        "matches('junk', '')",
        "replace(@missing, 'x', 'y') = ''",
        "replace('junk', 'j', '') = 'unk'",
        "count(tokenize(@missing, 'x')) = 0",
        "matches('junk', 'JUNK', 'i') and matches('junk', 'junk', '')",
    ]);
}

// --- B04 ---

#[test]
fn b04_the_i_flag_leaves_categories_alone() {
    all_hold(&[
        r"not(matches('abc', '^\p{Lu}+$', 'i'))",
        r"replace('aBc', '\p{Lu}', '_', 'i') = 'a_c'",
        r"replace('aBc', '\P{Lu}', '_', 'i') = '_B_'",
        r"not(matches('abc', '^[\p{Lu}]+$', 'i'))",
        r"matches('abc', '^[^\p{Lu}]+$', 'i')",
        r"not(matches('ABC', '^[^\p{Lu}]+$', 'i'))",
        // A combining mark that folds to a letter stays the only mark.
        r"not(matches('&#921;', '\p{M}', 'i'))",
        // Categories and cased letters in one class: only the letters fold.
        r"replace('aBc-X', '[\p{Lu}x]', '_', 'i') = 'a_c-_'",
        r"replace('aBc-X', '[x\p{Lu}]{1}', '_', 'i') = 'a_c-_'",
        r"replace('aZb1', '[\p{Lu}a-b]', '_', 'i') = '___1'",
        // Nothing here has a case, so a negation or subtraction is exact.
        r"replace('aB 1.', '[^\p{L}0-9 ]', '_', 'i') = 'aB 1_'",
        r"replace('a1-2', '[\p{Nd}-[1]]', '_', 'i') = 'a1-_'",
        r"replace('aB1', '[^\p{Lu}\d]', '_', 'i') = '_B1'",
        // Literals outside classes and classes without a category still fold.
        r"matches('ABC', '^a\p{Ll}*[c]$', 'i') = false()",
        r"matches('AbC', '^a\p{Ll}[c]$', 'i')",
    ]);
}

#[test]
fn b04_the_i_flag_folds_the_letters_of_a_negated_or_subtracted_class() {
    all_hold(&[
        // Neither case of an excluded letter, and no uppercase at all.
        r"replace('aAbB1', '[^\p{Lu}a]', '_', 'i') = 'aA_B_'",
        r"replace('aAbB1', '[\p{L}-[a]]', '_', 'i') = 'aA__1'",
        r"replace('aAbB1', '[a-z-[\p{Lu}]]', '_', 'i') = '_A_B1'",
        r"replace('qQrR5', '[^0-9-[\p{Lu}-[q]]]', '_', 'i') = '___R5'",
        r"matches('bcd', '^[\p{L}-[aeiou]]+$', 'i')",
        r"not(matches('bcE', '^[\p{L}-[aeiou]]+$', 'i'))",
        r"matches('Q', '^[a-z-[\p{Nd}]]$', 'i')",
        r"matches('Q', '^[^\p{Nd}a-p]$', 'i')",
        r"not(matches('P', '^[^\p{Nd}a-p]$', 'i'))",
        // The Kelvin sign is a case of k.
        r"not(matches('&#8490;', '^[^\p{Nd}k]$', 'i'))",
    ]);
}

#[test]
fn b04_a_reversed_range_is_still_an_error_under_the_i_flag() {
    for pattern in [r"[z-a\p{L}]", r"[\p{L}-[z-a]]", r"[z-a]"] {
        let error = check_regex(pattern, Some("i")).expect_err(pattern);
        assert!(error.starts_with("FORX0002"), "{pattern}: {error}");
    }
}

// --- B05 ---

#[test]
fn b05_deep_equal_keeps_text_split_by_a_comment_or_instruction_apart() {
    for node in ["<!--c-->", "<?p d?>"] {
        let split = format!("<r><a>x{node}y</a><b><a>xy</a></b></r>");
        let same = format!("<r><a>x{node}y</a><b><a>x<!--other-->y</a></b></r>");
        let ignored = format!("<r><a>xy{node}</a><b><a>{node}xy</a></b></r>");
        for binding in ["xslt2", "xslt3"] {
            let test = "deep-equal(a, b/a)";
            assert_eq!(outcome_on(binding, test, &split), Ok(false), "{split}");
            assert_eq!(outcome_on(binding, test, &same), Ok(true), "{same}");
            assert_eq!(outcome_on(binding, test, &ignored), Ok(true), "{ignored}");
        }
    }
    // CDATA and character references are not nodes of their own.
    assert_eq!(
        outcome_on(
            "xslt2",
            "deep-equal(a, b/a)",
            "<r><a>x<![CDATA[y]]>&#122;</a><b><a>xyz</a></b></r>"
        ),
        Ok(true)
    );
}

// --- B13 ---

#[test]
fn b13_multiline_anchors_do_not_start_a_line_after_the_final_newline() {
    all_hold(&[
        "not(matches('a&#10;', '^$', 'm'))",
        "not(matches('a&#10;', 'x*^$', 'm'))",
        "matches('a&#10;&#10;', '^$', 'm')",
        "matches('&#10;', '^$', 'm')",
        "matches('', '^$', 'm')",
        "matches('a&#10;b', '^b$', 'm')",
        "matches('a&#10;', 'a&#10;$', 'm')",
        "matches('a&#10;', '^a$', 'm')",
    ]);
}

#[test]
fn b13_range_bounds_that_are_not_integers_are_a_type_error() {
    all_fail_with(
        &[
            "count(1 to 5 div 2) = 2",
            "count(1.5 to 3) = 2",
            "count(1 to xs:double('2.5')) = 2",
            "count(() to 2.5) = 0",
            "count(1 to @n) = 2",
        ],
        r#"<r n="2.5"/>"#,
        "XPTY0004",
    );
    all_hold(&["count(1 to 4 div 2) = 2", "count(1e0 to 2.0) = 2"]);
}

#[test]
fn b13_sum_takes_the_value_of_an_empty_sequence() {
    all_hold(&[
        "sum((), 0) = 0",
        "sum((), 'none') = 'none'",
        "count(sum((), ())) = 0",
        "sum((1, 2), 10) = 3",
        "sum(missing, 0.5) instance of xs:decimal",
    ]);
    all_fail_with(&["sum((), (1, 2)) = 0"], "<r/>", "XPTY0004");
    assert!(check_function("sum", 2, XPathVersion::V2).is_ok());
    assert!(check_function("sum", 2, XPathVersion::V1).is_err());
    assert!(check_function("sum", 3, XPathVersion::V2).is_err());
}

#[test]
fn b13_a_large_bounded_repetition_of_word_characters_compiles() {
    check_regex(r"^\w{1,1000}$", None).unwrap();
    let thousand = "é".repeat(1000);
    let test = format!(r"matches('{thousand}', '^\w{{1,1000}}$')");
    all_hold(&[&test]);
    // The limit still exists, and the error says what hit it.
    let error = check_regex(r"^\w{100000}$", None).unwrap_err();
    assert!(error.starts_with("FORX0002"), "{error}");
    assert!(error.contains("size limit"), "{error}");
}

#[test]
fn b13_the_current_date_and_time_are_in_the_implicit_timezone() {
    let document = Document::from_str("<r/>").unwrap();
    let variables = Variables::new();
    let namespaces = Namespaces::new();
    let value = |expression: &str, zone: i32| {
        let context = EvalContext::new(&document, document.root(), &variables, &namespaces)
            .with_version(XPathVersion::V2)
            // 1970-01-01T02:30:15Z
            .with_current_time(9015.0)
            .with_implicit_timezone(zone);
        evaluate(&parse(expression).unwrap(), &context)
            .unwrap()
            .to_xpath_string(&document)
    };
    assert_eq!(value("string(current-date())", 0), "1970-01-01Z");
    assert_eq!(value("string(current-date())", -300), "1969-12-31-05:00");
    assert_eq!(value("string(current-time())", -300), "21:30:15-05:00");
    assert_eq!(
        value("string(current-dateTime())", 330),
        "1970-01-01T08:00:15+05:30"
    );

    // The same through a validation run.
    let options = ValidateOptions::new()
        .with_current_time(9015.0)
        .with_implicit_timezone(-300);
    let report = schema("xslt2", "string(current-date()) = '1969-12-31-05:00'")
        .validate_with(&document, &options)
        .unwrap();
    assert!(report.is_valid());
}

#[test]
fn b13_the_xpath_three_spec_lists_what_is_missing() {
    let spec = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../schematron/spec/xpath3/index.md"
    ))
    .unwrap();
    assert!(!spec.contains("No gap remains open"));
    let (_, gaps) = spec.split_once("## What is not implemented").unwrap();
    let (gaps, _) = gaps.split_once("\n## ").unwrap();
    let names: Vec<&str> = gaps
        .lines()
        .filter_map(|line| line.strip_prefix("| ")?.split_once(" |"))
        .flat_map(|(cell, _)| cell.split('`'))
        .filter_map(|part| part.strip_suffix("()"))
        .collect();
    for required in ["path", "format-integer", "parse-xml"] {
        assert!(names.contains(&required), "{required} is not listed");
    }
    for name in names {
        for arity in 0..=5 {
            assert!(
                check_function(name, arity, XPathVersion::V3).is_err(),
                "{name}#{arity} is listed as missing but is implemented"
            );
        }
    }
    assert!(gaps.contains("`q` flag"));
    assert!(check_regex(".", Some("q")).is_err());
}
