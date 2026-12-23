//! Regression tests for the 2026-12-22 audit. Test names carry the finding's
//! number in `docs/audits/2026-12-22.md`.

use std::sync::Arc;

use schematron_core::schema::{MemoryResolver, SchemaOptions};
use schematron_core::validate::ValidateOptions;
use schematron_core::xml::MAX_DEPTH;
use schematron_core::{Document, Schema};

const NAMESPACE: &str = "http://purl.oclc.org/dsdl/schematron";

fn compile(binding: &str, declarations: &str, test: &str) -> Result<Schema, String> {
    Schema::from_str(&format!(
        r#"<schema xmlns="{NAMESPACE}" queryBinding="{binding}">{declarations}
             <pattern><rule context="a"><assert test="{test}">no</assert></rule></pattern>
           </schema>"#
    ))
    .map_err(|e| e.to_string())
}

fn run(binding: &str, test: &str, document: &str) -> Result<bool, String> {
    let document = Document::from_str(document).unwrap();
    compile(binding, "", test)
        .unwrap()
        .validate(&document)
        .map(|report| report.is_valid())
        .map_err(|e| e.to_string())
}

#[test]
fn e01_a_node_is_compared_with_a_boolean_by_its_value_under_xpath_two() {
    for binding in ["xslt2", "xslt3"] {
        let holds = |test: &str, document: &str| run(binding, test, document).unwrap();
        for (value, truth) in [
            ("true", true),
            ("1", true),
            ("false", false),
            (" 0 ", false),
        ] {
            let document = format!("<a b='{value}'/>");
            assert_eq!(holds("@b = true()", &document), truth, "{value}");
            assert_eq!(holds("true() = @b", &document), truth, "{value}");
            assert_eq!(holds("@b = false()", &document), !truth, "{value}");
            assert_eq!(holds("@b != true()", &document), !truth, "{value}");
            assert_eq!(holds("@b &lt; true()", &document), !truth, "{value}");
            assert_eq!(holds("@b >= true()", &document), truth, "{value}");
            // An atomized value answers as its node does.
            assert_eq!(holds("data(@b) = true()", &document), truth, "{value}");
            assert_eq!(holds("string(@b) = true()", &document), truth, "{value}");
            assert_eq!(
                holds("@b = xs:boolean('true')", &document),
                truth,
                "{value}"
            );
        }

        // Existential over the nodes, so nothing satisfies an empty set.
        let mixed = "<a><b>false</b><b>true</b></a>";
        assert!(holds("b = true() and b = false()", mixed));
        for test in ["c = true()", "c = false()", "c != true()", "c >= false()"] {
            assert!(!holds(test, "<a/>"), "{test}");
        }

        // Only a pair holding a boolean is compared as booleans.
        assert!(holds("('x', true()) = 'x'", "<a/>"));
        assert!(holds("('x', true()) != 'y'", "<a/>"));
        assert!(holds("(2, true()) > 1", "<a/>"));
    }
}

#[test]
fn e01_a_value_that_is_not_a_boolean_is_an_error_not_a_false_test() {
    for test in ["@b = true()", "true() = @b"] {
        let error = run("xslt2", test, "<a b='maybe'/>").unwrap_err();
        assert!(
            error.contains("maybe") && error.contains("xs:boolean"),
            "{error}"
        );
    }
}

#[test]
fn e01_xpath_one_still_asks_whether_the_node_exists() {
    let holds = |test: &str, document: &str| run("xslt", test, document).unwrap();
    assert!(holds("@b = true()", "<a b='false'/>"));
    assert!(holds("@b = false()", "<a/>"));
    assert!(holds("@b >= false()", "<a/>"));
}

/// Builds `links` closures, each capturing the one before it.
fn closure_chain(links: usize) -> Result<bool, String> {
    let test = format!(
        "count(fold-left(1 to {links}, function() {{ 0 }}, \
         function($f, $n) {{ function() {{ $f }} }})) = 1"
    );
    // The default stack of a spawned thread, which a parallel run evaluates on.
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || run("xslt3", &test, "<a/>"))
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn e02_a_long_chain_of_closures_is_an_error_and_a_short_one_works() {
    assert_eq!(closure_chain(500), Ok(true));
    for links in [600, 200_000] {
        let error = closure_chain(links).unwrap_err();
        assert!(error.contains("capture one another"), "{error}");
    }
}

#[test]
fn e02_functions_bound_side_by_side_do_not_reach_the_limit() {
    let lets: Vec<String> = (0..100)
        .map(|n| format!(r#"<let name="f{n}" value="function($x) {{ $x + {n} }}"/>"#))
        .collect();
    let schema = compile("xslt3", &lets.concat(), "$f99(1) = 100").unwrap();
    let document = Document::from_str("<a/>").unwrap();
    assert!(schema.validate(&document).unwrap().is_valid());
}

fn nested(levels: usize, inside: &str) -> String {
    format!("{}{inside}{}", "<x>".repeat(levels), "</x>".repeat(levels))
}

fn compile_included(files: &[(String, String)], main: &str) -> Result<Schema, String> {
    let resolver = files
        .iter()
        .fold(MemoryResolver::new(), |all, (name, text)| {
            all.with(name, text)
        });
    Schema::from_str_with(
        main,
        &SchemaOptions::new().with_resolver(Arc::new(resolver)),
    )
    .map_err(|e| e.to_string())
}

#[test]
fn e03_nesting_is_limited_across_included_files() {
    let files: Vec<_> = (0..20)
        .map(|n| {
            let next = format!(r#"<include xmlns="{NAMESPACE}" href="{}.xml"/>"#, n + 1);
            (format!("{n}.xml"), nested(MAX_DEPTH - 1, &next))
        })
        .collect();
    let main = format!(r#"<schema xmlns="{NAMESPACE}"><include href="0.xml"/></schema>"#);
    let error = compile_included(&files, &main).unwrap_err();
    assert!(error.contains("nests elements deeper"), "{error}");
}

#[test]
fn e03_nesting_is_limited_across_same_document_includes() {
    let parts: Vec<String> = (0..20)
        .map(|n| {
            let next = format!(r##"<include href="#p{}"/>"##, n + 1);
            format!(r#"<x id="p{n}">{}</x>"#, nested(500, &next))
        })
        .collect();
    let parts = parts.concat();
    let main = format!(r#"<schema xmlns="{NAMESPACE}">{parts}</schema>"#);
    let error = compile_included(&[], &main).unwrap_err();
    assert!(error.contains("nests elements deeper"), "{error}");
}

#[test]
fn e04_attributes_need_white_space_between_them() {
    let schema = compile("xslt", "", "true()").unwrap();
    for document in [
        "<a b='1'c='2'/>",
        "<a b=\"1\"c='2'></a>",
        "<a xmlns:p='u'p:c='2'/>",
        "<a><d b='1' c='2'e='3'/></a>",
    ] {
        let error = Document::from_str(document).unwrap_err().to_string();
        assert!(
            error.contains("white space is required"),
            "{document}: {error}"
        );
        let streamed = schema.validate_streaming(document.as_bytes(), &ValidateOptions::new());
        assert!(streamed.is_err(), "{document}");
    }
    for document in [
        "<a b='1' c='2'/>",
        "<a b='1'\n\tc='2' />",
        "<a b='\"' c=\"it's\"/>",
        "<a b='x=1' ></a>",
    ] {
        assert!(Document::from_str(document).is_ok(), "{document}");
    }
}

#[test]
fn e05_casts_check_the_range_of_derived_integer_types() {
    for (name, inside, outside) in [
        ("long", "-9223372036854775808", "9223372036854775808"),
        ("int", "2147483647", "-2147483649"),
        ("short", "-32768", "32768"),
        ("byte", "127", "300"),
        (
            "unsignedLong",
            "18446744073709551615",
            "18446744073709551616",
        ),
        ("unsignedInt", "4294967295", "4294967296"),
        ("unsignedShort", "65535", "65536"),
        ("unsignedByte", "0", "-1"),
        ("nonNegativeInteger", "0", "-1"),
        ("positiveInteger", "1", "0"),
        ("nonPositiveInteger", "0", "1"),
        ("negativeInteger", "-1", "0"),
    ] {
        let castable = |value: &str| {
            let test = format!("@v castable as xs:{name}");
            run("xslt2", &test, &format!("<a v='{value}'/>")).unwrap()
        };
        assert!(castable(inside), "{name} {inside}");
        assert!(!castable(outside), "{name} {outside}");
        assert!(!castable("1.5"), "{name}");
    }
    let error = run("xslt2", "300 cast as xs:byte = 300", "<a/>").unwrap_err();
    assert!(error.contains("outside the range"), "{error}");
}

#[test]
fn e05_a_type_the_crate_cannot_answer_for_is_refused_when_the_schema_compiles() {
    for (test, message) in [
        ("1 instance of xs:byte", "castable as xs:byte"),
        ("(1 treat as xs:int) = 1", "castable as xs:int"),
        ("@v castable as xs:NCName", "not an atomic type"),
        ("@v castable as xs:duration", "not an atomic type"),
        ("@v instance of xs:gYear", "not an atomic type"),
        ("@v castable as integr", "not an atomic type"),
        ("@v castable as foo:integer", "\"foo\" is not declared"),
        ("b instance of element(foo:b)", "\"foo\" is not declared"),
    ] {
        let error = compile("xslt2", "", test).unwrap_err();
        assert!(error.contains(message), "{test}: {error}");
    }
    assert!(compile(
        "xslt2",
        "",
        "xs:yearMonthDuration('P1M') instance of xs:duration"
    )
    .is_ok());
}

#[test]
fn e05_a_type_prefix_must_name_the_xml_schema_namespace() {
    let ns = |prefix: &str, uri: &str| format!(r#"<ns prefix="{prefix}" uri="{uri}"/>"#);
    let schema = "http://www.w3.org/2001/XMLSchema";
    for prefix in ["xs", "xsd"] {
        let test = format!("@v castable as {prefix}:integer");
        assert!(compile("xslt2", &ns(prefix, schema), &test).is_ok());
        let error = compile("xslt2", &ns(prefix, "urn:other"), &test).unwrap_err();
        assert!(error.contains("not an XML Schema type"), "{error}");
    }
}
