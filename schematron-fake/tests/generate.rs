//! Whatever is generated must validate, checked here by the validator itself.

use schematron_core::{Document, PhaseSelection, Schema, ValidateOptions};
use schematron_fake::{generate, Error, Options};

fn check(schema: &Schema, phase: &str, seed: u64) -> String {
    let phase = PhaseSelection::from(phase);
    let options = Options::new().with_seed(seed).with_phase(phase.clone());
    let fake = generate(schema, &options).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    let document = Document::from_str(&fake.xml).unwrap();
    let report = schema
        .validate_with(&document, &ValidateOptions::new().with_phase(phase))
        .unwrap();
    assert!(
        report.is_valid(),
        "seed {seed}:\n{}\n{}",
        fake.xml,
        report.to_text()
    );
    assert_eq!(
        fake.unfired,
        Vec::<String>::new(),
        "seed {seed}:\n{}",
        fake.xml
    );
    fake.xml
}

fn invoice() -> Schema {
    Schema::from_str(include_str!("../../schematron/examples/invoice.sch")).unwrap()
}

#[test]
fn the_example_invoice_schema_is_satisfied_in_every_phase() {
    let schema = invoice();
    for phase in ["#DEFAULT", "strict", "#ALL"] {
        for seed in 0..20 {
            check(&schema, phase, seed);
        }
    }
}

#[test]
fn the_seed_decides_the_document() {
    let schema = invoice();
    assert_eq!(check(&schema, "strict", 1), check(&schema, "strict", 1));
    assert_ne!(check(&schema, "strict", 1), check(&schema, "strict", 2));
}

#[test]
fn namespaces_types_and_string_constraints_are_satisfied() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <ns prefix="p" uri="urn:example:people"/>
             <pattern>
               <rule context="p:team/p:person">
                 <assert test="@born castable as xs:date">born</assert>
                 <assert test="string-length(@initials) = 3">initials</assert>
                 <assert test="starts-with(@badge, 'B-')">badge</assert>
                 <assert test="@role = ('lead', 'dev') or @role = 'ops'">role</assert>
                 <assert test="p:email and contains(p:email, '@')">email</assert>
                 <assert test="not(@retired)">retired</assert>
               </rule>
               <rule context="p:team">
                 <assert test="count(p:person) >= 2">two people</assert>
                 <assert test="@size = count(p:person)">size</assert>
               </rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();
    for seed in 0..10 {
        check(&schema, "#DEFAULT", seed);
    }
}

#[test]
fn alternative_rules_and_unrelated_contexts_all_get_a_node() {
    for schema in [
        include_str!("../../schematron-core/tests/corpus/rule-alternatives/schema.sch"),
        include_str!("../../schematron-core/tests/corpus/abstract-patterns/schema.sch"),
    ] {
        check(&Schema::from_str(schema).unwrap(), "#ALL", 1);
    }
}

#[test]
fn an_unsatisfiable_schema_is_an_error_not_an_invalid_document() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="a"><assert test="false()">never</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let error = generate(&schema, &Options::new().with_attempts(50)).unwrap_err();
    assert!(matches!(error, Error::Unsatisfied { .. }), "{error}");
    assert!(error.to_string().contains("never"), "{error}");
}

#[test]
fn a_schema_naming_no_element_is_an_error() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="*"><assert test="true()">m</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    assert!(matches!(
        generate(&schema, &Options::new()),
        Err(Error::NoElements)
    ));
}

/// A schema of `rules`, each `(context, tests)`, in one pattern.
fn schema(binding: &str, rules: &[(&str, &[&str])]) -> Schema {
    use std::fmt::Write as _;

    let mut body = String::new();
    for (context, tests) in rules {
        write!(body, r#"<rule context="{context}">"#).unwrap();
        for test in *tests {
            write!(body, r#"<assert test="{test}">m</assert>"#).unwrap();
        }
        body.push_str("</rule>");
    }
    Schema::from_str(&format!(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="{binding}">
             <ns prefix="xs" uri="http://www.w3.org/2001/XMLSchema"/>
             <ns prefix="p" uri="urn:p"/><pattern>{body}</pattern></schema>"#
    ))
    .unwrap()
}

#[test]
fn e17_a_value_that_makes_an_expression_raise_is_replaced() {
    let schema = schema(
        "xslt2",
        &[(
            "order",
            &[
                "xs:date(@from) &lt; xs:date(@to)",
                "xs:date(@from) ge xs:date('2024-01-31')",
                "xs:dateTime(@sent) &lt; current-dateTime()",
                "@closed = true()",
                "(@size cast as xs:integer) &gt; 100",
                "sum(line/@qty) &gt; 3",
                "xs:dayTimeDuration(@wait) &gt; xs:dayTimeDuration('PT1H')",
                // Nothing says that this has to be a number.
                "round(@odd div 1) = 3 and string-length(string-join(for $i in 1 to @odd return 'x', '')) = 3",
            ],
        )],
    );
    for seed in 0..10 {
        check(&schema, "#ALL", seed);
    }
}

#[test]
fn e17_a_schema_that_always_raises_is_unsatisfied() {
    let raising = schema("xslt2", &[("a", &["xs:date('never') = xs:date(@d)"])]);
    let error = generate(&raising, &Options::new().with_attempts(50)).unwrap_err();
    assert!(matches!(error, Error::Unsatisfied { .. }), "{error}");
    assert!(error.to_string().contains("never"), "{error}");

    // An unknown phase is a mistake in the request, not in the candidates.
    let options = Options::new().with_phase(PhaseSelection::from("none"));
    let error = generate(&raising, &options).unwrap_err();
    assert!(matches!(error, Error::Schematron(_)), "{error}");
}

#[test]
fn e26_a_huge_length_is_not_a_panic() {
    let huge = schema(
        "xslt",
        &[("a", &["string-length(@b) &lt; 18446744073709551615"])],
    );
    check(&huge, "#ALL", 1);
}

#[test]
fn e27_names_with_a_uri_are_written_with_a_prefix() {
    let schema = schema(
        "xslt3",
        &[(
            "Q{urn:q}list/Q{urn:p}item",
            &["@Q{urn:q}kind = 'k'", "Q{}plain = 'x'", "p:other = 'y'"],
        )],
    );
    for seed in 0..5 {
        let xml = check(&schema, "#ALL", seed);
        assert!(xml.contains("<p:item"), "{xml}");
        assert!(xml.contains(r#"xmlns:ns="urn:q""#), "{xml}");
    }
}

#[test]
fn e27_attribute_contexts_are_satisfied() {
    let schema = schema(
        "xslt",
        &[
            ("order/line/@qty", &[". &gt; 100", "../@unit = 'kg'"]),
            ("@code", &["starts-with(., 'C-')"]),
            ("order", &["line"]),
        ],
    );
    for seed in 0..10 {
        let xml = check(&schema, "#ALL", seed);
        assert!(
            xml.contains("qty=") && xml.contains("code=\"C-1\""),
            "{xml}"
        );
    }
}

#[test]
fn e27_white_space_in_an_attribute_survives() {
    let schema = schema("xslt", &[("a", &["@b = 'x&#10;y&#9;z&#13;'"])]);
    let xml = check(&schema, "#ALL", 1);
    assert!(xml.contains("x&#10;y&#9;z&#13;"), "{xml}");
}

#[test]
fn e27_a_rule_shadowed_by_one_with_its_context_is_named() {
    let schema = schema("xslt", &[("a", &["@b"]), ("a", &["@c"])]);
    let fake = generate(&schema, &Options::new()).unwrap();
    assert_eq!(fake.unfired, ["a"]);

    // Named once, also when no node can match either.
    let never: (&str, &[&str]) = ("b[false()]", &["@b"]);
    let schema = self::schema("xslt", &[("a", &["@b"]), never, never]);
    let fake = generate(&schema, &Options::new()).unwrap();
    assert_eq!(fake.unfired, ["b[false()]"]);
}
