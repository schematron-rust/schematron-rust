//! What the recorded results in `xpath_recorded.rs` cannot show: functions that
//! depend on where a document came from, what each binding refuses, and messages.

use std::sync::Arc;

use assertables::*;
use schematron_core::schema::{MemoryResolver, SchemaOptions};
use schematron_core::{Document, Schema, ValidateOptions};

/// A schema with one report on `r`, which gives the value of `select`.
fn schema(binding: &str, namespaces: &str, select: &str) -> String {
    format!(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="{binding}">
             {namespaces}<pattern><rule context="r"><report test="true()"
             ><value-of select="{select}"/></report></rule></pattern></schema>"#
    )
}

/// The value of `select` in a document whose base URI is `base`.
fn value(select: &str, base: Option<&str>) -> Result<String, String> {
    let resolver = MemoryResolver::new().with("other.xml", "<other/>");
    let options = SchemaOptions::new().with_resolver(Arc::new(resolver));
    let source = schema("xslt3", "", select);
    let schema = Schema::from_str_with(&source, &options).map_err(|e| e.to_string())?;
    let mut document = Document::from_str(
        r#"<r><a xml:base="sub/"><b xml:base="deep/x.xml" t="1">text</b></a><c xml:lang="en-GB"/></r>"#,
    )
    .unwrap();
    if let Some(base) = base {
        document.set_base_uri(base);
    }
    let report = schema.validate(&document).map_err(|e| e.to_string())?;
    let found = report.reports().next().expect("the report fires");
    Ok(found.text.clone())
}

fn compile_error(binding: &str, select: &str) -> String {
    match Schema::from_str(&schema(binding, "", select)) {
        Ok(_) => panic!("{select} compiled under {binding}"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn base_uri_follows_xml_base() {
    let base = Some("http://example.com/d/doc.xml");
    for (select, expected) in [
        ("base-uri()", "http://example.com/d/doc.xml"),
        ("base-uri(/)", "http://example.com/d/doc.xml"),
        ("base-uri(a)", "http://example.com/d/sub/"),
        ("base-uri(a/b)", "http://example.com/d/sub/deep/x.xml"),
        ("base-uri(a/b/@t)", "http://example.com/d/sub/deep/x.xml"),
        (
            "base-uri(a/b/text())",
            "http://example.com/d/sub/deep/x.xml",
        ),
        ("base-uri(c)", "http://example.com/d/doc.xml"),
        ("empty(base-uri(()))", "true"),
        ("document-uri(/)", "http://example.com/d/doc.xml"),
        ("empty(document-uri(a))", "true"),
        ("document-uri(document('other.xml'))", "other.xml"),
        ("base-uri(document('other.xml')/*)", "other.xml"),
    ] {
        assert_eq!(value(select, base).as_deref(), Ok(expected), "{select}");
    }
    // (A `MemoryResolver` uses its keys as URIs.)
    // A document read from a string came from nowhere.
    assert_eq!(value("empty(base-uri())", None).as_deref(), Ok("true"));
    assert_eq!(value("base-uri(a)", None).as_deref(), Ok("sub/"));
}

#[test]
fn doc_loads_one_document() {
    let base = Some("http://example.com/d/doc.xml");
    let both = value("name(doc('other.xml')/*)", base);
    assert_eq!(both.as_deref(), Ok("other"));
    let several = value("doc(('a.xml', 'b.xml'))", base).unwrap_err();
    assert_contains!(several, "document()");
}

#[test]
fn lang_can_test_another_node() {
    assert_eq!(value("lang('en', c)", None).as_deref(), Ok("true"));
    assert_eq!(value("lang('en', a)", None).as_deref(), Ok("false"));
    assert_eq!(value("lang('en', ())", None).as_deref(), Ok("false"));
    assert!(value("(1, 2)[lang('en')]", None).is_err());
    assert_eq!(
        value(
            "count((1, 2)[lang('en', $n)])".replace("$n", "()").as_str(),
            None
        )
        .as_deref(),
        Ok("0")
    );
}

#[test]
fn error_stops_the_validation_with_its_description() {
    for (select, message) in [
        ("error()", "FOER0000"),
        (
            "error((), 'the order is empty')",
            "FOER0000: the order is empty",
        ),
        (
            "error('E1', 'the order is empty')",
            "E1: the order is empty",
        ),
    ] {
        assert_contains!(value(select, None).unwrap_err(), message);
    }
}

#[test]
fn a_prefix_for_the_function_or_schema_namespace_is_understood() {
    let functions = r#"<ns prefix="f" uri="http://www.w3.org/2005/xpath-functions"/>"#;
    let types = r#"<ns prefix="t" uri="http://www.w3.org/2001/XMLSchema"/>"#;
    let other = r#"<ns prefix="fn" uri="urn:other"/>"#;
    let compiles = |binding, namespaces, select| {
        Schema::from_str(&schema(binding, namespaces, select)).is_ok()
    };
    assert!(compiles("xslt2", functions, "f:exists(a)"));
    assert!(compiles("xslt2", types, "t:date('2024-01-31')"));
    assert!(compiles("xslt3", types, "t:date#1"));
    assert!(compiles("xslt2", "", "fn:exists(a)"));
    assert!(!compiles("xslt2", other, "fn:exists(a)"));
    assert!(!compiles("xslt2", "", "f:exists(a)"));
    assert!(!compiles("xslt2", functions, "f:nonsense(a)"));
    // XPath 1.0 has no namespace for its functions.
    assert!(!compiles("xslt", functions, "f:count(a)"));
    assert!(!compiles("xslt", "", "fn:count(a)"));
}

#[test]
fn an_xpath_one_binding_refuses_the_newer_syntax_by_name() {
    for (select, named) in [
        ("a/name()", "step"),
        ("a/(b | c)", "step"),
        ("+1", "+"),
        ("1e3", "1e3"),
        ("count(*:b)", "*:"),
        ("1 (: one :)", "comment"),
        ("..[a]", ".."),
        ("compare('a', 'b')", "compare"),
    ] {
        let error = compile_error("xslt", select);
        assert_contains!(error, named, "{select}");
        assert_contains!(error, "2.0", "{select}: {error}");
    }
    assert_contains!(compile_error("xslt2", "head(a)"), "3.0");
    assert_contains!(compile_error("xslt2", "round(1.5, 1)"), "round");
    assert_contains!(compile_error("xslt2", "node-name(a)"), "node-name");
}

#[test]
fn malformed_newer_syntax_is_refused() {
    for select in [
        "1 (: open",
        "a/",
        "a//",
        "a/(b",
        "a/1 +",
        "*:",
        "*:1",
        "1e",
        "1e+",
        "+",
        "a/name(",
        "..[",
        "a/name()[",
        "a (: open",
        "for (: open",
        "every (: open",
        "instance (: open",
        "cast (: open",
    ] {
        assert!(
            Schema::from_str(&schema("xslt2", "", select)).is_err(),
            "{select}"
        );
    }
}

#[test]
fn a_path_over_values_is_an_error() {
    assert_contains!(value("(1, 2)/a", None).unwrap_err(), "node-set");
    assert_contains!(value("a/(1, 2)/(b, .)", None).unwrap_err(), "XPTY0019");
    assert_contains!(value("*/(1, .)", None).unwrap_err(), "XPTY0018");
}

#[test]
fn functions_that_look_outside_a_record_cannot_be_streamed() {
    for select in [
        "root()",
        "base-uri()",
        "document-uri(/)",
        "generate-id()",
        "doc('x')",
    ] {
        let schema = Schema::from_str(&schema("xslt2", "", select)).unwrap();
        let error = schema
            .validate_streaming("<x><r/></x>".as_bytes(), &ValidateOptions::new())
            .unwrap_err()
            .to_string();
        let name = select.split('(').next().unwrap();
        assert_contains!(error, name);
    }
}

#[test]
fn a_bad_precision_or_code_point_is_refused() {
    for (select, message) in [
        ("round-half-to-even(1.5, 0.5)", "whole number"),
        (
            "round-half-to-even(xs:date('2024-01-31'))",
            "round-half-to-even",
        ),
        ("codepoints-to-string(-1)", "FOCH0001"),
        ("codepoints-to-string(1114112)", "FOCH0001"),
        ("dateTime('x', '01:02:03')", "x"),
        ("dateTime('2024-01-31', 'x')", "x"),
        ("outermost(1)", "XPTY0004"),
        ("root(1)", "root()"),
        ("base-uri(1)", "base-uri()"),
        ("has-children(1)", "has-children()"),
        ("generate-id(1)", "generate-id()"),
        ("lang('en', 1)", "lang()"),
        ("a/error()", "FOER0000"),
    ] {
        assert_contains!(value(select, None).unwrap_err(), message, "{select}");
    }
}

#[test]
fn rounding_works_at_the_limits_of_a_decimal_and_a_double() {
    for (select, expected) in [
        // 29 digits, the largest exact number.
        (
            "round-half-to-even(79228162514264337593543950325, -1)",
            "79228162514264337593543950320",
        ),
        (
            "round-half-to-even(-79228162514264337593543950334, -1)",
            "-79228162514264337593543950330",
        ),
        ("round(4.9999999999999999999999999999, -1)", "0"),
        ("round(5, -1)", "10"),
        ("round(-5, -1)", "0"),
        ("round(-6, -1)", "-10"),
        ("round-half-to-even(5, -1)", "0"),
        ("round-half-to-even(15, -1)", "20"),
        ("round-half-to-even(16, -1)", "20"),
        ("round-half-to-even(16, -29)", "0"),
        ("round-half-to-even(16, -9999999999)", "0"),
        // Doubles that no decimal can hold.
        ("round(1.26e30, -29)", "1.3E30"),
        ("round-half-to-even(2.5e30, -30)", "2.0E30"),
        ("round(2.5e30, -30)", "3.0E30"),
        ("round(2.5e30, -400)", "0"),
        ("round(2.5e30, -9999999999)", "0"),
        ("round(2.5e30, 9999999999)", "2.5E30"),
        ("round(1.26e-30, 31)", "1.3E-30"),
        ("round(xs:double('-INF'), -2)", "-INF"),
    ] {
        assert_eq!(value(select, None).as_deref(), Ok(expected), "{select}");
    }
    for select in [
        "round-half-to-even(79228162514264337593543950335, -1)",
        "round-half-to-even(79228162514264337593543950335, -29)",
    ] {
        assert_contains!(value(select, None).unwrap_err(), "FOAR0002", "{select}");
    }
}

#[test]
fn values_in_sequences_compare_as_text_by_code_point() {
    assert_eq!(value("('b', 'c') &lt; 'c'", None).as_deref(), Ok("true"));
    assert_eq!(value("('10', '9') &lt; '1'", None).as_deref(), Ok("false"));
    assert_eq!(value("count(3 to 1)", None).as_deref(), Ok("0"));
    assert_eq!(value("count(3e0 to 1)", None).as_deref(), Ok("0"));
}

#[test]
fn the_newer_syntax_counts_towards_the_nesting_limit() {
    let deep = [
        format!("{}1", "+".repeat(2000)),
        format!("-{}1", "+".repeat(2000)),
        format!("a{}", "/name()".repeat(2000)),
        "(: (: 1 :)".to_string(),
    ];
    for select in deep {
        assert!(Schema::from_str(&schema("xslt2", "", &select)).is_err());
    }
    // A comment nests without recursion.
    let comment = format!("1{}{}", "(:".repeat(5000), ":)".repeat(5000));
    assert_eq!(value(&comment, None).as_deref(), Ok("1"));
}

#[test]
fn an_escaped_string_is_held_to_the_length_limit() {
    let source = schema("xslt2", "", "string-length(encode-for-uri(.))");
    let text = "ß".repeat(3_000_000);
    let document = Document::from_str(&format!("<r>{text}</r>")).unwrap();
    let error = Schema::from_str(&source).unwrap().validate(&document);
    assert_contains!(error.unwrap_err().to_string(), "exceeds the limit");
}

#[test]
fn a_rule_that_a_local_name_wildcard_shadows_is_reported() {
    let rules = |first: &str, second: &str| {
        let source = format!(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2"><pattern>
                 <rule context="{first}"><assert test="@x">x</assert></rule>
                 <rule context="{second}"><assert test="@x">x</assert></rule>
               </pattern></schema>"#
        );
        let lints = Schema::from_str(&source).unwrap().lint();
        lints.iter().any(|lint| lint.to_string().contains("never"))
    };
    assert!(rules("*:b", "b"));
    assert!(rules("*", "*:b"));
    assert!(!rules("*:b", "c"));
}

#[test]
fn audit_path_focus_and_sequence_filters() {
    for (expression, expected) in [
        ("string-join((a,c,a)/name(), ',')", "a,c,a"),
        ("string-join(reverse(*)/name(), ',')", "c,a"),
        ("string-join((a,c,a)/./name(), ',')", "a,c"),
        (
            "string-join((c,a,a)/concat(name(),position(),last()), ',')",
            "c13,a23,a33",
        ),
        ("string-join((1,2) ! (string(.))[1], ',')", "1,2"),
        ("sum((1,2) ! (3,4)[. > 3])", "8"),
    ] {
        assert_eq!(value(expression, None).unwrap(), expected, "{expression}");
    }
}

#[test]
fn audit_numeric_results_keep_their_types() {
    for test in [
        "sum(missing) instance of xs:integer",
        "0.1 + sum(missing) + 0.2 = 0.3",
        "9007199254740993 + sum(()) != 9007199254740992",
        "(sum(()) + 0e0) instance of xs:double",
        "min((2,3.0)) instance of xs:integer",
        "max((2.0,3)) instance of xs:integer",
        "round-half-to-even(123,4294967296) = 123",
        "round(42,4294967295) = 42",
        "round(42,4294967296) = 42",
    ] {
        assert_eq!(value(test, None).unwrap(), "true", "{test}");
    }
}

#[test]
fn audit_dot_excludes_both_line_endings() {
    for test in [
        "not(matches(codepoints-to-string(13),'.'))",
        "not(matches(codepoints-to-string(10),'.'))",
        "matches(codepoints-to-string(13),'.','s')",
        r"matches('.','\.') and not(matches('x','\.'))",
        "matches('.','[.]') and not(matches('x','[.]'))",
        "replace(codepoints-to-string(13),'.','x') = codepoints-to-string(13)",
        "count(tokenize(codepoints-to-string(13),'.')) = 1",
    ] {
        assert_eq!(value(test, None).unwrap(), "true", "{test}");
    }
    let rules = Schema::from_str(&schema("xslt2", "", "matches(@code,@pattern)")).unwrap();
    let doc = Document::from_str("<r code='A&#13;B' pattern='^A.B$'/>").unwrap();
    assert_eq!(
        rules.validate(&doc).unwrap().reports().next().unwrap().text,
        "false"
    );
}

#[test]
fn audit_duration_retains_fractional_seconds() {
    assert!(value(
        "xs:date('2025-01-01') + xs:dayTimeDuration('P100000000000000000000D')",
        None
    )
    .is_err());
    let d = "xs:dayTimeDuration('P365DT0.000000001S')";
    let year = "xs:dayTimeDuration('P365D')";
    for (expr, expected) in [
        (format!("{d} gt {year}"), "true"),
        (format!("{d} - {year}"), "PT0.000000001S"),
        (format!("count(distinct-values(({d},{year},{d})))"), "2"),
        (format!("seconds-from-duration({d})"), "0.000000001"),
        (format!("{d} * 2 div 2"), "P365DT0.000000001S"),
        (format!("{d} div {year} gt 1"), "true"),
        (
            format!("xs:dateTime('2024-01-01T00:00:00Z') + {d}"),
            "2024-12-31T00:00:00.000000001Z",
        ),
        (
            "xs:dateTime('2024-12-31T00:00:00.000000001Z') - xs:dateTime('2024-01-01T00:00:00Z')"
                .into(),
            "P365DT0.000000001S",
        ),
    ] {
        assert_eq!(value(&expr, None).unwrap(), expected, "{expr}");
    }
}

#[test]
fn audit_text_extrema_include_empty_sequences_and_equal_endpoints() {
    for test in [
        "not(data(missing) &lt; data(*))",
        "not(data(*) > data(missing))",
        "('a','z') &lt;= ('a','a')",
        "('a','z') >= ('z','z')",
        "not(('z','z') &lt; ('a','z'))",
        "not(('a','a') > ('a','z'))",
        "('2',9) > (3,'0')",
    ] {
        assert_eq!(value(test, None).unwrap(), "true", "{test}");
    }
}
