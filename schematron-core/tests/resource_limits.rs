//! Limits on what a small input can ask for: namespace nodes, strings held in
//! sequences, and XPath work across a whole document.

use schematron_core::validate::ValidateOptions;
use schematron_core::xml::MAX_NAMESPACE_NODES;
use schematron_core::{Document, Schema};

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
        "for $i in 1 to 200 return count(tokenize($m, 'z'))",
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

    // Splitting a string past MAX_SEQUENCE_ITEMS must fail without materializing
    // millions of Item::String entries.
    let too_many_commas = format!("<r>{}</r>", ",".repeat(1_000_000));
    let item_limit_error = validate(
        &rule("/r", "count(tokenize(., ',')) gt 0"),
        &too_many_commas,
    )
    .unwrap_err();
    assert!(
        item_limit_error.contains("exceeds the limit of 1000000"),
        "{item_limit_error}"
    );
    let max_commas = format!("<r>{}</r>", ",".repeat(999_999));
    assert_eq!(
        validate(
            &rule("/r", "count(tokenize(., ',')) eq 1000000"),
            &max_commas
        ),
        Ok(0)
    );

    // Distinct nested elements sharing one large tail payload exceed
    // MAX_SEQUENCE_BYTES in `data()` and `distinct-values()` without holding
    // all strings simultaneously.
    let nested_doc = |depth: usize| {
        use std::fmt::Write as _;

        let mut open = String::new();
        for i in 0..depth {
            let _ = write!(open, "<a>{i}:");
        }
        let payload = "x".repeat(1_048_576);
        let close = "</a>".repeat(depth);
        format!("<r>{open}{payload}{close}</r>")
    };
    let over_bytes_doc = nested_doc(140);
    for expr in ["count(data(//a)) gt 0", "count(distinct-values(//a)) gt 0"] {
        let error = validate(&rule("/r", expr), &over_bytes_doc).unwrap_err();
        assert!(error.contains("bytes of strings"), "{expr}: {error}");
    }
    let within_bytes_doc = nested_doc(100);
    for expr in [
        "count(data(//a)) eq 100",
        "count(distinct-values(//a)) eq 100",
    ] {
        assert_eq!(
            validate(&rule("/r", expr), &within_bytes_doc),
            Ok(0),
            "{expr}"
        );
    }
}

/// The fixed part and the part per node of the scaled allowance the `g03`
/// fixtures run under: a ten-thousandth and a thousandth of the shipped ones,
/// so that they reach the same boundaries with small documents.
const FIXED: u64 = 1_000;
const PER_NODE: u64 = 10;

fn scaled<T>(body: impl FnOnce() -> T) -> T {
    Schema::with_scaled_work_allowance(FIXED, PER_NODE, body)
}

#[test]
fn g03_the_shipped_allowance_is_pinned() {
    assert_eq!(Schema::shipped_work_allowance(), (100_000_000, 10_000));

    // The boundary itself: `<r><e/></r>` is three nodes (the root, `r` and
    // `e`), whole or as a skeleton and one record, so the allowance is
    // exactly FIXED + 3 * PER_NODE items.
    let document = "<r><e/></r>";
    let exact = FIXED + 3 * PER_NODE;
    let within = rule("r/e", &format!("count(1 to {exact}) gt 0"));
    let over = rule("r/e", &format!("count(1 to {}) gt 0", exact + 1));
    scaled(|| {
        assert_eq!(validate(&within, document), Ok(0));
        assert_eq!(stream(&within, document), Ok(0));
        for error in [validate(&over, document), stream(&over, document)] {
            let error = error.unwrap_err();
            assert!(
                error.contains(&format!(
                    "more than {FIXED} items plus {PER_NODE} for each node"
                )),
                "{error}"
            );
        }
    });

    // The scaled allowance ends with the closure that set it.
    assert_eq!(validate(&over, document), Ok(0));
}

#[test]
fn g03_work_is_bounded_over_a_whole_pattern_at_shipped_settings() {
    // One end-to-end refusal at the shipped allowance, so slower than the
    // rest: a million items for each of 105 nodes is past 100,000,000 plus
    // 10,000 per node, which allows about 101 of them.
    let items = "<r>".to_string() + &"<e/>".repeat(105) + "</r>";
    let error = validate(&rule("e", "count(1 to 1000000) gt 0"), &items).unwrap_err();
    assert!(
        error.contains("more than 100000000 items plus 10000 for each node"),
        "{error}"
    );
}

#[test]
fn g03_work_is_bounded_over_a_whole_pattern() {
    // A hundred items for each of 200 nodes: FIXED plus PER_NODE per node
    // allows about 30 of them, while any one node is well under FIXED, so a
    // budget that restarted per node or per record would pass.
    let items = "<r>".to_string() + &"<e/>".repeat(200) + "</r>";
    let costly = "count(1 to 100) gt 0";
    scaled(|| {
        for (what, schema) in [
            ("rule", rule("e", costly)),
            ("predicate", rule("/r", &format!("count(e[{costly}]) gt 0"))),
            (
                "key",
                schema(
                    r#"<key name="k" match="e" use="string(count(1 to 100))"/><pattern><rule context="/r"><assert test="true()">no</assert></rule></pattern>"#,
                ),
            ),
        ] {
            let error = validate(&schema, &items).unwrap_err();
            assert!(error.contains("over the whole document"), "{what}: {error}");
        }
        let error = stream(&rule("r/e", costly), &items).unwrap_err();
        assert!(error.contains("over the whole document"), "{error}");

        // Parallel patterns refuse the same thing: the workers run under the
        // caller's allowance, not the shipped one.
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
    });
}

#[test]
fn g03_a_large_document_earns_a_large_allowance() {
    // 5 items for each of 300 nodes is 1,500, past FIXED: only the part that
    // grows with the document, whole or record by record, lets it through.
    let items = "<r>".to_string() + &"<e/>".repeat(300) + "</r>";
    let lookup = "some $i in 1 to 5 satisfies $i eq 1";
    scaled(|| {
        assert_eq!(validate(&rule("e", lookup), &items), Ok(0));
        assert_eq!(stream(&rule("r/e", lookup), &items), Ok(0));
    });
    // And the fixed part alone would not.
    Schema::with_scaled_work_allowance(FIXED, 0, || {
        assert!(validate(&rule("e", lookup), &items).is_err());
        assert!(stream(&rule("r/e", lookup), &items).is_err());
    });
}
