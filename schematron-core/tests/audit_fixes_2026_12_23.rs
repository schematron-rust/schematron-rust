//! Regression tests for the audit findings fixed from 2026-12-23. Test names
//! carry the finding's number in `docs/audits/2026-12-22.md`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use schematron_core::schema::{
    DirectoryResolver, FileResolver, MemoryResolver, Resolver, SchemaOptions,
};
use schematron_core::validate::ValidateOptions;
use schematron_core::xml::NodeId;
use schematron_core::xpath::check_regex;
use schematron_core::{Document, Error, LintKind, Schema};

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

/// The messages that `body` reports for `document`, in order.
fn messages(body: &str, document: &str) -> Vec<String> {
    let report = schema(body)
        .unwrap()
        .validate(&Document::from_str(document).unwrap())
        .unwrap();
    let found = report.assertions().map(|a| a.text.clone()).collect();
    found
}

#[test]
fn e39_text_copied_by_abstractions_is_limited() {
    let long = |bytes: usize| "x".repeat(bytes);
    let user = "<pattern><rule context='a'><assert test='b'>b</assert></rule></pattern>";
    let instances =
        |count: usize, params: &str| format!("<pattern is-a='t'>{params}</pattern>").repeat(count);
    let template = |attributes: &str, rule: &str| {
        format!("<pattern abstract='true' id='t' {attributes}>{rule}</pattern>")
    };
    let rule = |attributes: &str, body: &str| {
        format!("<rule context='a' {attributes}>{body}<assert test='b'>b</assert></rule>")
    };
    // Each is under 1 MB of schema, and would copy 20 MB or more.
    let text = long(100_000);
    let refused = [
        template("", &rule("", &format!("<report test='c'>{text}</report>"))) + &instances(200, ""),
        template("", &rule("", &format!("<report test='c'><emph>{text}</emph></report>")))
            + &instances(200, ""),
        template("", &rule("", &format!("<report test='c'><span class='{text}'/></report>")))
            + &instances(200, ""),
        template("", &rule("", &format!("<report test='c' see='{text}'/>"))) + &instances(200, ""),
        template("", &rule("", &format!("<report test='c' diagnostics='{text}'/>")))
            + &instances(200, ""),
        template("", &rule("", &format!("<let name='v'>{text}</let>"))) + &instances(200, ""),
        template("", &rule("", &format!("<p>{text}</p>"))) + &instances(200, ""),
        template("", &rule(&format!("role='{text}'"), "")) + &instances(200, ""),
        template(&format!("documents=\"'{text}'\""), &rule("", "")) + &instances(200, ""),
        // One abstract rule, extended many times.
        format!(
            "<pattern><rule abstract='true' id='r'><assert test='b'>{text}</assert></rule>{}</pattern>",
            "<rule context='a'><extends rule='r'/></rule>".repeat(200)
        ),
        // One label, inherited by many assertions.
        format!(
            "<pattern><rule abstract='true' id='r' role='{text}'>{}</rule>\
             <rule context='a'><extends rule='r'/></rule></pattern>",
            "<assert test='b'>b</assert>".repeat(200)
        ),
    ];
    for body in refused {
        assert!(body.len() < 1_000_000, "{}", body.len());
        let error = schema(&format!("{user}{body}")).unwrap_err();
        assert!(
            error.contains("exceeds the limit of 16777216 bytes of text"),
            "{error}"
        );
    }

    // One parameter many times in one expression, and one long expression that
    // is different in each copy.
    let in_test = |test: &str| {
        template(
            "",
            &rule("", &format!("<report test=\"'{test}'\">r</report>")),
        )
    };
    let param = |value: &str| format!("<param name='p' value='{value}'/>");
    for body in [
        in_test(&"$p".repeat(500)) + &instances(1, &param(&long(10_000))),
        in_test(&format!("$p{}", long(10_000))) + &instances(500, &param("v")),
    ] {
        let error = schema(&format!("{user}{body}")).unwrap_err();
        assert!(
            error.contains("limit of 4194304 bytes in expressions with a parameter"),
            "{error}"
        );
    }

    // What the author wrote out, and copies within the limit, are accepted.
    let written = format!(
        "<pattern><rule context='a'><assert test='b'>{}</assert></rule></pattern>",
        long(17 << 20)
    );
    assert!(schema(&written).is_ok());
    let within = template("", &rule("", &format!("<report test='c'>{text}</report>")));
    assert!(schema(&(within + &instances(100, ""))).is_ok());
}

#[test]
fn e39_text_copied_by_includes_is_limited() {
    let with = |count: usize| {
        let library = format!(
            "<p xmlns='{NAMESPACE}' class='{}'>{}</p>",
            "c".repeat(1 << 19),
            "x".repeat(1 << 19)
        );
        let options = SchemaOptions::new()
            .with_resolver(Arc::new(MemoryResolver::new().with("lib.sch", library)));
        let source = format!(
            "<schema xmlns='{NAMESPACE}'>{}<pattern><rule context='a'><assert test='b'>b</assert>\
             </rule></pattern></schema>",
            "<include href='lib.sch'/>".repeat(count)
        );
        Schema::from_str_with(&source, &options).map_err(|e| e.to_string())
    };
    assert!(with(64).is_ok());
    let error = with(65).unwrap_err();
    assert!(
        error.contains("more than the limit of 67108864 bytes"),
        "{error}"
    );
}

#[test]
fn e13_extends_reaches_an_abstract_rule_in_another_pattern() {
    let library = "<pattern id='lib'><rule abstract='true' id='dated'>\
        <assert test='@date'>date</assert></rule></pattern>";
    let user = "<pattern><rule context='a'><extends rule='dated'/>\
        <assert test='@own'>own</assert></rule></pattern>";
    // Before or after the pattern that uses it.
    for body in [format!("{library}{user}"), format!("{user}{library}")] {
        assert_eq!(messages(&body, "<a/>"), ["date", "own"]);
        // A pattern that only holds rules for others is not a mistake.
        let lints = schema(&body).unwrap().lint();
        assert!(lints.is_empty(), "{lints:?}");
    }
    // One whose rules nothing uses is.
    let lints = schema(&format!(
        "{library}<pattern><rule context='a'><assert test='b'>m</assert></rule></pattern>"
    ))
    .unwrap()
    .lint();
    assert_eq!(lints.len(), 1);
    assert_eq!(lints[0].kind, LintKind::PatternWithNoRules);
}

#[test]
fn e13_a_rule_of_the_same_pattern_comes_first() {
    let rule = |id: &str, body: &str| format!("<rule abstract='true' id='{id}'>{body}</rule>");
    let says = |text: &str| format!("<assert test='false()'>{text}</assert>");
    let first = format!("<pattern>{}</pattern>", rule("r", &says("one")));
    let second = format!(
        "<pattern>{}<rule context='a'><extends rule='r'/></rule></pattern>",
        rule("r", &says("two"))
    );
    assert_eq!(messages(&format!("{first}{second}"), "<a/>"), ["two"]);

    // With no rule of its own, a pattern cannot choose between two others.
    let third = "<pattern><rule context='a'><extends rule='r'/></rule></pattern>";
    let error = schema(&format!("{first}{second}{third}")).unwrap_err();
    assert!(error.contains("several patterns declare"), "{error}");
    let error = schema(third).unwrap_err();
    assert!(error.contains("no abstract rule"), "{error}");

    // A name means what it means where it is written: `outer` extends the
    // `inner` beside it, not the one in the pattern that uses `outer`. Two
    // rules with one id in different patterns are also not a cycle.
    let library = format!(
        "<pattern>{}{}</pattern>",
        rule("outer", "<extends rule='inner'/>"),
        rule("inner", &says("library"))
    );
    let user = format!(
        "<pattern>{}<rule context='a'><extends rule='inner'/></rule></pattern>",
        rule("inner", &format!("<extends rule='outer'/>{}", says("user")))
    );
    assert_eq!(
        messages(&format!("{library}{user}"), "<a/>"),
        ["library", "user"]
    );

    // A cycle across patterns is still one.
    let error = schema(&format!(
        "<pattern>{}</pattern><pattern>{}<rule context='a'><extends rule='x'/></rule></pattern>",
        rule("x", "<extends rule='y'/>"),
        rule("y", "<extends rule='x'/>")
    ))
    .unwrap_err();
    assert!(error.contains("cycle: x -> y -> x"), "{error}");
}

#[test]
fn e14_a_rule_takes_paragraphs_and_active_takes_rich_text() {
    let compiled = schema(
        "<phase id='f'><active pattern='p'>Only <emph>the</emph> <span class='c'>first \
         <dir value='rtl'>one</dir></span></active></phase>\
         <pattern id='p'><rule abstract='true' id='r'><p>Template.</p><assert test='b'>b</assert></rule>\
         <rule context='a'><p class='why'>Because.</p><extends rule='r'/><p>And.</p></rule></pattern>",
    )
    .unwrap();
    let model = compiled.model();
    assert_eq!(model.phases[0].actives, ["p"]);
    let rule = &model.patterns[0].rules[0];
    assert_eq!(rule.paragraphs.len(), 2);
    assert_eq!(rule.paragraphs[0].class.as_deref(), Some("why"));
    assert_eq!(rule.assertions().count(), 1);

    let error = schema(
        "<pattern><rule context='a'><p><valueof/></p><assert test='b'>b</assert></rule></pattern>",
    )
    .unwrap_err();
    assert!(error.contains("not a Schematron element"), "{error}");
    for wrong in ["<value-of select='1'/>", "<emph><p>x</p></emph>"] {
        let error = schema(&format!(
            "<phase id='f'><active pattern='p'>{wrong}</active></phase>\
             <pattern id='p'><rule context='a'><assert test='b'>b</assert></rule></pattern>"
        ))
        .unwrap_err();
        assert!(error.contains("not allowed inside <active>"), "{error}");
    }
}

#[test]
fn e15_a_schema_of_only_abstract_patterns_is_refused() {
    let template = "<pattern abstract='true' id='t'><rule context='$x'>\
        <assert test='b'>b</assert></rule></pattern>";
    let error = schema(template).unwrap_err();
    assert!(
        error.contains("every <pattern> in this schema is abstract"),
        "{error}"
    );

    let used = format!("{template}<pattern is-a='t'><param name='x' value='a'/></pattern>");
    assert_eq!(messages(&used, "<a/>"), ["b"]);
    assert!(schema(&used).unwrap().lint().is_empty());

    let other = "<pattern><rule context='a'><assert test='c'>c</assert></rule></pattern>";
    let lints = schema(&format!("{template}{other}")).unwrap().lint();
    assert_eq!(lints.len(), 1);
    assert_eq!(lints[0].kind, LintKind::UnusedAbstractPattern);
    assert_eq!(lints[0].kind.as_str(), "unused-abstract-pattern");
    assert_eq!(lints[0].location, "pattern[@id='t']");

    // Used for one of its rules is used.
    let holder = "<pattern abstract='true' id='t'><rule abstract='true' id='r'>\
        <assert test='b'>b</assert></rule></pattern>\
        <pattern><rule context='a'><extends rule='r'/></rule></pattern>";
    assert_eq!(messages(holder, "<a/>"), ["b"]);
    assert!(schema(holder).unwrap().lint().is_empty());
}

/// What `select` gives with `document`'s root as the context, or its error.
fn value_in(binding: &str, select: &str, document: &str) -> Result<String, String> {
    let schema = Schema::from_str(&format!(
        r#"<schema xmlns="{NAMESPACE}" queryBinding="{binding}"><ns prefix="xs" uri="http://www.w3.org/2001/XMLSchema"/>
             <pattern><rule context="r"><report test="true()"><value-of select="{select}"/></report></rule></pattern></schema>"#
    ))
    .unwrap_or_else(|e| panic!("{select}: {e}"));
    let report = schema
        .validate(&Document::from_str(document).unwrap())
        .map_err(|e| e.to_string())?;
    let text = report.assertions().next().unwrap().text.clone();
    Ok(text)
}

/// Under both later versions, which must agree.
fn value(select: &str, document: &str) -> Result<String, String> {
    let two = value_in("xslt2", select, document);
    assert_eq!(value_in("xslt3", select, document), two, "{select}");
    two
}

const NUMBERS: &str = "<r n='1.0' m='1e3' plus='+5' inf='INF' bad='abc' blank=''>\
    <q>10</q><q>9</q><w>10</w><w>x</w></r>";

#[test]
fn e06_an_atomized_value_compares_with_a_number_as_its_node_does() {
    for (test, expected) in [
        ("data(@n) = 1", "true"),
        ("data(@n) != 1", "false"),
        ("1.0 = data(@n)", "true"),
        ("(data(@n), 5) = 1", "true"),
        ("(@n, 5) = 1", "true"),
        ("data(@m) = 1000", "true"),
        ("data(@m) &lt; 1001", "true"),
        ("data(q) = 9", "true"),
        ("(true(), data(@n)) = 1.0", "true"),
        // Untyped values are cast to xs:double, which rounds.
        ("data(@n) = 1.00000000000000000001", "true"),
        // Two exact numbers are not.
        ("(1.0, 5) = 1.00000000000000000001", "false"),
        // Text that is not a number equals none.
        ("data(@bad) = 1", "false"),
        ("data(@bad) != 1", "true"),
    ] {
        assert_eq!(value(test, NUMBERS).as_deref(), Ok(expected), "{test}");
    }
}

#[test]
fn e07_numbers_are_read_as_xml_schema_doubles_from_xpath_two() {
    for (select, expected) in [
        ("@m = 1000", "true"),
        ("@m &gt; 999", "true"),
        ("@m + 1", "1001"),
        ("-@m", "-1000"),
        ("number(@m)", "1000"),
        ("floor(@m)", "1000"),
        ("abs(@m)", "1000"),
        ("sum(@m)", "1000"),
        ("substring('abc', @plus - 3)", "bc"),
        ("substring('abcdefg', 1, @plus)", "abcde"),
        ("@plus = 5", "true"),
        ("@inf &gt; 5", "true"),
        ("number('Infinity')", "NaN"),
        ("number(xs:boolean('true'))", "1"),
        ("number(xs:boolean('false'))", "0"),
        ("number(())", "NaN"),
        ("xs:double('INF') + 1 = xs:double('INF')", "true"),
        ("-xs:double('INF') &lt; 0", "true"),
        ("count(1 to @plus)", "5"),
        ("xs:dayTimeDuration('P1D') * @plus", "P5D"),
        ("@plus * xs:dayTimeDuration('P1D')", "P5D"),
        ("subsequence((1, 2, 3), 1, 1)", "1"),
    ] {
        assert_eq!(value(select, NUMBERS).as_deref(), Ok(expected), "{select}");
    }
    // XPath 1.0 has no exponent, plus sign or INF.
    for (select, expected) in [
        ("@m = 1000", "false"),
        ("@m + 1", "NaN"),
        ("@plus = 5", "false"),
        ("number(@inf)", "NaN"),
        ("floor(@m)", "NaN"),
        ("sum(@m)", "NaN"),
    ] {
        let one = value_in("xslt", select, NUMBERS);
        assert_eq!(one.as_deref(), Ok(expected), "{select}");
    }
}

#[test]
fn e08_arithmetic_on_nothing_is_nothing() {
    for operand in ["@none", "()"] {
        for expression in [
            "{} + 1",
            "1 - {}",
            "{} * 2",
            "2 div {}",
            "{} mod 2",
            "-{}",
            "abs({})",
            "floor({})",
            "ceiling({})",
            "round({})",
            "xs:date('2024-01-01') + {}",
            "{} * xs:dayTimeDuration('P1D')",
            "xs:dayTimeDuration('P1D') div {}",
            "max({})",
            "avg({})",
        ] {
            let expression = expression.replace("{}", operand);
            let empty = format!("empty({expression})");
            assert_eq!(value(&empty, NUMBERS).as_deref(), Ok("true"), "{empty}");
        }
    }
    assert_eq!(value("(@none + 1) != 5", NUMBERS).as_deref(), Ok("false"));
    assert_eq!(value("sum(())", NUMBERS).as_deref(), Ok("0"));

    // XPath 1.0 converts an empty node-set to NaN, which is not 5.
    let one = |select| value_in("xslt", select, NUMBERS).unwrap();
    assert_eq!(one("(@none + 1) != 5"), "true");
    assert_eq!(one("-@none"), "NaN");
    assert_eq!(one("round(@none)"), "NaN");

    // An empty operand does not excuse one that cannot be atomized.
    let error = value_in("xslt3", "() + concat#2", NUMBERS).unwrap_err();
    assert!(error.contains("function item"), "{error}");
}

#[test]
fn e08_min_and_max_order_every_ordered_type() {
    for (select, expected) in [
        ("max(('a', 'c', 'b'))", "c"),
        ("min(('b', 'a', 'c'))", "a"),
        ("max(('10', 'a'))", "a"),
        ("max((true(), false()))", "true"),
        ("min((true(), false()))", "false"),
        (
            "max((xs:date('2024-01-01'), xs:date('2024-02-01')))",
            "2024-02-01",
        ),
        (
            "min((xs:time('11:00:00'), xs:time('10:00:00')))",
            "10:00:00",
        ),
        (
            "max((xs:dayTimeDuration('P1D'), xs:dayTimeDuration('PT25H')))",
            "P1DT1H",
        ),
        (
            "min((xs:yearMonthDuration('P1Y'), xs:yearMonthDuration('P11M')))",
            "P11M",
        ),
        ("max(xs:date('2024-01-01'))", "2024-01-01"),
        // Untyped values are numbers: 10 and not 9.
        ("max(q)", "10"),
        ("min(q)", "9"),
        ("max(data(q))", "10"),
        ("max((1, q))", "10"),
        ("max((1, 2.5)) instance of xs:decimal", "true"),
        ("max((1, xs:double('NaN')))", "NaN"),
        ("min((3, xs:double('2')))", "2"),
    ] {
        assert_eq!(value(select, NUMBERS).as_deref(), Ok(expected), "{select}");
    }
}

#[test]
fn e08_sums_and_averages_of_durations() {
    for (select, expected) in [
        (
            "sum((xs:dayTimeDuration('P1D'), xs:dayTimeDuration('PT1H')))",
            "P1DT1H",
        ),
        (
            "avg((xs:dayTimeDuration('P1D'), xs:dayTimeDuration('P3D')))",
            "P2D",
        ),
        (
            "avg((xs:yearMonthDuration('P1Y'), xs:yearMonthDuration('P2Y')))",
            "P1Y6M",
        ),
        ("sum(q)", "19"),
        ("avg(q)", "9.5"),
        ("avg((1, 2))", "1.5"),
    ] {
        assert_eq!(value(select, NUMBERS).as_deref(), Ok(expected), "{select}");
    }
}

#[test]
fn e08_an_aggregate_names_the_value_it_cannot_use() {
    for name in ["sum", "avg", "min", "max"] {
        for (argument, text) in [("w", "x"), ("@blank", ""), ("(1, data(@bad))", "abc")] {
            let error = value(&format!("{name}({argument})"), NUMBERS).unwrap_err();
            let expected = format!("FORG0001: {name}() was given {text:?}");
            assert!(error.contains(&expected), "{error}");
        }
    }
    for wrong in [
        "sum((true(), true()))",
        "avg(true())",
        "sum(xs:date('2024-01-01'))",
        "sum((xs:dayTimeDuration('P1D'), 1))",
        "max((1, xs:date('2024-01-01')))",
        "max((xs:date('2024-01-01'), xs:time('10:00:00')))",
        "min((xs:dayTimeDuration('P1D'), xs:yearMonthDuration('P1Y')))",
    ] {
        let error = value(wrong, NUMBERS).unwrap_err();
        assert!(error.contains("FORG0006"), "{wrong}: {error}");
    }
    let mixed = "sum((xs:dayTimeDuration('P1D'), xs:yearMonthDuration('P1Y')))";
    assert!(value(mixed, NUMBERS).is_err());

    // XPath 1.0 keeps NaN.
    let one = value_in("xslt", "sum(w)", NUMBERS);
    assert_eq!(one.as_deref(), Ok("NaN"));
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

/// `value` as an XPath 2.0 schema prints it, or the error.
fn value_of(select: &str) -> Result<String, String> {
    let schema = schema(&format!(
        r#"<ns prefix="p" uri="urn:p"/><pattern><rule context="a"><report test="true()"><value-of select="{select}"/></report></rule></pattern>"#
    ))?;
    let document =
        Document::from_str("<a xmlns:p='urn:p' d='\u{a0}2024-01-31'><p:b/><c/></a>").unwrap();
    let report = schema.validate(&document).map_err(|e| e.to_string())?;
    let text = report.assertions().map(|a| a.text.clone()).collect();
    Ok(text)
}

#[test]
fn e28_seconds_add_up_as_decimals() {
    for (select, expected) in [
        ("xs:dayTimeDuration('PT0.1S') + xs:dayTimeDuration('PT0.2S')", "PT0.3S"),
        ("xs:dayTimeDuration('PT0.1S') + xs:dayTimeDuration('PT0.2S') = xs:dayTimeDuration('PT0.3S')", "true"),
        ("xs:dayTimeDuration('PT0.3S') - xs:dayTimeDuration('PT0.1S')", "PT0.2S"),
        ("xs:dayTimeDuration('-PT1M0.3S')", "-PT1M0.3S"),
        ("seconds-from-duration(xs:dayTimeDuration('PT1M0.3S'))", "0.3"),
        ("xs:dayTimeDuration('PT0.1S') * 3", "PT0.3S"),
        ("xs:dayTimeDuration('PT0.3S') div 3", "PT0.1S"),
        ("xs:dayTimeDuration('PT0.3S') div xs:dayTimeDuration('PT0.1S')", "3"),
        ("(xs:dayTimeDuration('PT3S') div xs:dayTimeDuration('PT1S')) instance of xs:decimal", "true"),
        ("sum((xs:dayTimeDuration('PT0.1S'), xs:dayTimeDuration('PT0.2S')))", "PT0.3S"),
        ("avg((xs:dayTimeDuration('PT0.1S'), xs:dayTimeDuration('PT0.2S')))", "PT0.15S"),
        ("xs:dateTime('2024-01-31T12:00:00.1Z') + xs:dayTimeDuration('PT0.2S')", "2024-01-31T12:00:00.3Z"),
        ("xs:dateTime('2024-01-31T12:00:00.1Z') - xs:dayTimeDuration('PT0.2S')", "2024-01-31T11:59:59.9Z"),
        ("xs:dateTime('2024-01-31T12:00:59.9Z') + xs:dayTimeDuration('PT0.1S')", "2024-01-31T12:01:00Z"),
        ("xs:dateTime('2024-01-31T12:01:00.1Z') - xs:dateTime('2024-01-31T12:00:00.3Z')", "PT59.8S"),
    ] {
        assert_eq!(value_of(select).as_deref(), Ok(expected), "{select}");
    }
}

#[test]
fn e28_dates_times_and_durations_cast_to_each_other() {
    for (select, expected) in [
        (
            "xs:date(xs:dateTime('2024-01-31T12:00:00+02:00'))",
            "2024-01-31+02:00",
        ),
        (
            "xs:dateTime('2024-01-31T24:00:00') cast as xs:date",
            "2024-02-01",
        ),
        (
            "xs:dateTime('2024-01-31T12:00:00Z') castable as xs:date",
            "true",
        ),
        (
            "xs:dateTime('2024-01-31T12:00:07.5Z') cast as xs:time",
            "12:00:07.5Z",
        ),
        (
            "xs:time(xs:dateTime('2024-01-31T12:00:00')) = xs:time('12:00:00')",
            "true",
        ),
        (
            "xs:dateTime(xs:date('2024-01-31Z'))",
            "2024-01-31T00:00:00Z",
        ),
        ("xs:date('2024-01-31') castable as xs:time", "false"),
        ("xs:time('12:00:00') castable as xs:date", "false"),
        ("xs:time('12:00:00') castable as xs:dateTime", "false"),
        (
            "xs:yearMonthDuration('P1Y') cast as xs:dayTimeDuration",
            "PT0S",
        ),
        ("xs:yearMonthDuration(xs:dayTimeDuration('P400D'))", "P0M"),
        // Only XML white space may surround a value; @d starts with U+00A0.
        ("@d castable as xs:date", "false"),
        ("' 2024-01-31 ' castable as xs:date", "true"),
    ] {
        assert_eq!(value_of(select).as_deref(), Ok(expected), "{select}");
    }
    for (select, why) in [
        ("xs:time(xs:date('2024-01-31'))", "it is an xs:date"),
        ("xs:date(('2024-01-01', '2024-01-02'))", "zero or one item"),
    ] {
        let error = value_of(select).unwrap_err();
        assert!(error.contains(why), "{select}: {error}");
    }
}

#[test]
fn e28_a_date_or_duration_is_not_a_number() {
    for select in [
        "xs:date('2024-01-31') * 2",
        "2 mod xs:dayTimeDuration('PT1S')",
        "xs:dayTimeDuration('PT7S') idiv 2",
        "-xs:dayTimeDuration('PT1S')",
        "abs(xs:dayTimeDuration('PT1S'))",
        "round(xs:time('12:00:00'))",
    ] {
        let error = value_of(select).unwrap_err();
        assert!(error.contains("XPTY0004"), "{select}: {error}");
    }
}

#[test]
fn e28_idiv_divides_toward_zero() {
    for (select, expected) in [
        ("7 idiv 2", "3"),
        ("-7 idiv 2", "-3"),
        ("7.5 idiv 2", "3"),
        ("0.3 idiv 0.1", "3"),
        ("xs:double('7.5') idiv 2", "3"),
        ("1 idiv xs:double('INF')", "0"),
        ("9999999999999999999 idiv 10", "999999999999999999"),
        ("2 * 7 idiv 4", "3"),
        ("(xs:double('7') idiv 2) instance of xs:integer", "true"),
        ("count(() idiv 2)", "0"),
    ] {
        assert_eq!(value_of(select).as_deref(), Ok(expected), "{select}");
    }
    for (select, code) in [
        ("1 idiv 0", "FOAR0001"),
        ("xs:double('1') idiv 0", "FOAR0001"),
        ("xs:double('INF') idiv 2", "FOAR0002"),
        ("xs:double('NaN') idiv 1", "FOAR0002"),
    ] {
        let error = value_of(select).unwrap_err();
        assert!(error.contains(code), "{select}: {error}");
    }
}

#[test]
fn e28_union_intersect_and_except_combine_nodes() {
    for (select, expected) in [
        ("count(* union c)", "2"),
        ("count(* intersect c)", "1"),
        ("count(* except c)", "1"),
        ("local-name(* except c)", "b"),
        ("count(* except c except *)", "0"),
        // They bind tighter than a union, and a node counts once.
        ("count(* | c intersect zz)", "2"),
        ("count((c, c) intersect *)", "1"),
        ("count(() intersect *)", "0"),
        // Still names wherever an operator cannot stand.
        ("count(union | intersect | except | idiv)", "0"),
    ] {
        assert_eq!(value_of(select).as_deref(), Ok(expected), "{select}");
    }
    let error = value_of("* except 1").unwrap_err();
    assert!(error.contains("operator except"), "{error}");

    for operator in ["union", "intersect", "except", "idiv"] {
        let source = format!(
            r#"<schema xmlns="{NAMESPACE}"><pattern><rule context="a"><assert test="b {operator} c">m</assert></rule></pattern></schema>"#
        );
        let error = Schema::from_str(&source).unwrap_err().to_string();
        assert!(error.contains(operator) && error.contains("2.0"), "{error}");
    }
}

#[test]
fn e28_a_kind_test_takes_a_whole_name() {
    for select in ["c instance of element(p:*)", "count(element(p:*))"] {
        let error = value_of(select).unwrap_err();
        assert!(error.contains("write self::p:*"), "{error}");
    }
    assert_eq!(value_of("c instance of element(*)").as_deref(), Ok("true"));
    assert_eq!(
        value_of("p:b instance of element(p:b)").as_deref(),
        Ok("true")
    );
    assert!(value_of("c instance of text(c)").is_err());
}

/// Serves one library, counting how often it is read.
#[derive(Debug)]
struct Library {
    text: String,
    reads: Arc<AtomicUsize>,
}

impl Resolver for Library {
    fn resolve(&self, _: &str, _: Option<&str>) -> schematron_core::Result<String> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        Ok(self.text.clone())
    }
}

#[test]
fn e29_a_library_is_read_once_however_many_fragments_it_gives() {
    let (mut patterns, mut includes) = (String::new(), String::new());
    for n in 0..50 {
        patterns += &format!(
            r#"<pattern id="p{n}"><rule context="a"><assert test="b">{n}</assert></rule></pattern>"#
        );
        includes += &format!(r#"<include href="lib.sch#p{}"/>"#, 49 - n);
    }
    let reads = Arc::new(AtomicUsize::new(0));
    let resolver = Library {
        text: format!(r#"<schema xmlns="{NAMESPACE}">{patterns}</schema>"#),
        reads: Arc::clone(&reads),
    };
    let schema = Schema::from_str_with(
        &format!(r#"<schema xmlns="{NAMESPACE}">{includes}</schema>"#),
        &SchemaOptions::new().with_resolver(Arc::new(resolver)),
    )
    .unwrap();
    assert_eq!(reads.load(Ordering::Relaxed), 1);
    let report = schema
        .validate(&Document::from_str("<a/>").unwrap())
        .unwrap();
    let found: Vec<_> = report.assertions().map(|a| a.text.clone()).collect();
    let expected: Vec<_> = (0..50).rev().map(|n| n.to_string()).collect();
    assert_eq!(found, expected);
}

#[test]
fn e29_a_parameter_is_given_once() {
    let instance = |params: &str| {
        schema(&format!(
            r#"<pattern abstract="true" id="base"><rule context="$at"><assert test="$need">m</assert></rule></pattern>
               <pattern is-a="base">{params}</pattern>"#
        ))
    };
    assert!(instance(r#"<param name="at" value="a"/><param name="need" value="b"/>"#).is_ok());
    let error = instance(
        r#"<param name="at" value="a"/><param name="need" value="b"/><param name="need" value="c"/>"#,
    )
    .unwrap_err();
    assert!(
        error.contains("need") && error.contains("more than once"),
        "{error}"
    );
}

#[test]
fn e29_an_unused_abstract_rule_must_still_parse() {
    let with = |rules: &str, more: &str| {
        schema(&format!(
            r#"<pattern id="lib">{rules}<rule context="a"><assert test="b">m</assert></rule></pattern>{more}"#
        ))
    };
    let broken = r#"<rule abstract="true" id="r"><assert test="count(b">m</assert></rule>"#;
    let error = with(broken, "").unwrap_err();
    assert!(
        error.contains("pattern[@id='lib']/rule[@id='r']/assert[1]/@test"),
        "{error}"
    );
    // The first in a fixed order, and every kind of expression.
    let two = r#"<rule abstract="true" id="z"><let name="v" value="("/><assert test="b">m</assert></rule>
                 <rule abstract="true" id="y"><assert test="b"><value-of select=")"/></assert></rule>"#;
    let error = with(two, "").unwrap_err();
    assert!(
        error.contains("rule[@id='y']/assert[1]/value-of"),
        "{error}"
    );

    // What a name means may depend on the schema that uses the rule.
    let names = r#"<rule abstract="true" id="r"><assert test="$v = f:x(p:b)">m</assert></rule>"#;
    assert!(with(names, "").is_ok());
    // A parameter can stand for any text, so `$op` cannot be judged.
    let placeholder = r#"<rule abstract="true" id="r"><assert test="b $op c">m</assert></rule>"#;
    assert!(with(placeholder, "").is_err());
    let template = r#"<pattern abstract="true" id="t"><rule abstract="true" id="u"><assert test="b $op c">m</assert></rule><rule context="c"><assert test="b">m</assert></rule></pattern>"#;
    assert!(with(placeholder, template).is_ok());
}

/// A new directory for one test, holding the named files.
fn directory(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("schematron-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    root
}

#[test]
fn e29_an_href_is_a_uri_reference() {
    let pattern = format!(
        r#"<pattern xmlns="{NAMESPACE}"><include href="../50%25%20off/rule.sch"/></pattern>"#
    );
    let rule = format!(
        r#"<rule xmlns="{NAMESPACE}" context="a"><assert test="false()">found</assert></rule>"#
    );
    let main =
        format!(r#"<schema xmlns="{NAMESPACE}"><include href="my%20rules/p%C3%A9.sch"/></schema>"#);
    let root = directory(
        "e29-href",
        &[
            ("main.sch", main.as_str()),
            ("my rules/pé.sch", pattern.as_str()),
            ("50% off/rule.sch", rule.as_str()),
        ],
    );
    let instance = Document::from_str("<a/>").unwrap();
    let confined: Arc<dyn Resolver> = Arc::new(DirectoryResolver::new(&root).unwrap());
    let options = SchemaOptions::new().with_base_uri("main.sch");
    for schema in [
        Schema::from_path(root.join("main.sch")),
        Schema::from_str_with(&main, &options.with_resolver(Arc::clone(&confined))),
    ] {
        let report = schema.unwrap().validate(&instance).unwrap();
        assert_eq!(report.count_failures(), 1);
    }

    // A base is a path, unless it is written as a URI.
    let files = FileResolver::new();
    for (href, base, path) in [
        ("b.sch", Some("/x%20y/a.sch"), "/x%20y/b.sch"),
        ("b.sch", Some("file:///x%20y/a.sch"), "/x y/b.sch"),
        ("file:///x%20y/b.sch", None, "/x y/b.sch"),
        // Not escapes, or not UTF-8 once decoded: left as written.
        ("/100%.sch", None, "/100%.sch"),
        ("/a%zz%2.sch", None, "/a%zz%2.sch"),
        ("/a%FF.sch", None, "/a%FF.sch"),
    ] {
        assert_eq!(files.rebase(href, base).as_deref(), Some(path), "{href}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn e29_a_refusal_does_not_say_whether_a_file_exists() {
    let outer = directory(
        "e29-refuse",
        &[("root/in.sch", "<a/>"), ("secret.sch", "<b/>")],
    );
    let resolver = DirectoryResolver::new(outer.join("root")).unwrap();
    assert!(resolver.resolve("in.sch", None).is_ok());
    let message = |href: &str| {
        let error = resolver.resolve(href, None).unwrap_err().to_string();
        error.replace(href, "HREF")
    };
    let refused = message("../secret.sch");
    assert!(refused.contains("outside it is refused"), "{refused}");
    for href in [
        "../missing.sch",
        "missing.sch",
        "..%2Fsecret.sch",
        "%2e%2e/secret.sch",
    ] {
        assert_eq!(message(href), refused, "{href}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outer, outer.join("root/link")).unwrap();
        assert_eq!(message("link/secret.sch"), refused);
        assert_eq!(message("link/missing.sch"), refused);
    }
    std::fs::remove_dir_all(&outer).unwrap();
}

/// The line, column and message of the error for XML that is not well formed,
/// which must be the same for a whole document and a streamed one.
fn xml_error(source: &[u8]) -> (usize, usize, String) {
    let position = |error: Error| match error {
        Error::XmlParse {
            line,
            column,
            message,
        } => (line, column, message),
        other => panic!("not a parse error: {other}"),
    };
    let whole = position(Document::from_bytes(source).unwrap_err());
    let schema =
        schema(r#"<pattern><rule context="b"><assert test="true()">m</assert></rule></pattern>"#)
            .unwrap();
    let streamed = position(
        schema
            .validate_streaming(source, &ValidateOptions::new())
            .unwrap_err(),
    );
    assert_eq!(
        (whole.0, whole.1),
        (streamed.0, streamed.1),
        "{whole:?} {streamed:?}"
    );
    whole
}

#[test]
fn e30_an_xml_error_is_reported_where_it_is() {
    for (source, line, column, message) in [
        // An illegal character, in every construct.
        ("<a>one\ntwo\nth\u{1}ree\n</a>", 3, 3, "U+0001"),
        ("<a>\n<b\n x='1'\n y='a\u{1}'/></a>", 4, 6, "U+0001"),
        ("<a>\n<b\n y='\u{1}'></b></a>", 3, 5, "U+0001"),
        ("<a>\n<!-- x\n y \u{1} --></a>", 3, 4, "U+0001"),
        ("<a>\n<!--\u{1}--></a>", 2, 5, "U+0001"),
        ("<a><![CDATA[x\u{1}]]></a>", 1, 14, "U+0001"),
        ("<a>\n<?p x\u{1}?></a>", 2, 6, "U+0001"),
        ("<a>&\u{1};</a>", 1, 5, "U+0001"),
        ("<a/>\n<!-- \u{1} -->", 2, 6, "U+0001"),
        // quick-xml drops the white space here, so this is the start.
        ("\n<!DOCTYPE  a \u{1}>\n<a/>", 2, 1, "U+0001"),
        // A column counts characters, and CR LF ends one line.
        ("<a>éé𝄞\u{1}</a>", 1, 7, "U+0001"),
        ("<a>one\r\ntwo\u{1}</a>", 2, 4, "U+0001"),
        ("\u{feff}<a>\u{1}</a>", 1, 4, "U+0001"),
        // Other text.
        ("<a>\nfoo\nbar ]]> x</a>", 3, 5, "]]>"),
        ("<a/>\n\n  x", 3, 3, "outside the document element"),
        ("<a>one &amp;\ntwo &zz; x</a>", 2, 5, "&zz;"),
        // The attribute at fault, not the tag it is in.
        ("<a>\n<b x='1'\n q:y='1'/></a>", 3, 2, "\"q\""),
        ("<a>\n<b x='1'\n x='1'/></a>", 3, 2, "duplicate attribute x"),
        ("<a>\n<b x='1'\n y='a<b'/></a>", 3, 2, "unescaped '<'"),
        ("<a>\n<b x='1'\n y='&zz;'/></a>", 3, 2, "&zz;"),
        ("<a>\n<b x='1'\n xmlns:q=''/></a>", 3, 2, "q"),
        (
            "<a xmlns:p='u' xmlns:q='u'\n p:x='1'\n q:x='1'/>",
            3,
            2,
            "duplicate attribute q:x",
        ),
        // Structure.
        ("<a>\n<b>\n</c></a>", 3, 1, "</c>"),
        ("<a>\n<b>\n", 3, 1, "unclosed"),
        ("<a/>\n<b/>", 2, 1, "more than one document element"),
        ("\n", 1, 1, "no element"),
    ] {
        let (at_line, at_column, text) = xml_error(source.as_bytes());
        assert_eq!((at_line, at_column), (line, column), "{source:?}: {text}");
        assert!(text.contains(message), "{source:?}: {text}");
    }

    // Bytes that are not UTF-8, in text and in a tag.
    for (source, line, column) in [
        (&b"<a>\nfo\xC3\xA9\n\xFF more\n</a>"[..], 3, 1),
        (&b"<a>\n<b\n x='\xFF'/></a>"[..], 3, 5),
    ] {
        let (at_line, at_column, text) = xml_error(source);
        assert_eq!((at_line, at_column), (line, column), "{text}");
        assert!(text.contains("utf-8"), "{text}");
    }
    // An unpaired surrogate in UTF-16, which streaming does not read.
    let mut utf16 = vec![0xFF, 0xFE];
    for unit in "<a>\néx".encode_utf16().chain([0xD800, 0x61]) {
        utf16.extend(unit.to_le_bytes());
    }
    assert!(matches!(
        Document::from_bytes(&utf16),
        Err(Error::XmlParse {
            line: 2,
            column: 3,
            ..
        })
    ));
}

#[test]
fn e32_a_pattern_level_let_is_evaluated_at_the_document_root() {
    let schema = schema(
        r#"<pattern><let name="n" value="count(a/b)"/>
             <rule context="b"><assert test="$n = 2">no</assert></rule></pattern>"#,
    )
    .unwrap();
    let document = Document::from_str("<a><b/><b/></a>").unwrap();
    assert!(schema.validate(&document).unwrap().is_valid());
}

#[test]
fn e32_a_phase_that_names_an_abstract_pattern_is_refused() {
    let error = schema(
        r#"<phase id="p"><active pattern="t"/></phase>
           <pattern id="t" abstract="true"><rule context="$e"><assert test="1">m</assert></rule></pattern>
           <pattern is-a="t"><param name="e" value="a"/></pattern>"#,
    )
    .unwrap_err();
    assert!(
        error.contains("an abstract pattern cannot be activated"),
        "{error}"
    );
}

#[test]
fn e34_an_id_index_gives_each_element_once_and_in_document_order() {
    let document = Document::from_str(
        r#"<a><b id="x" xml:id="y"/><b xml:id="z"/><b id="x"/><b id=" z "/></a>"#,
    )
    .unwrap();
    for (test, count) in [
        ("id('x')", 2),
        ("id('y x')", 2),
        ("id('z x y')", 3),
        ("id('none')", 0),
        ("id('')", 0),
    ] {
        let schema = schema(&format!(
            r#"<pattern><rule context="a"><assert test="count({test}) = {count}">no</assert>
                 <assert test="deep-equal({test}, b intersect {test})">order</assert></rule></pattern>"#
        ))
        .unwrap();
        let report = schema.validate(&document).unwrap();
        assert!(report.is_valid(), "{test}: {}", report.to_text());
    }
}

/// Each target of `pattern/@documents` reuses the space of the one before, so an
/// index that outlived its document would answer for the wrong one.
#[test]
fn e34_an_id_index_does_not_outlive_its_document() {
    let (schema, _) = with_targets(
        r#"<pattern documents="/list/d"><rule context="t">
             <assert test="id(@n)/self::u">own</assert>
             <assert test="not(id('here'))">instance</assert>
             <assert test="count(id('one two three')) = 1">others</assert></rule></pattern>
           <pattern><rule context="list">
             <assert test="id('here') and not(id('one'))">list</assert></rule></pattern>"#,
        &[
            ("1.xml", r#"<t n="one"><u id="one"/></t>"#),
            ("2.xml", r#"<t n="two"><u id="two"/></t>"#),
            ("3.xml", r#"<t n="three"><u id="three"/></t>"#),
        ],
    );
    let document =
        Document::from_str(r#"<list id="here"><d>1.xml</d><d>2.xml</d><d>3.xml</d></list>"#)
            .unwrap();
    let report = schema.validate(&document).unwrap();
    assert!(report.is_valid(), "{}", report.to_text());
}

#[test]
fn e34_sequences_compare_as_every_pair_would() {
    for (test, expected) in [
        ("('a', 'b') = ('c', 'b')", true),
        ("('a', 'b') = ('c', 'd')", false),
        ("('a', 'a') != ('a', 'a')", false),
        ("('a', 'a') != ('a', 'b')", true),
        ("() != ('a', 'b')", false),
        ("('a', 'b') != ()", false),
        ("('x', 1.0) = ('y', 1)", true),
        ("tokenize('a b', ' ') = tokenize('b c', ' ')", true),
    ] {
        assert_eq!(holds(test), expected, "{test}");
    }
}

/// The message for a document that both modes refuse.
fn refusal(document: &[u8]) -> String {
    let message = |error| match error {
        Error::XmlParse { message, .. } => message,
        other => panic!("{other}"),
    };
    let whole = message(Document::from_bytes(document).unwrap_err());
    let schema =
        schema(r#"<pattern><rule context="b"><assert test="@c"/></rule></pattern>"#).unwrap();
    let options = ValidateOptions::new();
    let streamed = message(schema.validate_streaming(document, &options).unwrap_err());
    assert_eq!(whole, streamed);
    whole
}

#[test]
fn a_refused_document_says_why() {
    for (document, reason) in [
        ("<a><b/><!-- c -- d --></a>", "`--`"),
        ("<a><b/></c></a>", "`</c>`"),
        ("<a><b/><!-- c", "comment not closed"),
        ("<a><b/><![CDATA[ c", "CDATA not closed"),
        ("<a><b/><?c", "processing instruction not closed"),
        ("<a><b c='1", "not closed"),
        ("<a><b/>", "unclosed element"),
    ] {
        let message = refusal(document.as_bytes());
        assert!(message.contains(reason), "{document}: {message}");
    }
}

#[test]
fn an_unsupported_encoding_is_named_before_its_bytes_are_blamed() {
    let latin1 = b"<?xml version='1.0' encoding='ISO-8859-1'?><a><b c='\xe9'/></a>";
    assert!(refusal(latin1).contains("\"ISO-8859-1\""));
    let undeclared = Document::from_bytes(b"<a>\xe9</a>").unwrap_err();
    assert!(undeclared.to_string().contains("invalid UTF-8"));
}
