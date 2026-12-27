//! Regression tests for the 2026-12-07 audit and the 0.20.0 review. The task
//! numbers (C01–C14, R01–R07, G04, G05) are those in the repository's
//! `tasks.md`.

use std::io::Read;
use std::sync::Arc;

use schematron_core::schema::MemoryResolver;
use schematron_core::xml::Document;
use schematron_core::{Schema, SchemaOptions, ValidateOptions};

const SCH: &str = "http://purl.oclc.org/dsdl/schematron";

/// A schema under `binding` holding `body`.
fn schema_source(binding: &str, body: &str) -> String {
    format!(r#"<schema xmlns="{SCH}" queryBinding="{binding}">{body}</schema>"#)
}

/// One assertion on the document element.
fn one_assert(binding: &str, test: &str) -> String {
    schema_source(
        binding,
        &format!(
            r#"<pattern><rule context="/*"><assert test="{test}">no</assert></rule></pattern>"#
        ),
    )
}

/// Whether `test` holds on `xml`, or the error compiling or running it.
fn outcome(binding: &str, test: &str, xml: &str) -> Result<bool, String> {
    let schema = Schema::from_str(&one_assert(binding, test)).map_err(|e| e.to_string())?;
    let document = Document::from_str(xml).unwrap();
    schema
        .validate(&document)
        .map(|report| report.is_valid())
        .map_err(|e| e.to_string())
}

#[track_caller]
fn all_hold(binding: &str, tests: &[&str], xml: &str) {
    let failed: Vec<_> = tests
        .iter()
        .map(|test| (test, outcome(binding, test, xml)))
        .filter(|(_, result)| *result != Ok(true))
        .collect();
    assert!(failed.is_empty(), "did not hold: {failed:#?}");
}

/// The error for each test, which must not compile or must not run.
#[track_caller]
fn all_fail(binding: &str, tests: &[&str], xml: &str, expected: &str) {
    for test in tests {
        match outcome(binding, test, xml) {
            Err(error) => assert!(error.contains(expected), "{test}: {error}"),
            Ok(valid) => panic!("{test} was accepted and gave valid = {valid}"),
        }
    }
}

fn compile_error(source: &str) -> String {
    Schema::from_str(source)
        .map_or_else(|error| error.to_string(), |_| panic!("compiled: {source}"))
}

/// A scratch directory holding `files`, removed on drop.
struct Files(std::path::PathBuf);

impl Files {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let root = std::env::temp_dir().join(format!(
            "schematron-audit-1207-{name}-{}",
            std::process::id()
        ));
        for (path, body) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        }
        Self(root)
    }

    /// The failure messages from validating `in.xml`, read from disk.
    fn findings(&self, source: &str, options: &ValidateOptions) -> Result<Vec<String>, String> {
        let schema = Schema::from_str(source).map_err(|e| e.to_string())?;
        let document = Document::from_path(self.0.join("in.xml")).map_err(|e| e.to_string())?;
        let report = schema
            .validate_with(&document, options)
            .map_err(|e| e.to_string())?;
        Ok(report
            .failures()
            .map(|failure| failure.text.clone())
            .collect())
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn utf16(text: &str, big_endian: bool) -> Vec<u8> {
    let mut out = if big_endian {
        vec![0xFE, 0xFF]
    } else {
        vec![0xFF, 0xFE]
    };
    for unit in text.encode_utf16() {
        out.extend(if big_endian {
            unit.to_be_bytes()
        } else {
            unit.to_le_bytes()
        });
    }
    out
}

#[test]
fn a_second_utf16_bom_cannot_hide_an_encoding_mismatch() {
    for big_endian in [false, true] {
        for body in ["<r/>", "<?xml version='1.0' encoding='UTF-8'?><r/>"] {
            let bytes = utf16(&format!("\u{feff}{body}"), big_endian);
            let error = Document::from_bytes(&bytes).unwrap_err();
            assert!(error.to_string().contains("duplicate UTF-16"), "{error}");
        }
        Document::from_bytes(&utf16("<r>\u{feff}</r>", big_endian)).unwrap();
    }
}

#[test]
fn c01_a_declared_encoding_must_match_the_bytes() {
    // The audit's two probes: UTF-8 bytes declared as something else.
    for declared in ["UTF-16", "ISO-8859-1", "UTF-16LE"] {
        let xml = format!(r#"<?xml version="1.0" encoding="{declared}"?><r>é</r>"#);
        let error = Document::from_bytes(xml.as_bytes())
            .unwrap_err()
            .to_string();
        assert!(error.contains(declared), "{declared}: {error}");
        // The streaming reader reads raw UTF-8 too.
        let schema = Schema::from_str(&one_assert("xslt2", "true()")).unwrap();
        assert!(schema
            .validate_streaming(xml.as_bytes(), &ValidateOptions::default())
            .is_err());
    }
    // A string has already been decoded, so only a non-Unicode label is wrong.
    assert!(Document::from_str(r#"<?xml version="1.0" encoding="ISO-8859-1"?><r/>"#).is_err());
    Document::from_str(r#"<?xml version="1.0" encoding="UTF-16"?><r/>"#).unwrap();

    // Controls: a declaration that matches, a BOM that matches, and none.
    let schema = Schema::from_str(&one_assert("xslt2", ". = 'é'")).unwrap();
    for bytes in [
        r#"<?xml version="1.0" encoding="utf-8"?><r>é</r>"#.as_bytes().to_vec(),
        utf16(r#"<?xml version="1.0" encoding="UTF-16"?><r>é</r>"#, false),
        utf16(
            r#"<?xml version="1.0" encoding="UTF-16LE"?><r>é</r>"#,
            false,
        ),
        utf16(r#"<?xml version="1.0" encoding="UTF-16BE"?><r>é</r>"#, true),
        utf16("<r>é</r>", true),
        b"<?xml-stylesheet href='s.xsl'?><r>\xC3\xA9</r>".to_vec(),
    ] {
        let document = Document::from_bytes(&bytes).unwrap();
        assert!(schema.validate(&document).unwrap().is_valid());
    }
    // A UTF-8 byte-order mark, a processing instruction that is not a
    // declaration, and a declaration that never ends.
    Document::from_bytes(b"\xEF\xBB\xBF<?xml version='1.0' encoding='UTF-8'?><r/>").unwrap();
    Document::from_bytes(b"<?xml-model href='m'?><r/>").unwrap();
    Document::from_bytes(b"<?pi data?><r/>").unwrap();
    assert!(Document::from_bytes(b"<?xml version='1.0'").is_err());
    // A UTF-16 BOM with the other byte order's label, or a UTF-8 label.
    for (label, big_endian) in [("UTF-16BE", false), ("UTF-16LE", true), ("UTF-8", false)] {
        let bytes = utf16(
            &format!(r#"<?xml version="1.0" encoding="{label}"?><r/>"#),
            big_endian,
        );
        assert!(Document::from_bytes(&bytes).is_err(), "{label}");
    }
}

#[test]
fn c02_regex_class_subtraction_and_xml_whitespace() {
    all_hold(
        "xslt2",
        &[
            "not(matches('a', '^[a-z-[aeiou]]$'))",
            "matches('b', '^[a-z-[aeiou]]$')",
            "not(matches('b', '^[^a-z-[aeiou]]$'))",
            "matches('1', '^[^a-z-[aeiou]]$')",
            "matches('e', '^[a-z-[a-f-[e]]]$')",
            "not(matches('b', '^[a-z-[a-f-[e]]]$'))",
            "matches('-', '^[a-]$')",
            "matches('-', '^[a--[a]]$')",
            "matches('&amp;&amp;', '^[&amp;&amp;]+$')",
            "matches('~', '^[~~]$')",
            r"matches(']', '^[\]]$')",
            r"matches(' ', '^\s$')",
            r"not(matches('&#xA0;', '^\s$'))",
            r"matches('&#xA0;', '^\S$')",
            r"not(matches('&#xA0;', '^[\s]$'))",
            r"matches('&#xA0;', '^[\S]$')",
            r"matches('a b', '^[a\s]+b$')",
            "matches('b', ' ^ [a-z-[aeiou]] $ ', 'x')",
            "not(matches('a', ' ^ [a-z-[aeiou]] $ ', 'x'))",
            "matches('b ', '^[a-z -[aeiou]]+$', 'x')",
            r"matches('^', '^[\^]$')",
            "matches('b', ' ^ [^ a] $ ', 'x')",
            "not(matches('a', ' ^ [^ a] $ ', 'x'))",
        ],
        "<r/>",
    );
}

#[test]
fn c02_unsupported_class_syntax_is_refused() {
    for pattern in [
        "[]", "[^]", "[-[a]]", "[a-[b]c]", "[a[b]]", "[a-\\s]", "[\\s-z]", "[a-z", "[a-z-[b",
        "[a\\", "a\\",
    ] {
        let test = format!("matches('a', '{pattern}')");
        let error = compile_error(&one_assert("xslt2", &test));
        assert!(error.contains("FORX0002"), "{pattern}: {error}");
        // The same pattern, built at run time, is refused at run time.
        let test = format!("matches('a', concat('{pattern}', ''))");
        let error = outcome("xslt2", &test, "<r/>").unwrap_err();
        assert!(error.contains("FORX0002"), "{pattern}: {error}");
    }
}

#[test]
fn c03_every_spelling_of_document_loads_the_file() {
    let files = Files::new(
        "c03",
        &[
            ("in.xml", "<r/>"),
            ("other.xml", "<prices><price>5</price></prices>"),
        ],
    );
    for lookup in [
        "document('other.xml')",
        "function-lookup('document', 1)('other.xml')",
        "function-lookup#2('document', 1)('other.xml')",
    ] {
        let source = one_assert("xslt3", &format!("not({lookup}/prices/price)"));
        assert_eq!(
            files.findings(&source, &ValidateOptions::default()),
            Ok(vec!["no".to_string()]),
            "{lookup}"
        );
    }
}

#[test]
fn c04_an_operator_name_after_a_wildcard_is_an_operator() {
    let xml = r#"<r id="r"><v>5</v></r>"#;
    all_hold(
        "xslt",
        &["* and @id", "* * 2 = 10", "(*) and @id", "not(* and @x)"],
        xml,
    );
    all_hold(
        "xslt2",
        &["* * 2 = 10", "* or false()", "* div 5 = 1", "* mod 2 = 1"],
        xml,
    );
    // A name test that happens to be spelled like an operator still works.
    all_hold(
        "xslt",
        &["count(and) = 1", "count(*/and) = 0"],
        "<r><and/></r>",
    );
}

#[test]
fn c05_the_failure_cap_wins_over_discovering_a_missing_document() {
    let files = Files::new("c05", &[("in.xml", "<r/>"), ("present.xml", "<p/>")]);
    let pattern = |test: &str| {
        format!(
            r#"<pattern><rule context="r"><assert test="{test}">{test}</assert></rule></pattern>"#
        )
    };
    let capped = ValidateOptions::new().with_max_failures(1);
    // The cap is reached before the missing document matters.
    let source = schema_source(
        "xslt2",
        &format!(
            "{}{}",
            pattern("false()"),
            pattern("document('absent.xml')")
        ),
    );
    assert_eq!(
        files.findings(&source, &capped),
        Ok(vec!["false()".to_string()])
    );
    // Without the cap, the missing document is still an error.
    let error = files
        .findings(&source, &ValidateOptions::new())
        .unwrap_err();
    assert!(error.contains("absent.xml"), "{error}");
    // A failure that only came from a document not yet loaded is retried.
    let source = schema_source(
        "xslt2",
        &format!(
            "{}{}",
            pattern("exists(document('present.xml')/p)"),
            pattern("false()")
        ),
    );
    assert_eq!(
        files.findings(&source, &capped),
        Ok(vec!["false()".to_string()])
    );
}

#[test]
fn c06_temporal_values_keep_sub_microsecond_precision() {
    let midnight = "xs:dateTime('2026-12-07T00:00:00Z')";
    let later = "xs:dateTime('2026-12-07T00:00:00.0000001Z')";
    let epoch = "xs:dateTime('1970-01-01T00:00:00Z')";
    let epoch_later = "xs:dateTime('1970-01-01T00:00:00.0000001Z')";
    let step = "xs:dayTimeDuration('PT0.0000001S')";
    all_hold(
        "xslt2",
        &[
            &format!("{midnight} ne {later}"),
            &format!("{midnight} lt {later}"),
            &format!("not({midnight} = {later})"),
            &format!("{epoch} lt {epoch_later}"),
            &format!("count(distinct-values(({midnight}, {later}))) = 2"),
            &format!("count(distinct-values(({midnight}, {midnight}))) = 1"),
            &format!("string({later}) = '2026-12-07T00:00:00.0000001Z'"),
            &format!("string({midnight}) = '2026-12-07T00:00:00Z'"),
            &format!("{later} - {midnight} = {step}"),
            &format!("string({step}) = 'PT0.0000001S'"),
            &format!("{midnight} + {step} = {later}"),
            &format!("{later} - {step} = {midnight}"),
            &format!(
                "string(adjust-dateTime-to-timezone({later}, xs:dayTimeDuration('PT1H'))) = '2026-12-07T01:00:00.0000001+01:00'"
            ),
            "string(xs:time('23:59:59.5') + xs:dayTimeDuration('PT0.5S')) = '00:00:00'",
            "string(xs:dateTime('2026-12-31T23:59:59.75') + xs:dayTimeDuration('PT0.25S')) = '2027-01-01T00:00:00'",
            "string(xs:dateTime('2026-01-01T00:00:00') - xs:dayTimeDuration('PT0.25S')) = '2025-12-31T23:59:59.75'",
            "string(xs:date('2026-12-07') + xs:dayTimeDuration('PT36H')) = '2026-12-08'",
            "string(xs:dayTimeDuration('PT90S')) = 'PT1M30S'",
            "string(xs:dayTimeDuration('PT1.5S')) = 'PT1.5S'",
        ],
        "<r/>",
    );
    // A difference too large to hold exactly is an error, not a rounded value.
    all_fail(
        "xslt2",
        &["exists(xs:dateTime('999999999999-01-01T00:00:00Z') - xs:dateTime('2000-01-01T00:00:00Z'))"],
        "<r/>",
        "",
    );
}

#[test]
fn c07_node_steps_need_a_node_under_the_simple_map() {
    let xml = r#"<r id="r"><v/></r>"#;
    let key = r#"<key name="k" match="r" use="@id"/>"#;
    for (test, code) in [
        ("exists(1 ! /r)", "XPTY0020"),
        ("exists(1 ! //v)", "XPTY0020"),
        ("exists(1 ! self::node())", "XPTY0020"),
        ("exists(1 ! v)", "XPTY0020"),
        ("exists(1 ! ..)", "XPTY0020"),
        ("exists(1 ! @id)", "XPTY0020"),
        ("exists(1 ! id('r'))", "XPTY0004"),
        ("exists(1 ! key('k', 'r'))", "XTDE1270"),
    ] {
        let source = schema_source(
            "xslt3",
            &format!(
                r#"{key}<pattern><rule context="/*"><assert test="{test}">no</assert></rule></pattern>"#
            ),
        );
        let schema = Schema::from_str(&source).unwrap();
        let error = schema
            .validate(&Document::from_str(xml).unwrap())
            .unwrap_err()
            .to_string();
        assert!(error.contains(code), "{test}: {error}");
    }
    all_hold(
        "xslt3",
        &[
            "(1 ! .) = 1",
            "deep-equal((1, 2) ! (. * 2), (2, 4))",
            "count((1, 2, 3) ! .[. gt 1]) = 2",
            "exists(/r ! id('r'))",
            "count(. ! v) = 1",
        ],
        xml,
    );
}

#[test]
fn c08_a_function_item_is_not_atomized() {
    let f = "function($x) { $x }";
    let refused: Vec<String> = [
        format!("contains('abc', {f})"),
        format!("contains({f}, 'a')"),
        format!("string-join((1, 2), {f}) = '12'"),
        format!("string-join(({f}, 1), '') = '1'"),
        format!("-({f}) = 0"),
        format!("{f} + 1 = 1"),
        format!("1 * {f} = 1"),
        format!("count(1 to {f}) = 0"),
        format!("count({f} to 2) = 0"),
        format!("concat('a', {f}) = 'a'"),
        format!("upper-case({f}) = ''"),
        format!("number({f}) = 0"),
        format!("sum(({f}, 1)) = 1"),
        format!("index-of((1, 2), {f})"),
        format!("data({f})"),
        format!("distinct-values({f})"),
        format!("exists(function-lookup({f}, 1))"),
    ]
    .to_vec();
    all_fail(
        "xslt3",
        &refused.iter().map(String::as_str).collect::<Vec<_>>(),
        "<r/>",
        "function item",
    );
    // Functions that only count or move items still take one.
    all_hold(
        "xslt3",
        &[
            &format!("count(({f}, 1)) = 2"),
            &format!("exists(subsequence(({f}, 1), 1, 1))"),
            &format!("count(remove(({f}, 1), 2)) = 1"),
            &format!("count(insert-before((1, 2), 2, {f})) = 3"),
            &format!("count(reverse(({f}, 1))) = 2"),
            &format!("function-arity({f}) = 1"),
        ],
        "<r/>",
    );
    // A pattern's documents are atomized too.
    let source = schema_source(
        "xslt3",
        &format!(
            r#"<pattern documents="{f}"><rule context="r"><assert test="true()">m</assert></rule></pattern>"#
        ),
    );
    let error = Schema::from_str(&source)
        .unwrap()
        .validate(&Document::from_str("<r/>").unwrap())
        .unwrap_err()
        .to_string();
    assert!(error.contains("FOTY0013"), "{error}");

    let distinct_error = Schema::from_str(&one_assert(
        "xslt3",
        &format!("exists(distinct-values({f}))"),
    ))
    .unwrap()
    .validate(&Document::from_str("<r/>").unwrap())
    .unwrap_err()
    .to_string();
    assert!(distinct_error.contains("FOTY0013"), "{distinct_error}");
    assert!(distinct_error.contains("function item"), "{distinct_error}");
}

#[test]
fn c09_range_endpoints_compare_exactly_before_narrowing() {
    all_hold(
        "xslt2",
        &[
            "empty(-9223372036854775808 to -9223372036854775809)",
            "empty(9223372036854775808 to 9223372036854775807)",
            "empty(9223372036854775809 to 9223372036854775808)",
            "empty(9223372036854775808 to xs:double(1))",
            "empty(xs:double(1) to -9223372036854775809)",
            "empty(xs:double('1e19') to xs:double(1))",
            "empty(xs:double(1) to -xs:double('1e19'))",
            "empty(xs:double('1e19') to -xs:double('1e19'))",
            "empty(9223372036854775808 to -xs:double('1e19'))",
            "count(-9223372036854775808 to -9223372036854775807) = 2",
            "count(9223372036854775806 to 9223372036854775807) = 2",
            "count(xs:double(1) to 3) = 3",
            "count(1.9 to 3.2) = 3",
        ],
        "<r/>",
    );
    all_fail(
        "xslt2",
        &[
            "count(-9223372036854775809 to -9223372036854775808) = 2",
            "count(9223372036854775807 to 9223372036854775808) = 2",
            "count(-xs:double('1e19') to 1) = 0",
            "count(1 to xs:double('1e19')) = 0",
            "count(-xs:double('1e19') to xs:double('1e19')) = 0",
            "count(-9223372036854775809 to xs:double(1)) = 0",
        ],
        "<r/>",
        "outside the exact integer range",
    );
    let error = outcome("xslt2", "count(xs:double(1) to 5000000) = 0", "<r/>").unwrap_err();
    assert!(error.contains("range"), "{error}");
    all_fail(
        "xslt2",
        &["count('a' to 1) = 0", "count(1 to xs:double('NaN')) = 0"],
        "<r/>",
        "must be numbers",
    );
}

#[test]
fn c10_xpath_names_follow_the_xml_name_productions() {
    // U+00D7 is not a name character; U+00B7 is one, after the first.
    let error = compile_error(&schema_source(
        "xslt2",
        r#"<pattern><rule context="pay×ment"><assert test="false()">m</assert></rule></pattern>"#,
    ));
    assert!(error.contains('×'), "{error}");
    all_hold(
        "xslt2",
        &[
            "count(café) = 1",
            "count(données·x) = 0",
            "count(_é.1-x) = 0",
        ],
        "<r><café/></r>",
    );
    all_hold("xslt3", &["count(Q{}café) = 1"], "<r><café/></r>");
    let abstract_rule = |params: &str, context: &str, test: &str| {
        schema_source(
            "xslt2",
            &format!(
                r#"<pattern abstract="true" id="a">
                     <rule context="{context}"><assert test="{test}">fired</assert></rule>
                   </pattern>
                   <pattern is-a="a">{params}</pattern>"#
            ),
        )
    };
    let fired = |source: &str, xml: &str| {
        Schema::from_str(source)
            .unwrap()
            .validate(&Document::from_str(xml).unwrap())
            .unwrap()
            .failures()
            .count()
    };
    // A legal parameter name with U+00B7, and prefixed ones.
    let source = abstract_rule(r#"<param name="a·b" value="r"/>"#, "$a·b", "false()");
    assert_eq!(fired(&source, "<r/>"), 1);
    let source = abstract_rule(r#"<param name="p:x" value="r"/>"#, "$p:x", "false()");
    assert_eq!(fired(&source, "<r/>"), 1);
    let source = abstract_rule(
        r#"<param name="p:xy" value="false()"/>"#,
        "r",
        "$p:xy and true()",
    );
    assert_eq!(fired(&source, "<r/>"), 1);
    // A colon not followed by a name is not part of the parameter, and a
    // lone dollar sign is left alone.
    let source = abstract_rule(
        r#"<param name="p" value="'$'"/>"#,
        "r",
        "concat($p, ':') != '$:'",
    );
    assert_eq!(fired(&source, "<r/>"), 1);
    let source = abstract_rule(
        r#"<param name="p" value="r"/>"#,
        "$p",
        "concat($p:1, '') = ''",
    );
    assert!(Schema::from_str(&source).is_err());
}

fn key_lint(test: &str) -> bool {
    let source = schema_source(
        "xslt3",
        &format!(
            r#"<key name="k" match="r" use="@id"/>
               <pattern><rule context="r"><assert test="{test}">m</assert></rule></pattern>"#
        ),
    );
    Schema::from_str(&source)
        .unwrap()
        .lint()
        .iter()
        .any(|lint| lint.kind.as_str() == "unreferenced-key")
}

#[test]
fn c11_a_dynamic_key_lookup_counts_as_using_the_key() {
    for test in [
        "key('k', @id)",
        "function-lookup('key', 2)('k', @id)",
        "function-lookup#2('key', 2)('k', @id)",
        "key#2('k', @id)",
        "key#2(string(@name), @id)",
        "function-lookup(string(@name), 2)('k', @id)",
        "exists(function-lookup('key', 2))",
        "exists(function-lookup(string(@f), 2))",
        "function-lookup('concat', 2)('a', key('k', @id))",
        "exists(function-lookup('concat', key('k', @id)))",
        "exists(key#2)",
    ] {
        assert!(!key_lint(test), "{test}");
    }
    // Controls: nothing that can reach this key.
    for test in [
        "@id",
        "function-lookup('key', 2)('other', @id)",
        "key#2('other', @id)",
        "function-lookup('concat', 2)('a', 'b')",
        "exists(function-lookup('concat', 2))",
    ] {
        assert!(key_lint(test), "{test}");
    }
}

#[test]
fn c12_unknown_schematron_children_are_refused() {
    let good = r#"<pattern><rule context="r"><assert test="true()">m</assert></rule></pattern>"#;
    let bad = "<unrecognised/>";
    for (body, container) in [
        (
            format!("{good}<diagnostics>{bad}</diagnostics>"),
            "diagnostics",
        ),
        (
            format!("{good}<properties>{bad}</properties>"),
            "properties",
        ),
        (format!("<title>T {bad}</title>{good}"), "title"),
        (format!("<title><dir>{bad}</dir></title>{good}"), "title"),
        (format!("<title><emph>{bad}</emph></title>{good}"), "title"),
        (
            format!(
                r#"<pattern><title>{bad}</title><rule context="r"><assert test="true()">m</assert></rule></pattern>"#
            ),
            "title",
        ),
        (
            format!(r#"<ns prefix="p" uri="urn:p">{bad}</ns>{good}"#),
            "ns",
        ),
        (
            format!(r#"<key name="k" match="r" use="@id">{bad}</key>{good}"#),
            "key",
        ),
        (
            format!(r#"<let name="v" value="1">{bad}</let>{good}"#),
            "let",
        ),
        (
            format!(
                r#"<phase id="x"><active pattern="p">{bad}</active></phase><pattern id="p"><rule context="r"><assert test="true()">m</assert></rule></pattern>"#
            ),
            "active",
        ),
        (
            format!(
                r#"<pattern abstract="true" id="a"><rule context="$c"><assert test="true()">m</assert></rule></pattern><pattern is-a="a"><param name="c" value="r">{bad}</param></pattern>"#
            ),
            "param",
        ),
        (
            format!(
                r#"<pattern><rule abstract="true" id="m"><assert test="true()">m</assert></rule><rule context="r"><extends rule="m">{bad}</extends></rule></pattern>"#
            ),
            "extends",
        ),
        (
            format!(
                r#"<pattern><rule context="r"><assert test="false()">a <value-of select="1">{bad}</value-of></assert></rule></pattern>"#
            ),
            "value-of",
        ),
        (
            format!(
                r#"<pattern><rule context="r"><assert test="false()">a <name>{bad}</name></assert></rule></pattern>"#
            ),
            "name",
        ),
    ] {
        let error = compile_error(&schema_source("xslt", &body));
        assert!(
            error.contains(&format!("inside <{container}>")),
            "{body}: {error}"
        );
    }
    // Foreign elements are annotations, and a title may hold dir.
    for body in [
        format!(r#"{good}<diagnostics><h:note xmlns:h="urn:h"/></diagnostics>"#),
        format!(r#"{good}<properties><h:note xmlns:h="urn:h"/></properties>"#),
        format!(
            r#"<title>T <dir value="ltr">x <dir>y</dir></dir> <h:b xmlns:h="urn:h"/></title>{good}"#
        ),
        format!(r#"<ns prefix="p" uri="urn:p"><h:note xmlns:h="urn:h"/></ns>{good}"#),
    ] {
        Schema::from_str(&schema_source("xslt", &body)).unwrap_or_else(|e| panic!("{body}: {e}"));
    }
}

#[test]
fn c13_doubled_quotes_escape_a_delimiter_from_xpath_two() {
    all_hold(
        "xslt2",
        &[
            "string-length('a''b') = 3",
            "'It''s' = concat('It', &quot;'&quot;, 's')",
            "&quot;Bob&quot;&quot;s&quot; = 'Bob&quot;s'",
            "'''' = &quot;'&quot;",
            "string-length('') = 0",
        ],
        "<r/>",
    );
    let error = compile_error(&one_assert("xslt", "string-length('a''b') = 3"));
    assert!(error.contains("doubled quote"), "{error}");
}

#[test]
fn c14_inline_function_parameters_must_differ() {
    let error = compile_error(&one_assert("xslt3", "function($x, $x) { $x }(1, 2) eq 2"));
    assert!(error.contains("XQST0039"), "{error}");
    assert!(error.contains("$x"), "{error}");
    all_hold("xslt3", &["function($x, $y) { $y }(1, 2) eq 2"], "<r/>");
}

#[test]
fn r01_sequence_building_functions_keep_the_limits() {
    all_fail(
        "xslt2",
        &["count(insert-before(1 to 1000000, 1, 0)) = 1000001"],
        "<r/>",
        "exceeds the limit",
    );
    all_hold(
        "xslt3",
        &[
            "count(insert-before(1 to 999999, 1, 0)) = 1000000",
            "count(data((1, 'a', /r))) = 3",
            "fold-left(1 to 5, '', function($a, $b) { concat($a, $b) }) = '12345'",
            "fold-right(1 to 5, '', function($a, $b) { concat($b, $a) }) = '54321'",
            "string-length(fold-left(1 to 100, '', function($a, $b) { concat($a, string-join((1 to 100) ! 'x', '')) })) = 10000",
        ],
        "<r/>",
    );
}

#[test]
fn r06_streaming_shares_the_failure_cap_with_the_wrapper_pass() {
    let schema = Schema::from_str(&schema_source(
        "xslt2",
        r#"<pattern>
             <rule context="/*"><assert test="false()">wrapper</assert></rule>
             <rule context="rec"><assert test="false()">record</assert></rule>
           </pattern>"#,
    ))
    .unwrap();
    let xml = "<root><rec/><rec/></root>";
    let failures = |options: &ValidateOptions| {
        schema
            .validate_streaming(xml.as_bytes(), options)
            .unwrap()
            .failures()
            .map(|failure| failure.text.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        failures(&ValidateOptions::new().with_max_failures(1)),
        ["wrapper"]
    );
    assert_eq!(
        failures(&ValidateOptions::new().with_max_failures(2)),
        ["wrapper", "record"]
    );
    assert_eq!(
        failures(&ValidateOptions::new()),
        ["wrapper", "record", "record"]
    );
}

#[test]
fn r07_a_document_already_loaded_shares_its_root() {
    let files = Files::new(
        "r07",
        &[
            ("in.xml", r#"<r id="A"/>"#),
            ("other.xml", r#"<r id="O"/>"#),
        ],
    );
    let source = schema_source(
        "xslt2",
        r#"<key name="k" match="r" use="@id"/>
           <pattern><rule context="/r">
             <assert test="document('in.xml')/r is /r">primary is reloaded</assert>
             <assert test="count(document('in.xml') | /) = 1">two roots</assert>
             <assert test="document('other.xml')/r/@id = 'O'">other</assert>
           </rule></pattern>
           <pattern documents="'in.xml'"><rule context="/r">
             <assert test="count(key('k', 'A')) = 1">self target</assert>
           </rule></pattern>
           <pattern documents="'other.xml'"><rule context="/r">
             <assert test="count(key('k', 'O')) = 1">loaded target</assert>
             <assert test="/r is document('other.xml')/r">target is reloaded</assert>
           </rule></pattern>"#,
    );
    for options in [
        ValidateOptions::new(),
        ValidateOptions::new().with_parallel_patterns(true),
    ] {
        assert_eq!(files.findings(&source, &options), Ok(Vec::new()));
    }
}

/// Hands out the given chunks one per read, as a pipe does.
struct Chunks(Vec<Vec<u8>>);

impl Read for Chunks {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.0.is_empty() {
            return Ok(0);
        }
        let chunk = &mut self.0[0];
        let count = chunk.len().min(buf.len());
        buf[..count].copy_from_slice(&chunk[..count]);
        chunk.drain(..count);
        if chunk.is_empty() {
            self.0.remove(0);
        }
        Ok(count)
    }
}

#[test]
fn g04_streaming_accepts_a_byte_order_mark_split_across_reads() {
    let schema = Schema::from_str(&schema_source(
        "xslt2",
        r#"<pattern><rule context="rec"><assert test="@ok">bad</assert></rule></pattern>"#,
    ))
    .unwrap();
    let run = |chunks: &[&[u8]]| {
        schema
            .validate_streaming(
                Chunks(chunks.iter().map(|c| c.to_vec()).collect()),
                &ValidateOptions::default(),
            )
            .map(|report| report.failures().count())
            .map_err(|e| e.to_string())
    };
    let body: &[u8] = b"<root><rec ok='1'/><rec/></root>";
    assert_eq!(run(&[&[0xEF], &[0xBB], &[0xBF], body]), Ok(1));
    assert_eq!(run(&[&[0xEF, 0xBB], &[0xBF, b'<'], &body[1..]]), Ok(1));
    assert_eq!(run(&[&[0xEF, 0xBB, 0xBF], body]), Ok(1));
    assert_eq!(run(&[body]), Ok(1));
    let error = run(&[&[0xEF], &[0xBB, 0xBF, 0xEF], &[0xBB, 0xBF], body]).unwrap_err();
    assert!(error.contains("duplicate"), "{error}");
    // Part of a mark is not a mark.
    assert!(run(&[&[0xEF, 0xBB], body]).is_err());
    // A read that fails after the mark, or in the middle of the document.
    for prefix in [&[0xEF, 0xBB, 0xBF][..], b"<root><rec ok='1'/>"] {
        let error = schema
            .validate_streaming(Read::chain(prefix, Failing), &ValidateOptions::default())
            .unwrap_err()
            .to_string();
        assert!(error.contains("pipe"), "{error}");
    }
}

/// A source whose every read fails.
struct Failing;

impl Read for Failing {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "pipe closed",
        ))
    }
}

#[test]
fn g05_for_let_some_and_every_take_several_bindings() {
    all_hold(
        "xslt2",
        &[
            "sum(for $a in (1, 2), $b in (10, 20) return $a + $b) = 66",
            "deep-equal(for $a in (1, 2), $b in ($a, 10) return $b, (1, 10, 2, 10))",
            "some $a in (1, 2), $b in (3, 4) satisfies $a + $b = 6",
            "not(some $a in (1, 2), $b in (3, 4) satisfies $a + $b = 7)",
            "every $a in (1, 2), $b in (3, 4) satisfies $a lt $b",
            "not(every $a in (1, 2), $b in (2, 4) satisfies $a lt $b)",
        ],
        "<r/>",
    );
    all_hold(
        "xslt3",
        &[
            "let $a := 1, $b := $a + 1 return $b = 2",
            "let $a := 1, $a := $a + 1 return $a = 2",
        ],
        "<r/>",
    );
    // Each further binding is a level of nesting, within the parser's limit.
    let bindings = |count: usize, keyword: &str, separator: &str, tail: &str| {
        let list: Vec<String> = (0..count).map(|i| format!("$v{i} {separator} 1")).collect();
        format!("{keyword} {} {tail} 1", list.join(", "))
    };
    for (keyword, separator, tail) in [
        ("for", "in", "return"),
        ("some", "in", "satisfies"),
        ("let", ":=", "return"),
    ] {
        assert!(schematron_core::xpath::parse(&bindings(4, keyword, separator, tail)).is_ok());
        let deep = bindings(
            schematron_core::xpath::MAX_RECURSION_DEPTH + 1,
            keyword,
            separator,
            tail,
        );
        assert!(schematron_core::xpath::parse(&deep).is_err(), "{keyword}");
    }
}

#[test]
fn durations_compare_with_nodes_and_refuse_other_types() {
    let xml = r#"<r d="P1D" bad="x"/>"#;
    all_hold(
        "xslt2",
        &[
            "@d = xs:dayTimeDuration('P1D')",
            "xs:dayTimeDuration('PT24H') = @d",
            "@d != xs:dayTimeDuration('P2D')",
            "not(@d != xs:dayTimeDuration('P1D'))",
            "@d < xs:dayTimeDuration('P2D')"
                .replace('<', "&lt;")
                .as_str(),
            "not(xs:dayTimeDuration('P1D') > xs:dayTimeDuration('P2D'))",
            "xs:yearMonthDuration('P0M') = xs:dayTimeDuration('PT0S')",
        ],
        xml,
    );
    all_fail(
        "xslt2",
        &[
            "xs:dayTimeDuration('P1D') = 'P1D'",
            "1 = xs:dayTimeDuration('P1D')",
            "xs:yearMonthDuration('P1M') > xs:dayTimeDuration('P1D')",
        ],
        xml,
        "XPTY0004",
    );
    all_fail("xslt2", &["@bad = xs:dayTimeDuration('P1D')"], xml, "x");
}

#[test]
fn an_external_document_through_a_memory_resolver_is_shared() {
    let resolver = MemoryResolver::new().with("lookup.xml", r#"<l id="L"/>"#);
    let options = SchemaOptions::new().with_resolver(Arc::new(resolver));
    let schema = Schema::from_str_with(
        &one_assert(
            "xslt2",
            "document('lookup.xml')/l is document('lookup.xml')/l",
        ),
        &options,
    )
    .unwrap();
    assert!(schema
        .validate(&Document::from_str("<r/>").unwrap())
        .unwrap()
        .is_valid());
}
