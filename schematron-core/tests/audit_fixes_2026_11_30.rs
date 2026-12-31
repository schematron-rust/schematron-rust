//! Regression tests for high-priority defects found in the 2026-11-30 audit.
//!
//! Each test exercises a defect that previously crashed, hung, exhausted
//! memory, or produced a silently wrong validation result.

use std::sync::Arc;

use schematron_core::schema::{FileResolver, MemoryResolver, Resolver, SchemaOptions};
use schematron_core::xml::Document;
use schematron_core::xpath::{evaluate, parse, EvalContext, Namespaces, Variables, XPathVersion};
use schematron_core::{Error, Schema, ValidateOptions};

fn eval_v3(expr: &str, xml: &str) -> Result<schematron_core::xpath::Value, String> {
    let document = Document::from_str(xml).unwrap();
    let variables = Variables::new();
    let namespaces = Namespaces::new();
    let context = EvalContext::new(
        &document,
        document.document_element().unwrap(),
        &variables,
        &namespaces,
    )
    .with_version(XPathVersion::V3);
    let parsed = parse(expr).map_err(|e| e.to_string())?;
    evaluate(&parsed, &context).map_err(|e| e.to_string())
}

fn check_v3(expr: &str, xml: &str) -> bool {
    eval_v3(expr, xml)
        .unwrap_or_else(|e| panic!("{expr} failed: {e}"))
        .to_boolean()
}

// --- C1: Recursive inline function call depth ---

#[test]
fn recursive_inline_function_hits_call_depth_limit_instead_of_overflowing_stack() {
    let err = eval_v3("let $f := function($s) { $s($s) } return $f($f)", "<a/>").unwrap_err();
    assert!(err.contains("nested more than"), "{err}");
}

// --- C2: `to` range bounds >= 2^53 ---

#[test]
fn range_at_or_above_two_pow_53_terminates_and_rejects_huge_bounds() {
    assert!(check_v3(
        "count(9007199254740992 to 9007199254740992) = 1",
        "<a/>"
    ));
    assert!(check_v3(
        "count(9007199254740992 to 9007199254740994) = 3",
        "<a/>"
    ));
    let err = eval_v3(
        "1000000000000000000000000000000 to 1000000000000000000000000000000",
        "<a/>",
    )
    .unwrap_err();
    assert!(err.contains("exact integer range"), "{err}");
}

// --- C3: Exponential string and sequence growth limits ---

#[test]
fn exponential_string_and_sequence_doubling_are_bounded() {
    for expr in [
        "fold-left(1 to 26, 'a', function($a, $x) { $a || $a })",
        "fold-left(1 to 26, 'a', function($a, $x) { concat($a, $a) })",
        "fold-left(1 to 26, 'a', function($a, $x) { string-join(($a, $a), '') })",
        "fold-left(1 to 10, 'a', function($s, $i) { replace($s, 'a', 'aaaaaaaaaa') })",
    ] {
        let err = eval_v3(expr, "<a/>").unwrap_err();
        assert!(err.contains("exceeds the limit"), "{expr}: {err}");
    }

    // String-join separator overflow path and replace tail overflow path.
    let err = eval_v3(
        "let $big := fold-left(1 to 23, 'a', function($a, $x) { $a || $a }) \
         return string-join(('x', 'y', 'z'), $big)",
        "<a/>",
    )
    .unwrap_err();
    assert!(err.contains("exceeds the limit"), "{err}");

    let err = eval_v3(
        "let $big := fold-left(1 to 23, 'b', function($a, $x) { $a || $a }) \
         return replace('a' || $big, 'a', $big || $big)",
        "<a/>",
    )
    .unwrap_err();
    assert!(err.contains("exceeds the limit"), "{err}");

    // Sequence doubling in fold-left and nested let.
    let err = eval_v3(
        "fold-left(1 to 22, (1), function($a, $x) { ($a, $a) })",
        "<a/>",
    )
    .unwrap_err();
    assert!(err.contains("exceeds the limit"), "{err}");
}

// --- H1: Schema DAG expansion bombs ---

#[test]
fn extends_rule_dag_expansion_bomb_is_refused() {
    let mut rules =
        String::from(r#"<rule abstract="true" id="r0"><assert test="a">m</assert></rule>"#);
    for i in 1..=20 {
        rules.push_str(&format!(
            r#"<rule abstract="true" id="r{i}"><extends rule="r{}"/><extends rule="r{}"/></rule>"#,
            i - 1,
            i - 1
        ));
    }
    let schema = format!(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               {rules}
               <rule context="x"><extends rule="r20"/></rule>
             </pattern>
           </schema>"#
    );
    let err = Schema::from_str(&schema).unwrap_err();
    assert!(err.to_string().contains("exceeds the limit"), "{err}");

    // Same DAG bomb using `<let>` items instead of `<assert>`.
    let mut let_rules =
        String::from(r#"<rule abstract="true" id="l0"><let name="v" value="1"/></rule>"#);
    for i in 1..=20 {
        let_rules.push_str(&format!(
            r#"<rule abstract="true" id="l{i}"><extends rule="l{}"/><extends rule="l{}"/></rule>"#,
            i - 1,
            i - 1
        ));
    }
    let let_schema = format!(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               {let_rules}
               <rule context="x"><extends rule="l20"/></rule>
             </pattern>
           </schema>"#
    );
    let err = Schema::from_str(&let_schema).unwrap_err();
    assert!(err.to_string().contains("exceeds the limit"), "{err}");
}

#[test]
fn include_href_dag_expansion_bomb_is_refused() {
    let mut rules =
        String::from(r#"<rule abstract="true" id="r0"><assert test="a">m</assert></rule>"#);
    for i in 1..=20 {
        rules.push_str(&format!(
            r##"<rule abstract="true" id="r{i}"><extends href="#r{}"/><extends href="#r{}"/></rule>"##,
            i - 1,
            i - 1
        ));
    }
    let schema = format!(
        r##"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               {rules}
               <rule context="x"><extends href="#r20"/></rule>
             </pattern>
           </schema>"##
    );
    let err = Schema::from_str(&schema).unwrap_err();
    assert!(err.to_string().contains("exceeds the limit"), "{err}");
}

// --- H2: Streaming inter-record and epilog memory bounds ---

#[test]
fn streaming_discards_inter_record_and_epilog_comments() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="item"><assert test="@ok">bad</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let mut xml = String::from("<items>");
    for _ in 0..500 {
        xml.push_str("<!-- inter-record comment -->");
    }
    xml.push_str("<item ok='1'/></items>");
    for _ in 0..500 {
        xml.push_str("<!-- epilog comment -->");
    }
    let report = schema
        .validate_streaming(xml.as_bytes(), &ValidateOptions::new())
        .unwrap();
    assert!(report.is_valid());
}

// --- H3: max_failures(0) refused consistently ---

#[test]
fn max_failures_zero_is_refused_in_both_modes() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="item"><assert test="@ok">bad</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let opts = ValidateOptions::new().with_max_failures(0);
    let doc = Document::from_str("<items><item/></items>").unwrap();
    assert!(matches!(
        schema.validate_with(&doc, &opts),
        Err(Error::InvalidOption {
            option: "max_failures",
            ..
        })
    ));
    assert!(matches!(
        schema.validate_streaming("<items><item/></items>".as_bytes(), &opts),
        Err(Error::InvalidOption {
            option: "max_failures",
            ..
        })
    ));
}

// --- H4: XML 1.0 CharRef and Namespaces 1.0 constraints ---

#[test]
fn invalid_xml_char_refs_and_namespace_declarations_are_rejected() {
    for bad in [
        "<a>&#0;</a>",
        "<a>&#1;</a>",
        "<a>&#xFFFE;</a>",
        "<a>&#xFFFF;</a>",
        "<a>&#X41;</a>",
        "<a>&#+65;</a>",
        "<a>&#x+41;</a>",
        "<a>&#;</a>",
        "<a>&#x;</a>",
        r#"<a xmlns:xml="urn:evil"/>"#,
        r#"<a xmlns:xml=""/>"#,
        r#"<a xmlns:p="http://www.w3.org/XML/1998/namespace"/>"#,
        r#"<a xmlns:xmlns="urn:x"/>"#,
        r#"<a xmlns:p="http://www.w3.org/2000/xmlns/"/>"#,
        r#"<a xmlns="http://www.w3.org/2000/xmlns/"/>"#,
        r#"<a xmlns:p=""/>"#,
        r#"<a xmlns:="urn:x"/>"#,
        r#"<a xmlns:p:q="urn:x"/>"#,
        r#"<r xmlns="urn:d"><:a/></r>"#,
        r#"<p: xmlns:p="urn:p"/>"#,
        r#"<p:a:b xmlns:p="urn:p"/>"#,
    ] {
        assert!(Document::from_str(bad).is_err(), "should reject: {bad}");
    }

    // Legal bindings still succeed.
    assert!(Document::from_str(
        r#"<a xmlns="urn:d" xmlns:xml="http://www.w3.org/XML/1998/namespace"><b xmlns=""/></a>"#
    )
    .is_ok());
}

// --- H5: XPath parser and lexer fixes ---

#[test]
fn if_branches_do_not_swallow_commas_and_unary_minus_binds_tighter_than_type_and_arrow() {
    assert!(check_v3(
        "concat(if (true()) then 'a' else 'b', 'c') = 'ac'",
        "<a/>"
    ));
    assert!(check_v3(
        "count((if (true()) then 1 else 2, 3)) = 2",
        "<a/>"
    ));
    assert!(check_v3("-1 instance of xs:integer", "<a/>"));
    assert!(check_v3(
        "(-1 cast as xs:string) instance of xs:string",
        "<a/>"
    ));
    assert!(check_v3("(-1 => abs()) = 1", "<a/>"));
}

#[test]
fn lexer_disambiguates_clause_keywords_and_sequence_type_occurrence_indicators() {
    let xml = "<root><a/><div/><mod/></root>";
    assert!(check_v3("count(if (true()) then * else a) = 3", xml));
    assert!(check_v3("count(for $x in * return *) = 9", xml));
    assert!(check_v3("count(let $x := 1 return *) = 3", xml));
    assert!(check_v3("some $x in * satisfies *", xml));
    assert!(check_v3("exists(if (true()) then div else mod)", xml));
    assert!(check_v3("(1, 2) instance of xs:integer+ and true()", xml));
    assert!(check_v3("(a) instance of element(a)* or false()", xml));
    assert!(check_v3("(1) treat as xs:integer+ eq 1", xml));
    // Ordinary binary `+`/`*` after names/numbers remain unaffected.
    assert!(check_v3("to * 2 = 6", "<r><to>3</to></r>"));
    assert!(check_v3("1 + and = 5", "<r><and>4</and></r>"));
    assert!(check_v3("(1 + 2) + 3 = 6", "<r/>"));
    // Unmatched paren and non-type-operator lookbehind edge cases.
    assert!(parse("a + b").is_ok());
    assert!(parse("a b + c").is_err());
    assert!(parse("a b c + and").is_err());
    assert!(parse(") + and").is_err());
}

// --- H6: Zero-arg context functions under simple map `!` ---

#[test]
fn zero_arg_context_functions_use_context_item_inside_simple_map() {
    let xml = "<root xml:lang='en'>hello<a/></root>";
    assert!(check_v3(
        "string-join(('a', 'bb') ! string-length(), ',') = '1,2'",
        xml
    ));
    assert!(check_v3(
        "string-join(('  a  b ', ' c ') ! normalize-space(), '|') = 'a b|c'",
        xml
    ));
    assert!(check_v3("string-join((1, 2) ! string(), ',') = '1,2'", xml));
    assert!(check_v3("sum(('10', '20') ! number()) = 30", xml));
    assert!(check_v3("name(()) = ''", xml));
    assert!(check_v3("name(reverse(a)) = 'a'", xml));

    for bad in [
        "(1, 2) ! name()",
        "(1, 2) ! lang('en')",
        "(true#0) ! string()",
        "(true#0) ! string-length()",
        "(true#0) ! normalize-space()",
        "(true#0) ! number()",
        "name((1))",
        "name((1, 2))",
    ] {
        assert!(eval_v3(bad, xml).is_err(), "should error: {bad}");
    }
}

// --- H7: Sequence general comparisons ---

#[test]
fn general_comparisons_on_sequences_respect_nan_numeric_nodes_and_exact_decimals() {
    assert!(!check_v3("(number('x'), 1) = (number('x'))", "<a/>"));
    assert!(check_v3(
        "(number('x'), number('x')) != (number('x'))",
        "<a/>"
    ));
    assert!(check_v3("(1, 2) = n", "<root><n>01</n></root>"));
    assert!(check_v3("(xs:double(1), 2) = n", "<root><n>01</n></root>"));
    assert!(check_v3("(true(), false()) = true()", "<a/>"));
    assert!(check_v3(
        "(100000000000000000, 0) < 100000000000000001",
        "<a/>"
    ));
    assert!(check_v3("('a', 'b') = 'b'", "<a/>"));
    assert!(check_v3("(1, 2) < n", "<root><n>3</n></root>"));
}

// --- H8: Cross-kind temporal type safety & implicit timezone subtraction ---

#[test]
fn temporal_operations_reject_cross_kind_mixing_and_respect_implicit_timezone() {
    for bad in [
        "year-from-date(xs:time('12:00:00'))",
        "timezone-from-date(xs:time('12:00:00Z'))",
        "xs:date('1972-12-31') = xs:time('00:00:00')",
        "xs:date('2020-01-01') = xs:dateTime('2020-01-01T00:00:00')",
        "xs:time('12:00:00') + xs:yearMonthDuration('P1M')",
        "xs:yearMonthDuration('P1M') + xs:time('12:00:00')",
        "1 + xs:date('2020-01-01')",
    ] {
        assert!(eval_v3(bad, "<a/>").is_err(), "should error: {bad}");
    }

    let document = Document::from_str("<a/>").unwrap();
    let variables = Variables::new();
    let namespaces = Namespaces::new();
    let context = EvalContext::new(
        &document,
        document.document_element().unwrap(),
        &variables,
        &namespaces,
    )
    .with_version(XPathVersion::V2)
    .with_implicit_timezone(120);
    let expr =
        parse("xs:dateTime('2020-01-01T12:00:00') - xs:dateTime('2020-01-01T10:00:00Z') eq xs:dayTimeDuration('PT0S')")
            .unwrap();
    assert!(evaluate(&expr, &context).unwrap().to_boolean());
}

// --- H9, H10, H11: @documents, document(), key() scoping, subject/name sequences, FileResolver ---

#[derive(Debug)]
struct RelativeMemoryResolver {
    inner: MemoryResolver,
}

impl Resolver for RelativeMemoryResolver {
    fn resolve(&self, href: &str, base: Option<&str>) -> schematron_core::Result<String> {
        let key = self.rebase(href, base).unwrap_or_else(|| href.to_string());
        self.inner.resolve(&key, None)
    }
}

#[derive(Debug)]
struct NoRebaseMemoryResolver {
    inner: MemoryResolver,
}

impl Resolver for NoRebaseMemoryResolver {
    fn resolve(&self, href: &str, _base: Option<&str>) -> schematron_core::Result<String> {
        self.inner.resolve(href, None)
    }

    fn rebase(&self, _href: &str, _base: Option<&str>) -> Option<String> {
        None
    }
}

#[test]
fn pattern_documents_sees_schema_variables_handles_sequences_and_rebases_target_uri() {
    let resolver = Arc::new(RelativeMemoryResolver {
        inner: MemoryResolver::new()
            .with("dir/sub/target.xml", "<target/>")
            .with("dir/sub/sibling.xml", "<ok/>")
            .with("dir/a.xml", "<a/>")
            .with("dir/b.xml", "<b/>"),
    });

    let schema = Schema::from_str_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <let name="target" value="'sub/target.xml'"/>
             <pattern documents="$target">
               <rule context="target">
                 <assert test="ends-with(resolve-uri('sibling.xml'), 'sub/sibling.xml')">bad base</assert>
                 <assert test="document('sibling.xml', .)/ok">missing sibling</assert>
               </rule>
             </pattern>
             <pattern documents="('a.xml', 'b.xml')">
               <rule context="b">
                 <assert test="false()">saw b</assert>
               </rule>
             </pattern>
             <pattern documents="()">
               <rule context="*">
                 <assert test="false()">never</assert>
               </rule>
             </pattern>
           </schema>"#,
        &SchemaOptions::new().with_resolver(resolver),
    )
    .unwrap();

    let mut doc = Document::from_str("<root/>").unwrap();
    doc.set_base_uri("dir/instance.xml");
    let report = schema.validate(&doc).unwrap();
    let messages: Vec<&str> = report.failures().map(|f| f.text.as_str()).collect();
    assert_eq!(messages, vec!["saw b"]);

    // Resolver returning None from rebase() falls back to the raw URI.
    let no_rebase = Arc::new(NoRebaseMemoryResolver {
        inner: MemoryResolver::new().with("t.xml", "<t/>"),
    });
    let fallback_schema = Schema::from_str_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern documents="'t.xml'">
               <rule context="t"><assert test="true()">ok</assert></rule>
             </pattern>
           </schema>"#,
        &SchemaOptions::new().with_resolver(no_rebase),
    )
    .unwrap();
    assert!(fallback_schema
        .validate(&Document::from_str("<root/>").unwrap())
        .unwrap()
        .is_valid());
}

#[test]
fn document_function_handles_sequences_function_lookup_pass1_errors_and_max_failures() {
    let mut builder = MemoryResolver::new().with("other.xml", "<other><bad/></other>");
    for i in 1..=9 {
        builder = builder.with(format!("{i}.xml"), "<ok/>");
    }
    let resolver = Arc::new(builder);

    // XPath 3.0 function-lookup('document', 1) triggers document loading.
    let schema = Schema::from_str_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt3">
             <pattern>
               <rule context="root">
                 <assert test="empty(function-lookup('document', 1)('other.xml')//bad)">found bad</assert>
                 <assert test="count(document(('1.xml', '2.xml'))) = 2">two docs</assert>
                 <assert test="empty(document(()))">empty docs</assert>
                 <assert test="exists(document('1.xml', reverse(.))/ok)">seq base</assert>
                 <assert test="exactly-one(document('1.xml')/ok)">pass1 safe</assert>
               </rule>
             </pattern>
           </schema>"#,
        &SchemaOptions::new().with_resolver(resolver.clone()),
    )
    .unwrap();
    let report = schema
        .validate(&Document::from_str("<root/>").unwrap())
        .unwrap();
    let messages: Vec<&str> = report.failures().map(|f| f.text.as_str()).collect();
    assert_eq!(messages, vec!["found bad"]);

    // Non-node scalar and non-node sequence in 2nd arg both error cleanly.
    for test_expr in ["document('1.xml', 1)", "document('1.xml', (1, 2))"] {
        let bad_schema = Schema::from_str_with(
            &format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
                     <pattern>
                       <rule context="root">
                         <assert test="{test_expr}">bad base</assert>
                       </rule>
                     </pattern>
                   </schema>"#
            ),
            &SchemaOptions::new().with_resolver(resolver.clone()),
        )
        .unwrap();
        assert!(bad_schema
            .validate(&Document::from_str("<root/>").unwrap())
            .is_err());
    }

    // 9 elements with max_failures(1) do not starve document discovery.
    let cap_schema = Schema::from_str_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="r">
                 <assert test="document(@href)/ok">missing ok</assert>
               </rule>
             </pattern>
           </schema>"#,
        &SchemaOptions::new().with_resolver(resolver),
    )
    .unwrap();
    let mut xml = String::from("<root>");
    for i in 1..=9 {
        xml.push_str(&format!("<r href='{i}.xml'/>"));
    }
    xml.push_str("</root>");
    let report = cap_schema
        .validate_with(
            &Document::from_str(&xml).unwrap(),
            &ValidateOptions::new().with_max_failures(1),
        )
        .unwrap();
    assert!(report.is_valid());
}

#[test]
fn keys_are_scoped_to_the_context_nodes_document() {
    let resolver =
        Arc::new(MemoryResolver::new().with("other.xml", "<other><part id='B'/></other>"));

    let schema = Schema::from_str_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt3">
             <key name="parts" match="part" use="@id"/>
             <pattern>
               <rule context="doc">
                 <assert test="exists(key('parts', 'A'))">A in instance</assert>
                 <assert test="empty(document('other.xml')/other ! key('parts', 'A'))">A not in other</assert>
                 <assert test="exists(document('other.xml')/other ! key('parts', 'B'))">B in other</assert>
               </rule>
             </pattern>
           </schema>"#,
        &SchemaOptions::new().with_resolver(resolver),
    )
    .unwrap();

    let report = schema
        .validate(&Document::from_str("<doc><part id='A'/></doc>").unwrap())
        .unwrap();
    assert!(
        report.is_valid(),
        "unexpected failures: {:?}",
        report.failures().collect::<Vec<_>>()
    );
}

#[test]
fn subject_and_name_path_accept_xpath_two_node_sequences() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern>
               <rule context="root">
                 <assert test="false()" subject="(child, @id)">Bad <name path="(child, @id)"/></assert>
                 <assert test="false()" subject="(1, 'x')">Fallback seq</assert>
                 <assert test="false()" subject="'x'">Fallback scalar</assert>
               </rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();
    let report = schema
        .validate(&Document::from_str("<root id='1'><child/></root>").unwrap())
        .unwrap();
    let failures: Vec<_> = report.failures().collect();
    assert_eq!(failures[0].location, "/root[1]/child[1]");
    assert_eq!(failures[0].text, "Bad child");
    assert_eq!(failures[1].location, "/root[1]");
    assert_eq!(failures[2].location, "/root[1]");
}

#[test]
fn file_resolver_refuses_uppercase_http_and_rebases_file_uris() {
    let resolver = FileResolver::new();
    assert!(resolver
        .resolve("HTTP://example.com/schema.sch", None)
        .is_err());
    assert!(resolver
        .resolve("HTTPS://example.com/schema.sch", None)
        .is_err());
    let rebased = resolver.rebase("c.sch", Some("file:///tmp/dir/b.sch"));
    assert_eq!(rebased.as_deref(), Some("/tmp/dir/c.sch"));
}

// --- Wave 2: XML WFCs, Streaming I/O, Locations, SVRL, Text, CLI ---

#[test]
fn xml_well_formedness_rejects_raw_lt_in_attr_cdata_end_in_text_xml_pi_and_deep_empty() {
    assert!(Document::from_str(r#"<a x="<"/>"#).is_err());
    assert!(Document::from_str(r#"<a x="&lt;"/>"#).is_ok());
    assert!(Document::from_str("<a>]]></a>").is_err());
    assert!(Document::from_str("<a><?XML foo?></a>").is_err());
    assert!(Document::from_str("<a><??></a>").is_err());

    let deep_empty = format!("{}<b/>{}", "<a>".repeat(1024), "</a>".repeat(1024));
    assert!(Document::from_str(&deep_empty).is_err());
}

#[test]
fn streaming_preserves_io_errors_with_source() {
    use std::error::Error as _;
    struct FailingReader;
    impl std::io::Read for FailingReader {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "denied",
            ))
        }
    }
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="item"><assert test="@ok">m</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let err = schema
        .validate_streaming(FailingReader, &ValidateOptions::new())
        .unwrap_err();
    assert!(matches!(err, Error::Io { .. }), "{err:?}");
    assert!(err.source().is_some());
}

#[test]
fn document_locations_emit_valid_xpath_for_default_ns_and_dual_quote_uris() {
    let doc = Document::from_str(
        r#"<a xmlns="urn:default" xmlns:q="http://example.com/'&quot;"><q:b/></a>"#,
    )
    .unwrap();
    let root = doc.document_element().unwrap();
    let default_ns = doc
        .namespaces(root)
        .iter()
        .copied()
        .find(|&n| doc.name(n).is_some_and(|name| name.local.is_empty()))
        .unwrap();
    let ns_loc = doc.location(default_ns);
    assert!(
        ns_loc.ends_with("/namespace::*[local-name()='']"),
        "{ns_loc}"
    );
    assert!(parse(&ns_loc).is_ok(), "{ns_loc}");

    let child = doc.children(root)[0];
    let child_loc = doc.location(child);
    assert!(child_loc.contains("concat("), "{child_loc}");
    assert!(parse(&child_loc).is_ok(), "{child_loc}");

    let sq_doc = Document::from_str(r#"<a xmlns:q="http://example.com/it's"><q:b/></a>"#).unwrap();
    let sq_child = sq_doc.children(sq_doc.document_element().unwrap())[0];
    let quoted_location = sq_doc.location(sq_child);
    assert!(
        quoted_location.contains("\"http://example.com/it's\""),
        "{quoted_location}"
    );
    assert!(parse(&quoted_location).is_ok(), "{quoted_location}");
}

#[test]
fn svrl_preserves_cr_omits_empty_patterns_in_findings_only_and_reads_inline_rich_text() {
    use schematron_core::{Report, SvrlOptions, TextOptions};

    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern id="clean"><rule context="a"><assert test="true()">ok</assert></rule></pattern>
             <pattern id="rep"><rule context="a"><report test="true()">note</report></rule></pattern>
             <pattern id="cr"><rule context="a"><assert test="false()">a&#13;b</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let report = schema
        .validate(&Document::from_str("<a/>").unwrap())
        .unwrap();

    // CR survives SVRL round-trip via `&#13;` in `escape_text`.
    let svrl = report.to_svrl();
    assert!(svrl.contains("a&#13;b"), "{svrl}");
    let round_tripped = Report::from_svrl(&svrl).unwrap();
    assert_eq!(round_tripped.failures().next().unwrap().text, "a\rb");

    // findings_only omits patterns with no emitted findings.
    let findings_only = report.to_svrl_with(&SvrlOptions::findings_only());
    assert!(!findings_only.contains("id=\"clean\""), "{findings_only}");
    assert!(findings_only.contains("id=\"rep\""), "{findings_only}");
    assert!(findings_only.contains("id=\"cr\""), "{findings_only}");

    let mut no_reports = SvrlOptions::findings_only();
    no_reports.include_successful_reports = false;
    let only_asserts = report.to_svrl_with(&no_reports);
    assert!(!only_asserts.contains("id=\"rep\""), "{only_asserts}");

    // Inline rich text inside bare diagnostic-reference is preserved.
    let external_svrl = r#"<svrl:schematron-output xmlns:svrl="http://purl.oclc.org/dsdl/svrl">
        <svrl:active-pattern id="p1"/>
        <svrl:fired-rule context="a"/>
        <svrl:failed-assert test="false()" location="/a[1]">
          <svrl:text>bad</svrl:text>
          <svrl:diagnostic-reference diagnostic="d1">Value <svrl:emph>42</svrl:emph> invalid.</svrl:diagnostic-reference>
        </svrl:failed-assert>
      </svrl:schematron-output>"#;
    let parsed = Report::from_svrl(external_svrl).unwrap();
    assert_eq!(
        parsed.failures().next().unwrap().diagnostics[0].text,
        "Value 42 invalid."
    );

    // Non-SVRL root error has clean spacing.
    let err = Report::from_svrl("<other/>").unwrap_err().to_string();
    assert!(!err.contains("   "), "{err}");

    // TextOptions::with_reports(false) does not count suppressed reports in summary.
    let report_only_schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="a"><report test="true()">note</report></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let rep_only = report_only_schema
        .validate(&Document::from_str("<a/>").unwrap())
        .unwrap();
    let rendered = rep_only.to_text_with(&TextOptions::new().with_reports(false));
    assert!(rendered.contains("no findings"), "{rendered}");

    // UnsupportedQueryBinding names XPath 2.0 and 3.0 bindings.
    let err = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="bogus">
             <pattern><rule context="a"><assert test="true()">m</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("xslt2") && err.contains("xslt3"), "{err}");
}

#[test]
fn svrl_portability_and_resolver_edge_paths() {
    use schematron_core::SvrlOptions;

    let mut no_reports = SvrlOptions::findings_only();
    no_reports.include_successful_reports = false;
    let mixed_schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern id="mix"><rule context="a">
               <assert test="false()">err</assert>
               <report test="true()">note</report>
             </rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let mixed = mixed_schema
        .validate(&Document::from_str("<a/>").unwrap())
        .unwrap();
    let mixed_svrl = mixed.to_svrl_with(&no_reports);
    assert!(mixed_svrl.contains("svrl:failed-assert"), "{mixed_svrl}");
    assert!(
        !mixed_svrl.contains("svrl:successful-report"),
        "{mixed_svrl}"
    );

    let port_schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="/"><assert test="true()">root</assert></rule>
               <rule context="@*"><let name="x">text</let><assert test="$x != ''">attr</assert></rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();
    assert!(port_schema.portability().is_empty());

    let existing_dir = std::env::temp_dir();
    assert!(schematron_core::schema::DirectoryResolver::new(existing_dir.clone()).is_ok());
    assert!(schematron_core::schema::DirectoryResolver::new(
        existing_dir.join("schematron-nonexistent-resolver-dir-xyz")
    )
    .is_err());

    // Compile-time check_node_test declared & undeclared prefix + streaming resolve-uri#1.
    assert!(Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <ns prefix="p" uri="urn:p"/>
             <pattern><rule context="p:a"><assert test="exists(element(p:a))">ok</assert></rule></pattern>
           </schema>"#,
    )
    .is_ok());
    assert!(Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="a"><assert test="exists(element(p:a))">bad</assert></rule></pattern>
           </schema>"#,
    )
    .is_err());
    let resolve_uri_ref = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt3">
             <pattern><rule context="a"><assert test="exists(resolve-uri#1)">m</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    assert!(resolve_uri_ref
        .validate_streaming(&b"<r><a/></r>"[..], &ValidateOptions::new())
        .is_err());
}

// --- Wave 2: XPath sequences, union, predicates, casting, deep-equal, id, distinct-values ---

#[test]
fn xpath_sequences_work_in_unions_predicates_paths_and_dot_filters() {
    let xml = "<root><a x='1'><c>1</c></a><b><c>2</c></b></root>";
    assert!(check_v3("count(() | a) = 1", xml));
    assert!(check_v3("count(reverse(a) | b) = 2", xml));
    assert!(check_v3("count((a, b) | b) = 2", xml));
    assert!(check_v3("(1, 2, 3)[2] = 2", xml));
    assert!(check_v3("tokenize('a,b,c', ',')[1] = 'a'", xml));
    assert!(check_v3("string(reverse((a, b))[1]/c) = '2'", xml));
    assert!(check_v3("count((a, b)/c) = 2", xml));
    assert!(check_v3("string-join((1, 2, 3)[. > 1], ',') = '2,3'", xml));
    assert!(check_v3("count(a/.[@x='1']) = 1", xml));
    assert!(check_v3(
        "string-join((1, 2, 3) ! .[. > 1], ',') = '2,3'",
        xml
    ));
    assert!(check_v3(
        "empty(() to 5) and empty(1 to ()) and empty(missing to 5)",
        xml
    ));

    // Type errors and predicate error propagation in union, path steps, and dot filters.
    for bad in [
        "(1, 2) | a",
        "a | (1, 2)",
        "'x' | a",
        "(1, 2)/c",
        "(1 div 0)[1]",
        "(a)[1 div 0]",
        "(1, 2)[1 div 0]",
        "(1, 2)[(1, 2)]",
        "(1, 2) ! .[1 div 0]",
        "reverse((a, b))[1 div 0]/c",
    ] {
        assert!(eval_v3(bad, xml).is_err(), "should error: {bad}");
    }
    assert!(parse(".[1").is_err());
    // Under XPath 1.0, predicate on scalar expression is still rejected.
    let document = Document::from_str(xml).unwrap();
    let variables = Variables::new();
    let namespaces = Namespaces::new();
    let context = EvalContext::new(
        &document,
        document.document_element().unwrap(),
        &variables,
        &namespaces,
    );
    assert!(evaluate(&parse("('x')[1]").unwrap(), &context).is_err());
}

#[test]
fn casts_function_item_rejections_deep_equal_id_and_distinct_values_are_conformant() {
    let xml = "<root><a id='x'/><b id='y'/><item><!--c-->h<?pi?>i</item><item>hi</item><item><k/></item></root>";
    for test in [
        "xs:boolean(2) eq true()",
        "xs:boolean(0) eq false()",
        "xs:boolean(number('x')) eq false()",
        "xs:double(true()) eq xs:double(1)",
        "xs:double(false()) eq xs:double(0)",
        "xs:double('1e5') = 100000",
        "xs:double('INF') > 1000000",
        "xs:double('+INF') > 1000000",
        "xs:double('-INF') < -1000000",
        "string(xs:double('NaN')) = 'NaN'",
        "xs:decimal(true()) eq 1.0",
        "xs:decimal(false()) eq 0.0",
        "xs:integer(true()) eq 1",
        "xs:integer(false()) eq 0",
        "xs:integer('+5') eq 5",
        "xs:integer(1.5) eq 1",
        "xs:integer(xs:double(1.5)) eq 1",
        "not('1.0' castable as xs:integer)",
        "not('bad' castable as xs:double)",
        "not(xs:double('INF') castable as xs:integer)",
        "not((true#0) castable as xs:string)",
        "not(deep-equal(item[1], item[2]))",
        "deep-equal(item[2]/text(), item[2]/text())",
        "not(deep-equal(item[1], item[3]))",
        "count(id(('x', 'y'))) = 2",
        "count(distinct-values((xs:date('24000000000000-01-01'), xs:date('24000000000000-01-01')))) = 1",
        "translate('abcba', 'ab', '1') = '1c1'",
    ] {
        assert!(check_v3(test, xml), "{test}");
    }

    for bad in [
        "data((true#0))",
        "deep-equal(true#0, true#0)",
        "deep-equal(1, true#0)",
        "count(distinct-values((xs:date('999999999999999-01-01'), xs:date('999999999999999-01-01'))))",
        "string-join((true#0), ',')",
        "sum((true#0))",
    ] {
        assert!(eval_v3(bad, xml).is_err(), "should error: {bad}");
    }
}

// --- Wave 2: Temporal & duration edge cases ---

#[test]
fn temporal_and_duration_edge_cases_round_trip_and_reject_invalid_forms() {
    for test in [
        "hours-from-dateTime(xs:dateTime('1970-01-01T00:00:00Z') - xs:dayTimeDuration('PT0.0000000000001S')) = 23",
        "string(xs:date('-0044-03-15')) = '-0044-03-15'",
        "xs:date(string(xs:date('-0044-03-15'))) eq xs:date('-0044-03-15')",
        "string(xs:time('10:30:05.5')) = '10:30:05.5'",
        "string(xs:time('10:30:59.9999999')) = '10:30:59.9999999'",
        "empty(xs:date(()))",
        "empty(xs:dayTimeDuration(()))",
        "empty(year-from-date(()))",
        "empty(timezone-from-date(()))",
        "empty(days-from-duration(()))",
        "not('02026-01-01' castable as xs:date)",
        "not('99999999999999999999-01-01' castable as xs:date)",
        "not('2026-+1-+1' castable as xs:date)",
        "not('2026-1x-01' castable as xs:date)",
        "not('+1:00:00' castable as xs:time)",
        "not('10:00:05.' castable as xs:time)",
        "not('P0D' castable as xs:yearMonthDuration)",
        "not('PT0S' castable as xs:yearMonthDuration)",
        "not('P0Y' castable as xs:dayTimeDuration)",
        "not('P1.5D' castable as xs:dayTimeDuration)",
        "not('PT1.S' castable as xs:dayTimeDuration)",
    ] {
        assert!(check_v3(test, "<a/>"), "{test}");
    }

    let huge_sec = format!("xs:dayTimeDuration('PT1{}S')", "0".repeat(310));
    let huge_day = format!("xs:dayTimeDuration('P1{}D')", "0".repeat(305));
    for bad in [
        huge_sec.as_str(),
        huge_day.as_str(),
        "xs:dayTimeDuration('PT1S') div 0",
        "xs:dayTimeDuration('PT1S') div xs:dayTimeDuration('PT0S')",
        "xs:yearMonthDuration('P1M') div xs:yearMonthDuration('P0M')",
        "xs:dayTimeDuration('PT1S') * xs:double('INF')",
        "xs:dayTimeDuration('PT1000000000000000000000000000000S') * xs:double('1e300')",
    ] {
        assert!(eval_v3(bad, "<a/>").is_err(), "should error: {bad}");
    }
}

// --- Wave 2: Schema compile, expand, include, and lint fixes ---

#[test]
fn schema_compile_expand_include_and_lint_bugs_are_fixed() {
    // Parenthesised path start rejected in match pattern.
    for bad_ctx in ["(a)/b", "(ancestor::a)/b"] {
        let schema = format!(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="{bad_ctx}"><assert test="true()">m</assert></rule></pattern>
               </schema>"#
        );
        assert!(Schema::from_str(&schema).is_err(), "{bad_ctx}");
    }

    // Empty param name rejected.
    let empty_param = r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
        <pattern abstract="true" id="t"><rule context="a"><assert test="true()">m</assert></rule></pattern>
        <pattern is-a="t"><param name="" value="x"/></pattern>
      </schema>"#;
    assert!(Schema::from_str(empty_param).is_err());

    // Abstract rule inherits flag/role/subject; @is-a preserves its own <let>;
    // non-ASCII punctuation terminates $param cleanly.
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern abstract="true" id="t">
               <let name="v" value="'base'"/>
               <rule abstract="true" id="r" flag="warn" role="biz" subject="@id">
                 <assert test="false()"><value-of select="concat('«$el»:', $v)"/></assert>
                 <assert test="false()" flag="own-f" role="own-r" subject=".">own</assert>
               </rule>
               <rule context="$el"><extends rule="r"/></rule>
             </pattern>
             <pattern is-a="t" id="i">
               <param name="el" value="item"/>
               <let name="v" value="'override'"/>
             </pattern>
           </schema>"#,
    )
    .unwrap();
    let report = schema
        .validate(&Document::from_str("<root><item id='k'/></root>").unwrap())
        .unwrap();
    let failures: Vec<_> = report.failures().collect();
    assert_eq!(failures[0].flag.as_deref(), Some("warn"));
    assert_eq!(failures[0].role.as_deref(), Some("biz"));
    assert_eq!(failures[0].location, "/root[1]/item[1]/@id");
    assert_eq!(failures[0].text, "«item»:override");
    assert_eq!(failures[1].flag.as_deref(), Some("own-f"));
    assert_eq!(failures[1].role.as_deref(), Some("own-r"));
    assert_eq!(failures[1].location, "/root[1]/item[1]");
}

#[derive(Debug)]
struct CheckingBaseResolver;

impl Resolver for CheckingBaseResolver {
    fn resolve(&self, href: &str, base: Option<&str>) -> schematron_core::Result<String> {
        assert!(
            !base.is_some_and(|b| b.contains('#')),
            "fragment leaked into base URI: {base:?}"
        );
        assert_eq!(href, "ext.sch");
        Ok(
            r#"<assert xmlns="http://purl.oclc.org/dsdl/schematron" test="true()">ok</assert>"#
                .to_string(),
        )
    }
}

#[test]
fn include_base_uri_and_lint_portability_bugs_are_fixed() {
    // Same-document fragment include passes clean base URI (no #fragment).
    let inc_schema = Schema::from_str_with(
        r##"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
              <pattern>
                <rule abstract="true" id="frag"><include href="ext.sch"/></rule>
                <rule context="a"><extends href="#frag"/></rule>
              </pattern>
            </schema>"##,
        &SchemaOptions::new().with_resolver(Arc::new(CheckingBaseResolver)),
    )
    .unwrap();
    assert!(inc_schema
        .validate(&Document::from_str("<a/>").unwrap())
        .unwrap()
        .is_valid());

    // Linter: nested key() and EQNames do not false-positive (kept separate from
    // `key#2` so HashMap iteration order never short-circuits nested-key lookup).
    let nested_key_schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt3">
             <ns prefix="p" uri="urn:p"/>
             <key name="inner" match="p:a" use="@id"/>
             <key name="outer" match="p:b" use="@ref"/>
             <pattern>
               <rule context="Q{urn:p}invoice">
                 <assert test="exists(key('outer', key('inner', @id)))">nested key</assert>
               </rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();
    assert!(
        nested_key_schema.lint().is_empty(),
        "unexpected lints: {:?}",
        nested_key_schema.lint()
    );

    let key_ref_schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt3">
             <key name="dyn" match="c" use="@id"/>
             <pattern>
               <rule context="invoice">
                 <assert test="let $f := key#2 return exists($f('dyn', @id))">key ref</assert>
               </rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();
    assert!(
        key_ref_schema.lint().is_empty(),
        "unexpected lints: {:?}",
        key_ref_schema.lint()
    );

    // Portability: partial flag/role override and phase-let shadowing are detected.
    let port_schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <phase id="p1">
               <let name="x" value="1"/>
               <active pattern="pat"/>
             </phase>
             <pattern id="pat">
               <let name="x" value="2"/>
               <rule context="a" flag="warning">
                 <assert test="$x = 2" role="business">msg</assert>
               </rule>
             </pattern>
             <pattern id="inactive">
               <rule context="b">
                 <assert test="true()">ok</assert>
               </rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();
    let kinds: Vec<_> = port_schema
        .portability()
        .into_iter()
        .map(|l| l.kind)
        .collect();
    assert!(
        kinds.contains(&schematron_core::LintKind::FlagOrRoleOnTheRule),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&schematron_core::LintKind::VariableShadowsAnOuterScope),
        "{kinds:?}"
    );
}

// --- Wave 3: Regex cache, DirectoryResolver, include depth/cycles, lexer/eval/engine/error edges ---

#[test]
fn regex_cache_handles_hits_and_eviction_above_capacity() {
    // 70 distinct patterns exceed MAX_REGEX_CACHE (64), exercising cache insert,
    // eviction/clear, and repeat lookup hits.
    assert!(check_v3(
        "count(for $i in 1 to 70 return if (matches(concat('v', $i), concat('^v', $i, '$'))) then $i else ()) = 70",
        "<a/>",
    ));
    assert!(check_v3(
        "matches('abc', '^a') and matches('ax', '^a')",
        "<a/>"
    ));
}

#[test]
fn directory_resolver_confines_files_and_normalizes_relative_cycles() {
    use schematron_core::schema::DirectoryResolver;

    let base_dir = std::env::temp_dir().join(format!(
        "schematron-dir-resolver-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let root = base_dir.join("root");
    let sub = root.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let outside = base_dir.join("secret.sch");
    let inside = root.join("main.sch");
    let nested = sub.join("part.sch");
    let self_cycle = root.join("self.sch");
    std::fs::write(&outside, "<secret/>").unwrap();
    std::fs::write(&inside, "<pattern/>").unwrap();
    std::fs::write(&nested, "<rule/>").unwrap();
    std::fs::write(
        &self_cycle,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"><include href="./self.sch"/></schema>"#,
    )
    .unwrap();

    // Missing root fails cleanly with Error::Io.
    assert!(matches!(
        DirectoryResolver::new(base_dir.join("no-such-dir")).unwrap_err(),
        Error::Io { .. }
    ));

    let resolver = DirectoryResolver::new(&root).unwrap();
    assert!(resolver.root().is_absolute());

    // Relative, nested-base, dot-segment, and canonical absolute paths inside root work.
    assert_eq!(resolver.resolve("main.sch", None).unwrap(), "<pattern/>");
    assert_eq!(
        resolver.resolve("./sub/../main.sch", None).unwrap(),
        "<pattern/>"
    );
    assert_eq!(
        resolver.resolve("part.sch", Some("sub/other.sch")).unwrap(),
        "<rule/>"
    );
    let abs_inside = resolver.root().join("main.sch");
    assert_eq!(
        resolver
            .resolve(abs_inside.to_str().unwrap(), None)
            .unwrap(),
        "<pattern/>"
    );
    assert!(resolver
        .rebase("part.sch", Some("sub/other.sch"))
        .unwrap()
        .ends_with("part.sch"));

    // Network URIs, missing files, `../` escapes, and absolute escapes are refused.
    assert!(resolver.resolve("HTTPS://example.com/a.sch", None).is_err());
    assert!(resolver.resolve("missing.sch", None).is_err());
    assert!(resolver.resolve("../secret.sch", None).is_err());
    assert!(resolver
        .resolve(outside.to_str().unwrap(), None)
        .unwrap_err()
        .to_string()
        .contains("outside it is refused"));

    // Normalized `./self.sch` triggers IncludeCycle immediately rather than depth 64.
    let err = Schema::from_path(&self_cycle).unwrap_err();
    assert!(matches!(err, Error::IncludeCycle { .. }), "{err:?}");

    std::fs::remove_dir_all(&base_dir).unwrap();
}

#[test]
fn include_depth_with_base_uri_lexer_namespace_value_of_and_multiline_excerpt() {
    use schematron_core::schema::MemoryResolver;

    // `max_include_depth = 1` allows one include level even when `base_uri` is set,
    // and rejects two levels.
    let resolver = Arc::new(
        MemoryResolver::new()
            .with(
                "level1.sch",
                r#"<pattern xmlns="http://purl.oclc.org/dsdl/schematron"><rule context="a"><assert test="true()">ok</assert></rule></pattern>"#,
            )
            .with(
                "chain1.sch",
                r#"<pattern xmlns="http://purl.oclc.org/dsdl/schematron"><include href="level1.sch"/></pattern>"#,
            ),
    );
    let opts = SchemaOptions::new()
        .with_resolver(resolver)
        .with_base_uri("/schemas/main.sch")
        .with_max_include_depth(1);
    assert!(Schema::from_str_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"><include href="level1.sch"/></schema>"#,
        &opts,
    )
    .is_ok());
    assert!(matches!(
        Schema::from_str_with(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"><include href="chain1.sch"/></schema>"#,
            &opts,
        )
        .unwrap_err(),
        Error::IncludeDepth { limit: 1, .. }
    ));

    // Double-colon wildcard `a:b:*` is rejected by the lexer.
    assert!(parse("a:b:*").is_err());

    // `namespace::` axis never matches prefixed names or non-empty EQNames.
    let ns_xml = r#"<p:root xmlns:p="urn:p"/>"#;
    let ns_schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt3">
             <ns prefix="p" uri="urn:p"/>
             <pattern>
               <rule context="p:root">
                 <assert test="count(namespace::p) = 1">unprefixed matches</assert>
                 <assert test="count(namespace::Q{}p) = 1">empty-uri EQName matches</assert>
                 <assert test="count(namespace::p:p) = 0">prefixed does not match</assert>
                 <assert test="count(namespace::Q{urn:p}p) = 0">non-empty EQName does not match</assert>
               </rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();
    assert!(ns_schema
        .validate(&Document::from_str(ns_xml).unwrap())
        .unwrap()
        .is_valid());

    // `<value-of>` rejects bare and sequence-wrapped function items (FOTY0013).
    for select in ["true#0", "(1, true#0)"] {
        let s = Schema::from_str(&format!(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt3">
                 <pattern><rule context="a"><assert test="false()"><value-of select="{select}"/></assert></rule></pattern>
               </schema>"#
        ))
        .unwrap();
        let err = s
            .validate(&Document::from_str("<a/>").unwrap())
            .unwrap_err();
        assert!(matches!(err, Error::XPathEval { .. }), "{select}: {err:?}");
    }
    let ok_seq = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt3">
             <pattern><rule context="a"><assert test="false()"><value-of select="(1, 2)"/></assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    assert_eq!(
        ok_seq
            .validate(&Document::from_str("<a/>").unwrap())
            .unwrap()
            .failures()
            .next()
            .unwrap()
            .text,
        "1"
    );

    // Multiline XPath syntax error flattens newlines/tabs so the caret stays aligned.
    // Character references preserve literal `\n`/`\t` past XML attribute normalization.
    let err = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="a"><assert test="1 +&#10;&#9;)">m</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("  expression: 1 +  )\n"), "{err}");
}

// --- Wave 4: Cross-subtype duration equality, streaming wrapper attribute `.`, union portability ---

#[test]
fn duration_equality_agrees_across_eq_ne_deep_equal_index_of_and_distinct_values() {
    for test in [
        "xs:yearMonthDuration('P0M') eq xs:dayTimeDuration('PT0S')",
        "not(xs:yearMonthDuration('P0M') ne xs:dayTimeDuration('PT0S'))",
        "xs:yearMonthDuration('P1M') ne xs:dayTimeDuration('P30D')",
        "xs:yearMonthDuration('P1Y') gt xs:yearMonthDuration('P6M')",
        "deep-equal(xs:yearMonthDuration('P0M'), xs:dayTimeDuration('PT0S'))",
        "not(deep-equal(xs:yearMonthDuration('P1M'), xs:dayTimeDuration('P30D')))",
        "index-of((xs:yearMonthDuration('P0M'), xs:yearMonthDuration('P1M')), xs:dayTimeDuration('PT0S')) = 1",
        "count(distinct-values((xs:yearMonthDuration('P0M'), xs:dayTimeDuration('PT0S')))) = 1",
    ] {
        assert!(check_v3(test, "<a/>"), "{test}");
    }
    // Cross-subtype ordering remains a type error.
    assert!(eval_v3(
        "xs:yearMonthDuration('P1M') lt xs:dayTimeDuration('P30D')",
        "<a/>"
    )
    .is_err());
}

#[test]
fn streaming_allows_dot_on_wrapper_attributes_and_finalizes_skeleton() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="orders/@version">
                 <assert test=". = '1'">expected version 1, got <value-of select="."/></assert>
               </rule>
               <rule context="item">
                 <assert test="@ok">missing @ok</assert>
               </rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();

    let good = schema
        .validate_streaming(
            "<orders version='1'><item ok='yes'/></orders>".as_bytes(),
            &ValidateOptions::new(),
        )
        .unwrap();
    assert!(good.is_valid());

    let bad = schema
        .validate_streaming(
            "<orders version='2'><item ok='yes'/></orders>".as_bytes(),
            &ValidateOptions::new(),
        )
        .unwrap();
    let failure = bad.failures().next().unwrap();
    assert_eq!(failure.location, "/orders[1]/@version");
    assert_eq!(failure.text, "expected version 1, got 2");

    // Bare `.` on the wrapper *element* still fails because child text isn't loaded.
    let wrapper_el = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="orders"><assert test=". = 'x'">bad</assert></rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();
    assert!(matches!(
        wrapper_el
            .validate_streaming(
                "<orders><item/></orders>".as_bytes(),
                &ValidateOptions::new()
            )
            .unwrap_err(),
        Error::Streaming { .. }
    ));
}

#[test]
fn portability_detects_non_element_and_colliding_attribute_union_contexts() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <ns prefix="p" uri="urn:p"/>
             <pattern>
               <rule context="a | text()"><assert test="true()">m</assert></rule>
               <rule context="@x | b"><assert test="true()">m</assert></rule>
               <rule context="@p:x | c"><assert test="true()">m</assert></rule>
             </pattern>
             <pattern>
               <rule context="@y | @p:y"><assert test="true()">same rule</assert></rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();
    let lints = schema.portability();
    let kinds: Vec<_> = lints.iter().map(|l| l.kind).collect();
    assert!(
        kinds.contains(&schematron_core::LintKind::ContextSelectsANonElementKind),
        "{kinds:?}"
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|&&k| k == schematron_core::LintKind::CollidingAttributeContexts)
            .count(),
        1,
        "only cross-rule collision should fire, not single-rule @y | @p:y: {lints:?}"
    );
}

// --- Wave 5: XML prolog/DOCTYPE/BOM/empty-name WFCs & duplicate schema IDs ---

#[test]
fn xml_prolog_doctype_empty_name_and_double_bom_are_rejected() {
    // Valid XML declaration + single DOCTYPE still parses cleanly.
    assert!(Document::from_str("<?xml version='1.0'?><!DOCTYPE a><a/>").is_ok());

    for bad in [
        " <?xml version='1.0'?><a/>",
        "<!-- c --><?xml version='1.0'?><a/>",
        "<?xml version='1.0'?><?xml version='1.0'?><a/>",
        "<!DOCTYPE a><!DOCTYPE a><a/>",
        "<a/><!DOCTYPE a>",
        "<></>",
    ] {
        assert!(Document::from_str(bad).is_err(), "should reject: {bad}");
    }

    // Duplicate UTF-8 BOM is rejected rather than silently stripped twice.
    assert!(Document::from_bytes(b"\xEF\xBB\xBF\xEF\xBB\xBF<a/>").is_err());
}

#[test]
fn schema_rejects_duplicate_phase_diagnostic_property_ids_and_conflicting_ns() {
    for bad in [
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <key name="k" match="a" use="@id"/>
             <key name="k" match="b" use="@id"/>
             <pattern><rule context="a"><assert test="true()">ok</assert></rule></pattern>
           </schema>"#,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <phase id="p"><active pattern="pat"/></phase>
             <phase id="p"><active pattern="pat"/></phase>
             <pattern id="pat"><rule context="a"><assert test="true()">ok</assert></rule></pattern>
           </schema>"#,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="a"><assert test="true()">ok</assert></rule></pattern>
             <diagnostics><diagnostic id="d">1</diagnostic><diagnostic id="d">2</diagnostic></diagnostics>
           </schema>"#,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="a"><assert test="true()">ok</assert></rule></pattern>
             <properties><property id="p">1</property><property id="p">2</property></properties>
           </schema>"#,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <ns prefix="p" uri="urn:one"/>
             <ns prefix="p" uri="urn:two"/>
             <pattern><rule context="p:a"><assert test="true()">ok</assert></rule></pattern>
           </schema>"#,
    ] {
        assert!(
            matches!(Schema::from_str(bad).unwrap_err(), Error::Schema { .. }),
            "{bad}"
        );
    }

    // Identical repeated <ns> binding (e.g. from includes) remains allowed.
    let same_ns = r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
        <ns prefix="p" uri="urn:one"/>
        <ns prefix="p" uri="urn:one"/>
        <pattern><rule context="p:a"><assert test="true()">ok</assert></rule></pattern>
      </schema>"#;
    assert!(Schema::from_str(same_ns).is_ok());

    // Non-path rule context and XPath 2.0/3.0 constructs under XPath 1.0 are rejected at compile time.
    assert!(Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="1 + 1"><assert test="true()">ok</assert></rule></pattern>
           </schema>"#,
    )
    .is_err());
    for bad_v1_test in [
        "1 eq 1",
        "unknown() + 1 + 2",
        "1 + 2 + unknown()",
        "1 || 2 || 3",
        "if (true()) then 1 else 2",
        "1 instance of xs:integer",
        "(1, 2)",
        "1 to 2",
        "for $x in a return $x",
    ] {
        let s = format!(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a"><assert test="{bad_v1_test}">m</assert></rule></pattern>
               </schema>"#
        );
        assert!(Schema::from_str(&s).is_err(), "{bad_v1_test}");
    }
    assert!(Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="a"><assert test="matches('a', '[')">m</assert></rule></pattern>
           </schema>"#,
    )
    .is_err());
}

#[derive(Debug)]
struct InfiniteChainResolver;

impl Resolver for InfiniteChainResolver {
    fn resolve(&self, href: &str, _base: Option<&str>) -> schematron_core::Result<String> {
        let next: usize = href
            .trim_start_matches('d')
            .trim_end_matches(".xml")
            .parse()
            .unwrap_or(0)
            + 1;
        Ok(format!("<doc next='d{next}.xml'/>"))
    }
}

#[test]
fn engine_document_loading_and_message_error_paths() {
    use schematron_core::schema::MemoryResolver;

    // `validate_loading_documents` caps chained dynamic document() passes.
    let chain_schema = Schema::from_str_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="root">
               <assert test="count(document(document(document(document(document(document(document(document(document('d1.xml')/doc/@next)/doc/@next)/doc/@next)/doc/@next)/doc/@next)/doc/@next)/doc/@next)/doc/@next)) = 1">chain</assert>
             </rule></pattern>
           </schema>"#,
        &SchemaOptions::new().with_resolver(Arc::new(InfiniteChainResolver)),
    )
    .unwrap();
    assert!(matches!(
        chain_schema
            .validate(&Document::from_str("<root/>").unwrap())
            .unwrap_err(),
        Error::XPathEval { .. }
    ));

    // Malformed XML loaded via document() returns XmlParse.
    let bad_doc_schema = Schema::from_str_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="root"><assert test="count(document('bad.xml')) = 1">m</assert></rule></pattern>
           </schema>"#,
        &SchemaOptions::new()
            .with_resolver(Arc::new(MemoryResolver::new().with("bad.xml", "<broken"))),
    )
    .unwrap();
    assert!(matches!(
        bad_doc_schema
            .validate(&Document::from_str("<root/>").unwrap())
            .unwrap_err(),
        Error::XmlParse { .. }
    ));

    // Error propagation in `@subject`, `<value-of>`, `<name path>`, and `<emph>`.
    for bad_schema in [
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="a"><assert test="false()" subject="1 div 0">m</assert></rule></pattern>
           </schema>"#,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="a"><assert test="false()"><value-of select="1 div 0"/></assert></rule></pattern>
           </schema>"#,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="a"><assert test="false()"><name path="1 div 0"/></assert></rule></pattern>
           </schema>"#,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="a"><assert test="false()"><emph><value-of select="1 div 0"/></emph></assert></rule></pattern>
           </schema>"#,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="a"><assert test="false()"><span class="c"><value-of select="1 div 0"/></span></assert></rule></pattern>
           </schema>"#,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="a"><assert test="false()"><dir value="ltr"><value-of select="1 div 0"/></dir></assert></rule></pattern>
           </schema>"#,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><let name="x" value="1 div 0"/><rule context="a"><assert test="true()">m</assert></rule></pattern>
           </schema>"#,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="a[1 div 0]"><assert test="true()">m</assert></rule></pattern>
           </schema>"#,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern documents="1 div 0"><rule context="a"><assert test="true()">m</assert></rule></pattern>
           </schema>"#,
    ] {
        let s = Schema::from_str(bad_schema).unwrap();
        assert!(matches!(
            s.validate(&Document::from_str("<a/>").unwrap())
                .unwrap_err(),
            Error::XPathEval { .. }
        ));
    }
}

#[test]
fn engine_pattern_documents_and_streaming_caps_cover_edge_paths() {
    use schematron_core::schema::MemoryResolver;

    // `pattern/@documents` malformed external XML returns XmlParse.
    let bad_target_schema = Schema::from_str_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern documents="'bad.xml'"><rule context="a"><assert test="true()">m</assert></rule></pattern>
           </schema>"#,
        &SchemaOptions::new()
            .with_resolver(Arc::new(MemoryResolver::new().with("bad.xml", "<broken"))),
    )
    .unwrap();
    assert!(matches!(
        bad_target_schema
            .validate(&Document::from_str("<a/>").unwrap())
            .unwrap_err(),
        Error::XmlParse { .. }
    ));

    // Streaming: ineligible schema and multi-pattern max_failures early stop.
    let ineligible = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="item"><assert test="preceding::item">m</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    assert!(ineligible
        .validate_streaming(&b"<root><item/></root>"[..], &ValidateOptions::new())
        .is_err());

    let multi = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern id="p1"><rule context="item"><assert test="@ok">m1</assert></rule></pattern>
             <pattern id="p2"><rule context="item"><assert test="@ok">m2</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    assert!(matches!(
        multi
            .validate_streaming(
                &b"<root><item/><item/></root>"[..],
                &ValidateOptions::new().with_max_failures(1),
            )
            .unwrap_err(),
        Error::Streaming { .. }
    ));

    let single = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern id="p1"><rule context="item"><assert test="@ok">m1</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let capped = single
        .validate_streaming(
            &b"<root><item/><item/></root>"[..],
            &ValidateOptions::new().with_max_failures(1),
        )
        .unwrap();
    assert_eq!(capped.count_failures(), 1);

    // Streaming record-level duplicate rule claim, empty <name path>, and eval errors.
    let overlapping = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="item"><assert test="false()">missing <name path="absent"/></assert></rule>
               <rule context="*"><assert test="true()">fallback</assert></rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();
    let rep = overlapping
        .validate_streaming(&b"<root><item/></root>"[..], &ValidateOptions::new())
        .unwrap();
    assert_eq!(rep.count_failures(), 1);

    for bad_stream in [
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="item[1 div 0]"><assert test="true()">m</assert></rule></pattern>
           </schema>"#,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="item"><assert test="(1 div 0) = 0">m</assert></rule></pattern>
           </schema>"#,
    ] {
        let s = Schema::from_str(bad_stream).unwrap();
        assert!(s
            .validate_streaming(&b"<root><item/></root>"[..], &ValidateOptions::new())
            .is_err());
    }
}

#[test]
fn xml_parser_and_xpath_eval_and_functions_lib_edge_paths() {
    // XML parser error paths in the `lib` instantiation.
    for bad_xml in [
        "<p:a/>",
        "<a x='1' x='2'/>",
        "<a xmlns:p='urn:a' xmlns:q='urn:a' p:x='1' q:x='2'/>",
        "<a x='&bad;'/>",
        "<a>&unknown;</a>",
        "&amp;<a/>",
        "<!-- no root -->",
        "<a xmlns:p='&bad;'/>",
    ] {
        assert!(Document::from_str(bad_xml).is_err(), "{bad_xml}");
    }

    // XPath eval error propagation and budget enforcement in the `lib` instantiation.
    let doc = Document::from_str("<r><a x='1'/><a x='2'/><b/></r>").unwrap();
    for bad in [
        "-(1 div 0)",
        "(1, 1 div 0)",
        "(1 div 0) to 5",
        "1 to (1 div 0)",
        "let $x := (1 div 0) return $x",
        "(1 div 0) ! .",
        "filter((1, 2), function($x) { (1, 2) })",
        "filter((1, 2), 1)",
        "filter((1, 2), function($x, $y) { true() })",
        "for $a in 1 to 5000 return (for $b in 1 to 5000 return 1)",
        "some $a in 1 to 5000 satisfies (some $b in 1 to 5000 satisfies false())",
        "(1 to 5000) ! ((1 to 5000) ! 1)",
        "xs:date('2020-01-01') - xs:time('12:00:00')",
        "for $a in 1 to 2000 return filter(1 to 2000, function($x) { false() })",
        "for $a in 1 to 2000 return fold-left(1 to 2000, 0, function($acc, $x) { $acc })",
        "for $a in 1 to 2000 return fold-right(1 to 2000, 0, function($x, $acc) { $acc })",
        "for $a in 1 to 2000 return for-each-pair(1 to 2000, 1 to 2000, function($x, $y) { () })",
    ] {
        assert!(eval_v3(bad, "<r/>").is_err(), "should error: {bad}");
    }

    // Undeclared prefix in direct `evaluate` node test.
    let vars = Variables::new();
    let empty_ns = Namespaces::new();
    let root = doc.document_element().unwrap();
    let ctx = EvalContext::new(&doc, root, &vars, &empty_ns).with_version(XPathVersion::V3);
    assert!(evaluate(&parse("p:a").unwrap(), &ctx).is_ok());

    // XPath functions `lib` instantiation branches.
    for expr in [
        "starts-with('abc', 'a')",
        "substring-before('a-b', '-') = 'a'",
        "substring-after('a-b', '-') = 'b'",
        "floor(1.5) = 1 and ceiling(1.5) = 2 and round(1.5) = 2",
        "floor(xs:double(1.5)) = 1 and ceiling(xs:double(1.5)) = 2 and round(xs:double(1.5)) = 2",
        "-xs:double(1.5) = xs:double(-1.5)",
        "matches('a\nb', '^b', 'ms')",
        "not(deep-equal(a[1], a[2]))",
        "not(deep-equal(a[1], a[3]))",
        "not(deep-equal(a[1], a[1]/@x))",
        "not(deep-equal(a[1], b[1]))",
        "a[1]/@x = true()",
        "count(filter((true(), false()), function($x) { $x })) = 1",
    ] {
        assert!(
            check_v3(expr, "<r><a x='1'/><a x='2'/><a x='1' y='2'/><b/></r>"),
            "{expr}"
        );
    }
    let ctx_timed = ctx.with_current_time(0.0);
    assert!(evaluate(&parse("exists(current-time())").unwrap(), &ctx_timed).is_ok());
}

#[test]
fn xpath_type_op_node_test_and_duration_error_paths() {
    use schematron_core::xpath::{Duration, DurationKind, Temporal, TemporalKind, Value};

    // XPath 2.0/3.0 type operators, item-type matching, duration scaling, and error propagation.
    let ns_doc = Document::from_str(r#"<p:root xmlns:p="urn:p"><p:a/><b/></p:root>"#).unwrap();
    let vars = Variables::new();
    let empty_ns = Namespaces::new();
    let mut declared_ns = Namespaces::new();
    declared_ns.insert("p", "urn:p");
    let root = ns_doc.document_element().unwrap();

    let ctx_undeclared =
        EvalContext::new(&ns_doc, root, &vars, &empty_ns).with_version(XPathVersion::V3);
    let ctx_declared =
        EvalContext::new(&ns_doc, root, &vars, &declared_ns).with_version(XPathVersion::V3);
    for expr in [
        "count(p:*) = 0",
        "count(element(p:a)) = 0",
        "not(*[1] instance of element(p:a))",
    ] {
        assert_eq!(
            evaluate(&parse(expr).unwrap(), &ctx_undeclared).unwrap(),
            Value::Boolean(true),
            "{expr}"
        );
    }
    for expr in [
        "count(p:*) = 1",
        "count(element(p:a)) = 1",
        "p:a instance of element(p:a)",
        "1 instance of item()",
        "not(1 instance of node())",
        "empty(() cast as xs:integer?)",
        "() castable as xs:integer?",
        "not(() castable as xs:integer)",
        "not((1, 2) castable as xs:integer)",
    ] {
        assert_eq!(
            evaluate(&parse(expr).unwrap(), &ctx_declared).unwrap(),
            Value::Boolean(true),
            "{expr}"
        );
    }

    assert!(parse("1 cast as node()").is_err());

    for bad_expr in [
        "() cast as xs:integer",
        "(1, 2) cast as xs:integer",
        "xs:dayTimeDuration('PT1S') * xs:dayTimeDuration('PT1S')",
        "xs:dayTimeDuration('PT1S') div xs:yearMonthDuration('P1M')",
        "2 div xs:dayTimeDuration('PT1S')",
        "xs:date('2020-01-01') + xs:date('2020-01-02')",
        "some $x in (1 div 0) satisfies true()",
        "for $x in (1 div 0) return $x",
        "filter((1, 2), function($x) { 1 div 0 })",
    ] {
        assert!(
            evaluate(&parse(bad_expr).unwrap(), &ctx_declared).is_err(),
            "should error: {bad_expr}"
        );
    }

    // Lexer, parser, and temporal `lib` edge paths.
    let _ = parse("1 instance of document-node(element(a))* and true()");
    assert!(parse("foo $x").is_err());
    assert!(parse("1 instance of 2").is_err());
    let ym = Duration::parse("P1Y", DurationKind::YearMonth).unwrap();
    let dt = Duration::parse("P1D", DurationKind::DayTime).unwrap();
    assert!(ym.partial_cmp(&dt).is_none());
    assert!(Duration::parse("P1D1D", DurationKind::DayTime).is_err());
    assert!(Duration::parse("P1", DurationKind::DayTime).is_err());
    assert!(Temporal::parse("2020-01-01", TemporalKind::DateTime).is_err());
    assert!(Temporal::parse("badT12:00:00", TemporalKind::DateTime).is_err());
    assert!(Temporal::parse("2020-01-01Tbad", TemporalKind::DateTime).is_err());
    assert!(Temporal::parse("2020-01-xx", TemporalKind::Date).is_err());
    assert!(Temporal::parse("12:00", TemporalKind::Time).is_err());
    assert!(Temporal::parse("2020-13-01", TemporalKind::Date).is_err());
}
