//! Regression tests for the audit findings fixed from 2026-12-23. Test names
//! carry the finding's number in `docs/audits/2026-12-22.md`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use schematron_core::schema::{MemoryResolver, Resolver, SchemaOptions};
use schematron_core::validate::ValidateOptions;
use schematron_core::xml::NodeId;
use schematron_core::xpath::check_regex;
use schematron_core::{Document, Schema};

const NAMESPACE: &str = "http://purl.oclc.org/dsdl/schematron";

fn schema(body: &str) -> Result<Schema, String> {
    Schema::from_str(&format!(
        r#"<schema xmlns="{NAMESPACE}" queryBinding="xslt2">{body}</schema>"#
    ))
    .map_err(|e| e.to_string())
}

fn holds(test: &str) -> bool {
    schema(&format!(
        r#"<pattern><rule context="a"><assert test="{test}">no</assert></rule></pattern>"#
    ))
    .unwrap()
    .validate(&Document::from_str("<a/>").unwrap())
    .unwrap()
    .is_valid()
}

#[test]
fn e09_word_characters_are_those_of_xml_schema() {
    for (character, word) in [
        ("a", true),
        ("é", true),
        ("7", true),
        // Symbols are word characters in XML Schema; punctuation is not.
        ("+", true),
        ("$", true),
        ("_", false),
        ("-", false),
        (".", false),
        (" ", false),
        ("&#160;", false),
    ] {
        assert_eq!(holds(&format!(r"matches('{character}', '^\w$')")), word);
        assert_eq!(holds(&format!(r"matches('{character}', '^[\w]$')")), word);
        assert_eq!(holds(&format!(r"matches('{character}', '^\W$')")), !word);
        assert_eq!(holds(&format!(r"matches('{character}', '^[^\w]$')")), !word);
    }
    // The usual way to accept an underscore too.
    assert!(holds(r"matches('a_b', '^[\w_]+$')"));
    assert!(holds(r"replace('a_b c', '\W', '') = 'abc'"));
    assert!(holds(r"matches('b', '^[\w-[aeiou]]$')"));
}

#[test]
fn e09_syntax_only_rust_defines_is_refused() {
    for pattern in [
        r"(?i)abc",
        r"(?i:abc)",
        r"(?P<n>a)",
        r"(?<n>a)",
        r"(?#comment)a",
        r"a{,3}",
        r"\bword\b",
        r"\Aab",
        r"ab\z",
        r"\x41",
        r"\x{41}",
        r"\a",
        r"a\/b",
        r"[\b]",
        r"\pL",
        r"\p",
        r"\p{Greek}",
        r"\p{Letter}",
        r"\p{Script=Greek}",
        r"\p{^L}",
        // A block, which Rust would read as the script of that name.
        r"\p{IsGreek}",
        r"[\p{IsArabic}]",
        r"\i\c*",
        r"[\i]",
        r"(a)\1",
        "a\\",
        "[a\\",
    ] {
        let error = check_regex(pattern, None).unwrap_err();
        assert!(error.starts_with("FORX0002"), "{pattern}: {error}");
        assert!(error.contains(&format!("{pattern:?}")), "{error}");
    }
    // The reason is about the pattern as written, not Rust's reading of it.
    assert!(check_regex("(?i)a", None).unwrap_err().contains("(?:...)"));
    assert!(check_regex(r"\p{IsGreek}", None)
        .unwrap_err()
        .contains("blocks"));

    for endpoint in [r"[a-\w]", r"[\w-z]", r"[\d-z]", r"[\p{L}-z]", r"[a-\D]"] {
        let error = check_regex(endpoint, None).unwrap_err();
        assert!(error.contains("range endpoint"), "{endpoint}: {error}");
    }
}

#[test]
fn e09_every_escape_of_xml_schema_still_works() {
    for (character, escape) in [
        ("&#10;", r"\n"),
        ("&#13;", r"\r"),
        ("&#9;", r"\t"),
        (r"\", r"\\"),
        ("|", r"\|"),
        (".", r"\."),
        ("-", r"\-"),
        ("^", r"\^"),
        ("$", r"\$"),
        ("?", r"\?"),
        ("*", r"\*"),
        ("+", r"\+"),
        ("{", r"\{"),
        ("}", r"\}"),
        ("(", r"\("),
        (")", r"\)"),
        ("[", r"\["),
        ("]", r"\]"),
        ("7", r"\d"),
        ("x", r"\D"),
        ("X", r"\p{Lu}"),
        ("x", r"\P{Lu}"),
    ] {
        for pattern in [format!("^{escape}$"), format!("^[{escape}]$")] {
            assert!(
                holds(&format!("matches('{character}', '{pattern}')")),
                "{pattern}"
            );
        }
    }
    assert!(holds("matches('abab', '^(?:ab){1,2}$')"));
    assert!(holds("matches('ab', '^(a)(b){0,}$')"));
}

/// `rules` concrete rules that each extend an abstract rule of `size`
/// assertions.
fn extending(rules: usize, size: usize) -> String {
    format!(
        "<pattern><rule abstract='true' id='m'>{}</rule>{}</pattern>",
        "<assert test='1'>m</assert>".repeat(size),
        "<rule context='a'><extends rule='m'/></rule>".repeat(rules)
    )
}

#[test]
fn e10_the_expansion_cap_covers_the_whole_schema() {
    // Each copy is a rule and its 999 assertions.
    assert!(schema(&extending(100, 999)).is_ok());
    let error = schema(&extending(101, 999)).unwrap_err();
    assert!(error.contains("exceeds the limit of 100000"), "{error}");

    // Across patterns too.
    let error = schema(&extending(60, 999).repeat(2)).unwrap_err();
    assert!(error.contains("exceeds the limit of 100000"), "{error}");

    // Instances of an abstract pattern: its variable, its rule, the rule's
    // variable and 997 assertions.
    let instances = |count: usize| {
        schema(&format!(
            "<pattern abstract='true' id='p'><let name='v' value='1'/>\
               <rule context='a'><let name='w' value='1'/>{}</rule></pattern>{}",
            "<assert test='1'>m</assert>".repeat(997),
            "<pattern is-a='p'/>".repeat(count)
        ))
    };
    assert!(instances(100).is_ok());
    let error = instances(101).unwrap_err();
    assert!(error.contains("exceeds the limit of 100000"), "{error}");
}

#[test]
fn e10_what_the_author_wrote_out_is_not_counted() {
    let written = format!(
        "<rule context='b'>{}</rule>",
        "<assert test='1'>m</assert>".repeat(999)
    );
    // 10,000 items written out, and 95,000 copied.
    let body = format!(
        "<pattern>{}</pattern>{}",
        written.repeat(10),
        extending(95, 999)
    );
    assert_eq!(schema(&body).map(|_| ()), Ok(()));
}

/// Counts what it is asked for.
#[derive(Debug)]
struct Counting {
    inner: MemoryResolver,
    resolved: AtomicUsize,
}

impl Resolver for Counting {
    fn resolve(&self, href: &str, base: Option<&str>) -> schematron_core::Result<String> {
        self.resolved.fetch_add(1, Ordering::Relaxed);
        self.inner.resolve(href, base)
    }

    fn rebase(&self, href: &str, base: Option<&str>) -> Option<String> {
        self.inner.rebase(href, base)
    }
}

fn with_targets(body: &str, targets: &[(&str, &str)]) -> (Schema, Arc<Counting>) {
    let inner = targets
        .iter()
        .fold(MemoryResolver::new(), |inner, (name, text)| {
            inner.with(*name, *text)
        });
    let resolver = Arc::new(Counting {
        inner,
        resolved: AtomicUsize::new(0),
    });
    let options = SchemaOptions::default().with_resolver(resolver.clone());
    let schema = Schema::from_str_with(
        &format!(r#"<schema xmlns="{NAMESPACE}" queryBinding="xslt2">{body}</schema>"#),
        &options,
    )
    .unwrap();
    (schema, resolver)
}

#[test]
fn e11_a_repeated_target_is_loaded_once_and_reported_each_time() {
    let (schema, resolver) = with_targets(
        r#"<pattern documents="r/t"><rule context="x"><report test="true()"><value-of select="."/></report></rule></pattern>"#,
        &[("a.xml", "<x>A</x>"), ("b.xml", "<x>B</x>")],
    );
    let document =
        Document::from_str("<r><t>a.xml</t><t>b.xml</t><t>a.xml</t><t>a.xml</t></r>").unwrap();
    let report = schema.validate(&document).unwrap();
    let found: Vec<_> = report.assertions().map(|a| a.text.as_str()).collect();
    assert_eq!(found, ["A", "B", "A", "A"]);
    let labels: Vec<_> = report
        .patterns
        .iter()
        .map(|p| p.documents.as_deref().unwrap())
        .collect();
    assert_eq!(labels, ["a.xml", "b.xml", "a.xml", "a.xml"]);
    assert_eq!(resolver.resolved.load(Ordering::Relaxed), 2);
}

#[test]
fn e11_a_failure_cap_or_an_error_stops_at_that_target() {
    let files = [("a.xml", "<x n='1'/>"), ("b.xml", "<x n='z'/>")];
    let document = Document::from_str("<r><t>a.xml</t><t>b.xml</t></r>").unwrap();

    let (schema, _) = with_targets(
        r#"<pattern documents="r/t"><rule context="x"><assert test="false()">m</assert></rule></pattern>"#,
        &files,
    );
    let capped = ValidateOptions::new().with_max_failures(1);
    let report = schema.validate_with(&document, &capped).unwrap();
    assert_eq!(report.patterns.len(), 1);
    assert_eq!(schema.validate(&document).unwrap().patterns.len(), 2);

    let (schema, _) = with_targets(
        r#"<pattern documents="r/t"><rule context="x"><assert test="xs:integer(@n) = 1">m</assert></rule></pattern>"#,
        &files,
    );
    let error = schema.validate(&document).unwrap_err().to_string();
    assert!(error.contains("xs:integer"), "{error}");
}

#[test]
fn e11_a_target_sees_its_own_keys_and_the_instance_but_no_other_target() {
    // $here is bound over the instance, so key() from it reads the instance's
    // index; from a target's own node it reads that target's.
    let (schema, _) = with_targets(
        r#"<key name="k" match="x" use="@id"/><let name="here" value="/r"/>
           <pattern documents="r/t"><rule context="x"><report test="true()"><value-of select="concat(
             string-join(key('k', '1'), ','), '+', count($here[key('k', '1') = 'I']))"/></report></rule></pattern>"#,
        &[
            ("a.xml", "<x id='1'>A</x>"),
            ("b.xml", "<x id='1'>B</x>"),
            ("c.xml", "<x id='2'>C</x>"),
        ],
    );
    let document =
        Document::from_str("<r><x id='1'>I</x><t>a.xml</t><t>b.xml</t><t>c.xml</t></r>").unwrap();
    let report = schema.validate(&document).unwrap();
    let found: Vec<_> = report.assertions().map(|a| a.text.as_str()).collect();
    assert_eq!(found, ["A+1", "B+1", "+1"]);
}

#[test]
fn e12_a_nearer_declaration_hides_one_only_while_it_is_open() {
    let document = Document::from_str(
        "<a xmlns='u:0' xmlns:p='u:p0' xmlns:q='u:q'>\
           <b xmlns='' xmlns:p='u:p1'><c xmlns='u:2' xmlns:p='u:p2'/><p:d/></b><p:e/></a>",
    )
    .unwrap();
    let outer = document.document_element().unwrap();
    let (inner, after) = (document.children(outer)[0], document.children(outer)[1]);
    let (nested, prefixed) = (document.children(inner)[0], document.children(inner)[1]);
    let uri = |node: NodeId| document.name(node).unwrap().uri.clone();
    assert_eq!(uri(outer).as_deref(), Some("u:0"));
    assert_eq!(uri(inner), None);
    assert_eq!(uri(nested).as_deref(), Some("u:2"));
    assert_eq!(uri(prefixed).as_deref(), Some("u:p1"));
    assert_eq!(uri(after).as_deref(), Some("u:p0"));

    // Nearest declaration only, in the order the declarations were made.
    let scope = |node: NodeId| -> Vec<String> {
        document
            .namespaces(node)
            .iter()
            .map(|&n| format!("{}={}", document.name(n).unwrap().local, document.value(n)))
            .collect()
    };
    let xml = "xml=http://www.w3.org/XML/1998/namespace";
    assert_eq!(scope(outer), [xml, "=u:0", "p=u:p0", "q=u:q"]);
    assert_eq!(scope(inner), [xml, "q=u:q", "p=u:p1"]);
    assert_eq!(scope(nested), [xml, "q=u:q", "=u:2", "p=u:p2"]);
    assert_eq!(scope(prefixed), [xml, "q=u:q", "p=u:p1"]);
    assert_eq!(scope(after), scope(outer));
}
