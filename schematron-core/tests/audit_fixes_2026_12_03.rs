//! Regression tests for the 2026-12-03 audit. The task numbers are those in
//! the repository's `tasks.md`.

use schematron_core::xml::Document;
use schematron_core::{Schema, ValidateOptions};

/// An XPath 2.0 schema with one rule on the root holding `body`.
fn schema_with(body: &str) -> String {
    format!(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="/*">{body}</rule></pattern>
           </schema>"#
    )
}

fn holds(test: &str, xml: &str) -> bool {
    let source = schema_with(&format!(r#"<assert test="{test}">no</assert>"#));
    let schema = Schema::from_str(&source).unwrap_or_else(|e| panic!("{test}: {e}"));
    let document = Document::from_str(xml).unwrap();
    schema
        .validate(&document)
        .unwrap_or_else(|e| panic!("{test}: {e}"))
        .is_valid()
}

#[track_caller]
fn all_hold(tests: &[&str], xml: &str) {
    let failed: Vec<_> = tests.iter().filter(|test| !holds(test, xml)).collect();
    assert!(failed.is_empty(), "did not hold: {failed:#?}");
}

fn compile_error(source: &str) -> String {
    Schema::from_str(source).unwrap_err().to_string()
}

#[test]
fn d14_the_documented_decimal_conversion_compiles_and_holds() {
    let documented = "xs:decimal(xs:double('0.1'))";
    let spec = include_str!("../../schematron/spec/xpath2/index.md");
    assert!(
        spec.contains(&format!("`{documented}` is exactly")),
        "spec/xpath2/ no longer shows the expression this test checks"
    );
    all_hold(&[&format!("{documented} = 0.1")], "<r/>");
}

#[test]
fn d02_aggregates_of_nothing_are_the_empty_sequence() {
    all_hold(
        &[
            "empty(min(@amount))",
            "empty(max(@amount))",
            "empty(avg(@amount))",
            "empty(min(()))",
            "empty(max(()))",
            "empty(avg(()))",
            "min((3, 1)) = 1",
            "max((3, 1)) = 3",
            "avg((3, 1)) = 2",
        ],
        "<r/>",
    );
}

#[test]
fn d04_regex_flag_x_follows_xpath_not_the_rust_crate() {
    all_hold(
        &[
            "not(matches('ab', '^a#b$', 'x'))",
            "matches('a#b', '^a#b$', 'x')",
            "matches(' ', '^[a b]$', 'x')",
            "matches('ab', ' ^ a b $ ', 'x')",
            "matches(']', '^[\\] x]$', 'x')",
            "matches('[a', '^\\[ a$', 'x')",
            "matches('7', '^\\ d$', 'x')",
            "replace('a#b', ' # ', '-', 'x') = 'a-b'",
            "count(tokenize('a b', '[ ]', 'x')) = 2",
        ],
        "<r/>",
    );
}

#[test]
fn d06_duplicate_abstract_ids_are_refused() {
    let first = r#"<rule abstract="true" id="m"><assert test="false()">a</assert></rule>"#;
    let second = r#"<rule abstract="true" id="m"><assert test="true()">b</assert></rule>"#;
    for (a, b) in [(first, second), (second, first)] {
        let error = compile_error(&format!(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern>{a}{b}<rule context="r"><extends rule="m"/></rule></pattern>
               </schema>"#
        ));
        assert!(error.contains("more than once"), "{error}");

        let patterns = [a, b].map(|rule| {
            let rule = rule.replace(r#"abstract="true" id="m""#, r#"context="r""#);
            format!(r#"<pattern abstract="true" id="p">{rule}</pattern>"#)
        });
        let error = compile_error(&format!(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 {}{}<pattern is-a="p"/>
               </schema>"#,
            patterns[0], patterns[1]
        ));
        assert!(error.contains("more than once"), "{error}");
    }
    // The control: one declaration still compiles.
    Schema::from_str(&format!(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>{first}<rule context="r"><extends rule="m"/></rule></pattern>
           </schema>"#
    ))
    .unwrap();
}

#[test]
fn d09_large_integer_range_endpoints_stay_exact() {
    all_hold(
        &[
            "string(9007199254740993 to 9007199254740993) = '9007199254740993'",
            "string(-9007199254740993 to -9007199254740993) = '-9007199254740993'",
            "count(9007199254740993 to 9007199254740992) = 0",
            "count(-9007199254740992 to -9007199254740993) = 0",
            "count(9007199254740993 to 9007199254740995) = 3",
        ],
        "<r/>",
    );
}

#[test]
fn d10_general_and_value_comparison_agree_on_durations() {
    let d = |lexical: &str| format!("xs:dayTimeDuration('{lexical}')");
    let (two, one) = (d("P2D"), d("P1D"));
    let months = "xs:yearMonthDuration('P0M')";
    let seconds = d("PT0S");
    for test in [
        format!("{two} > {one}"),
        format!("{two} >= {one}"),
        format!("{one} &lt; {two}"),
        format!("{one} &lt;= {one}"),
        format!("{two} gt {one}"),
        format!("{months} = {seconds}"),
        format!("{months} eq {seconds}"),
        format!("not({months} != {seconds})"),
        format!("{two} != {one}"),
        format!("not({one} > {two})"),
        format!("({one}, {two}) = {two}"),
    ] {
        assert!(holds(&test, "<r/>"), "{test}");
    }
}

#[test]
fn d12_an_unknown_schematron_element_in_a_message_is_refused() {
    for body in [
        r#"<assert test="false()">Invalid <value-off select="@ref"/></assert>"#,
        r#"<assert test="false()"><emph><value-off/></emph></assert>"#,
        r#"<assert test="false()"><b xmlns="urn:html"><value-off xmlns="http://purl.oclc.org/dsdl/schematron"/></b></assert>"#,
    ] {
        let error = compile_error(&schema_with(body));
        assert!(error.contains("value-off"), "{error}");
        assert!(error.contains("not a Schematron element"), "{error}");
    }
    // Every place that holds mixed content refuses it.
    let bad = "<value-off/>";
    let good = r#"<pattern><rule context="a"><assert test="b">m</assert></rule></pattern>"#;
    for body in [
        format!("<p>{bad}</p>{good}"),
        format!(r#"<phase id="q"><p>{bad}</p></phase>{good}"#),
        format!(r#"<phase id="q"><let name="v">{bad}</let></phase>{good}"#),
        format!(r#"<let name="v">{bad}</let>{good}"#),
        format!(r"<pattern><p>{bad}</p></pattern>{good}"),
        format!(r#"<pattern><let name="v">{bad}</let></pattern>{good}"#),
        format!(r#"<pattern><rule context="a"><let name="v">{bad}</let></rule></pattern>"#),
        format!(r#"{good}<diagnostics><diagnostic id="d">{bad}</diagnostic></diagnostics>"#),
        format!(r#"{good}<properties><property id="p">{bad}</property></properties>"#),
        format!("<p><emph>{bad}</emph></p>{good}"),
        format!("<p><span>{bad}</span></p>{good}"),
        format!("<p><dir>{bad}</dir></p>{good}"),
        format!("<p><title>{bad}</title></p>{good}"),
    ] {
        let error = compile_error(&format!(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">{body}</schema>"#
        ));
        assert!(error.contains("value-off"), "{body}: {error}");
    }
    // Foreign presentation markup still contributes its text.
    let source =
        schema_with(r#"<assert test="false()">a <b xmlns="urn:html">bold</b> word</assert>"#);
    Schema::from_str(&source).unwrap();
}

/// Both readers, since they share the checks but not the loop.
fn both_readers(xml: &str) -> [(&'static str, Result<(), String>); 2] {
    let tree = Document::from_str(xml).map(drop).map_err(|e| e.to_string());
    let source = schema_with(r#"<assert test="true()">no</assert>"#);
    let schema = Schema::from_str(&source).unwrap();
    let streamed = schema
        .validate_streaming(xml.as_bytes(), &ValidateOptions::default())
        .map(drop)
        .map_err(|e| e.to_string());
    [("tree", tree), ("streaming", streamed)]
}

#[test]
fn d01_malformed_names_declarations_and_characters_are_refused() {
    let control = '\u{1}';
    let mut bad: Vec<String> = [
        "<1invoice/>",
        "<-a/>",
        "<r><.a/></r>",
        r#"<r xmlns:1p="urn:p"><1p:x/></r>"#,
        r#"<r xmlns:p="urn:p"><p:1x/></r>"#,
        r#"<r 1a="x"/>"#,
        r#"<r a&amp;b="x"/>"#,
        "<?1ok data?><r/>",
        "<r><?a<b data?></r>",
        r#"<?xml encoding="UTF-8"?><r/>"#,
        "<?xml ?><r/>",
        r#"<?xml version="2.0"?><r/>"#,
        r#"<?xml version="1."?><r/>"#,
        r"<?xml version=1.0?><r/>",
        r#"<?xml version="1.0'?><r/>"#,
        r#"<?xml version "1.0"?><r/>"#,
        r#"<?xml version="1.0"encoding="UTF-8"?><r/>"#,
        r#"<?xml version="1.0" standalone="maybe"?><r/>"#,
        r#"<?xml version="1.0" encoding="1x"?><r/>"#,
        r#"<?xml version="1.0" standalone="no" encoding="UTF-8"?><r/>"#,
        r#"<?xml version="1.0" other="x"?><r/>"#,
    ]
    .map(String::from)
    .to_vec();
    bad.extend([
        format!("<r>a{control}b</r>"),
        format!(r#"<r x="a{control}b"/>"#),
        format!("<r><![CDATA[{control}]]></r>"),
        format!("<r><!--{control}--></r>"),
        format!("<r><?p {control}?></r>"),
        "<r>\u{fffe}</r>".to_string(),
    ]);
    let accepted: Vec<_> = bad
        .iter()
        .flat_map(|xml| {
            both_readers(xml)
                .into_iter()
                .filter(|(_, outcome)| outcome.is_ok())
                .map(move |(reader, _)| (reader, xml))
        })
        .collect();
    assert!(accepted.is_empty(), "accepted: {accepted:#?}");
}

#[test]
fn d01_legal_names_and_declarations_are_still_accepted() {
    for xml in [
        "<facture·1 année='x'/>",
        "<データ/>",
        "<_a-b.c9/>",
        r#"<é:ü xmlns:é="urn:p" é:ß="1"/>"#,
        "<\u{10000}/>",
        "<?a-b.c data?><r/>",
        "<r>\t\r\n\u{85}\u{10ffff}</r>",
        r#"<?xml version="1.0"?><r/>"#,
        r#"<?xml version = '1.1' encoding='utf-8' standalone="yes" ?><r/>"#,
        r#"<?xml version="1.0" standalone="no"?><r/>"#,
    ] {
        for (reader, outcome) in both_readers(xml) {
            assert_eq!(outcome, Ok(()), "{reader}: {xml}");
        }
    }
}

/// A scratch directory holding `files`, removed on drop.
struct Files(std::path::PathBuf);

impl Files {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let root =
            std::env::temp_dir().join(format!("schematron-audit-{name}-{}", std::process::id()));
        for (path, body) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        }
        Self(root)
    }

    /// The findings of validating `in.xml` against `body`, from disk.
    fn findings(&self, body: &str, options: &ValidateOptions) -> Result<Vec<String>, String> {
        let source = format!(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">{body}</schema>"#
        );
        let schema = Schema::from_str(&source).map_err(|e| e.to_string())?;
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

fn sequential_and_parallel() -> [ValidateOptions; 2] {
    [
        ValidateOptions::new(),
        ValidateOptions::new().with_parallel_patterns(true),
    ]
}

#[test]
fn d03_a_target_leaves_primary_nodes_with_their_own_base_and_keys() {
    let files = Files::new(
        "d03",
        &[
            ("in.xml", r#"<r id="A"/>"#),
            ("ref.xml", r#"<ref origin="primary"/>"#),
            ("sub/ref.xml", r#"<ref origin="target"/>"#),
            ("sub/target.xml", r#"<r id="T"/>"#),
        ],
    );
    let pattern = r#"<pattern documents="'sub/target.xml'"><rule context="/*">
        <let name="here" value="."/>
        <assert test="document('ref.xml', $primary)/ref/@origin = 'primary'">base of a primary node</assert>
        <assert test="document('ref.xml', $here)/ref/@origin = 'target'">base of a target node</assert>
        <assert test="count($primary[key('k', @id)]) = 1">key in the primary document</assert>
        <assert test="count($here[key('k', @id)]) = 1">key in the target</assert>
        <assert test="count($here[key('k', 'A')]) = 0 and key('k', 'T')">keys stay per document</assert>
      </rule></pattern>"#;
    // A second pattern, so that the parallel run has something to split.
    let body = format!(
        r#"<let name="primary" value="/r"/><key name="k" match="r" use="@id"/>{pattern}{pattern}"#
    );
    for options in sequential_and_parallel() {
        assert_eq!(files.findings(&body, &options), Ok(Vec::new()));
    }
}

#[test]
fn d07_a_missing_document_in_a_branch_not_taken_is_not_an_error() {
    let files = Files::new(
        "d07",
        &[
            ("in.xml", "<r/>"),
            ("dir.xml", "<catalog/>"),
            ("empty.xml", "<other/>"),
            ("old.xml", "<catalog/>"),
        ],
    );
    let assertion = |test: &str| {
        format!(r#"<pattern><rule context="/*"><assert test="{test}">no</assert></rule></pattern>"#)
    };
    for options in sequential_and_parallel() {
        // The branch that names the missing file is not taken.
        let unused = assertion(
            "if (document('dir.xml')/catalog) then true() else exists(document('gone.xml'))",
        );
        assert_eq!(files.findings(&unused, &options), Ok(Vec::new()));
        // The inverse: the condition is false and the fallback is real.
        let used = assertion(
            "if (document('empty.xml')/catalog) then false() else exists(document('old.xml'))",
        );
        assert_eq!(files.findings(&used, &options), Ok(Vec::new()));
        // A missing file that the resolved flow needs is still reported.
        for needed in [
            "if (document('empty.xml')/catalog) then true() else exists(document('gone.xml'))",
            "exists(document('gone.xml'))",
        ] {
            let error = files.findings(&assertion(needed), &options).unwrap_err();
            assert!(error.contains("gone.xml"), "{error}");
        }
    }
}

#[test]
fn d08_one_external_document_has_one_root() {
    let files = Files::new(
        "d08",
        &[
            ("in.xml", "<r/>"),
            ("catalog.xml", r#"<c name="top"/>"#),
            ("sub/catalog.xml", r#"<c name="sub"/>"#),
            ("sub/anchor.xml", "<a/>"),
        ],
    );
    let body = r#"<pattern><rule context="/*">
        <assert test="count(document('catalog.xml') | document('catalog.xml', .)) = 1">base</assert>
        <assert test="count(document('catalog.xml') | document('./catalog.xml')) = 1">spelling</assert>
        <assert test="count(document('catalog.xml') | document('sub/../catalog.xml')) = 1">parent</assert>
        <assert test="count(document('catalog.xml') | document('catalog.xml', document('sub/anchor.xml'))) = 2">two real files</assert>
      </rule></pattern>"#;
    for options in sequential_and_parallel() {
        assert_eq!(files.findings(body, &options), Ok(Vec::new()));
    }
}

#[test]
fn d13_a_cached_expression_is_still_checked_for_each_use() {
    // Legal as a test, then illegal as a rule context, in both orders.
    let as_test = r#"<pattern><rule context="r"><assert test="true()">m</assert></rule></pattern>"#;
    let as_context =
        r#"<pattern><rule context="true()"><assert test="1">m</assert></rule></pattern>"#;
    for body in [
        format!("{as_test}{as_context}"),
        format!("{as_context}{as_test}"),
    ] {
        compile_error(&format!(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">{body}</schema>"#
        ));
    }
    Schema::from_str(&schema_with(
        r#"<assert test="@a">m</assert><assert test="@a">m</assert>"#,
    ))
    .unwrap();
}
