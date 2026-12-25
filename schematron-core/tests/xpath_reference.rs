//! Compare the XPath 2.0 and 3.0 subsets with Saxon-HE. The ISO skeleton
//! suite uses libxslt, which only evaluates XPath 1.0.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use schematron_core::{xml::escape_attribute, Document, Schema};

const INPUT: &str = "tests/corpus/predicate-context/input.xml";
// Attributes, whose untyped values are cast to the other operand's type.
const UNTYPED_INPUT: &str = "tests/differential/untyped.xml";

// Each expression produces one scalar without a line break. Include both
// boolean outcomes and ordered values so a constant or reordered result fails.
const XPATH2: &[&str] = &[
    "sum((order,order)/position())",
    "sum(missing) instance of xs:integer",
    "9007199254740993 + sum(missing) = 9007199254740992",
    "min((2,3.0)) instance of xs:integer",
    "matches(codepoints-to-string(13),'.')",
    "xs:dayTimeDuration('P365DT0.000000001S') - xs:dayTimeDuration('P365D')",
    "round-half-to-even(123,4294967296)",
    "0.1 + 0.2 eq 0.3",
    "(0.1 + 0.2) instance of xs:decimal",
    "xs:decimal('0.1') + xs:decimal('0.2') eq xs:decimal('0.3')",
    "sum(9007199254740992 to 9007199254740993)",
    "empty(avg(missing))",
    "avg((1, 2, 3, 4))",
    "count(order/line[1])",
    "order[1]/line[1] is order[2]/line[1]",
    "if (* and order) then 'yes' else 'no'",
    "every $o in order, $l in $o/line satisfies $l/parent::* is $o",
    "string-join(for $o in order, $n in 1 to count($o/line) return string($n), ',')",
    "string-join(distinct-values(('b', 'a', 'b')), '/')",
    "string-join(tokenize('a,,b', ','), '|')",
    "replace('letters', '[a-z-[aeiou]]', '_')",
    r"matches(' ', '^\s$')",
    "matches('a b', ' ^ [a b]+ $ ', 'x')",
    "upper-case('don''t')",
    r"string-join(for $c in ('a', '7', '_', '-', '.', '+', '$', ' ') return string(matches($c, '^\w$')), ',')",
    r"string-join(for $c in ('a', '_', '+') return string(matches($c, '^[^\w]$')), ',')",
    r"replace('a_b-c d+e', '\W', '')",
    r"tokenize('one_two', '\W')[2]",
    r"matches('X', '^\p{Lu}$') and not(matches('x', '^[\p{Lu}\d]$'))",
    "xs:date('2024-01-31') + xs:yearMonthDuration('P1M')",
    "xs:time('12:00:00.0000001') lt xs:time('12:00:00.0000002')",
    "xs:dayTimeDuration('P1D') gt xs:dayTimeDuration('PT25H')",
    // Seconds are decimals.
    "xs:dayTimeDuration('PT0.1S') + xs:dayTimeDuration('PT0.2S') = xs:dayTimeDuration('PT0.3S')",
    "xs:dayTimeDuration('PT0.1S') * 3",
    "xs:dayTimeDuration('PT0.3S') div xs:dayTimeDuration('PT0.1S')",
    "xs:dateTime('2024-01-31T12:00:00.1Z') - xs:dayTimeDuration('PT0.2S')",
    "xs:dateTime('2024-01-31T12:01:00.1Z') - xs:dateTime('2024-01-31T12:00:00.3Z')",
    "seconds-from-duration(xs:dayTimeDuration('PT1M0.3S'))",
    // Casts between typed values.
    "xs:date(xs:dateTime('2024-01-31T12:00:00+02:00'))",
    "xs:dateTime('2024-01-31T24:00:00') cast as xs:date",
    "xs:dateTime('2024-01-31T12:00:07.5Z') cast as xs:time",
    "xs:dateTime(xs:date('2024-01-31Z'))",
    "xs:date('2024-01-31') castable as xs:time",
    "xs:time('12:00:00') castable as xs:dateTime",
    "xs:yearMonthDuration('P1Y') cast as xs:dayTimeDuration",
    // Integer division, and the operators on nodes.
    "string-join(for $n in (7, -7, 7.5, xs:double('7.5')) return string($n idiv 2), ',')",
    "string-join(for $n in (2, -2, 0.1) return string(7 idiv $n), ',')",
    "2 * 7 idiv 4",
    "(xs:double('7') idiv 2) instance of xs:integer",
    "count(//line union //order)",
    "count(//* intersect //line)",
    "count(//* except //line)",
    "count(//order | //line intersect //order)",
    "count(//* except //line except //order)",
];

const XPATH3: &[&str] = &[
    "string-join((1,2) ! (string(.))[1], ',')",
    "let $a := 3, $b := $a + 1 return $a * $b",
    "let $x := 2, $f := function($n) { $x * $n } return $f(5)",
    "string-join(order ! (position() || '/' || last() || ':' || count(line)), ',')",
    "string-join((3, 1, 3) ! string(. * 2), ',')",
    "string-join(for-each(('ab', 'cd'), upper-case#1), '-')",
    "sum(filter(1 to 6, function($n) { $n mod 2 eq 0 }))",
    "fold-left((1, 2, 3), 0, function($a, $b) { $a - $b })",
    "fold-right((1, 2, 3), 0, function($a, $b) { $a - $b })",
    "sum(for-each-pair((1, 2), (3, 4, 5), function($a, $b) { $a * $b }))",
    "function-arity(concat#3)",
    "count(Q{}order/Q{}line)",
];

const UNTYPED: &[&str] = &[
    "@yes = true()",
    "@no = true()",
    "@no = false()",
    "@one = xs:boolean('true')",
    "@zero = true()",
    "@no != true()",
    "@no < true()",
    "@* [. = ('true', 'false')] = false()",
    "data(@no) = true()",
    "missing = false()",
    "missing != true()",
    "missing >= false()",
    "@big castable as xs:byte",
    "@one castable as xs:byte",
    "'-1' castable as xs:nonNegativeInteger",
    "'0' castable as xs:positiveInteger",
    "'18446744073709551615' castable as xs:unsignedLong",
    "'18446744073709551616' castable as xs:unsignedLong",
    "xs:yearMonthDuration('P1M') instance of xs:duration",
    // Atomized values against numbers.
    "data(@n) = 1",
    "data(@n) != 1",
    "(data(@n), 5) = 5",
    "data(@m) = 1000",
    "data(@big) < 1000",
    // The lexical forms of xs:double.
    "@m = 1000",
    "@m + 1",
    "number(@plus)",
    "@inf > 5",
    "number('Infinity')",
    "number(xs:boolean('true'))",
    "xs:double('INF') + 1 = xs:double('INF')",
    // Empty operands.
    "(@missing + 1) != 5",
    "empty(1 - @missing)",
    "empty(-@missing)",
    "empty(round(@missing))",
    "empty(xs:date('2024-01-01') + ())",
    "empty(() * xs:dayTimeDuration('P1D'))",
    "sum(@missing)",
    // Aggregates of every ordered type.
    "max(('a', 'c', 'b'))",
    "max((@big, @one))",
    "max(data(@big))",
    "min((true(), false()))",
    "max((xs:date('2024-01-01'), xs:date('2024-02-01')))",
    "min((xs:yearMonthDuration('P1Y'), xs:yearMonthDuration('P11M')))",
    "sum((xs:dayTimeDuration('P1D'), xs:dayTimeDuration('PT1H')))",
    "avg((xs:yearMonthDuration('P1Y'), xs:yearMonthDuration('P2Y')))",
    "max((1, xs:double('NaN')))",
];

/// Run a stylesheet, sent over stdin, and return what it writes.
///
/// The implicit timezone is UTC, as it is by default in this crate.
pub(super) fn saxon(stylesheet: &str, input: &str) -> String {
    let jars = PathBuf::from(std::env::var_os("SCHEMATRON_SAXON").expect(
        "set SCHEMATRON_SAXON to the directory populated by tests/differential/fetch-saxon.sh",
    ));
    let mut saxon = Command::new("java")
        .arg("-Duser.timezone=UTC")
        .arg("-cp")
        .arg(jars.join("*"))
        .args(["net.sf.saxon.Transform", "-xsl:-", &format!("-s:{input}")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start Saxon-HE with java");
    saxon
        .stdin
        .take()
        .unwrap()
        .write_all(stylesheet.as_bytes())
        .unwrap();
    let output = saxon.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "Saxon failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// Send one stylesheet per binding over stdin, so parallel tests share no
/// scratch files. The same select attributes go into the Schematron messages.
fn compare(binding: &str, version: &str, input: &str, expressions: &[&str]) {
    let mut stylesheet = format!(
        r#"<xsl:stylesheet version="{version}" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
            xmlns:xs="http://www.w3.org/2001/XMLSchema">
          <xsl:output method="text" encoding="UTF-8"/>
          <xsl:template match="/"><xsl:for-each select="orders">"#
    );
    let mut schema = format!(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="{binding}">
             <pattern><rule context="orders">"#
    );
    for expression in expressions {
        let select = escape_attribute(expression);
        stylesheet.push_str(&format!(
            r#"<xsl:value-of select="{select}"/><xsl:text>&#10;</xsl:text>"#
        ));
        schema.push_str(&format!(
            r#"<report test="true()"><value-of select="{select}"/></report>"#
        ));
    }
    stylesheet.push_str("</xsl:for-each></xsl:template></xsl:stylesheet>");
    schema.push_str("</rule></pattern></schema>");

    let expected = saxon(&stylesheet, input);
    let values: Vec<_> = expected.lines().collect();
    assert_eq!(
        values.len(),
        expressions.len(),
        "Saxon output: {expected:?}"
    );

    let document = Document::from_path(input).unwrap();
    let report = Schema::from_str(&schema)
        .unwrap()
        .validate(&document)
        .unwrap();
    assert_eq!(report.assertions().count(), expressions.len());
    for ((expression, expected), actual) in expressions.iter().zip(values).zip(report.assertions())
    {
        assert_eq!(actual.text, expected, "XPath {version}: {expression}");
    }
}

#[test]
#[ignore = "needs Java and Saxon-HE, see spec/testing"]
fn xpath_two_agrees_with_saxon() {
    compare("xslt2", "2.0", INPUT, XPATH2);
    compare("xslt2", "2.0", UNTYPED_INPUT, UNTYPED);
}

#[test]
#[ignore = "needs Java and Saxon-HE, see spec/testing"]
fn xpath_three_agrees_with_saxon() {
    compare("xslt3", "3.0", INPUT, XPATH3);
    compare("xslt3", "3.0", UNTYPED_INPUT, UNTYPED);
}
