//! The limit on how much a report may hold, and the option that changes it.
//! See the limits in `spec/conformance/`.

use std::sync::Arc;

use schematron_core::schema::{MemoryResolver, SchemaOptions};
use schematron_core::validate::{ValidateOptions, DEFAULT_MAX_REPORT_BYTES};
use schematron_core::{Document, Error, Report, Result, Schema};

const SCH: &str = "http://purl.oclc.org/dsdl/schematron";

fn schema(body: &str) -> Schema {
    Schema::from_str(&format!(r#"<schema xmlns="{SCH}">{body}</schema>"#)).unwrap()
}

/// A rule over every `e` that says `message`.
fn each_e(message: &str) -> Schema {
    schema(&format!(
        r#"<pattern><rule context="e"><assert test="false()">{message}</assert></rule></pattern>"#
    ))
}

/// `count` empty `e` elements and one `t` holding `length` characters.
fn document(count: usize, length: usize) -> String {
    format!(
        "<r><t>{}</t>{}</r>",
        "x".repeat(length),
        "<e/>".repeat(count)
    )
}

fn run(schema: &Schema, xml: &str, options: &ValidateOptions) -> Result<Report> {
    schema.validate_with(&Document::from_str(xml).unwrap(), options)
}

fn limited(bytes: usize) -> ValidateOptions {
    ValidateOptions::new().with_max_report_bytes(bytes)
}

#[track_caller]
fn too_large(result: Result<Report>, bytes: usize) {
    match result {
        Err(Error::ReportTooLarge { limit }) => assert_eq!(limit, bytes),
        other => panic!("expected a report over {bytes} bytes: {other:?}"),
    }
}

#[test]
fn a_report_has_a_limit_without_asking_for_one() {
    assert_eq!(DEFAULT_MAX_REPORT_BYTES, 256 * 1024 * 1024);
    // 300 findings that each quote a megabyte.
    let schema = each_e(r#"<value-of select="/r/t"/>"#);
    let xml = document(300, 1 << 20);
    too_large(
        run(&schema, &xml, &ValidateOptions::new()),
        DEFAULT_MAX_REPORT_BYTES,
    );
    let raised = limited(400 << 20);
    assert_eq!(run(&schema, &xml, &raised).unwrap().count_failures(), 300);
}

#[test]
fn findings_count_towards_the_limit() {
    let schema = each_e("m");
    let xml = document(100, 1);
    too_large(run(&schema, &xml, &limited(1000)), 1000);
    assert_eq!(
        run(&schema, &xml, &limited(1 << 20))
            .unwrap()
            .count_failures(),
        100
    );
    // No limit worth the name.
    assert!(run(&schema, &xml, &limited(usize::MAX)).is_ok());
}

#[test]
fn a_message_is_stopped_while_it_is_being_built() {
    // One finding whose message alone is far over.
    let schema = each_e(&r#"<emph><value-of select="/r/t"/></emph>"#.repeat(50));
    too_large(
        run(&schema, &document(1, 100_000), &limited(200_000)),
        200_000,
    );
}

#[test]
fn diagnostics_and_properties_count() {
    let quote = r#"<value-of select="/r/t"/>"#;
    let schema = schema(&format!(
        r#"<pattern><rule context="e">
             <assert test="false()" diagnostics="d" properties="p">m</assert>
           </rule></pattern>
           <diagnostics><diagnostic id="d">{quote}</diagnostic></diagnostics>
           <properties><property id="p" role="a" scheme="b">{quote}</property></properties>"#
    ));
    let xml = document(1, 10_000);
    for bytes in [5_000, 15_000] {
        too_large(run(&schema, &xml, &limited(bytes)), bytes);
    }
    assert!(run(&schema, &xml, &limited(30_000)).is_ok());
}

#[test]
fn fired_rules_count_when_they_are_kept() {
    let schema = schema(
        r#"<pattern><rule context="e" id="i" role="a" flag="b"><assert test="true()">m</assert></rule></pattern>"#,
    );
    let xml = document(100, 1);
    too_large(run(&schema, &xml, &limited(2_000)), 2_000);
    let findings_only = limited(2_000).with_record_fired_rules(false);
    assert!(run(&schema, &xml, &findings_only).is_ok());
}

// A location repeats the namespace URI at every step.
#[test]
fn a_long_location_counts_only_if_it_is_reported() {
    let uri = format!("urn:{}", "u".repeat(10_000));
    let xml = format!(r#"<a xmlns="{uri}"><a><a><a/></a></a></a>"#);
    let source = |test: &str| {
        schema(&format!(
            r#"<ns prefix="p" uri="{uri}"/><pattern><rule context="p:a"><assert test="{test}">m</assert></rule></pattern>"#
        ))
    };
    let findings_only = limited(15_000).with_record_fired_rules(false);
    assert!(run(&source("true()"), &xml, &findings_only).is_ok());
    too_large(run(&source("false()"), &xml, &findings_only), 15_000);
    too_large(run(&source("true()"), &xml, &limited(15_000)), 15_000);
}

#[test]
fn patterns_share_one_limit_however_they_are_run() {
    let pattern =
        r#"<pattern><rule context="e"><assert test="false()">m</assert></rule></pattern>"#;
    let one = schema(pattern);
    let two = schema(&pattern.repeat(2));
    let xml = document(20, 1);
    // Enough for either pattern, not for both.
    let bytes = (1_000..)
        .step_by(500)
        .find(|&bytes| run(&one, &xml, &limited(bytes)).is_ok())
        .unwrap();
    for parallel in [false, true] {
        let options = limited(bytes).with_parallel_patterns(parallel);
        too_large(run(&two, &xml, &options), bytes);
    }
}

#[test]
fn streaming_has_the_same_limit() {
    let schema = each_e("m");
    let xml = document(100, 1);
    too_large(
        schema.validate_streaming(xml.as_bytes(), &limited(1000)),
        1000,
    );
    let report = schema.validate_streaming(xml.as_bytes(), &limited(1 << 20));
    assert_eq!(report.unwrap().count_failures(), 100);
}

#[test]
fn every_target_document_counts() {
    let targets = "'t.xml', ".repeat(200);
    let source = format!(
        r#"<schema xmlns="{SCH}" queryBinding="xslt2"><pattern documents="({targets}'t.xml')"><rule context="none"><assert test="true()">m</assert></rule></pattern></schema>"#
    );
    let resolver = MemoryResolver::new().with("t.xml", "<t/>");
    let schema = Schema::from_str_with(
        &source,
        &SchemaOptions::new().with_resolver(Arc::new(resolver)),
    )
    .unwrap();
    too_large(run(&schema, "<r/>", &limited(2_000)), 2_000);
    assert!(run(&schema, "<r/>", &limited(1 << 20)).is_ok());
}

#[test]
fn a_limit_of_nothing_is_refused_before_validating() {
    let error = run(&each_e("m"), "<r/>", &limited(0)).unwrap_err();
    assert!(
        matches!(
            error,
            Error::InvalidOption {
                option: "max_report_bytes",
                ..
            }
        ),
        "{error}"
    );
}

// Wherever the limit falls, the report is refused or whole.
#[test]
fn every_limit_gives_the_whole_report_or_none() {
    let schema = schema(
        r#"<pattern><rule context="e">
             <assert test="false()" diagnostics="d" properties="p">message</assert>
           </rule></pattern>
           <diagnostics><diagnostic id="d">why</diagnostic></diagnostics>
           <properties><property id="p">what</property></properties>"#,
    );
    let xml = document(2, 1);
    for recorded in [true, false] {
        let options = |bytes| limited(bytes).with_record_fired_rules(recorded);
        let whole = run(&schema, &xml, &options(usize::MAX)).unwrap();
        let needed = (1..100_000)
            .find(|&bytes| match run(&schema, &xml, &options(bytes)) {
                Ok(report) => {
                    assert_eq!(report, whole);
                    true
                }
                Err(Error::ReportTooLarge { limit }) => {
                    assert_eq!(limit, bytes);
                    false
                }
                Err(error) => panic!("{bytes}: {error}"),
            })
            .unwrap();
        assert_eq!(run(&schema, &xml, &options(needed + 1)).unwrap(), whole);
    }
}
