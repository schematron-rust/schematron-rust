//! Generated XPath 2.0 and 3.0 expressions, compared with Saxon-HE.
//!
//! The tables in `xpath_reference.rs` hold the cases somebody thought of. This
//! generates the ones nobody did: well-typed expressions from a grammar of the
//! constructs both implementations support, evaluated by both, with the type
//! and the value of every resulting item compared.
//!
//! The grammar leaves out what `spec/xpath2/` records as a divergence, such as
//! comparing text with a number, because a generator that rediscovers a known
//! difference in every third case reports nothing.
//!
//! It is `#[ignore]`d because it needs Java and Saxon-HE:
//!
//! ```sh
//! sh tests/differential/fetch-saxon.sh /tmp/saxon
//! SCHEMATRON_SAXON=/tmp/saxon cargo test --test main xpath_generated -- --ignored
//! ```
//!
//! `SCHEMATRON_FUZZ_CASES` sets how many expressions each version gets, and
//! `SCHEMATRON_FUZZ_SEED` the first seed. One seed reproduces one expression.

use std::sync::atomic::{AtomicU32, Ordering};

use schematron_core::{xml::escape_attribute, Document, Schema};

use super::differential::Rng;
use super::xpath_reference::saxon;

/// Attributes hold every lexical form the grammar casts from. The names say
/// what a value is, so that the generator can stay well typed.
pub(super) const DOCUMENT: &str = r#"<r xmlns:p="http://example.com/p"><a n="1" s="foo" b="true" d="2024-01-31" i="7"><b n="2.5" s="Bar baz" b="false" d="2023-12-01" i="-3">text</b><b n="10" s="" b="1" d="2024-02-29" i="0">12</b><!-- note --><c n="-4" s="a,b,,c" b="0" d="2000-02-28" i="12"/></a><a n="0" s="ß" b="false" d="1999-12-31" i="2"><c n="1e3" s=" x  y " b="true" d="2024-01-31" i="100">tail</c><p:b n="3" s="q" b="true" d="2024-03-01" i="5"/></a><?pi data?><b n="0.1" s="foo" b="true" d="2024-06-30" i="1"><b n="4" s="z" b="false" d="2024-07-01" i="4"/></b></r>"#;

/// What a generated expression yields.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Type {
    Integer,
    Decimal,
    Double,
    Text,
    Boolean,
    Date,
    DateTime,
    Time,
    DayTime,
    YearMonth,
}

use Type::{Boolean, Date, DateTime, DayTime, Decimal, Double, Integer, Text, Time, YearMonth};

const TYPES: [Type; 10] = [
    Integer, Decimal, Double, Text, Boolean, Date, DateTime, Time, DayTime, YearMonth,
];

/// Positions and lengths. Saxon-HE 12.7 crashes on, or overflows with, some
/// others, such as a fractional position below one with a length.
const PLACES: &[&str] = &["0", "1", "2", "3", "7", "1.5", "2.5e0", "-1"];

struct Generator {
    rng: Rng,
    /// Whether XPath 3.0 syntax may be used.
    three: bool,
    /// Variables in scope, each bound to one item.
    variables: Vec<(String, Type)>,
    /// Inside an inline function, whose body has no context item.
    no_context: bool,
}

impl Generator {
    fn any_type(&mut self) -> Type {
        TYPES[self.rng.below(TYPES.len())]
    }

    fn numeric_type(&mut self) -> Type {
        [Integer, Integer, Decimal, Double][self.rng.below(4)]
    }

    fn ordered_type(&mut self) -> Type {
        [
            Integer, Decimal, Double, Text, Date, DateTime, Time, DayTime, YearMonth,
        ][self.rng.below(9)]
    }

    // One arm for each type.
    #[allow(clippy::too_many_lines)]
    fn literal(&mut self, of: Type) -> String {
        let text =
            |rng: &mut Rng, ctor: &str, items: &[&str]| format!("xs:{ctor}('{}')", rng.pick(items));
        let rng = &mut self.rng;
        match of {
            Integer => rng
                .pick(&[
                    "0",
                    "1",
                    "2",
                    "3",
                    "7",
                    "10",
                    "-1",
                    "-3",
                    "100",
                    "12345678901",
                ])
                .to_string(),
            Decimal => rng
                .pick(&[
                    "0.5",
                    "1.0",
                    "2.50",
                    "-0.5",
                    "-1.5",
                    "0.1",
                    "3.75",
                    "100.25",
                    "xs:decimal('7')",
                ])
                .to_string(),
            Double => rng
                .pick(&[
                    "1e0",
                    "2.5e0",
                    "-0.5e0",
                    "1e3",
                    "xs:double('7')",
                    "xs:double('0.1')",
                    "0e0",
                    "1.5e6",
                    "xs:double('INF')",
                    "xs:double('NaN')",
                    "1e-7",
                ])
                .to_string(),
            Text => rng
                .pick(&[
                    "''",
                    "'foo'",
                    "'a,b,,c'",
                    "'Bar baz'",
                    "' x  y '",
                    "'10'",
                    "'b'",
                    "'ß'",
                    "'a''b'",
                    "'é𝒳'",
                ])
                .to_string(),
            Boolean => rng.pick(&["true()", "false()"]).to_string(),
            Date => text(
                rng,
                "date",
                &[
                    "2024-01-31",
                    "2024-02-29",
                    "2023-12-31",
                    "2000-02-28Z",
                    "2024-01-31+05:30",
                    "1999-12-31-10:00",
                    "0001-01-01",
                ],
            ),
            DateTime => text(
                rng,
                "dateTime",
                &[
                    "2024-01-31T12:00:00",
                    "2024-02-29T23:59:59.5",
                    "2023-12-31T24:00:00",
                    "2000-02-28T00:00:00Z",
                    "2024-01-31T01:30:00+05:30",
                    "1999-12-31T20:00:00.125-10:00",
                ],
            ),
            Time => text(
                rng,
                "time",
                &[
                    "12:00:00",
                    "00:00:00",
                    "23:59:59.5",
                    "24:00:00",
                    "01:30:00+05:30",
                    "20:00:00Z",
                    "06:07:08.090-03:00",
                ],
            ),
            DayTime => text(
                rng,
                "dayTimeDuration",
                &[
                    "P1D",
                    "PT1H",
                    "PT0S",
                    "-PT30M",
                    "PT25H",
                    "P2DT3H4M5.6S",
                    "PT0.1S",
                    "-P1DT1S",
                ],
            ),
            YearMonth => text(
                rng,
                "yearMonthDuration",
                &["P1Y", "P1M", "P0M", "-P1M", "P14M", "P2Y6M", "-P1Y1M"],
            ),
        }
    }

    /// A path that may select any number of nodes.
    fn path(&mut self, depth: usize) -> String {
        let mut path = self
            .rng
            .pick(&[
                "a",
                "a/b",
                "//b",
                "*",
                "a/*",
                ".//c",
                "//*",
                "/r/a",
                "a/node()",
                "//p:b",
                "missing",
                "b/b",
                "//b/..",
                "//c/preceding::*",
                "//b/ancestor::*",
                "a[1]/following-sibling::*",
                "//text()",
                "//@n",
                "//c/preceding-sibling::node()",
                "a/element(b)",
                "//b/ancestor-or-self::b",
                "a/descendant::node()",
                "*:b",
                "//*:b",
                "a/(b | c)",
                "a/(c, b)",
                "//c/..",
                "b/(b, .)",
                "a/@*:i",
                "(a, b)/b",
                "/r/(a | b)/*",
                "a/(.[@i > 3])/b",
                "//(b | c)",
                "a (: one (: two :) :) /b",
            ])
            .to_string();
        if depth > 0 && self.rng.chance(1, 3) {
            let predicate = self.predicate(depth - 1);
            path = if self.rng.chance(1, 2) {
                format!("({path})[{predicate}]")
            } else {
                format!("{path}[{predicate}]")
            };
        }
        if depth > 0 && self.rng.chance(1, 8) {
            let other = self.path(depth - 1);
            let operator = self.rng.pick(&["|", "union", "intersect", "except"]);
            path = format!("({path} {operator} {other})");
        }
        path
    }

    fn predicate(&mut self, depth: usize) -> String {
        match self.rng.below(7) {
            0 => self
                .rng
                .pick(&["1", "2", "last()", "last() - 1", "3"])
                .to_string(),
            1 => format!(
                "position() {} {}",
                self.rng.pick(&["=", "<", ">=", "!="]),
                self.rng.pick(&["1", "2", "last()"])
            ),
            2 => format!(
                "@i {} {}",
                self.rng.pick(&["=", "<", ">", "!="]),
                self.literal(Integer)
            ),
            3 => format!("@s = {}", self.literal(Text)),
            4 => "self::b".to_string(),
            5 => "@b = true()".to_string(),
            _ => self.one(Boolean, depth),
        }
    }

    /// One atomized attribute, cast to the type. Always exactly one item.
    fn cast(&mut self, of: Type) -> String {
        if self.no_context {
            return self.literal(of);
        }

        // Inside a predicate the focus may be any node. For instance,
        // b/@i has two items at the first a, but just one at /r.
        let node = self.rng.pick(&[
            "/r/a[1]",
            "/r/a[2]",
            "/r/a[1]/b[1]",
            "/r/a[1]/b[2]",
            "/r/a[1]/c",
            "/r/a[2]/c",
            "/r/b",
            "/r/b/b",
        ]);
        match of {
            Integer => format!("xs:integer({node}/@i)"),
            Decimal => format!("xs:decimal({node}/@i)"),
            Double => format!("number({node}/@n)"),
            Text => format!("string({node}/@s)"),
            Boolean => format!("xs:boolean({node}/@b)"),
            Date => format!("xs:date({node}/@d)"),
            DateTime => format!("xs:dateTime(xs:date({node}/@d))"),
            _ => self.literal(of),
        }
    }

    /// An expression yielding exactly one item of a type.
    #[allow(clippy::too_many_lines)]
    fn one(&mut self, of: Type, depth: usize) -> String {
        let bound: Vec<String> = self
            .variables
            .iter()
            .filter(|(_, t)| *t == of)
            .map(|(n, _)| n.clone())
            .collect();
        if !bound.is_empty() && self.rng.chance(1, 3) {
            return format!("${}", bound[self.rng.below(bound.len())]);
        }
        if depth == 0 {
            return if self.rng.chance(1, 3) {
                self.cast(of)
            } else {
                self.literal(of)
            };
        }
        let d = depth - 1;
        if self.rng.chance(1, 10) {
            return format!(
                "(if ({}) then {} else {})",
                self.one(Boolean, d),
                self.one(of, d),
                self.one(of, d)
            );
        }
        if self.three && self.rng.chance(1, 12) {
            let bound = self.any_type();
            let value = self.one(bound, d);
            let name = format!("v{}", self.variables.len());
            self.variables.push((name.clone(), bound));
            let body = self.one(of, d);
            self.variables.pop();
            return format!("(let ${name} := {value} return {body})");
        }
        if self.rng.chance(1, 14) {
            let function = self.rng.pick(&[
                "exactly-one",
                "zero-or-one",
                "data",
                "reverse",
                "one-or-more",
            ]);
            return format!("{function}({})", self.one(of, d));
        }
        if of != Boolean && self.rng.chance(1, 14) {
            let function = self.rng.pick(&["min", "max"]);
            if of != Text {
                return format!("{function}({})", self.many(of, d));
            }
        }
        match of {
            Integer => match self.rng.below(14) {
                13 => format!("compare({}, {})", self.one(Text, d), self.one(Text, d)),
                12 => {
                    let places = self.rng.pick(&["-1", "-2", "0", "2"]);
                    format!("round-half-to-even({}, {places})", self.one(Integer, d))
                }
                0 => format!(
                    "({} {} {})",
                    self.one(Integer, d),
                    self.rng.pick(&["+", "-", "*"]),
                    self.one(Integer, d)
                ),
                1 => {
                    let t = self.numeric_type();
                    format!(
                        "({} idiv {})",
                        self.one(t, d),
                        self.rng.pick(&["2", "-3", "7", "0.5"])
                    )
                }
                2 => format!(
                    "({} mod {})",
                    self.one(Integer, d),
                    self.rng.pick(&["2", "-3", "7"])
                ),
                3 => format!("count({})", self.path(d)),
                4 => {
                    let t = self.any_type();
                    format!("count({})", self.maybe(t, d))
                }
                5 => format!("string-length({})", self.one(Text, d)),
                6 => {
                    let f = self
                        .rng
                        .pick(&["year-from-date", "month-from-date", "day-from-date"]);
                    format!("{f}({})", self.one(Date, d))
                }
                7 => {
                    let f = self.rng.pick(&[
                        "year-from-dateTime",
                        "month-from-dateTime",
                        "day-from-dateTime",
                        "hours-from-dateTime",
                        "minutes-from-dateTime",
                    ]);
                    format!("{f}({})", self.one(DateTime, d))
                }
                8 => {
                    let f = self.rng.pick(&[
                        "days-from-duration",
                        "hours-from-duration",
                        "minutes-from-duration",
                    ]);
                    format!("{f}({})", self.one(DayTime, d))
                }
                9 => {
                    let f = self
                        .rng
                        .pick(&["years-from-duration", "months-from-duration"]);
                    format!("{f}({})", self.one(YearMonth, d))
                }
                10 => {
                    let f = self
                        .rng
                        .pick(&["abs", "round", "floor", "ceiling", "-", "sum"]);
                    format!("{f}({})", self.one(Integer, d))
                }
                _ => {
                    let t = self.numeric_type();
                    let f = self.rng.pick(&["round", "floor", "ceiling"]);
                    if t == Double {
                        self.cast(Integer)
                    } else {
                        format!("xs:integer({f}({}))", self.one(t, d))
                    }
                }
            },
            Decimal => match self.rng.below(7) {
                6 => {
                    let f = self.rng.pick(if self.three {
                        &["round-half-to-even", "round"]
                    } else {
                        &["round-half-to-even"]
                    });
                    let places = self.rng.pick(&["-1", "0", "1", "2"]);
                    format!("{f}({}, {places})", self.one(Decimal, d))
                }
                0 => format!(
                    "({} {} {})",
                    self.one(Decimal, d),
                    self.rng.pick(&["+", "-", "*"]),
                    self.one(Integer, d)
                ),
                1 => format!(
                    "({} {} {})",
                    self.one(Decimal, d),
                    self.rng.pick(&["+", "-", "*"]),
                    self.one(Decimal, d)
                ),
                2 => format!(
                    "({} div {})",
                    self.one(Integer, d),
                    self.rng.pick(&["2", "4", "-5", "0.5", "8"])
                ),
                3 => {
                    let f = self.rng.pick(&["abs", "round", "floor", "ceiling", "-"]);
                    format!("{f}({})", self.one(Decimal, d))
                }
                4 => {
                    let f = self.rng.pick(&["sum", "max"]);
                    format!("{f}({})", self.many(Decimal, d))
                }
                _ => {
                    let f = self.rng.pick(&["seconds-from-duration"]);
                    format!("{f}({})", self.one(DayTime, d))
                }
            },
            Double => match self.rng.below(8) {
                7 => {
                    let p = self.path(d);
                    let s = self
                        .rng
                        .pick(&["xs:double(1)", "(count(*) * 1e0)", "number(.)"]);
                    format!("sum((0e0, {p}/{s}))")
                }
                0 | 1 => {
                    let t = self.numeric_type();
                    format!(
                        "({} {} {})",
                        self.one(Double, d),
                        self.rng.pick(&["+", "-", "*", "div", "mod"]),
                        self.one(t, d)
                    )
                }
                2 => {
                    let f = self.rng.pick(&["abs", "round", "floor", "ceiling", "-"]);
                    format!("{f}({})", self.one(Double, d))
                }
                3 => {
                    let t = self.numeric_type();
                    format!("xs:double({})", self.one(t, d))
                }
                4 => format!("sum({})", self.many(Double, d)),
                5 => {
                    let node = self.rng.pick(&["/r/a[1]", "/r/a[2]/c", "/r/b"]);
                    format!(
                        "({node}/@n {} {})",
                        self.rng.pick(&["+", "-", "*", "div"]),
                        self.one(Integer, d)
                    )
                }
                _ => "sum(//@i)".to_string(),
            },
            Text => match self.rng.below(17) {
                16 => {
                    let p = self.path(d);
                    let s = self.rng.pick(&[
                        "name()",
                        "string()",
                        "@s/string()",
                        "string(@n)",
                        "local-name(.)",
                        "concat(name(), '-', position(), '/', last())",
                        "(@i, @n)/string()",
                    ]);
                    format!("string-join({p}/{s}, ',')")
                }
                0 => {
                    let t = self.any_type();
                    let u = self.any_type();
                    format!("concat({}, {})", self.one(t, d), self.one(u, d))
                }
                1 => {
                    let t = self.any_type();
                    format!("string({})", self.one(t, d))
                }
                2 => {
                    let f = self
                        .rng
                        .pick(&["upper-case", "lower-case", "normalize-space"]);
                    format!("{f}({})", self.one(Text, d))
                }
                3 => {
                    format!(
                        "substring({}, {})",
                        self.one(Text, d),
                        self.rng.pick(PLACES)
                    )
                }
                4 => {
                    format!(
                        "substring({}, {}, {})",
                        self.one(Text, d),
                        self.rng.pick(PLACES),
                        self.rng.pick(PLACES)
                    )
                }
                5 => {
                    let f = self.rng.pick(&["substring-before", "substring-after"]);
                    format!("{f}({}, {})", self.one(Text, d), self.one(Text, 0))
                }
                6 => format!("translate({}, 'abxo', 'BA')", self.one(Text, d)),
                7 => {
                    let p = self.rng.pick(&[
                        "'[a-c]', 'x'",
                        "'o+', '<$0>'",
                        "'(a)(,)?', '$2$1'",
                        "'\\s+', '_'",
                        "'^.', ''",
                        "'B', '-', 'i'",
                        "'\\w', '.'",
                        "'[^a-z]', '#'",
                    ]);
                    format!("replace({}, {p})", self.one(Text, d))
                }
                8 => {
                    let t = self.any_type();
                    if t == Text {
                        format!("string-join({}, '|')", self.many(Text, d))
                    } else {
                        let v = format!("w{}", self.variables.len());
                        format!(
                            "string-join(for ${v} in {} return string(${v}), '|')",
                            self.maybe(t, d)
                        )
                    }
                }
                9 => format!(
                    "string-join(for $n in {} return name($n), ' ')",
                    self.path(d)
                ),
                10 => format!(
                    "string-join(tokenize({}, {}), '|')",
                    self.one(Text, d),
                    self.rng.pick(&["','", "'\\s+'", "'o'", "'[ab]'"])
                ),
                11 => {
                    let f = self.rng.pick(&["name", "local-name", "namespace-uri"]);
                    format!("string({f}(({})[1]))", self.path(d))
                }
                12 if self.three => {
                    let t = self.any_type();
                    let u = self.any_type();
                    format!("({} || {})", self.one(t, d), self.one(u, d))
                }
                13 => format!(
                    "string({})",
                    self.rng.pick(&[
                        "/r/a[1]",
                        "/r/a[2]/c",
                        "/r/b",
                        "/r/a[1]/comment()",
                        "/r/processing-instruction()",
                        "/r/missing"
                    ])
                ),
                _ => self.cast(Text),
            },
            Boolean => match self.rng.below(21) {
                20 => format!(
                    "(//@d {} //@d[. {} '2024'])",
                    self.rng.pick(&["=", "!=", "<", ">=", "<="]),
                    self.rng.pick(&["<", ">"])
                ),
                0 => {
                    let t = self.ordered_type();
                    format!(
                        "({} {} {})",
                        self.one(t, d),
                        self.rng.pick(&["eq", "ne", "lt", "le", "gt", "ge"]),
                        self.one(t, d)
                    )
                }
                1 => {
                    let t = self.ordered_type();
                    format!(
                        "({} {} {})",
                        self.maybe(t, d),
                        self.rng.pick(&["=", "!=", "<", "<=", ">", ">="]),
                        self.maybe(t, d)
                    )
                }
                2 => {
                    let t = self.numeric_type();
                    let u = self.numeric_type();
                    format!(
                        "({} {} {})",
                        self.one(t, d),
                        self.rng
                            .pick(&["eq", "ne", "lt", "le", "gt", "ge", "=", "<"]),
                        self.one(u, d)
                    )
                }
                3 => format!(
                    "({} {} {})",
                    self.one(Boolean, d),
                    self.rng.pick(&["and", "or", "eq", "=", "!=", "lt"]),
                    self.one(Boolean, d)
                ),
                4 => format!("not({})", self.one(Boolean, d)),
                5 => format!("boolean({})", self.path(d)),
                6 => {
                    let t = self.any_type();
                    let f = self.rng.pick(&["exists", "empty"]);
                    format!("{f}({})", self.maybe(t, d))
                }
                7 => {
                    let f = self.rng.pick(&["contains", "starts-with", "ends-with"]);
                    format!("{f}({}, {})", self.one(Text, d), self.one(Text, 0))
                }
                8 => {
                    let p = self.rng.pick(&[
                        "'^[a-z]+$'",
                        "'\\d'",
                        "'B', 'i'",
                        "'^\\s'",
                        "'a.b'",
                        "'(foo|bar)'",
                        "'\\p{Lu}'",
                        "'^$'",
                    ]);
                    format!("matches({}, {p})", self.one(Text, d))
                }
                9 => {
                    let t = self.any_type();
                    let u = self.any_type();
                    format!(
                        "deep-equal({}, {})",
                        self.maybe(t, d),
                        if self.rng.chance(1, 2) {
                            self.maybe(t, d)
                        } else {
                            self.maybe(u, d)
                        }
                    )
                }
                10 => {
                    let t = self.any_type();
                    let target = self.rng.pick(&[
                        "xs:integer",
                        "xs:decimal",
                        "xs:double",
                        "xs:string",
                        "xs:boolean",
                        "xs:date",
                        "xs:dateTime",
                        "xs:time",
                        "xs:dayTimeDuration",
                        "xs:yearMonthDuration",
                        "xs:float",
                        "xs:byte",
                        "xs:unsignedInt",
                    ]);
                    format!("({} castable as {target})", self.one(t, d))
                }
                11 => {
                    let t = self.any_type();
                    let target = self.rng.pick(&[
                        "xs:integer",
                        "xs:decimal+",
                        "xs:double?",
                        "xs:string",
                        "xs:boolean",
                        "xs:date*",
                        "xs:dateTime",
                        "xs:time",
                        "xs:dayTimeDuration",
                        "xs:yearMonthDuration",
                        "item()",
                        "node()",
                        "empty-sequence()",
                        "xs:anyAtomicType",
                    ]);
                    format!("({} instance of {target})", self.maybe(t, d))
                }
                12 | 13 => {
                    let t = self.any_type();
                    let source = self.maybe(t, d);
                    let name = format!("v{}", self.variables.len());
                    self.variables.push((name.clone(), t));
                    let body = self.one(Boolean, d);
                    self.variables.pop();
                    format!(
                        "({} ${name} in {source} satisfies {body})",
                        self.rng.pick(&["some", "every"])
                    )
                }
                14 => format!(
                    "(({})[1] {} ({})[1])",
                    self.path(0),
                    self.rng.pick(&["is", "<<", ">>"]),
                    self.path(0)
                ),
                15 => {
                    let node = self.path(0);
                    format!(
                        "({node} {} {})",
                        self.rng.pick(&["=", "!="]),
                        self.one(Text, d)
                    )
                }
                16 => format!(
                    "(//@i {} {})",
                    self.rng.pick(&["=", "!=", "<", ">"]),
                    self.one(Integer, d)
                ),
                17 => format!(
                    "(//@d {} {})",
                    self.rng.pick(&["=", "!=", "<", ">"]),
                    self.one(Date, d)
                ),
                18 => {
                    let t = self.numeric_type();
                    format!("boolean({})", self.one(t, d))
                }
                _ => self.cast(Boolean),
            },
            Date => match self.rng.below(5) {
                0 => format!(
                    "({} {} {})",
                    self.one(Date, d),
                    self.rng.pick(&["+", "-"]),
                    self.one(DayTime, d)
                ),
                1 => format!(
                    "({} {} {})",
                    self.one(Date, d),
                    self.rng.pick(&["+", "-"]),
                    self.one(YearMonth, d)
                ),
                2 => format!("xs:date({})", self.one(DateTime, d)),
                3 => {
                    let z = self.zone();
                    format!("adjust-date-to-timezone({}{z})", self.one(Date, d))
                }
                _ => self.cast(Date),
            },
            DateTime => match self.rng.below(5) {
                0 => format!(
                    "({} {} {})",
                    self.one(DateTime, d),
                    self.rng.pick(&["+", "-"]),
                    self.one(DayTime, d)
                ),
                1 => format!(
                    "({} {} {})",
                    self.one(DateTime, d),
                    self.rng.pick(&["+", "-"]),
                    self.one(YearMonth, d)
                ),
                2 => format!("xs:dateTime({})", self.one(Date, d)),
                3 => {
                    let z = self.zone();
                    format!("adjust-dateTime-to-timezone({}{z})", self.one(DateTime, d))
                }
                _ => self.cast(DateTime),
            },
            Time => match self.rng.below(3) {
                0 => format!(
                    "({} {} {})",
                    self.one(Time, d),
                    self.rng.pick(&["+", "-"]),
                    self.one(DayTime, d)
                ),
                1 => format!("xs:time({})", self.one(DateTime, d)),
                _ => {
                    let z = self.zone();
                    format!("adjust-time-to-timezone({}{z})", self.one(Time, d))
                }
            },
            // Saxon cuts a quotient off at nanoseconds, so these divide evenly.
            DayTime => match self.rng.below(5) {
                0 => format!(
                    "({} {} {})",
                    self.one(DayTime, d),
                    self.rng.pick(&["+", "-"]),
                    self.one(DayTime, d)
                ),
                1 => format!(
                    "({} {} {})",
                    self.one(DayTime, d),
                    self.rng.pick(&["*", "div"]),
                    self.rng.pick(&["2", "-4", "0.5", "2.5e0"])
                ),
                2 => {
                    let t = [Date, DateTime, Time][self.rng.below(3)];
                    format!("({} - {})", self.one(t, d), self.one(t, d))
                }
                3 => format!("xs:dayTimeDuration({})", self.one(YearMonth, d)),
                _ => format!("sum({})", self.many(DayTime, d)),
            },
            YearMonth => match self.rng.below(3) {
                0 => format!(
                    "({} {} {})",
                    self.one(YearMonth, d),
                    self.rng.pick(&["+", "-"]),
                    self.one(YearMonth, d)
                ),
                1 => format!(
                    "({} {} {})",
                    self.one(YearMonth, d),
                    self.rng.pick(&["*", "div"]),
                    self.rng.pick(&["2", "-3", "0.5", "1.5e0"])
                ),
                _ => format!("xs:yearMonthDuration({})", self.one(DayTime, d)),
            },
        }
    }

    fn zone(&mut self) -> String {
        self.rng
            .pick(&[
                "",
                ", ()",
                ", xs:dayTimeDuration('PT5H30M')",
                ", xs:dayTimeDuration('-PT10H')",
                ", xs:dayTimeDuration('PT0S')",
            ])
            .to_string()
    }

    /// A sequence of one or more items of a type.
    fn many(&mut self, of: Type, depth: usize) -> String {
        let count = 1 + self.rng.below(4);
        let items: Vec<String> = (0..count)
            .map(|_| self.one(of, depth.saturating_sub(1)))
            .collect();
        format!("({})", items.join(", "))
    }

    /// A sequence of any length, the empty one included.
    // One arm for each construct.
    #[allow(clippy::too_many_lines)]
    fn maybe(&mut self, of: Type, depth: usize) -> String {
        if depth == 0 {
            return if self.rng.chance(1, 6) {
                "()".to_string()
            } else {
                self.many(of, 0)
            };
        }
        let d = depth - 1;
        match self.rng.below(17) {
            16 if self.three => format!(
                "{}({})",
                self.rng.pick(&["head", "tail"]),
                self.maybe(of, d)
            ),
            0 => "()".to_string(),
            1 => format!("reverse({})", self.maybe(of, d)),
            2 => {
                format!(
                    "subsequence({}, {})",
                    self.maybe(of, d),
                    self.rng.pick(PLACES)
                )
            }
            3 => {
                format!(
                    "subsequence({}, {}, {})",
                    self.maybe(of, d),
                    self.rng.pick(PLACES),
                    self.rng.pick(PLACES)
                )
            }
            4 => format!(
                "insert-before({}, {}, {})",
                self.maybe(of, d),
                self.rng.pick(&["0", "1", "2", "3", "-1", "9"]),
                self.maybe(of, d)
            ),
            5 => format!("remove({}, {})", self.maybe(of, d), self.one(Integer, 0)),
            6 => format!("distinct-values({})", self.maybe(of, d)),
            7 | 8 => {
                let t = self.any_type();
                let source = self.maybe(t, d);
                let name = format!("v{}", self.variables.len());
                self.variables.push((name.clone(), t));
                let body = self.maybe(of, d);
                self.variables.pop();
                format!("(for ${name} in {source} return {body})")
            }
            9 => format!(
                "({})[{}]",
                self.maybe(of, d),
                self.rng.pick(&[
                    "1",
                    "2",
                    "last()",
                    "position() > 1",
                    "position() < last()",
                    ". = .",
                    "true()"
                ])
            ),
            10 if of == Integer => format!(
                "({} to {})",
                self.rng.pick(&["1", "0", "-2", "3"]),
                self.rng.pick(&["1", "3", "5"])
            ),
            10 if of == Text => format!(
                "tokenize({}, {})",
                self.one(Text, d),
                self.rng.pick(&["','", "'\\s+'"])
            ),
            11 if of == Integer => {
                let t = self.ordered_type();
                format!("index-of({}, {})", self.maybe(t, d), self.one(t, d))
            }
            11 if of == Text => format!("(for $n in {} return string($n))", self.path(d)),
            12 if self.three => {
                let t = self.any_type();
                let source = self.maybe(t, d);
                let body = match (t == of, self.rng.below(3)) {
                    (true, 0) => ".".to_string(),
                    (_, 1) if of == Integer => "position()".to_string(),
                    _ => {
                        let hide = std::mem::take(&mut self.variables);
                        let body = self.literal(of);
                        self.variables = hide;
                        format!("({body}, {body})")
                    }
                };
                format!("({source} ! {body})")
            }
            13 if self.three => {
                let t = self.any_type();
                let source = self.maybe(t, d);
                let name = format!("v{}", self.variables.len());
                self.variables.push((name.clone(), t));
                let filter = self.rng.chance(1, 2) && t == of;
                // A function body has no context item.
                let outside = std::mem::replace(&mut self.no_context, true);
                let body = if filter {
                    self.one(Boolean, 0)
                } else {
                    self.maybe(of, 0)
                };
                self.no_context = outside;
                self.variables.pop();
                format!(
                    "{}({source}, function(${name}) {{ {body} }})",
                    if filter { "filter" } else { "for-each" }
                )
            }
            _ => self.many(of, depth),
        }
    }
}

/// Compare integer results exactly, even beyond the range of a double.
/// The decimal generator uses terminating quotients. Saxon can label a
/// whole quotient as an integer, but its digits must still match exactly.
fn agree(expression: &str, theirs: &str, ours: &str) -> bool {
    let quotient = expression.contains(" div ");
    let (theirs, ours): (Vec<_>, Vec<_>) = (theirs.split('~').collect(), ours.split('~').collect());
    theirs.len() == ours.len()
        && theirs.iter().zip(&ours).all(|(a, b)| {
            if a == b {
                return true;
            }
            let (Some((ta, a)), Some((tb, b))) = (a.split_once(':'), b.split_once(':')) else {
                return false;
            };
            if quotient && (ta, tb) == ("integer", "decimal") {
                return a == b;
            }
            ta == tb
                && tb == "double"
                && a.contains('E') == b.contains('E')
                && match (a.parse::<f64>(), b.parse::<f64>()) {
                    (Ok(a), Ok(b)) => (a - b).abs() <= a.abs() * 1e-14,
                    _ => false,
                }
        })
}

#[test]
fn exact_results_must_agree() {
    assert!(!agree(
        "1 div 2",
        "integer:9007199254740992",
        "integer:9007199254740993"
    ));
    assert!(!agree("min((2,3.0))", "integer:2", "decimal:2"));
    assert!(!agree(
        "0.1 + 0.2",
        "decimal:0.3",
        "decimal:0.3000000000000001"
    ));
    assert!(!agree(
        "1 div 2",
        "decimal:0.5",
        "decimal:0.5000000000000001"
    ));
    assert!(agree("4 div 2", "integer:2", "decimal:2"));
    assert!(!agree("4 div 2", "integer:2", "decimal:2.0000000000000001"));
}

/// The type and the string value of each item, or of a node its name too.
fn describe(expression: &str) -> String {
    format!(
        "string-join(for $item in ({expression}) return concat(\
         if ($item instance of node()) then concat('node ', name($item)) \
         else if ($item instance of xs:integer) then 'integer' \
         else if ($item instance of xs:decimal) then 'decimal' \
         else if ($item instance of xs:double) then 'double' \
         else if ($item instance of xs:float) then 'float' \
         else if ($item instance of xs:boolean) then 'boolean' \
         else if ($item instance of xs:date) then 'date' \
         else if ($item instance of xs:dateTime) then 'dateTime' \
         else if ($item instance of xs:time) then 'time' \
         else if ($item instance of xs:dayTimeDuration) then 'dayTimeDuration' \
         else if ($item instance of xs:yearMonthDuration) then 'yearMonthDuration' \
         else 'text', ':', string($item)), '~')"
    )
}

fn generate(seed: u64, three: bool) -> String {
    let mut generator = Generator {
        rng: Rng::new(seed),
        three,
        variables: Vec::new(),
        no_context: false,
    };
    let of = generator.any_type();
    let expression = if generator.rng.chance(1, 8) {
        generator.path(2)
    } else if generator.rng.chance(1, 2) {
        generator.maybe(of, 2)
    } else {
        generator.one(of, 3)
    };
    // Keep the expression for every seed. Boolean probes bypass any type
    // exception in the descriptor comparison.
    if seed.is_multiple_of(32) {
        let n = 9_007_199_254_740_992 + seed % 1000;
        format!(
            "(({expression}), min(({n}, {n}.5)) instance of xs:integer, {n} + sum(()) eq {})",
            n + 1
        )
    } else {
        expression
    }
}

#[test]
fn casts_in_generated_predicates_keep_their_single_attribute() {
    let document = Document::from_str(DOCUMENT).unwrap();
    let expression = generate(71102, true);
    assert_eq!(
        ours(&expression, "xslt3", &document).unwrap(),
        "node r:text12tail~node a:text12~node b:",
        "{expression}"
    );
}

/// Evaluate every expression in one Java process. An error in one is reported
/// as its code and does not stop the rest.
///
/// The expressions are the input document and [`DOCUMENT`] is in the stylesheet,
/// not the other way round, so that Saxon cannot evaluate them while it
/// compiles the stylesheet, where an error stops everything.
/// How many times Saxon has run, because tests in one process run in parallel.
static RUNS: AtomicU32 = AtomicU32::new(0);

pub(super) fn theirs(expressions: &[String]) -> Vec<String> {
    let stylesheet = format!(
        r#"<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
            xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:err="http://www.w3.org/2005/xqt-errors"
            xmlns:p="http://example.com/p"
            xmlns:fn="http://www.w3.org/2005/xpath-functions"
            xmlns:xsd="http://www.w3.org/2001/XMLSchema">
          <xsl:output method="text" encoding="UTF-8"/>
          <xsl:variable name="r" select="parse-xml('{}')/r"/>
          <xsl:template match="/"><xsl:for-each select="cases/case">
            <xsl:variable name="e" select="string(.)"/>
            <xsl:variable name="out"><xsl:try><xsl:evaluate xpath="$e" context-item="$r"/>
            <xsl:catch errors="*"><xsl:value-of select="concat('error ', local-name-from-QName($err:code))"/></xsl:catch></xsl:try></xsl:variable>
            <xsl:value-of select="$out"/><xsl:text>&#10;</xsl:text>
          </xsl:for-each></xsl:template></xsl:stylesheet>"#,
        escape_attribute(DOCUMENT)
    );
    let mut cases = String::from("<cases>");
    for expression in expressions {
        cases.push_str(&format!(
            "<case>{}</case>",
            escape_attribute(&describe(expression))
        ));
    }
    cases.push_str("</cases>");

    let input = std::env::temp_dir().join(format!(
        "schematron-xpath-generated-{}-{}.xml",
        std::process::id(),
        RUNS.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&input, cases).unwrap();
    let output = saxon(&stylesheet, input.to_str().unwrap());
    let _ = std::fs::remove_file(&input);
    output.lines().map(ToString::to_string).collect()
}

pub(super) fn ours(
    expression: &str,
    binding: &str,
    document: &Document,
) -> schematron_core::Result<String> {
    let schema = format!(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="{binding}">
             <ns prefix="p" uri="http://example.com/p"/>
             <ns prefix="xsd" uri="http://www.w3.org/2001/XMLSchema"/>
             <pattern><rule context="r"><report test="true()"><value-of select="{}"/></report></rule></pattern></schema>"#,
        escape_attribute(&describe(expression))
    );
    let report = Schema::from_str(&schema)?.validate(document)?;
    let text = report
        .assertions()
        .next()
        .map_or_else(String::new, |found| found.text.clone());
    Ok(text)
}

/// A number from the environment, or the default.
fn setting(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

#[test]
#[ignore = "needs Java and Saxon-HE, see spec/testing"]
fn generated_expressions_agree_with_saxon() {
    let count = setting("SCHEMATRON_FUZZ_CASES", 2000);
    let first = setting("SCHEMATRON_FUZZ_SEED", 1);
    let document = Document::from_str(DOCUMENT).unwrap();
    let mut differences = Vec::new();
    for (binding, three) in [("xslt2", false), ("xslt3", true)] {
        let expressions: Vec<String> = (first..first + count)
            .map(|seed| generate(seed, three))
            .collect();
        let expected = theirs(&expressions);
        assert_eq!(expected.len(), expressions.len());
        let mut refused = 0;
        for (seed, (expression, expected)) in (first..).zip(expressions.iter().zip(&expected)) {
            // This crate gives a value for some type errors: see
            // "Divergences" in `spec/xpath2/`.
            if expected.starts_with("error ") {
                refused += 1;
                continue;
            }
            let actual = match ours(expression, binding, &document) {
                Ok(actual) if agree(expression, expected, &actual) => continue,
                Ok(actual) => actual,
                Err(error) => format!("error {error}"),
            };
            differences.push(format!(
                "seed {seed}, {binding}: {expression}\n  Saxon: {expected}\n  here:  {actual}"
            ));
        }
        // Otherwise the generator has stopped testing anything.
        assert!(refused * 20 <= count, "Saxon refused {refused} of {count}");
    }
    assert!(
        differences.is_empty(),
        "{} differences:\n{}",
        differences.len(),
        differences.join("\n")
    );
}
