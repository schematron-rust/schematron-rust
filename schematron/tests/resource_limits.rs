//! Limits on what a small input can ask for: namespace nodes, strings held in
//! sequences, and XPath work across a whole document.

use schematron::validate::ValidateOptions;
use schematron::xml::MAX_NAMESPACE_NODES;
use schematron::{Document, Schema};

fn schema(body: &str) -> Schema {
    Schema::from_str(&format!(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt3">{body}</schema>"#
    ))
    .unwrap()
}

fn rule(context: &str, test: &str) -> Schema {
    schema(&format!(
        r#"<pattern><rule context="{context}"><assert test="{test}">no</assert></rule></pattern>"#
    ))
}

fn declarations(prefixes: usize) -> String {
    (0..prefixes)
        .map(|n| [" xmlns:p", &n.to_string(), "=\"u:", &n.to_string(), "\""].concat())
        .collect()
}

fn declaring(prefixes: usize, children: usize) -> String {
    let declarations = declarations(prefixes);
    format!("<r{declarations}>{}</r>", "<e/>".repeat(children))
}

fn validate(schema: &Schema, document: &str) -> Result<usize, String> {
    let document = Document::from_str(document).map_err(|e| e.to_string())?;
    schema
        .validate(&document)
        .map(|report| report.failures().count())
        .map_err(|e| e.to_string())
}

fn stream(schema: &Schema, document: &str) -> Result<usize, String> {
    schema
        .validate_streaming(document.as_bytes(), &ValidateOptions::new())
        .map(|report| report.failures().count())
        .map_err(|e| e.to_string())
}

#[test]
fn g01_namespace_nodes_are_capped() {
    // 1,001 bindings (with `xml`) on 2,001 elements is about twice the cap.
    let wide = declaring(1_000, 2_000);
    let error = Document::from_str(&wide).unwrap_err().to_string();
    assert!(error.contains("namespace nodes"), "{error}");

    // Many elements with a few namespaces are ordinary, past the fixed part
    // of the cap too: the length of the source adds to it.
    let long = declaring(9, MAX_NAMESPACE_NODES / 10 + 10);
    assert!(Document::from_str(&long).is_ok());
}

#[test]
fn g01_streaming_counts_only_the_nodes_it_holds() {
    let any = rule("r/e", "true()");
    // Over a million namespace nodes in all, never more than a few at once.
    assert_eq!(stream(&any, &declaring(1_000, 1_100)), Ok(0));

    let nested = format!(
        "<r><a{}>{}</a></r>",
        declarations(1_000),
        "<e/>".repeat(1_100)
    );
    let error = stream(&any, &nested).unwrap_err();
    assert!(error.contains("namespace nodes"), "{error}");
}

#[test]
fn g02_strings_held_in_sequences_are_capped_together() {
    // $m is 1 MiB.
    let big = "let $k := '0123456789abcdef' return \
               let $a := concat($k,$k,$k,$k,$k,$k,$k,$k) return \
               let $b := concat($a,$a,$a,$a,$a,$a,$a,$a) return \
               let $c := concat($b,$b,$b,$b,$b,$b,$b,$b) return \
               let $d := concat($c,$c,$c,$c,$c,$c,$c,$c) return \
               let $e := concat($d,$d,$d,$d) return \
               let $m := concat($e,$e,$e,$e) return ";
    for held in [
        "count(for $i in 1 to 200 return $m) gt 0",
        "count((1 to 200) ! $m) gt 0",
        "count(for-each(1 to 200, function($i) { $m })) gt 0",
        "count(for-each-pair(1 to 200, 1 to 200, function($i, $j) { $m })) gt 0",
        "let $s := for $i in 1 to 70 return $m return count(($s, $s)) gt 0",
    ] {
        let error = validate(&rule("/r", &format!("{big}{held}")), "<r/>").unwrap_err();
        assert!(error.contains("bytes of strings"), "{held}: {error}");
    }

    // Under the cap, and a fold that only ever keeps one string.
    for kept in [
        "count(for $i in 1 to 100 return $m) eq 100",
        "string-length(fold-left(1 to 200, '', function($a, $i) { ($m, $a)[1] })) eq 1048576",
    ] {
        assert_eq!(
            validate(&rule("/r", &format!("{big}{kept}")), "<r/>"),
            Ok(0),
            "{kept}"
        );
    }
}

#[test]
fn g03_work_is_bounded_over_a_whole_pattern() {
    // A million items for each of 200 nodes: 100,000,000 plus 10,000 per
    // node allows about 100 of them.
    let items = "<r>".to_string() + &"<e/>".repeat(200) + "</r>";
    let costly = "count(1 to 1000000) gt 0";
    for (what, schema) in [
        ("rule", rule("e", costly)),
        ("predicate", rule("/r", &format!("count(e[{costly}]) gt 0"))),
        (
            "key",
            schema(
                r#"<key name="k" match="e" use="string(count(1 to 1000000))"/><pattern><rule context="/r"><assert test="true()">no</assert></rule></pattern>"#,
            ),
        ),
    ] {
        let error = validate(&schema, &items).unwrap_err();
        assert!(error.contains("over the whole document"), "{what}: {error}");
    }
    let error = stream(&rule("r/e", costly), &items).unwrap_err();
    assert!(error.contains("over the whole document"), "{error}");

    // Parallel patterns refuse the same thing.
    let two = schema(&format!(
        r#"<pattern><rule context="e"><assert test="{costly}">no</assert></rule></pattern><pattern><rule context="e"><assert test="true()">no</assert></rule></pattern>"#
    ));
    let document = Document::from_str(&items).unwrap();
    let parallel = two.validate_with(
        &document,
        &ValidateOptions::new().with_parallel_patterns(true),
    );
    assert!(parallel
        .unwrap_err()
        .to_string()
        .contains("over the whole document"));
}

#[test]
fn g03_a_large_document_earns_a_large_allowance() {
    // 5,000 items for each of 30,000 nodes is 150,000,000, past the fixed part.
    let items = "<r>".to_string() + &"<e/>".repeat(30_000) + "</r>";
    let lookup = "some $i in 1 to 5000 satisfies $i eq 1";
    assert_eq!(validate(&rule("e", lookup), &items), Ok(0));
    assert_eq!(stream(&rule("r/e", lookup), &items), Ok(0));
}
