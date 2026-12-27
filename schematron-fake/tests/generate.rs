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

#[test]
fn contexts_of_every_shape_get_a_node() {
    for contexts in [
        &["/order", "/order/line"][..],
        &["a | b/c"],
        &["root/a", "b"],
        &["/a/b[@kind = 'x']", "/a[@kind = 'y']"],
        &["a/a/a"],
        &["part[part]", "part[not(part)]"],
        &["a[@x][b = 'y'][1]"],
        &["a//b", "b/@c"],
        &["person/name", "person/city", "person/author/@email"],
        &["a[@xml:lang = 'en']"],
        &["a/@Q{http://www.w3.org/XML/1998/namespace}lang"],
    ] {
        let rules: Vec<(&str, &[&str])> = contexts.iter().map(|c| (*c, &["true()"][..])).collect();
        for seed in 0..5 {
            check(&schema("xslt3", &rules), "#ALL", seed);
        }
    }
}

#[test]
fn tests_of_every_shape_are_satisfied() {
    for tests in [
        &["/order/@id = 'x'", "/order/line/@n &gt; 5"][..],
        &["//line/@n = 7"],
        &["line/@n = 1 or line/@n = 2 or @closed = true()"],
        &["1 + 2 + line/@n - 1 = 4"],
        &["-line/@n = -3"],
        &["if (@kind = 'x') then line/@n = 4 else @other = 'z'"],
        &["every $l in line satisfies $l/@n &gt; 3", "line"],
        &["ends-with(@file, '.xml')", "contains(line, 'mid')"],
        &["@time cast as xs:time = xs:time('09:00:00')"],
        &[
            "xs:time(@time) != current-time()",
            "xs:date(@day) &lt; current-date()",
        ],
        &["xs:yearMonthDuration(@age) = xs:yearMonthDuration('P1Y')"],
        &[
            "(@n cast as xs:nonPositiveInteger) = -1",
            "(@m cast as xs:unsignedByte) = 7",
        ],
        &[
            "xs:decimal(@n) = 0.5",
            "(@m cast as xs:int) = 42",
            "xs:string(@s) = 'x'",
        ],
        &[
            "@n castable as xs:date and '5' castable as xs:integer",
            "line instance of element()",
        ],
        &["line/../@id = 'up'", "line/@n/../@m = 'q'"],
        &[
            "(line)[1]/@n or not(line)",
            "string(line[@n = '1'][2]) = ''",
        ],
        &["avg(line/@n) = 7", "max(line/@n) = 7"],
        &["for $l in line return $l/@n", "count(1 to @n) = 3"],
    ] {
        for seed in 0..5 {
            check(&schema("xslt2", &[("order", tests)]), "#ALL", seed);
        }
    }
}

#[test]
fn values_come_from_variables() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <let name="base" value="'c-9'"/><let name="tops" value="/order/@limit"/>
             <pattern><rule context="order">
               <let name="limit" value="@limit"/><let name="lines" value="count(line)"/>
               <assert test="$limit = 12">m <value-of select="@note"/></assert>
               <assert test="@total = $lines + 1">m</assert>
               <let name="least" value="$base"/>
               <assert test="@size = $least">m</assert>
             </rule>
             <rule context="line"><let name="limit" value="@max"/><assert test="$limit = 34">m</assert></rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();
    let xml = check(&schema, "#ALL", 3);
    assert!(
        xml.contains(r#"limit="12""#) && xml.contains("note="),
        "{xml}"
    );
}

#[test]
fn names_that_the_generator_would_choose_may_be_taken() {
    // It wraps unrelated elements in `root`, and calls a new prefix `ns`.
    let rules: &[(&str, &[&str])] = &[("root", &["@a"]), ("other", &["@Q{urn:q}b"])];
    let mut source = schema("xslt3", rules);
    check(&source, "#ALL", 1);
    source = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt3">
             <ns prefix="ns" uri="urn:taken"/><ns prefix="xml" uri="http://www.w3.org/XML/1998/namespace"/>
             <pattern><rule context="ns:a"><assert test="@Q{urn:q}b">m</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let xml = check(&source, "#ALL", 1);
    assert!(xml.contains(r#"xmlns:ns_="urn:q""#), "{xml}");
}

#[test]
fn a_phase_called_all_by_name_is_every_pattern() {
    let options = Options::new().with_phase(PhaseSelection::Named("#ALL".to_string()));
    let schema = schema("xslt", &[("a", &["@b"])]);
    assert!(generate(&schema, &options).unwrap().xml.contains("b="));
}

#[test]
fn tests_out_of_reach_are_unsatisfied_and_named() {
    for test in [
        "@a/@b",
        "@a/b = 'x'",
        "../../../@x = 'y'",
        "following::b = 'x'",
        "/other = 'x'",
        "matches(@a, '^[0-9]{12}$')",
        "namespace::q",
    ] {
        let unreachable = schema("xslt2", &[("/a", &[test])]);
        let options = Options::new().with_attempts(60);
        let error = generate(&unreachable, &options).unwrap_err();
        assert!(
            matches!(error, Error::Unsatisfied { .. }),
            "{test}: {error}"
        );
        assert!(error.to_string().contains(test), "{test}: {error}");
    }
}

#[test]
fn a_rule_on_the_document_itself_is_satisfied() {
    let on_document = schema(
        "xslt",
        &[
            (
                "/",
                &[
                    "order/@id = 'x'",
                    "count(order/line) = 3",
                    "not(order/@old)",
                ],
            ),
            ("line", &["@n = count(preceding-sibling::line) + 1"]),
        ],
    );
    for seed in 0..5 {
        let xml = check(&on_document, "#ALL", seed);
        assert_eq!(xml.matches("<line").count(), 3, "{xml}");
    }
}

#[test]
fn elements_that_only_contain_each_other_still_have_a_root() {
    let circular = schema("xslt", &[("a/b", &["@x"]), ("b/a", &["@y"])]);
    check(&circular, "#ALL", 1);
}

#[test]
fn predicates_and_contexts_that_say_little_do_no_harm() {
    let rules: &[(&str, &[&str])] = &[
        ("a[b = 'x']", &["@p"]),
        ("a[b/@c = 'y']", &["@q"]),
        ("a['z' = @d]", &["@r"]),
        ("a/text()", &["string-length(.) &gt; 0"]),
        ("comment() | processing-instruction()", &["true()"]),
        ("a", &["(@m | @n)/../@k = 'kk' or true()"]),
    ];
    for seed in 0..5 {
        // Some of these match nothing, which is not an error.
        let fake = generate(&schema("xslt", rules), &Options::new().with_seed(seed)).unwrap();
        assert!(fake.xml.contains("<a"), "{}", fake.xml);
    }
}

#[test]
fn many_elements_stop_at_the_size_limit() {
    use std::fmt::Write as _;

    let mut tests = Vec::new();
    for outer in 0..9 {
        for inner in 0..9 {
            let mut path = String::new();
            write!(path, "count(b{outer}/c{inner}/d) &gt; 0 or true()").unwrap();
            tests.push(path);
        }
    }
    let tests: Vec<&str> = tests.iter().map(String::as_str).collect();
    let fake = generate(&schema("xslt", &[("a", &tests)]), &Options::new()).unwrap();
    let elements = fake.xml.matches("</").count() + fake.xml.matches("/>").count();
    assert!((50..=201).contains(&elements), "{elements}");
}

#[test]
fn two_kinds_of_a_root_element_get_something_to_hold_them() {
    let rules: &[(&str, &[&str])] = &[("root[@k = 'x']", &["@a"]), ("root", &["@b"])];
    let xml = check(&schema("xslt", rules), "#ALL", 1);
    assert!(xml.contains("<root_"), "{xml}");
}

/// The generator does not follow `key()`, but trial values can still do.
#[test]
fn keys_and_text_variables_are_left_to_chance() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt">
             <key name="k" match="a" use="@b"/>
             <pattern>
               <rule context="a"><let name="t">text</let>
                 <assert test="$t = 'text' and @b">m</assert>
                 <assert test="@c and key('k', @b)/@c">m</assert>
                 <assert test="contains(key('k', @b)/@c, 'q') or @b">m</assert>
                 <report test="@b">seen</report>
               </rule>
             </pattern>
           </schema>"#,
    )
    .unwrap();
    let fake = generate(&schema, &Options::new()).unwrap();
    assert!(fake.xml.contains("b="), "{}", fake.xml);
}

#[test]
fn shared_contexts_keep_their_own_variables() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
        <pattern id="first"><rule context="r">
        <let name="x" value="concat('red','fox')"/>
        <assert test="@a = $x">wrong a</assert></rule></pattern>
        <pattern id="second"><rule context="r">
        <let name="x" value="concat('blue','cat')"/>
        <assert test="@b = $x">wrong b</assert></rule></pattern>
        </schema>"#,
    )
    .unwrap();
    for seed in [1, 77] {
        let xml = check(&schema, "#ALL", seed);
        assert!(xml.contains("redfox") && xml.contains("bluecat"));
    }
}

#[test]
fn outer_bindings_use_the_document_root_and_selected_phase() {
    let schema = Schema::from_str(r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2" defaultPhase="day">
        <let name="start" value="name(/*)"/>
        <phase id="day"><let name="word" value="concat($start,'ed')"/><active pattern="p"/></phase>
        <pattern id="p"><let name="x" value="concat($word,'fox')"/>
        <rule context="r"><assert test="@a = $x">wrong a</assert></rule></pattern>
        </schema>"#).unwrap();
    assert!(check(&schema, "#DEFAULT", 1).contains("redfox"));
}

#[test]
fn coverage_is_per_pattern_even_for_anonymous_patterns() {
    for (first, label) in [(r#"id="first""#, "first"), ("", "1")] {
        let schema = Schema::from_str(&format!(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
        <pattern {first}><rule context="*"><assert test="true()">any</assert></rule>
        <rule context="r"><assert test="true()">hidden</assert></rule></pattern>
        <pattern><rule context="r"><assert test="true()">other</assert></rule></pattern>
        </schema>"#
        ))
        .unwrap();
        let fake = generate(&schema, &Options::new().with_seed(1)).unwrap();
        assert_eq!(fake.unfired, [format!("r (pattern {label})")]);
    }
}

#[test]
fn external_targets_do_not_shift_primary_rule_indices() {
    use schematron_core::schema::{MemoryResolver, SchemaOptions};
    let resolver = MemoryResolver::new().with("other.xml", "<r/>");
    let options = SchemaOptions::new().with_resolver(std::sync::Arc::new(resolver));
    let schema = Schema::from_str_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
        <pattern id="external" documents="'other.xml'"><rule context="r">
            <assert test="empty(@a)">unexpected a</assert></rule></pattern>
        <pattern><rule context="r">
            <let name="x" value="concat('red','fox')"/>
            <assert test="@a = $x">wrong a</assert></rule></pattern>
        </schema>"#,
        &options,
    )
    .unwrap();
    assert!(check(&schema, "#ALL", 1).contains("redfox"));
}

#[test]
fn each_destination_has_its_own_document_uri() {
    let schema = schema("xslt2", &[("r", &["document-uri(root(.)) = 'one.xml'"])]);
    let options = Options::new().with_attempts(3);
    assert!(generate(&schema, &options.clone().with_base_uri("one.xml")).is_ok());
    assert!(generate(&schema, &options.clone().with_base_uri("two.xml")).is_err());
    assert!(generate(&schema, &options).is_err());
}

#[test]
fn rule_text_hides_the_outer_value_during_repair() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
        <let name="x" value="'outer'"/>
        <pattern><rule context="r"><let name="x">inner</let>
        <assert test="@a = $x">wrong a</assert></rule></pattern></schema>"#,
    )
    .unwrap();
    assert!(check(&schema, "#ALL", 77).contains("inner"));
}

#[test]
fn unnamed_external_patterns_have_distinct_coverage() {
    use schematron_core::schema::{MemoryResolver, SchemaOptions};
    let resolver = MemoryResolver::new().with("other.xml", "<outside/>");
    let options = SchemaOptions::new().with_resolver(std::sync::Arc::new(resolver));
    let schema = Schema::from_str_with(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
        <pattern><rule context="r"><assert test="@id">missing</assert></rule></pattern>
        <pattern documents="'other.xml'"><rule context="outside"><assert test="true()">one</assert></rule></pattern>
        <pattern documents="'other.xml'"><rule context="outside"><assert test="true()">two</assert></rule></pattern>
        </schema>"#, &options).unwrap();
    check(&schema, "#ALL", 7);
}
