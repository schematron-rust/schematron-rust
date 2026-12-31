//! Integration tests for schema loading: includes, resolvers, errors, and the
//! compile-time checks that catch a broken schema before it is ever run.

use std::sync::Arc;

use assertables::*;
use schematron_core::schema::{MemoryResolver, SchemaOptions};
use schematron_core::{Document, Error, Schema};

fn resolver(pairs: &[(&str, &str)]) -> Arc<MemoryResolver> {
    let mut resolver = MemoryResolver::new();
    for (href, source) in pairs {
        resolver = resolver.with(*href, *source);
    }
    Arc::new(resolver)
}

fn compile_with(source: &str, files: &[(&str, &str)]) -> Result<Schema, Error> {
    let options = SchemaOptions::new().with_resolver(resolver(files));
    Schema::from_str_with(source, &options)
}

#[test]
fn include_splices_a_pattern_into_the_schema() {
    let schema = compile_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <include href="lines.sch"/>
           </schema>"#,
        &[(
            "lines.sch",
            r#"<pattern xmlns="http://purl.oclc.org/dsdl/schematron" id="lines">
                 <rule context="line"><assert test="@qty">needs qty</assert></rule>
               </pattern>"#,
        )],
    )
    .unwrap();

    assert_eq!(schema.patterns().len(), 1);
    let report = schema
        .validate(&Document::from_str("<order><line/></order>").unwrap())
        .unwrap();
    assert_eq!(report.count_failures(), 1);
}

#[test]
fn includes_nest() {
    let schema = compile_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <include href="outer.sch"/>
           </schema>"#,
        &[
            (
                "outer.sch",
                r#"<pattern xmlns="http://purl.oclc.org/dsdl/schematron" id="outer">
                     <include href="inner.sch"/>
                   </pattern>"#,
            ),
            (
                "inner.sch",
                r#"<rule xmlns="http://purl.oclc.org/dsdl/schematron" context="a">
                     <assert test="b">from the inner include</assert>
                   </rule>"#,
            ),
        ],
    )
    .unwrap();

    let report = schema
        .validate(&Document::from_str("<a/>").unwrap())
        .unwrap();
    assert_eq!(
        report.failures().next().unwrap().text,
        "from the inner include"
    );
}

#[test]
fn include_cycles_are_reported_rather_than_looping() {
    let error = compile_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <include href="a.sch"/>
           </schema>"#,
        &[
            (
                "a.sch",
                r#"<pattern xmlns="http://purl.oclc.org/dsdl/schematron"><include href="b.sch"/></pattern>"#,
            ),
            (
                "b.sch",
                r#"<pattern xmlns="http://purl.oclc.org/dsdl/schematron"><include href="a.sch"/></pattern>"#,
            ),
        ],
    )
    .unwrap_err();

    assert!(matches!(error, Error::IncludeCycle { .. }), "{error}");
    assert_contains!(error.to_string(), "a.sch");
}

#[test]
fn a_missing_include_names_the_href() {
    let error = compile_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <include href="nowhere.sch"/>
           </schema>"#,
        &[],
    )
    .unwrap_err();
    assert_contains!(error.to_string(), "nowhere.sch");
}

#[test]
fn the_default_resolver_refuses_network_access() {
    let error = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <include href="https://example.com/rules.sch"/>
           </schema>"#,
    )
    .unwrap_err();
    assert_contains!(error.to_string(), "network");
}

#[test]
fn a_broken_expression_fails_at_compile_time_not_validation_time() {
    let error = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="a"><assert test="count(b">m</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap_err();
    assert!(matches!(error, Error::XPathSyntax { .. }), "{error}");
    // The message must locate the expression inside the schema.
    assert_contains!(error.to_string(), "@test");
    assert_contains!(error.to_string(), "count(b");
}

#[test]
fn an_xpath_two_construct_under_a_one_point_zero_binding_says_so_by_name() {
    let error = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt">
             <pattern><rule context="a">
               <assert test="matches(@x, '[0-9]+')">m</assert>
             </rule></pattern>
           </schema>"#,
    )
    .unwrap_err();
    assert_contains!(error.to_string(), "matches()");
    assert_contains!(error.to_string(), "XPath 2.0");
    // And it says what to do about it.
    assert_contains!(error.to_string(), "xslt2");
}

#[test]
fn an_unsupported_query_binding_is_refused_by_default_and_can_be_forced() {
    // XPath 3.1 and later remain refused: the crate implements 1.0, 2.0,
    // and the phase-1 subset of 3.0, and accepting 3.1 would overclaim —
    // it adds maps and arrays, which this crate does not have.
    let source = r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xpath31">
                      <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
                    </schema>"#;

    let error = Schema::from_str(source).unwrap_err();
    assert!(
        matches!(error, Error::UnsupportedQueryBinding { .. }),
        "{error}"
    );

    let forced = SchemaOptions::new().with_allow_unknown_query_binding(true);
    assert!(Schema::from_str_with(source, &forced).is_ok());
}

#[test]
fn a_missing_namespace_prefix_is_caught_before_validation() {
    let error = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="inv:invoice"><assert test="b">m</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap_err();
    assert_contains!(error.to_string(), "inv");
    assert_contains!(error.to_string(), "not declared");
}

#[test]
fn schema_metadata_is_available_after_compiling() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"
                   id="s1" schemaVersion="3" defaultPhase="quick">
             <title>My rules</title>
             <phase id="quick"><active pattern="p"/></phase>
             <pattern id="p"><rule context="a"><assert test="b">m</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();

    assert_eq!(schema.id(), Some("s1"));
    assert_eq!(schema.title(), Some("My rules"));
    assert_eq!(schema.schema_version(), Some("3"));
    assert_eq!(schema.default_phase(), Some("quick"));
    assert_eq!(schema.phases().collect::<Vec<_>>(), vec!["quick"]);
}

#[test]
fn the_legacy_schematron_namespace_still_compiles() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://www.ascc.net/xml/schematron">
             <pattern><rule context="a"><assert test="b">legacy</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let report = schema
        .validate(&Document::from_str("<a/>").unwrap())
        .unwrap();
    assert_eq!(report.failures().next().unwrap().text, "legacy");
}

#[test]
fn a_document_that_is_not_well_formed_reports_line_and_column() {
    let error = Document::from_str("<a>\n  <b>\n</a>").unwrap_err();
    match error {
        Error::XmlParse { line, .. } => assert!(line >= 1),
        other => panic!("expected a parse error, got {other}"),
    }
}

#[test]
fn external_entities_are_never_resolved() {
    // No DTD processing means XXE is structurally impossible rather than
    // merely switched off.
    let error =
        Document::from_str(r#"<!DOCTYPE a [<!ENTITY x SYSTEM "file:///etc/passwd">]><a>&x;</a>"#)
            .unwrap_err();
    assert_contains!(error.to_string(), "entity");
}

#[test]
fn pattern_documents_validates_external_files() {
    // `@documents` is Schematron's own mechanism for cross-document
    // validation: the expression names URIs, and the pattern's rules run
    // against each named document instead of against the instance.
    let directory =
        std::env::temp_dir().join(format!("schematron-documents-test-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("good.xml"),
        "<part><name>Widget</name></part>",
    )
    .unwrap();
    std::fs::write(directory.join("bad.xml"), "<part/>").unwrap();
    let instance = directory.join("catalog.xml");
    std::fs::write(
        &instance,
        r#"<catalog><ref href="good.xml"/><ref href="bad.xml"/></catalog>"#,
    )
    .unwrap();

    // The context node for @documents is the root node, matching the ISO
    // XSLT skeleton, so the path starts at the document element.
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern id="external" documents="catalog/ref/@href">
               <rule context="part">
                 <assert test="name">An external part must have a name.</assert>
               </rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();

    let document = Document::from_path(&instance).unwrap();
    let report = schema.validate(&document).unwrap();

    // One active-pattern run per external document.
    assert_eq!(report.patterns.len(), 2);
    assert_eq!(report.patterns[0].documents.as_deref(), Some("good.xml"));
    assert_eq!(report.patterns[1].documents.as_deref(), Some("bad.xml"));
    // Only the second document breaks the rule.
    assert_eq!(report.count_failures(), 1);

    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn schema_variables_keep_the_instance_nodes_inside_a_documents_pattern() {
    // `$expected` is bound once, against the instance. Inside a pattern
    // whose rules run over an external document it must still be the
    // instance's node, not the node at the same arena index in the target.
    // `/`, locations and pattern-level `let` belong to the target.
    let schema = compile_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <let name="expected" value="/order/@total"/>
             <pattern documents="order/@invoice">
               <let name="lines" value="count(//line)"/>
               <rule context="invoice">
                 <assert test="@total = $expected">invoice <value-of select="@total"/> does not match order <value-of select="$expected"/></assert>
                 <assert test="count(/invoice/line) = $lines">target root</assert>
                 <assert test="$lines = 2">lines <value-of select="$lines"/></assert>
               </rule>
             </pattern>
           </schema>"#,
        &[
            ("good.xml", r#"<invoice total="10"><line/><line/></invoice>"#),
            ("bad.xml", r#"<invoice total="12"><line/></invoice>"#),
        ],
    )
    .unwrap();

    let good = Document::from_str(r#"<order total="10" invoice="good.xml"/>"#).unwrap();
    assert_eq!(schema.validate(&good).unwrap().count_failures(), 0);

    let bad = Document::from_str(r#"<order total="10" invoice="bad.xml"/>"#).unwrap();
    for options in [
        schematron_core::validate::ValidateOptions::new(),
        schematron_core::validate::ValidateOptions::new().with_parallel_patterns(true),
    ] {
        let report = schema.validate_with(&bad, &options).unwrap();
        let found: Vec<_> = report
            .failures()
            .map(|f| (f.location.as_str(), f.text.trim()))
            .collect();
        assert_eq!(
            found,
            vec![
                ("/invoice[1]", "invoice 12 does not match order 10"),
                ("/invoice[1]", "lines 1"),
            ]
        );
    }
}

#[test]
fn an_xpath_two_kind_test_under_one_point_zero_is_named_in_the_error() {
    let error = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="a"><assert test="a/attribute()">m</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap_err();
    assert_contains!(error.to_string(), "attribute() kind test");
}

#[test]
fn a_bad_literal_regex_in_replace_fails_at_compile_time() {
    let error = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="a"><assert test="replace(., '(', 'x') = ''">m</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap_err();
    assert!(matches!(error, Error::XPathSyntax { .. }), "{error}");
}

#[test]
fn abstract_pattern_parameter_names_follow_xml_name_rules() {
    // Digits, `-` and `.` may follow the first character; `_` and
    // non-ASCII letters may start a name. An unsubstituted `$name` would be
    // an unbound variable and fail to compile.
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern abstract="true" id="t">
               <rule context="$_u"><assert test="$v-1 = $a.b and $p2 and $é">m</assert></rule>
             </pattern>
             <pattern is-a="t">
               <param name="_u" value="a"/><param name="v-1" value="1"/><param name="a.b" value="1"/>
               <param name="p2" value="true()"/><param name="é" value="true()"/>
             </pattern>
           </schema>"#,
    )
    .unwrap();
    let report = schema
        .validate(&Document::from_str("<a/>").unwrap())
        .unwrap();
    assert_eq!(report.count_fired_rules(), 1);
    assert_eq!(report.count_failures(), 0);
}

#[test]
fn an_include_fragment_matches_only_an_id() {
    // An earlier element has another attribute whose value is the fragment
    // name. Only `@id` (or `@xml:id`) identifies the included element.
    let schema = compile_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"><include href="lib.sch#frag"/></schema>"#,
        &[(
            "lib.sch",
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern id="other"><rule context="frag"><assert test="false()">wrong</assert></rule></pattern>
                 <pattern id="frag"><rule context="a"><assert test="false()">right</assert></rule></pattern>
               </schema>"#,
        )],
    )
    .unwrap();
    let report = schema
        .validate(&Document::from_str("<a/>").unwrap())
        .unwrap();
    let texts: Vec<_> = report
        .failures()
        .map(|f| f.text.trim().to_string())
        .collect();
    assert_eq!(texts, vec!["right"]);
}

#[test]
fn foreign_elements_in_a_message_contribute_only_their_text() {
    // A foreign `value-of` is not Schematron's, and a foreign `b` keeps
    // its text.
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" xmlns:h="urn:h">
             <pattern><rule context="a">
               <assert test="false()">x<h:value-of select="'no'"/><h:b>bold</h:b></assert>
             </rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let report = schema
        .validate(&Document::from_str("<a/>").unwrap())
        .unwrap();
    assert_eq!(report.failures().next().unwrap().text, "xbold");
}

#[test]
fn every_operand_and_operator_of_a_chain_is_checked_at_compile_time() {
    let wrap = |binding: &str, test: &str| {
        Schema::from_str(&format!(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"{binding}>
                 <pattern><rule context="a"><assert test="{test}">m</assert></rule></pattern>
               </schema>"#
        ))
    };
    // An unbound variable in the last operand is a compile error.
    let error = wrap("", "1 + 1 + 1 + $nope = 3").unwrap_err();
    assert_contains!(error.to_string(), "nope");
    // So is a function from a later XPath version, and an operator.
    let error = wrap("", "1 + 1 + upper-case('a')").unwrap_err();
    assert_contains!(error.to_string(), "XPath 2.0");
    let error = wrap("", "1 = 1 eq 1").unwrap_err();
    assert_contains!(error.to_string(), "XPath 2.0");
    let error = wrap(r#" queryBinding="xslt2""#, "1 + 1 + 1 || 1").unwrap_err();
    assert_contains!(error.to_string(), "XPath 3.0");
    // A bad literal pattern in a later operand is caught, too.
    let error = wrap(
        r#" queryBinding="xslt2""#,
        "1 + 1 + count(matches('a', '(')) = 0",
    )
    .unwrap_err();
    assert!(matches!(error, Error::XPathSyntax { .. }), "{error}");
    // The first operand is checked as well as the later ones.
    let error = wrap("", "$nope + 1 + 1 = 2").unwrap_err();
    assert_contains!(error.to_string(), "nope");
    let error = wrap("", "upper-case('a') + 1 + 1").unwrap_err();
    assert_contains!(error.to_string(), "XPath 2.0");
    // And a well-formed chain compiles.
    assert!(wrap(
        r#" queryBinding="xslt3""#,
        "1 + 1 + 1 = 3 and (1 = 1 = true())"
    )
    .is_ok());
}

#[test]
fn loading_from_a_path_reports_the_binding_version_and_names_a_bad_file() {
    let example =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../schematron/examples/invoice.sch");
    let schema = Schema::from_path(&example).unwrap();
    assert_eq!(schema.version(), schematron_core::xpath::XPathVersion::V1);
    assert_eq!(schema.query_binding().as_str(), None);

    let missing = example.with_file_name("no-such.sch");
    let error = Schema::from_path(&missing).unwrap_err();
    assert!(matches!(error, Error::Io { .. }), "{error}");

    // Bytes that are no encoding the reader knows, then XML that is not
    // well-formed: both errors name the file.
    for (name, content) in [("encoding", &[0xFF_u8][..]), ("markup", b"<a>")] {
        let path =
            std::env::temp_dir().join(format!("schematron-bad-{name}-{}.sch", std::process::id()));
        std::fs::write(&path, content).unwrap();
        let error = Schema::from_path(&path).unwrap_err();
        std::fs::remove_file(&path).unwrap();
        assert_contains!(error.to_string(), "schematron-bad-");
    }
}

#[test]
fn annotation_expressions_are_compiled_at_every_scope() {
    let schema = |root: &str, phase: &str, pattern: &str, rule: &str| {
        Schema::from_str(&format!(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
            {root}<phase id="one">{phase}<active pattern="a"/></phase>
            <pattern id="a">{pattern}<rule context="r">{rule}
            <assert test="true()">ok</assert></rule></pattern></schema>"#
        ))
    };
    let bad = r#"<p><span><value-of select="bogus("/></span></p>"#;
    let bad_title = r#"<title><emph><name path="bad("/></emph></title>"#;
    for result in [
        schema(bad, "", "", ""),
        schema("", bad, "", ""),
        schema("", "", bad, ""),
        schema("", "", "", bad),
        schema(bad_title, "", "", ""),
        schema("", "", bad_title, ""),
    ] {
        assert!(
            matches!(result, Err(Error::XPathSyntax { .. })),
            "{result:?}"
        );
    }
    // Both elements are allowed in a title, but a name cannot contain markup.
    let nested = "<title><name><emph/></name></title>";
    for result in [schema(nested, "", "", ""), schema("", "", nested, "")] {
        let message = result.unwrap_err().to_string();
        assert_contains!(message, "<emph> is not allowed inside <name>");
    }
    let title = r#"<title><emph>hello</emph><span><name path="."/></span></title>"#;
    let compiled = schema(
        title,
        "",
        title,
        r#"<p><value-of select="document('unused.xml')"/></p>"#,
    )
    .unwrap();
    assert!(compiled.streaming_eligible().is_ok());
    assert!(compiled
        .validate(&Document::from_str("<r/>").unwrap())
        .unwrap()
        .is_valid());
    assert_eq!(compiled.title(), Some("hello"));
    assert_eq!(compiled.model().title_content.len(), 2);
    assert_eq!(
        compiled.model().title_content,
        compiled.patterns()[0].title_content
    );
}

#[test]
fn abstract_annotations_share_pattern_parameter_substitution() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
        <pattern abstract="true" id="template">
        <title>Goods <emph><value-of select="$item"/></emph></title>
        <p><span><dir value="ltr"><name path="$item"/></dir></span></p>
        <rule context="r"><p><value-of select="$item"/></p><assert test="true()">ok</assert></rule>
        </pattern><pattern is-a="template"><param name="item" value="@item"/></pattern>
        </schema>"#,
    )
    .unwrap();
    let pattern = &schema.patterns()[0];
    assert_eq!(pattern.title_content.len(), 2);
    assert_eq!(pattern.paragraphs.len(), 1);
    assert_eq!(pattern.rules[0].paragraphs.len(), 1);
}
