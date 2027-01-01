//! Regressions for the engine findings of the 31 December 2026 audit: B01, B02,
//! B14, B15 and B16. See `docs/audits/2026-12-31.md`.

use std::fmt::Write as _;
use std::sync::Arc;

use schematron_core::schema::{MemoryResolver, SchemaOptions};
use schematron_core::validate::{PhaseSelection, ValidateOptions};
use schematron_core::{Document, Error, Schema};

const SCH: &str = "http://purl.oclc.org/dsdl/schematron";

fn schema(binding: &str, body: &str) -> String {
    format!(r#"<schema xmlns="{SCH}" queryBinding="{binding}">{body}</schema>"#)
}

fn findings(source: &str, document: &str) -> usize {
    let document = Document::from_str(document).unwrap();
    let report = Schema::from_str(source)
        .unwrap()
        .validate(&document)
        .unwrap();
    report.assertions().count()
}

fn refusal(source: &str) -> String {
    match Schema::from_str(source) {
        Ok(_) => panic!("compiled: {source}"),
        Err(error) => error.to_string(),
    }
}

// --- B01: current() in a match pattern ---------------------------------------

#[test]
fn b01_current_in_a_rule_context_is_refused() {
    for binding in ["xslt", "xslt2", "xslt3"] {
        for context in [
            "r[current()/@n = '1']",
            "a | r[current()/@n = '1']",
            "r[@n][e[. = current()]]",
            "doc[r[current()]]//r",
        ] {
            let source = schema(
                binding,
                &format!(
                    r#"<pattern><rule context="{context}"><assert test="false()">m</assert></rule></pattern>"#
                ),
            );
            let message = refusal(&source);
            assert!(message.contains("current()"), "{message}");
            assert!(message.contains("/@context"), "{message}");
        }
    }
    // XPath 3.0 can name the function without calling it here.
    for context in ["r[current#0]", "r[function-lookup('current', 0)]"] {
        let source = schema(
            "xslt3",
            &format!(
                r#"<pattern><rule context="{context}"><assert test="false()">m</assert></rule></pattern>"#
            ),
        );
        let message = refusal(&source);
        assert!(message.contains("current()"), "{context}: {message}");
    }
}

// A computed name says nothing until it is looked up, so these wait until then.
#[test]
fn b01_a_computed_function_lookup_is_refused_only_if_it_finds_current() {
    let source = |predicate: &str| {
        schema(
            "xslt3",
            &format!(
                r#"<pattern><rule context="r[{predicate}]"><assert test="false()">m</assert></rule></pattern>"#
            ),
        )
    };
    // Streaming refuses `function-lookup` altogether, so only the whole document.
    let upper = "function-lookup(concat('upper', '-case'), 1)(@n) = '1'";
    assert_eq!(findings(&source(upper), r#"<r n="1"/>"#), 1);
    let current = "function-lookup(concat('cur', 'rent'), 0)()/@n = '1'";
    let [whole, _] = outcomes(&source(current));
    assert!(whole.expect_err("current").contains("current()"));
}

#[test]
fn b01_current_in_a_key_match_is_refused() {
    for binding in ["xslt", "xslt2", "xslt3"] {
        let source = schema(
            binding,
            r#"<key name="k" match="r[current()/@n = '1']" use="@n"/>
               <pattern><rule context="doc"><assert test="key('k', '1')">m</assert></rule></pattern>"#,
        );
        let message = refusal(&source);
        assert!(message.contains("current()"), "{message}");
        assert!(message.contains("key[@name='k']/@match"), "{message}");
    }
}

#[test]
fn b01_current_outside_a_match_pattern_still_works() {
    let source = schema(
        "xslt",
        r#"<key name="k" match="r" use="current()/@n"/>
           <pattern>
             <let name="top" value="current()"/>
             <rule context="r">
               <let name="me" value="current()/@n"/>
               <assert test="$me = current()/@n">let</assert>
               <assert test="../r[@n = current()/@n]">predicate</assert>
               <assert test="key('k', current()/@n)">key</assert>
               <report test="$top/doc">fires</report>
             </rule>
           </pattern>"#,
    );
    assert_eq!(findings(&source, r#"<doc><r n="1"/></doc>"#), 1);
}

// --- B02: one name bound twice in an expanded rule ---------------------------

const HAS_X_AND_Y: &str = r#"
    <rule abstract="true" id="hasX"><let name="v" value="@x"/><assert test="$v">needs x</assert></rule>
    <rule abstract="true" id="hasY"><let name="v" value="@y"/><assert test="$v">needs y</assert></rule>"#;

#[test]
fn b02_two_extended_rules_binding_one_name_are_refused() {
    let source = schema(
        "xslt",
        &format!(
            r#"<pattern id="p">{HAS_X_AND_Y}
                 <rule context="r"><extends rule="hasX"/><extends rule="hasY"/></rule>
               </pattern>"#
        ),
    );
    let message = refusal(&source);
    assert!(message.contains("$v"), "{message}");
    assert!(message.contains("rule[@context='r']"), "{message}");
    assert!(message.contains("pattern[@id='p']"), "{message}");
}

#[test]
fn b02_a_rule_cannot_rebind_a_name_of_its_base_or_its_own() {
    for rules in [
        // Its own `let` and the base's, in either order.
        r#"<rule context="r"><let name="v" value="1"/><extends rule="hasX"/></rule>"#,
        r#"<rule context="r"><extends rule="hasX"/><let name="v" value="1"/></rule>"#,
        // Twice in one rule, with and without a base.
        r#"<rule context="r"><let name="v" value="1"/><let name="v" value="2"/><assert test="$v">m</assert></rule>"#,
        // The same base twice.
        r#"<rule context="r"><extends rule="hasX"/><extends rule="hasX"/></rule>"#,
        // Through a chain of `extends`.
        r#"<rule abstract="true" id="mid"><extends rule="hasX"/></rule>
           <rule context="r"><extends rule="mid"/><extends rule="hasY"/></rule>"#,
    ] {
        let source = schema("xslt", &format!("<pattern>{HAS_X_AND_Y}{rules}</pattern>"));
        let message = refusal(&source);
        assert!(message.contains("$v"), "{rules}: {message}");
        assert!(message.contains("bound twice"), "{rules}: {message}");
    }
}

#[test]
fn b02_shadowing_across_scopes_stays_legal() {
    let source = schema(
        "xslt",
        r#"<let name="v" value="'schema'"/>
           <phase id="all"><active pattern="p"/><let name="v" value="'phase'"/></phase>
           <pattern id="p">
             <let name="v" value="'pattern'"/>
             <rule abstract="true" id="base"><assert test="$v = 'rule'">m</assert></rule>
             <rule context="r"><let name="v" value="'rule'"/><extends rule="base"/></rule>
           </pattern>"#,
    );
    assert_eq!(findings(&source, "<r/>"), 0);
}

#[test]
fn b02_a_base_let_sees_what_was_bound_before_the_extends() {
    let source = schema(
        "xslt",
        r#"<pattern>
             <rule abstract="true" id="base">
               <let name="double" value="$n * 2"/>
               <assert test="$double = 4">base</assert>
             </rule>
             <rule abstract="true" id="outer">
               <let name="n" value="@n"/>
               <extends rule="base"/>
               <let name="after" value="$double + 1"/>
               <assert test="$after = 5">outer</assert>
             </rule>
             <rule context="r"><extends rule="outer"/></rule>
           </pattern>"#,
    );
    assert_eq!(findings(&source, r#"<r n="2"/>"#), 0);
    assert_eq!(findings(&source, r#"<r n="3"/>"#), 2);
}

#[test]
fn b02_a_base_let_still_cannot_see_a_later_one() {
    let source = schema(
        "xslt",
        r#"<pattern>
             <rule abstract="true" id="base"><let name="a" value="$n"/><assert test="$a">m</assert></rule>
             <rule context="r"><extends rule="base"/><let name="n" value="1"/></rule>
           </pattern>"#,
    );
    let error = Schema::from_str(&source)
        .unwrap()
        .validate(&Document::from_str("<r/>").unwrap())
        .unwrap_err()
        .to_string();
    assert!(error.contains("$n"), "{error}");
}

// --- B14: resource limits ----------------------------------------------------

fn nested(depth: usize) -> String {
    format!("{}{}", "<a>".repeat(depth), "</a>".repeat(depth))
}

#[test]
fn b14_copying_a_deep_document_on_a_worker_thread_does_not_overflow() {
    let pattern = r#"<pattern documents="'deep.xml'"><rule context="/a"><assert test="true()">m</assert></rule></pattern>"#;
    let source = schema("xslt", &format!("{pattern}{pattern}"));
    let resolver = MemoryResolver::new().with("deep.xml", nested(1024));
    let schema = Schema::from_str_with(
        &source,
        &SchemaOptions::new().with_resolver(Arc::new(resolver)),
    )
    .unwrap();
    let document = Document::from_str("<r/>").unwrap();
    let report = schema
        .validate_with(
            &document,
            &ValidateOptions::new().with_parallel_patterns(true),
        )
        .unwrap();
    assert_eq!(report.assertions().count(), 0);
}

#[test]
fn b14_elements_share_the_namespace_uris_in_scope() {
    let document = Document::from_str(r#"<a xmlns:p="urn:p"><b/></a>"#).unwrap();
    let a = document.document_element().unwrap();
    let b = document.children(a)[0];
    let uri = |element| {
        let node = document
            .namespaces(element)
            .iter()
            .copied()
            .find(|&node| document.value(node) == "urn:p")
            .unwrap();
        document.value(node).as_ptr()
    };
    assert_eq!(uri(a), uri(b));
}

#[test]
fn b14_names_in_a_long_namespace_are_limited() {
    // Each element's name holds its own copy of the URI, so 1,000 of them
    // would take 100 MB from a 105 KB file.
    let uri = "u".repeat(100_000);
    let source = format!(r#"<a xmlns="{uri}">{}</a>"#, "<b/>".repeat(1_000));
    let Err(error) = Document::from_str(&source) else {
        panic!("accepted 100 MB of names");
    };
    let error = error.to_string();
    assert!(error.contains("bytes of namespace names"), "{error}");
    let streamed = Schema::from_str(&schema(
        "xslt",
        r#"<pattern><rule context="b"><assert test="true()">m</assert></rule></pattern>"#,
    ))
    .unwrap()
    .validate_streaming(source.as_bytes(), &ValidateOptions::new());
    // Streaming holds one record at a time, so these records fit.
    assert_eq!(streamed.unwrap().assertions().count(), 0);
}

#[test]
fn b14_copied_prefixes_and_attribute_uris_count_towards_the_name_limit() {
    let long = "u".repeat(100_000);
    // Every element holds its own copy of each prefix in scope on it.
    let prefixes = format!(r#"<a xmlns:{long}="urn:p">{}</a>"#, "<b/>".repeat(1_000));
    // Every prefixed attribute holds its own copy of its namespace URI.
    let attributes = format!(
        r#"<a xmlns:p="{long}">{}</a>"#,
        r#"<b p:c=""/>"#.repeat(1_000)
    );
    for source in [prefixes, attributes] {
        let Err(error) = Document::from_str(&source) else {
            panic!("accepted 100 MB of names");
        };
        let error = error.to_string();
        assert!(error.contains("bytes of namespace names"), "{error}");
    }
}

#[test]
fn b14_a_long_unused_namespace_costs_nothing_per_element() {
    let uri = "u".repeat(100_000);
    let source = format!(r#"<a xmlns:p="{uri}">{}</a>"#, "<b/>".repeat(1_000));
    Document::from_str(&source).unwrap();
}

/// A schema with more than 100,000 namespace nodes and no include at all.
fn namespace_heavy_schema(extra: &str) -> String {
    let mut declarations = String::new();
    for n in 0..40 {
        write!(declarations, r#" xmlns:p{n}="urn:{n}""#).unwrap();
    }
    let assertions = r#"<assert test="true()">m</assert>"#.repeat(2_500);
    format!(
        r#"<schema xmlns="{SCH}"{declarations}><pattern><rule context="a">{assertions}{extra}</rule></pattern></schema>"#
    )
}

#[test]
fn b14_the_include_limit_does_not_count_a_schema_without_includes() {
    Schema::from_str(&namespace_heavy_schema("")).unwrap();
}

#[test]
fn b14_the_include_limit_counts_what_includes_add() {
    let fragment = format!(
        r#"<rule xmlns="{SCH}" abstract="true" id="x">{}</rule>"#,
        r#"<assert test="true()">m</assert>"#.repeat(1_000)
    );
    let includes = r#"<include href="lib.sch"/>"#.repeat(40);
    let source = schema("xslt", &format!("<pattern>{includes}</pattern>"));
    let resolver = MemoryResolver::new().with("lib.sch", &fragment);
    let error = Schema::from_str_with(
        &source,
        &SchemaOptions::new().with_resolver(Arc::new(resolver)),
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("added by includes exceeds the limit of 100000 XML nodes"),
        "{error}"
    );
}

#[test]
fn b14_the_include_limit_counts_the_namespace_uris_includes_copy() {
    // Each copy of the element's name holds the 1 MiB URI again.
    let fragment = format!(r#"<f:x xmlns:f="{}"/>"#, "u".repeat(1 << 20));
    let source = schema(
        "xslt",
        &format!(
            r#"{}<pattern><rule context="a"><assert test="true()">m</assert></rule></pattern>"#,
            r#"<include href="lib.sch"/>"#.repeat(65)
        ),
    );
    let resolver = MemoryResolver::new().with("lib.sch", fragment);
    let result = Schema::from_str_with(
        &source,
        &SchemaOptions::new().with_resolver(Arc::new(resolver)),
    );
    let Err(error) = result else {
        panic!("65 MiB of URIs copied by includes");
    };
    let error = error.to_string();
    assert!(
        error.contains("includes add more than the limit of"),
        "{error}"
    );
}

#[test]
fn b14_schema_and_phase_variables_share_a_work_budget() {
    let pattern =
        r#"<pattern id="p"><rule context="r"><assert test="true()">m</assert></rule></pattern>"#;
    let document = Document::from_str("<r/>").unwrap();
    // 1,000 fixed and 10 for each of two nodes. Each binding fits alone.
    let cases = [
        (
            "schema/let",
            format!(r#"<let name="a" value="count(1 to 5000)"/>{pattern}"#),
        ),
        (
            "schema/let",
            format!(
                r#"<let name="a" value="count(1 to 700)"/><let name="b" value="count(1 to 700)"/>{pattern}"#
            ),
        ),
        (
            "phase/let",
            format!(
                r#"<let name="a" value="count(1 to 700)"/>
                    <phase id="f"><active pattern="p"/><let name="b" value="count(1 to 700)"/></phase>{pattern}"#
            ),
        ),
    ];
    for (location, body) in cases {
        let schema = Schema::from_str(&schema("xslt2", &body)).unwrap();
        let options = if location == "phase/let" {
            ValidateOptions::new().with_phase(PhaseSelection::Named("f".into()))
        } else {
            ValidateOptions::new()
        };
        assert!(schema.validate_with(&document, &options).is_ok());
        let error = Schema::with_scaled_work_allowance(1_000, 10, || {
            schema.validate_with(&document, &options)
        })
        .expect_err(&body)
        .to_string();
        assert!(error.contains(location), "{error}");
    }
}

// --- B15: which file failed to parse -----------------------------------------

fn parse_failure(source: &str, files: MemoryResolver, document: &str) -> String {
    let error = Schema::from_str_with(
        &schema("xslt", source),
        &SchemaOptions::new().with_resolver(Arc::new(files)),
    )
    .and_then(|schema| schema.validate(&Document::from_str(document).unwrap()))
    .unwrap_err();
    assert!(matches!(error, Error::XmlParse { line: 3, .. }), "{error}");
    error.to_string()
}

#[test]
fn b15_a_parse_error_names_the_external_file() {
    let broken = || MemoryResolver::new().with("bad.xml", "<a>\n<b>\n</a>");
    let rule = r#"<rule context="r"><assert test="true()">m</assert></rule>"#;
    for source in [
        r#"<pattern><rule context="r"><assert test="document('bad.xml')">m</assert></rule></pattern>"#.to_string(),
        format!(r#"<pattern documents="'bad.xml'">{rule}</pattern>"#),
        r#"<include href="bad.xml"/>"#.to_string(),
        r#"<include href="bad.xml#frag"/>"#.to_string(),
        r#"<pattern><rule context="r"><extends href="bad.xml"/></rule></pattern>"#.to_string(),
    ] {
        let message = parse_failure(&source, broken(), "<r/>");
        assert!(message.contains("bad.xml"), "{source}: {message}");
    }
}

// --- B16: malformed DOCTYPE --------------------------------------------------

fn parses(source: &str) -> [bool; 2] {
    let schema = Schema::from_str(&schema(
        "xslt",
        r#"<pattern><rule context="b"><assert test="true()">m</assert></rule></pattern>"#,
    ))
    .unwrap();
    [
        Document::from_str(source).is_ok(),
        schema
            .validate_streaming(source.as_bytes(), &ValidateOptions::new())
            .is_ok(),
    ]
}

#[test]
fn b16_a_malformed_doctype_is_refused() {
    for doctype in [
        "<!DOCTYPE 123>",
        "<!DOCTYPE a nonsense>",
        "<!doctype a>",
        "<!DocType a>",
        "<!DOCTYPEa>",
        "<!DOCTYPE -a>",
        "<!DOCTYPE a SYSTEM>",
        "<!DOCTYPE a SYSTEM x.dtd>",
        "<!DOCTYPE a SYSTEM'x.dtd'>",
        "<!DOCTYPE a SYSTEM 'x.dtd' junk>",
        "<!DOCTYPE a PUBLIC 'id'>",
        "<!DOCTYPE a PUBLIC 'id''x.dtd'>",
        "<!DOCTYPE a PUBLIC '{id}' 'x.dtd'>",
        "<!DOCTYPE a system 'x.dtd'>",
        "<!DOCTYPE a [ junk ]>",
        "<!DOCTYPE a [ %1; ]>",
        "<!DOCTYPE a [ <!ELEMENT a EMPTY ]>",
        "<!DOCTYPE a [ <!-- ]>",
        "<!DOCTYPE a [ ] junk ]>",
        "<!DOCTYPE a [ <!WRONG b> ]>",
        "<!DOCTYPE a [ ] junk>",
    ] {
        let source = format!("{doctype}<a/>");
        assert_eq!(parses(&source), [false, false], "{doctype}");
    }
}

#[test]
fn b16_a_well_formed_doctype_still_parses() {
    for doctype in [
        "<!DOCTYPE a>",
        "<!DOCTYPE a >",
        "<!DOCTYPE\n\ta\n>",
        "<!DOCTYPE p:a>",
        "<!DOCTYPE a SYSTEM 'x.dtd'>",
        r#"<!DOCTYPE a SYSTEM "file:///etc/passwd" >"#,
        r#"<!DOCTYPE a PUBLIC "-//W3C//DTD XHTML 1.0 Strict//EN" "a.dtd">"#,
        "<!DOCTYPE a PUBLIC '' ''>",
        "<!DOCTYPE a[]>",
        "<!DOCTYPE a [ ] >",
        "<!DOCTYPE a SYSTEM 'x.dtd' [<!ELEMENT a EMPTY>]>",
        r#"<!DOCTYPE a [
             <!-- ] > -->
             <?pi ] > ?>
             <!ELEMENT a (#PCDATA)>
             <!ATTLIST a x CDATA "]>">
             <!ENTITY e "<b>]</b>">
             <!ENTITY % p SYSTEM "p.ent">
             %p;
             <!NOTATION n PUBLIC "n">
           ]>"#,
    ] {
        let source = format!("{doctype}<a/>");
        assert_eq!(parses(&source), [true, true], "{doctype}");
    }
}

/// What validating `<r n="1"/>` says, whole or streamed.
fn outcomes(source: &str) -> [Result<usize, String>; 2] {
    let schema = Schema::from_str(source).unwrap();
    let document = Document::from_str(r#"<r n="1"/>"#).unwrap();
    let options = ValidateOptions::new();
    [
        schema.validate_with(&document, &options),
        schema.validate_streaming(r#"<r n="1"/>"#.as_bytes(), &options),
    ]
    .map(|report| match report {
        Ok(report) => Ok(report.assertions().count()),
        Err(error) => Err(error.to_string()),
    })
}

// The compile-time check sees only the pattern. A function item made elsewhere
// takes its current node from whoever calls it, so the call must refuse too.
#[test]
fn b01_current_reached_through_a_variable_is_an_error_in_a_match_pattern() {
    for function in ["current#0", "function() { current() }"] {
        let source = schema(
            "xslt3",
            &format!(
                r#"<pattern><let name="f" value="{function}"/><rule context="r[$f()/@n = '1']"><assert test="false()">m</assert></rule></pattern>"#
            ),
        );
        for outcome in outcomes(&source) {
            assert!(outcome.is_err(), "{function}: {outcome:?}");
        }
    }
}

#[test]
fn b01_a_current_function_item_still_works_outside_match_patterns() {
    let source = schema(
        "xslt3",
        r#"<pattern><let name="f" value="current#0"/><rule context="r"><assert test="$f()/@n = '2'">m</assert></rule></pattern>"#,
    );
    assert_eq!(findings(&source, r#"<r n="1"/>"#), 1);
    assert_eq!(findings(&source, r#"<r n="2"/>"#), 0);
}

#[test]
fn b14_pattern_documents_runs_under_a_work_budget() {
    let source = schema(
        "xslt2",
        r#"<pattern documents="(1 to 5000)[. lt 0]"><rule context="r"><assert test="true()">m</assert></rule></pattern>"#,
    );
    let document = Document::from_str("<r/>").unwrap();
    let schema = Schema::from_str(&source).unwrap();
    assert!(schema.validate(&document).is_ok());
    let error = Schema::with_scaled_work_allowance(1_000, 10, || schema.validate(&document))
        .expect_err("5,000 items fit no allowance of 1,000 and ten for each node")
        .to_string();
    assert!(error.contains("too much work"), "{error}");
}

// ISO reads `$v` above `extends` as the pattern's `v`; binding the base's
// `let` first would hand it the base's.
#[test]
fn b02_an_assertion_cannot_read_a_name_that_a_later_extends_binds() {
    for first in [
        r#"<assert test="$v">m</assert>"#,
        r#"<report test="false()">was <value-of select="$v"/></report>"#,
        r#"<assert test="true()" subject="$v">m</assert>"#,
    ] {
        let source = schema(
            "xslt",
            &format!(
                r#"<pattern><let name="v" value="false()"/>{HAS_X_AND_Y}
                     <rule context="r">{first}<extends rule="hasY"/></rule>
                   </pattern>"#
            ),
        );
        let message = refusal(&source);
        assert!(message.contains("$v"), "{first}: {message}");
        assert!(message.contains("extends"), "{first}: {message}");
    }
}

#[test]
fn b02_an_assertion_above_extends_may_read_other_names() {
    let source = schema(
        "xslt",
        &format!(
            r#"<pattern><let name="vv" value="true()"/>{HAS_X_AND_Y}
                 <rule context="r">
                   <assert test="$vv and '$v' != ''">m</assert>
                   <extends rule="hasY"/>
                   <assert test="$v">m</assert>
                 </rule>
               </pattern>"#
        ),
    );
    assert!(Schema::from_str(&source).is_ok());
}

// Whatever prints with an assertion is evaluated where it is, too.
#[test]
fn b02_what_an_assertion_prints_is_read_with_it() {
    let extends = r#"<extends rule="hasY"/>"#;
    let declared = r#"<diagnostics><diagnostic id="d">was <value-of select="$v"/></diagnostic></diagnostics>
        <properties><property id="p"><value-of select="$v"/></property></properties>"#;
    for first in [
        r#"<assert test="true()"><emph><span><dir><value-of select="$v"/></dir></span></emph></assert>"#,
        r#"<assert test="true()"><name/> and <name path="$v"/></assert>"#,
        r#"<assert test="true()" diagnostics="d">m</assert>"#,
        r#"<assert test="true()" properties="p">m</assert>"#,
        // Attached twice, read once.
        r#"<assert test="true()" diagnostics="d">m</assert><assert test="true()" diagnostics="d">n</assert>"#,
    ] {
        let source = schema(
            "xslt",
            &format!(
                r#"<pattern><let name="v" value="false()"/>{HAS_X_AND_Y}
                     <rule context="r">{first}{extends}</rule>
                   </pattern>{declared}"#
            ),
        );
        let message = refusal(&source);
        assert!(message.contains("$v"), "{first}: {message}");
    }
}
