//! XPath 2.0 and 3.0 expressions with the results that Saxon-HE gives.
//!
//! `xpath_reference.rs` and `xpath_generated.rs` need Java. These results are
//! recorded, so that every run checks this crate against them, and the ignored
//! test checks the record against Saxon. The namespace prefixes `p` and `xsd` are
//! declared; `fn` and `xs` are not.

use schematron_core::{Document, Error};

use super::xpath_generated::{ours, theirs, DOCUMENT};

/// An expression, and the type and value of each item it gives, or `error` and a
/// code. This crate does not promise the same code.
type Recorded = (&'static str, &'static str);

/// Expression, Saxon-HE result and native result. See spec/xpath2/.
const DIFFERENCES: &[(&str, &str, &str)] = &[
    ("data(a[1]/@s) = 7", "error FORG0001", "boolean:false"),
    ("xs:date('2024-01-31') - @missing", "error XPTY0004", ""),
];

#[rustfmt::skip]
const XPATH2: &[Recorded] = &[
    ("string-join(a/name(), ',')", "text:a,a"),
    ("string-join(//b/name(..), ',')", "text:a,a,r,b"),
    ("string-join(a/(b | c)/@i, ',')", "text:-3,0,12,100"),
    ("string-join(a/(c, b)/@i, ',')", "text:-3,0,12,100"),
    ("string-join(a/@*/name(), ',')", "text:n,s,b,d,i,n,s,b,d,i"),
    ("a/count(*)", "integer:3~integer:2"),
    ("a/b/(@i * 2.5)", "double:-7.5~double:0"),
    ("a/b/xs:integer(@i)", "integer:-3~integer:0"),
    ("a[1]/b/position()", "integer:1~integer:2"),
    ("a/(if (b) then 'b' else 'none')", "text:b~text:none"),
    ("a/string(@s)", "text:foo~text:ß"),
    ("//b/../@i/string()", "text:7~text:1"),
    ("count(a/b/..)", "integer:1"),
    ("count(//c/..[@i > 3])", "integer:1"),
    ("count(a/(.)/b)", "integer:2"),
    ("(a, b)/@i/string()", "text:7~text:2~text:1"),
    ("(1, 2)/a", "error XPTY0019"),
    ("a/(1, b)", "error XPTY0018"),
    ("count(*:b)", "integer:1"),
    ("count(//*:b)", "integer:5"),
    ("count(a/@*:n)", "integer:2"),
    ("1 (: one (: nested :) :) + 2", "integer:3"),
    ("'(: text :)'", "text:(: text :)"),
    ("+3", "integer:3"),
    ("+@n", ""),
    ("- + -3", "integer:3"),
    ("1e3", "double:1000"),
    ("1.5e-7", "double:1.5E-7"),
    ("12345678901234567890", "integer:12345678901234567890"),
    ("0.00001", "decimal:0.00001"),
    ("1e-6", "double:0.000001"),
    ("999999e0", "double:999999"),
    ("1000000e0", "double:1.0E6"),
    ("1.5e0", "double:1.5"),
    ("-0e0", "double:-0"),
    ("1e0 div 0", "double:INF"),
    ("-1e0 div 0", "double:-INF"),
    ("string(1e6)", "text:1.0E6"),
    ("concat(1e6, 'x')", "text:1.0E6x"),
    ("xs:string(1.50)", "text:1.5"),
    ("xs:decimal(1e2)", "decimal:100"),
    ("xs:float('1.5')", "float:1.5"),
    ("xs:float('1e10')", "float:1.0E10"),
    ("count(a)", "integer:2"),
    ("position()", "integer:1"),
    ("last()", "integer:1"),
    ("string-length('abc')", "integer:3"),
    ("year-from-date(xs:date('2024-01-31'))", "integer:2024"),
    ("seconds-from-dateTime(xs:dateTime('2024-01-31T01:02:03.5'))", "decimal:3.5"),
    ("seconds-from-dateTime(xs:dateTime('2024-01-31T01:02:03'))", "decimal:3"),
    ("minutes-from-time(xs:time('01:02:03'))", "integer:2"),
    ("days-from-duration(xs:dayTimeDuration('-P3DT4H'))", "integer:-3"),
    ("hours-from-duration(xs:dayTimeDuration('-P3DT4H'))", "integer:-4"),
    ("seconds-from-duration(xs:dayTimeDuration('-PT1.25S'))", "decimal:-1.25"),
    ("months-from-duration(xs:yearMonthDuration('-P1Y2M'))", "integer:-2"),
    ("'a' < 'b'", "boolean:true"),
    ("'10' < '9'", "boolean:true"),
    ("@missing < 'a'", "boolean:false"),
    ("a[1]/@d < a[2]/@d", "boolean:false"),
    ("a[1]/@d >= '2024-01-31'", "boolean:true"),
    ("a[1]/@d > a[1]/b/@d", "boolean:true"),
    ("a[1]/@n < 5", "boolean:true"),
    ("a[1]/b/@n < a[1]/@n", "boolean:false"),
    ("a[2]/@b = true()", "boolean:false"),
    ("false() = data(a[2]/@b)", "boolean:true"),
    ("a[1]/b[2]/@b = true()", "boolean:true"),
    ("a[1]/c/@b = false()", "boolean:true"),
    ("a[1]/@s = true()", "error FORG0001"),
    ("a[1]/@b eq true()", "error XPTY0004"),
    ("data(a/b/@n) = 2.5", "boolean:true"),
    ("1000 = data(a[2]/c/@n)", "boolean:true"),
    ("data(a[1]/@i) eq 7", "error XPTY0004"),
    ("xs:double(data(a[1]/@s)) = 7", "error FORG0001"),
    ("@missing = false()", "boolean:false"),
    ("@missing eq false()", ""),
    ("@missing + 1", ""),
    ("round(-@missing)", ""),
    ("xs:date('2024-01-31') - xs:date(@missing)", ""),
    ("sum(@missing)", "integer:0"),
    ("avg(@missing)", ""),
    ("min(@missing)", ""),
    ("max(@missing)", ""),
    ("sum(a/b/@i)", "double:-3"),
    ("avg(data(a/@n))", "double:0.5"),
    ("min(a/b/@n)", "double:2.5"),
    ("max(data(a/b/@n))", "double:10"),
    ("max(a/@s)", "error FORG0001"),
    ("sum((true(), false()))", "error FORG0006"),
    ("min((true(), false()))", "boolean:false"),
    ("max(a/@d/xs:date(.))", "date:2024-01-31"),
    (r"replace('a_β-€ ９!', '\W', '')", "text:aβ€９"),
    (r"replace('a_β-€ ９!', '\w', '')", "text:_- !"),
    (r"matches(codepoints-to-string(769), '^[\w]$')", "boolean:true"),
    (r"matches(codepoints-to-string(8205), '^\w$')", "boolean:false"),
    ("compare('a', 'b')", "integer:-1"),
    ("compare('b', 'a')", "integer:1"),
    ("compare('a', 'a')", "integer:0"),
    ("compare((), 'a')", ""),
    ("compare('é', 'f')", "integer:1"),
    ("codepoint-equal('a', 'a')", "boolean:true"),
    ("codepoint-equal('a', 'b')", "boolean:false"),
    ("codepoint-equal('a', ())", ""),
    ("string-to-codepoints('aß𝒳')", "integer:97~integer:223~integer:119987"),
    ("string-to-codepoints('')", ""),
    ("string-to-codepoints(())", ""),
    ("codepoints-to-string((97, 223, 119987))", "text:aß𝒳"),
    ("codepoints-to-string(())", "text:"),
    ("codepoints-to-string(0)", "error FOCH0001"),
    ("codepoints-to-string(55296)", "error FOCH0001"),
    ("encode-for-uri('a b/ß~-_.%')", "text:a%20b%2F%C3%9F~-_.%25"),
    ("encode-for-uri(())", "text:"),
    (r#"iri-to-uri('http://example.com/a b?ß=%20&<>"{}|\^[]')"#, "text:http://example.com/a%20b?%C3%9F=%20&%3C%3E%22%7B%7D%7C%5C%5E[]"),
    ("escape-html-uri('javascript:f(''ß'') a')", "text:javascript:f('%C3%9F') a"),
    ("round-half-to-even(0.5)", "decimal:0"),
    ("round-half-to-even(1.5)", "decimal:2"),
    ("round-half-to-even(2.5)", "decimal:2"),
    ("round-half-to-even(-2.5)", "decimal:-2"),
    ("round-half-to-even(3)", "integer:3"),
    ("round-half-to-even(3.567812e3, 2)", "double:3567.81"),
    ("round-half-to-even(4.7564e-3, 2)", "double:0"),
    ("round-half-to-even(35612.25, -2)", "decimal:35600"),
    ("round-half-to-even(150, -2)", "integer:200"),
    ("round-half-to-even(250, -2)", "integer:200"),
    ("round-half-to-even(1.005, 2)", "decimal:1"),
    ("round-half-to-even(2.5e0)", "double:2"),
    ("round-half-to-even(-0.4e0)", "double:-0"),
    ("round-half-to-even(xs:double('NaN'))", "double:NaN"),
    ("round-half-to-even(xs:double('INF'), 2)", "double:INF"),
    ("round-half-to-even(12.345, 40)", "decimal:12.345"),
    ("round-half-to-even(())", ""),
    ("round-half-to-even(1e30, 2)", "double:1.0E30"),
    ("count(root()/r)", "integer:1"),
    ("count(root(a[1]/b[1])/r)", "integer:1"),
    ("empty(root(()))", "boolean:true"),
    ("root(a[1]) is root()", "boolean:true"),
    ("generate-id() = generate-id(.)", "boolean:true"),
    ("generate-id(a[1]) = generate-id(a[2])", "boolean:false"),
    ("generate-id(())", "text:"),
    ("count(distinct-values(//*/generate-id()))", "integer:10"),
    ("matches(generate-id(a[1]), '^[A-Za-z][A-Za-z0-9]*$')", "boolean:true"),
    ("lang('en', .)", "boolean:false"),
    ("dateTime(xs:date('2024-01-31'), xs:time('01:02:03'))", "dateTime:2024-01-31T01:02:03"),
    ("dateTime(xs:date('2024-01-31Z'), xs:time('01:02:03'))", "dateTime:2024-01-31T01:02:03Z"),
    ("dateTime(xs:date('2024-01-31'), xs:time('01:02:03+02:00'))", "dateTime:2024-01-31T01:02:03+02:00"),
    ("dateTime(xs:date('2024-01-31Z'), xs:time('01:02:03+02:00'))", "error FORG0008"),
    ("dateTime(xs:date('-0044-03-15'), xs:time('24:00:00'))", "dateTime:-0044-03-15T00:00:00"),
    ("dateTime((), xs:time('01:02:03'))", ""),
    ("error()", "error FOER0000"),
    ("error((), 'no')", "error FOER0000"),
    ("if (false()) then error() else 1", "integer:1"),
    ("xs:positiveInteger('5')", "integer:5"),
    ("xs:positiveInteger('0')", "error FORG0001"),
    ("xs:nonNegativeInteger('0')", "integer:0"),
    ("xs:byte('128')", "error FORG0001"),
    ("xs:unsignedByte(255)", "integer:255"),
    ("xs:int(())", ""),
    ("string(xs:untypedAtomic('5'))", "text:5"),
    ("fn:string-length('abc')", "integer:3"),
    ("fn:exists(a)", "boolean:true"),
    ("fn:concat('a', 'b')", "text:ab"),
    ("xsd:integer('4')", "integer:4"),
    ("'x' castable as xsd:integer", "boolean:false"),
    ("xsd:date('2024-01-31')", "date:2024-01-31"),
    ("sum(a/b/@i/xs:integer(.))", "integer:-3"),
    ("empty(a/zzz/name())", "boolean:true"),
    ("string-join(for $x in a/b return $x/name(), ',')", "text:b,b"),
    ("every $x in a/b satisfies $x/string-length(@d) = 10", "boolean:true"),
    ("a[1]/b[1]/following-sibling::*/name()", "text:b~text:c"),
    ("//b[last()]/@i/string()", "text:0~text:1~text:4"),
    ("(//b)[last()]/@i/string()", "text:4"),
];

#[rustfmt::skip]
const XPATH3: &[Recorded] = &[
    ("head((1, 2, 3))", "integer:1"),
    ("head(())", ""),
    ("head(a)/@i/string()", "text:7"),
    ("tail((1, 2, 3))", "integer:2~integer:3"),
    ("tail(1)", ""),
    ("tail(())", ""),
    ("has-children()", "boolean:true"),
    ("has-children(a[2]/c)", "boolean:true"),
    ("has-children(a[1]/c)", "boolean:false"),
    ("has-children(())", "boolean:false"),
    ("innermost(//*)/@i/string()", "text:-3~text:0~text:12~text:100~text:5~text:4"),
    ("outermost(//b)/@i/string()", "text:-3~text:0~text:1"),
    ("innermost((a[1], a[1]/b[1], a[1]))/@i/string()", "text:-3"),
    ("outermost((a[1]/@i, a[1], a[2]))/@i/string()", "text:7~text:2"),
    ("count(outermost(/))", "integer:1"),
    ("innermost(1)", "error XPTY0004"),
    ("round(2.567, 2)", "decimal:2.57"),
    ("round(-2.565, 2)", "decimal:-2.56"),
    ("round(1250, -2)", "integer:1300"),
    ("round(-1250, -2)", "integer:-1200"),
    ("round(1.45e0, 1)", "double:1.4"),
    ("round((), 2)", ""),
    ("round(2.5, 0)", "decimal:3"),
    ("round(1e300, 2)", "double:1.0E300"),
    ("string-join(('a', 'b'))", "text:ab"),
    ("string-join(())", "text:"),
    ("a ! (b/name())", "text:b~text:b"),
    ("let $x := a return $x/b/name()", "text:b~text:b"),
    ("round#2(2.345, 1)", "decimal:2.3"),
    ("fn:head#1((5, 6))", "integer:5"),
    ("for-each(a, function($x) { $x/name() })", "text:a~text:a"),
    ("document-uri()", ""),
    ("a => count()", "integer:2"),
    ("let $f := xs:date#1 return $f('2024-01-31')", "date:2024-01-31"),
];

#[test]
fn this_crate_gives_the_recorded_results() {
    let document = Document::from_str(DOCUMENT).unwrap();
    for (binding, recorded) in [("xslt2", XPATH2), ("xslt3", XPATH2), ("xslt3", XPATH3)] {
        for (expression, expected) in recorded {
            match ours(expression, binding, &document) {
                Ok(actual) => assert_eq!(actual, *expected, "{binding}: {expression}"),
                Err(error) => assert!(
                    expected.starts_with("error ") && matches!(error, Error::XPathEval { .. }),
                    "{binding}: {expression}: {error}"
                ),
            }
        }
    }
    for binding in ["xslt2", "xslt3"] {
        for &(expression, _, expected) in DIFFERENCES {
            assert_eq!(
                ours(expression, binding, &document).unwrap(),
                expected,
                "{binding}: {expression}"
            );
        }
    }
}

#[test]
#[ignore = "needs Java and Saxon-HE, see spec/testing"]
fn saxon_gives_the_recorded_results() {
    let recorded = || {
        XPATH2.iter().chain(XPATH3).copied().chain(
            DIFFERENCES
                .iter()
                .map(|&(expression, saxon, _)| (expression, saxon)),
        )
    };
    let expressions: Vec<String> = recorded().map(|(source, _)| source.to_string()).collect();
    let results = theirs(&expressions);
    assert_eq!(results.len(), expressions.len());
    for ((expression, expected), actual) in recorded().zip(results) {
        assert_eq!(actual, expected, "{expression}");
    }
}
