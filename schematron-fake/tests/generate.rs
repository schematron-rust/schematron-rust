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
