//! Integration tests for XPath `document()` and cross-document node-sets.
//!
//! A node-set is a list of indices into one arena, so returning nodes of
//! another document means merging that document into the same arena. And
//! because evaluation holds the tree immutably, a `document()` call cannot
//! load anything on the spot — it records a miss, and the validator runs
//! again with the document loaded. These tests pin down both halves.

use std::path::PathBuf;
use std::sync::Arc;

use assertables::*;
use schematron_core::schema::{DirectoryResolver, MemoryResolver, SchemaOptions};
use schematron_core::{Document, Schema};

/// Compiles a schema whose `document()` targets are served from memory.
fn schema_with(source: &str, files: &[(&str, &str)]) -> Schema {
    let mut resolver = MemoryResolver::new();
    for (href, body) in files {
        resolver = resolver.with(*href, *body);
    }
    let options = SchemaOptions::new().with_resolver(Arc::new(resolver));
    Schema::from_str_with(source, &options).expect("schema should compile")
}

const CATALOGUE: &str = r#"
    <parts>
      <part sku="A-1"><name>Widget</name></part>
      <part sku="B-2"><name>Gadget</name></part>
    </parts>
"#;

#[test]
fn the_instance_keeps_its_identity_when_opened_through_a_dot_segment() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/corpus/no-findings/./input.xml");
    let document = Document::from_path(path).unwrap();
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <let name="primary" value="/"/>
             <pattern><rule context="/*">
               <assert test="document('input.xml') is /">duplicate root</assert>
             </rule></pattern>
             <pattern documents="'input.xml'"><rule context="/*">
               <assert test="$primary is /">duplicate target</assert>
             </rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let report = schema.validate(&document).unwrap();
    assert_eq!(report.count_fired_rules(), 2);
    assert!(report.is_valid(), "{}", report.to_text());
}

#[test]
fn the_instance_keeps_its_identity_with_parent_segments_file_uri_and_directory_resolver() {
    let identity_schema = r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <let name="primary" value="/"/>
             <pattern><rule context="/*">
               <assert test="document('input.xml') is /">duplicate root</assert>
             </rule></pattern>
             <pattern documents="'input.xml'"><rule context="/*">
               <assert test="$primary is /">duplicate target</assert>
             </rule></pattern>
           </schema>"#;
    let schema = Schema::from_str(identity_schema).unwrap();

    // Parent (`..`) segment with the default FileResolver.
    let parent_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/corpus/no-findings/../no-findings/input.xml");
    let report = schema
        .validate(&Document::from_path(&parent_path).unwrap())
        .unwrap();
    assert_eq!(report.count_fired_rules(), 2);
    assert!(report.is_valid(), "{}", report.to_text());

    // `file://` URI base with the default FileResolver.
    let direct_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/corpus/no-findings/input.xml");
    let mut uri_doc = Document::from_path(&direct_path).unwrap();
    uri_doc.set_base_uri(format!("file://{}", direct_path.display()));
    let report = schema.validate(&uri_doc).unwrap();
    assert_eq!(report.count_fired_rules(), 2);
    assert!(report.is_valid(), "{}", report.to_text());

    // Relative primary base URI resolved under DirectoryResolver.
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/corpus/no-findings");
    let dir_schema = Schema::from_str_with(
        identity_schema,
        &SchemaOptions::new().with_resolver(Arc::new(DirectoryResolver::new(&dir).unwrap())),
    )
    .unwrap();
    let mut relative_doc = Document::from_path(&direct_path).unwrap();
    relative_doc.set_base_uri("./sub/../input.xml");
    let report = dir_schema.validate(&relative_doc).unwrap();
    assert_eq!(report.count_fired_rules(), 2);
    assert!(report.is_valid(), "{}", report.to_text());
}

const COMPARE_WITH_REFERENCE: &str = r#"
    <schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
      <pattern><rule context="/*">
        <assert test="document('input.xml')/r = 'reference'">instance read</assert>
      </rule></pattern>
      <pattern documents="'input.xml'"><rule context="/*">
        <assert test=". = 'reference'">instance validated</assert>
      </rule></pattern>
    </schema>"#;

/// A fresh, empty directory that no other test or process shares.
fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("schematron-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_relative_instance_is_not_the_same_named_file_under_the_resolver_root() {
    // The instance is found from the working directory, the reference from
    // the resolver root. Only their names relative to those agree.
    let relative = "tests/corpus/no-findings/input.xml";
    let root = scratch_dir("resolver-root");
    std::fs::create_dir_all(root.join(relative).parent().unwrap()).unwrap();
    std::fs::write(root.join(relative), "<r>reference</r>").unwrap();
    let schema = Schema::from_str_with(
        COMPARE_WITH_REFERENCE,
        &SchemaOptions::new().with_resolver(Arc::new(DirectoryResolver::new(&root).unwrap())),
    )
    .unwrap();
    let report = schema
        .validate(&Document::from_path(relative).unwrap())
        .unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(report.count_fired_rules(), 2);
    assert!(report.is_valid(), "{}", report.to_text());
}

#[cfg(unix)]
#[test]
fn a_parent_segment_after_a_symlink_does_not_merge_two_files() {
    let dir = scratch_dir("symlink-parent");
    std::fs::create_dir_all(dir.join("a")).unwrap();
    std::fs::create_dir_all(dir.join("elsewhere/deep")).unwrap();
    std::fs::write(dir.join("a/input.xml"), "<r>reference</r>").unwrap();
    std::fs::write(dir.join("elsewhere/input.xml"), "<r>instance</r>").unwrap();
    std::os::unix::fs::symlink(dir.join("elsewhere/deep"), dir.join("a/link")).unwrap();

    // The filesystem reads `elsewhere/input.xml`; lexically this is `a/input.xml`.
    let document = Document::from_path(dir.join("a/link/../input.xml")).unwrap();
    let report = Schema::from_str(COMPARE_WITH_REFERENCE)
        .unwrap()
        .validate(&document)
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(report.count_fired_rules(), 2);
    assert!(report.is_valid(), "{}", report.to_text());
}

#[test]
fn a_memory_key_that_looks_like_a_path_stays_literal() {
    let schema = schema_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="r">
               <assert test="document('in.xml')/r = 'other'">aliased key</assert>
             </rule></pattern>
             <pattern documents="'in.xml'"><rule context="r">
               <assert test=". = 'other'">aliased target</assert>
             </rule></pattern>
           </schema>"#,
        &[("in.xml", "<r>other</r>")],
    );
    let mut document = Document::from_str("<r>primary</r>").unwrap();
    document.set_base_uri("./in.xml");
    let report = schema.validate(&document).unwrap();
    assert_eq!(report.count_fired_rules(), 2);
    assert!(report.is_valid(), "{}", report.to_text());
}

#[test]
fn a_target_cannot_borrow_an_unrelated_root_with_the_same_name() {
    #[derive(Debug)]
    struct Resolver;
    impl schematron_core::schema::Resolver for Resolver {
        fn resolve(&self, href: &str, _: Option<&str>) -> schematron_core::Result<String> {
            Ok(format!("<r>{href}</r>"))
        }

        fn rebase(&self, href: &str, _: Option<&str>) -> Option<String> {
            (href != "instance").then(|| "shared".to_string())
        }
    }
    let schema = Schema::from_str_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <let name="other" value="document('other')"/>
             <pattern documents="('instance', 'target')">
               <rule context="r"><report test="true()"><value-of select="."/></report></rule>
             </pattern>
           </schema>"#,
        &SchemaOptions::new().with_resolver(Arc::new(Resolver)),
    )
    .unwrap();
    let mut document = Document::from_str("<r>primary</r>").unwrap();
    document.set_base_uri("instance");
    let report = schema.validate(&document).unwrap();
    let texts: Vec<_> = report.assertions().map(|a| a.text.as_str()).collect();
    assert_eq!(texts, ["instance", "target"]);
}

#[test]
fn a_time_based_document_uri_is_stable_across_loading_passes() {
    #[derive(Debug)]
    struct ClockResolver;
    impl schematron_core::schema::Resolver for ClockResolver {
        fn resolve(&self, href: &str, _base: Option<&str>) -> schematron_core::Result<String> {
            Ok(format!("<stamp>{href}</stamp>"))
        }
    }
    let options = SchemaOptions::new().with_resolver(Arc::new(ClockResolver));
    let schema = Schema::from_str_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="root">
               <assert test="document(string(current-dateTime()))/stamp = string(current-dateTime())">clock changed</assert>
             </rule></pattern>
           </schema>"#,
        &options,
    ).unwrap();
    let document = Document::from_str("<root/>").unwrap();
    assert!(schema.validate(&document).unwrap().is_valid());
}

#[test]
fn document_reads_an_external_file_by_literal_uri() {
    let schema = schema_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="line">
                 <assert test="document('parts.xml')/parts/part[@sku = current()/@sku]">
                   No part has sku <value-of select="@sku"/>.
                 </assert>
               </rule>
             </pattern>
           </schema>"#,
        &[("parts.xml", CATALOGUE)],
    );

    let document =
        Document::from_str(r#"<order><line sku="A-1"/><line sku="Z-9"/></order>"#).unwrap();
    let report = schema.validate(&document).unwrap();

    assert_eq!(report.count_failures(), 1);
    let failure = report.failures().next().unwrap();
    assert_eq!(failure.location, "/order[1]/line[2]");
    assert_contains!(failure.text, "Z-9");
}

#[test]
fn document_accepts_a_uri_computed_from_the_instance() {
    // `document(@href)` is the shape real schemas use: the URI is not known
    // until the document is being validated.
    let schema = schema_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="ref">
                 <assert test="document(@href)/doc/item"><value-of select="@href"/> has no item.</assert>
               </rule>
             </pattern>
           </schema>"#,
        &[("a.xml", "<doc><item/></doc>"), ("b.xml", "<doc/>")],
    );

    let document =
        Document::from_str(r#"<catalog><ref href="a.xml"/><ref href="b.xml"/></catalog>"#).unwrap();
    let report = schema.validate(&document).unwrap();

    assert_eq!(report.count_failures(), 1);
    assert_contains!(report.failures().next().unwrap().text, "b.xml");
}

#[test]
fn a_node_set_argument_loads_every_document_it_names() {
    let schema = schema_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="catalog">
                 <assert test="count(document(ref/@href)/doc/item) = 3">
                   Expected three items, found <value-of select="count(document(ref/@href)/doc/item)"/>.
                 </assert>
               </rule>
             </pattern>
           </schema>"#,
        &[
            ("a.xml", "<doc><item/><item/></doc>"),
            ("b.xml", "<doc><item/></doc>"),
        ],
    );

    let document =
        Document::from_str(r#"<catalog><ref href="a.xml"/><ref href="b.xml"/></catalog>"#).unwrap();
    let report = schema.validate(&document).unwrap();
    assert!(report.is_valid(), "{}", report.to_text());
}

#[test]
fn document_calls_can_be_chained_across_passes() {
    // The URI of the second document is inside the first, so one pass cannot
    // discover both. The fixpoint resolves it.
    let schema = schema_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="start">
                 <assert test="document(document(@first)/hop/@next)/hop/@final = 'yes'">
                   The chain did not resolve.
                 </assert>
               </rule>
             </pattern>
           </schema>"#,
        &[
            ("hop1.xml", r#"<hop next="hop2.xml"/>"#),
            ("hop2.xml", r#"<hop final="yes"/>"#),
        ],
    );

    let document = Document::from_str(r#"<start first="hop1.xml"/>"#).unwrap();
    assert!(schema.validate(&document).unwrap().is_valid());
}

#[test]
fn an_absolute_path_inside_a_loaded_document_means_that_documents_root() {
    // `/` is the root of the document the context node belongs to, not the
    // root of the instance. Getting this wrong would silently search the
    // wrong tree.
    let schema = schema_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="order">
                 <assert test="document('other.xml')/other/marker">Loaded root is wrong.</assert>
                 <assert test="not(document('other.xml')/order)">Loaded document must not see the instance.</assert>
               </rule>
             </pattern>
           </schema>"#,
        &[("other.xml", "<other><marker/></other>")],
    );

    let document = Document::from_str("<order/>").unwrap();
    let report = schema.validate(&document).unwrap();
    assert!(report.is_valid(), "{}", report.to_text());
}

#[test]
fn a_missing_document_is_an_error_naming_the_uri() {
    let schema = schema_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="a"><assert test="document('gone.xml')/x">m</assert></rule>
             </pattern>
           </schema>"#,
        &[],
    );

    let document = Document::from_str("<a/>").unwrap();
    let error = schema.validate(&document).unwrap_err();
    assert_contains!(error.to_string(), "gone.xml");
}

#[test]
fn the_default_resolver_still_refuses_the_network() {
    // `document()` must not become a hole in the no-implicit-network rule.
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="a">
                 <assert test="document('https://example.com/x.xml')/x">m</assert>
               </rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();

    let document = Document::from_str("<a/>").unwrap();
    let error = schema.validate(&document).unwrap_err();
    assert_contains!(error.to_string(), "network");
}

#[test]
fn document_relative_uris_resolve_against_the_instance() {
    let directory = std::env::temp_dir().join(format!(
        "schematron-document-fn-test-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("parts.xml"), CATALOGUE).unwrap();
    let instance: PathBuf = directory.join("order.xml");
    std::fs::write(&instance, r#"<order><line sku="A-1"/></order>"#).unwrap();

    // The default file resolver, and a relative href in the schema.
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="line">
                 <assert test="document('parts.xml')/parts/part[@sku = current()/@sku]">unknown sku</assert>
               </rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();

    let document = Document::from_path(&instance).unwrap();
    let report = schema.validate(&document).unwrap();
    assert!(report.is_valid(), "{}", report.to_text());

    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_two_argument_document_resolves_against_the_node_it_is_given() {
    // XSLT 1.0 section 12.1: with a second argument, a relative URI resolves
    // against the base URI of that node-set's first node, not the instance's.
    //
    // The test only means something because the two answers are *different
    // files*: `parts.xml` exists both beside the instance and beside the
    // catalogue, with different contents. A one-argument call finds the
    // former, a two-argument call the latter.
    let directory = std::env::temp_dir().join(format!(
        "schematron-document-two-arg-test-{}",
        std::process::id()
    ));
    let sub = directory.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(
        sub.join("catalogue.xml"),
        r#"<catalogue><ref href="parts.xml"/></catalogue>"#,
    )
    .unwrap();
    std::fs::write(
        sub.join("parts.xml"),
        r#"<parts><part id="A"/><part id="B"/></parts>"#,
    )
    .unwrap();
    std::fs::write(
        directory.join("parts.xml"),
        r#"<parts><part id="BESIDE-INSTANCE"/></parts>"#,
    )
    .unwrap();
    let instance = directory.join("order.xml");
    std::fs::write(&instance, "<order><load>sub/catalogue.xml</load></order>").unwrap();

    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="order">
                 <let name="catalogue" value="document(load)"/>
                 <assert test="count($catalogue//ref) = 1">the catalogue loads</assert>

                 <!-- Resolved beside the catalogue: two parts. -->
                 <assert test="count(document($catalogue//ref/@href, $catalogue)//part) = 2">
                   the two-argument form resolves beside the catalogue
                 </assert>
                 <assert test="document($catalogue//ref/@href, $catalogue)//part[1]/@id = 'A'">
                   and so reads the parts file next to it
                 </assert>

                 <!-- The same href, resolved beside the instance: one part. -->
                 <assert test="count(document($catalogue//ref/@href)//part) = 1">
                   the one-argument form resolves beside the instance
                 </assert>
                 <assert test="document($catalogue//ref/@href)//part[1]/@id = 'BESIDE-INSTANCE'">
                   and so reads a different file entirely
                 </assert>
               </rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();

    let document = Document::from_path(&instance).unwrap();
    let report = schema.validate(&document).unwrap();
    assert!(report.is_valid(), "{}", report.to_text());

    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn an_empty_second_argument_to_document_yields_nothing() {
    // Not an error: loading runs in passes, and on the first pass every
    // `document()` call returns empty, so a nested call's second argument is
    // empty until a later pass. Erroring would abort before the retry.
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="a">
                 <report test="count(document('parts.xml', nothing)) = 0">nothing to resolve against</report>
               </rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();

    let document = Document::from_str("<a/>").unwrap();
    let report = schema.validate(&document).unwrap();
    assert_eq!(report.count_fired_rules(), 1);
    assert_eq!(report.reports().count(), 1);
}

#[test]
fn a_schema_without_document_is_unaffected() {
    // The zero-cost path: no working copy, no extra pass.
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    assert!(!schema.uses_document_function());

    let with_it = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="a"><assert test="document('x')/y">m</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    assert!(with_it.uses_document_function());
}

#[test]
fn document_is_detected_inside_predicates_and_arguments() {
    // The zero-cost decision is only safe if the detector is thorough.
    for test in [
        "document('x')/y",
        "count(document('x')/y) > 0",
        "a[document('x')/y]",
        "-count(document('x')/y)",
        "a | document('x')/y",
        "concat('a', document('x')/y)",
    ] {
        let source = format!(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a"><assert test="{test}">m</assert></rule></pattern>
               </schema>"#
        );
        let schema = Schema::from_str(&source).unwrap();
        assert!(
            schema.uses_document_function(),
            "document() not detected in {test:?}"
        );
    }
}

#[test]
fn calling_document_without_a_registry_is_an_error() {
    // Evaluating XPath directly, outside a validation run, has no registry.
    // An empty node-set would turn a broken lookup into a passing assertion.
    use schematron_core::xpath::{evaluate, parse, EvalContext, Namespaces, Variables};

    let document = Document::from_str("<a/>").unwrap();
    let expr = parse("document('x.xml')").unwrap();
    let variables = Variables::new();
    let namespaces = Namespaces::new();
    let context = EvalContext::new(&document, document.root(), &variables, &namespaces);

    let error = evaluate(&expr, &context).unwrap_err();
    assert_contains!(error.message, "registry");
}

#[test]
fn a_loaded_document_keeps_namespace_and_attribute_order() {
    // Document order inside a merged document puts namespace nodes before
    // attributes and attributes in source order, so the first node of a
    // union is the earlier one whatever order the operands are written in.
    let schema = schema_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="/r">
                 <assert test="name((document('e.xml')/x/@b | document('e.xml')/x/@a)[1]) = 'a'">attributes</assert>
                 <assert test="name((document('e.xml')/x/@a | document('e.xml')/x/namespace::p)[1]) = 'p'">namespaces</assert>
                 <assert test="count(document('e.xml')/x | document('e.xml')/x/@* | document('e.xml')/x/namespace::*) = 5">count</assert>
                 <assert test="name((document('e.xml')/x/namespace::p | document('e.xml')/x/namespace::xml)[1]) = 'xml'">namespace order</assert>
                 <assert test="name((document('e.xml')/x/namespace::xml | document('e.xml')/x)[1]) = 'x'">element first</assert>
               </rule>
             </pattern>
           </schema>"#,
        &[("e.xml", r#"<x xmlns:p="urn:p" a="1" b="2"/>"#)],
    );
    let report = schema
        .validate(&Document::from_str("<r/>").unwrap())
        .unwrap();
    let failures: Vec<_> = report
        .failures()
        .map(|f| f.text.trim().to_string())
        .collect();
    assert_is_empty!(failures);
}

#[test]
fn document_is_found_inside_every_nesting_construct() {
    // Whether a schema calls document() decides whether validation loads
    // documents at all, so the search must see through every construct.
    for test in [
        "if (false()) then false() else exists(document('e.xml')/r)",
        "count(1 to count(document('e.xml')/r)) = 1",
        "exists(for $x in 1 return document('e.xml')/r)",
        "exists(let $x := 1 return document('e.xml')/r)",
        "some $x in 1 satisfies exists(document('e.xml')/r)",
        "exists(document#1('e.xml')/r)",
        "exists#1(document('e.xml')/r)",
    ] {
        let schema = schema_with(
            &format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt3">
                     <pattern><rule context="/a"><assert test="{test}">missed</assert></rule></pattern>
                   </schema>"#
            ),
            &[("e.xml", "<r/>")],
        );
        let report = schema
            .validate(&Document::from_str("<a/>").unwrap())
            .unwrap_or_else(|e| panic!("{test}: {e}"));
        assert_eq!(report.count_failures(), 0, "{test}");
    }
}

#[test]
fn deep_equal_compares_whole_documents() {
    // Same number of children at the root, different content.
    let schema = schema_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="/a">
               <assert test="not(deep-equal(document('x.xml'), document('y.xml')))">differ</assert>
               <assert test="deep-equal(document('x.xml'), document('x2.xml'))">same</assert>
             </rule></pattern>
           </schema>"#,
        &[
            ("x.xml", "<r><x/></r>"),
            ("y.xml", "<r><y/></r>"),
            ("x2.xml", "<r><x/></r>"),
        ],
    );
    let report = schema
        .validate(&Document::from_str("<a/>").unwrap())
        .unwrap();
    let failures: Vec<_> = report
        .failures()
        .map(|f| f.text.trim().to_string())
        .collect();
    assert_is_empty!(failures);
}

#[test]
fn document_is_found_in_a_later_chain_operand() {
    // The validator loads documents only for a schema that mentions
    // `document()`, so the search has to see past a chain's first operand.
    let schema = schema_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="/a">
               <assert test="1 + 1 + count(document('e.xml')/r) = 3">missed</assert>
             </rule></pattern>
           </schema>"#,
        &[("e.xml", "<r/>")],
    );
    let report = schema
        .validate(&Document::from_str("<a/>").unwrap())
        .unwrap();
    assert_eq!(report.count_failures(), 0);
}
