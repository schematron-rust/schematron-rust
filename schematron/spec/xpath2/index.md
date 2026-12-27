# XPath 2.0 support

The `xslt2` and `xpath2` bindings select XPath 2.0. Its type system differs
from XPath 1.0. Check the divergences below for cases where the crate still
applies 1.0 rules.

## Status

[What is implemented](#what-is-implemented) lists the supported constructs.
These rules apply across the list.

- **Atomization.** This crate does no schema-aware processing, so the typed value
  of a node is always untyped, and is represented as a plain string.
- **`deep-equal()`** compares atomic items by value: `NaN` equals `NaN`, and a
  mismatched type is unequal, not an error. It compares nodes recursively: the
  same kind, the same expanded name, the same set of attributes, and the same
  children in the same order. A node never equals an atomic value, even one with
  its string value. Each pair of exact numbers compares at decimal precision, so
  `deep-equal(9007199254740992, 9007199254740993)` is false. Dates and times
  without an offset use the run's implicit timezone.
- **`resolve-uri()`** follows RFC 3986. With one argument it resolves against the
  document's base URI, and is an error when the document has none.
- **The `adjust-…-to-timezone()` functions** share
  [`temporal::adjust_to_timezone`](../../../schematron-core/src/xpath/temporal.rs).
  A date is held at midnight, and a time on the reference day 1972-12-31.

An explicit adjustment offset must be a whole number of minutes in the
inclusive range −14:00 to +14:00. A duration such as `PT30S` raises
`FODT0003`. In a date or time string, an offset has the form `Z` or
`±hh:mm`, with two digits per field and the same limits.
[XPath timezone adjustment](https://www.w3.org/TR/2010/REC-xpath-functions-20101214/#func-adjust-dateTime-to-timezone)
and [XML Schema timezone syntax](https://www.w3.org/TR/xmlschema-2/#dateTime-timezones).

### The sequence type, and why XPath 1.0 is unaffected

XPath 2.0 replaces the node-set with the sequence: an ordered, possibly
heterogeneous list of items, where an item is a node or an atomic value.
Sequences do not nest — building one out of others flattens them.

This crate keeps the node-set as well, and adds `Value::Sequence` beside it.
The invariant that makes that safe is:

> **A `Value::Sequence` is unreachable under XPath 1.0.** Nothing in the 1.0
> grammar or function library can construct one.

So the sequence type cannot change an XPath 1.0 result. A path still gives a
node-set, which behaves as a sequence of nodes does in every operation the crate
supports.

### Effective boolean value

In a node predicate, a single number selects by position, including when
it comes from a sequence expression. For example, `item[2 to 2]` selects
the second item. Integer and decimal predicates use their exact value.
Other predicate results use the effective boolean value described below.

A sequence in a boolean position uses XPath 2.0's effective boolean value:

| Sequence | Result |
|---|---|
| empty | false |
| first item is a node | true |
| exactly one boolean | itself |
| exactly one string | non-empty |
| exactly one number | not zero and not NaN |
| anything else | **type error** |

The last row raises `FORG0006`. This includes a lone date or duration. The
same conversion applies to assertion and report tests, `boolean()`, `not()`,
and each evaluated operand of `and` and `or`. A short-circuited operand is
skipped.

## What is implemented

Available only when the schema declares `queryBinding="xslt2"` or
`"xpath2"`. Under an XPath 1.0 binding these are errors, so a 1.0 schema
cannot accidentally acquire 2.0 behaviour.

### Syntax

| Construct | Notes |
|---|---|
| `if (E) then E else E` | Both branches required, as XPath 2.0 requires |
| `(E, E, E)` | Sequence construction; nested sequences flatten |
| `E to E` | An ascending range of integers; descending yields the empty sequence |
| `'a''b'`, `"a""b"` | Doubled quote delimiter escaping inside string literals |
| `for $v in E, ... return E` | Iterates one or more bound sequences or node-sets, yielding a sequence |
| `some $v in E, ... satisfies E` | True when any tuple of items satisfies the test |
| `every $v in E, ... satisfies E` | True when every tuple of items does; true for an empty first input |
| `E eq E`, `ne`, `lt`, `le`, `gt`, `ge` | Value comparisons; see below |
| `E instance of T` | Whether a value matches a sequence type |
| `E castable as T` | Whether a value **could** be cast, without casting it |
| `E cast as T` | Casts, or raises an error |
| `E treat as T` | Passes the value through, or raises an error |
| `E is E` | Whether two expressions select the *same node* |
| `E << E`, `E >> E` | Whether one node precedes or follows another in document order |
| `E union E`, `E intersect E`, `E except E` | The nodes in either (the same as `\|`), in both, or only in the first |
| `E idiv E` | Division rounded toward zero, giving an `xs:integer` |
| `E/name()`, `E/(b \| c)`, `E/(@a * 2)` | A path step that is an expression; see below |
| `..[E]`, `.[E]` | A predicate on an abbreviated step |
| `*:name` | A name in any namespace, or in none |
| `(: text :)` | A comment, which may contain others |
| `1.5e3` | An `xs:double` literal |
| `+E` | `E` as a number |
| `fn:name(…)`, `xsd:date(…)` | A function may have a prefix that is bound to `http://www.w3.org/2005/xpath-functions`, and a constructor one that is bound to the XML Schema namespace. `fn` and `xs` need no `ns` element. |

A step that is an expression runs once for each node on its left, with that node
as the context item. The input retains its order and repeated nodes. Both
`position()` and `last()` count those nodes. When every
result is a node, the path gives them in document order without duplicates.
When none is, it gives the values in the order they were made:
`string-join(line/name(), ',')` and `sum(line/(@qty * @price))`. A mixture is the
error `XPTY0018`.

**The operators `<`, `<=`, `>` and `>=` compare two texts by code point**, as `=` does, and
a node counts as text. So `@start <= @end` orders two ISO 8601 dates, and
`'10' < '9'` is true. A comparison with a number is numeric: write
`@a < number(@b)` to compare two attributes as numbers. Under XPath 1.0 both sides
are always converted to numbers.

A general comparison with a boolean casts a node's value to `xs:boolean`, so
`@a = true()` is true for `a="true"` and `a="1"`, false for `a="false"` and
`a="0"`, and false when there is no `@a`. Any other value is an evaluation error.
Under XPath 1.0 the same test asks only whether `@a` exists; to ask that under
2.0, write `exists(@a)`.

General comparisons treat a pair of durations as `eq`, `lt` and the others do:
equality holds across the two duration subtypes, and ordering is defined only
within one subtype; ordering across the two subtypes (or comparing a duration
with a non-duration value other than an untyped node, which is cast to the
other side's duration subtype) raises `XPTY0004`.

### Functions

| Function | Notes |
|---|---|
| `matches(input, pattern)` | Regular expression test |
| `matches(input, pattern, flags)` | Flags `i`, `m`, `s`, `x`. `x` removes whitespace outside character classes; `#` stays literal |
| `replace(input, pattern, replacement)` | Numbered capture references and escaped literals |
| `replace(input, pattern, replacement, flags)` | |
| `upper-case(string)`, `lower-case(string)` | |
| `ends-with(string, string)` | The counterpart of 1.0's `starts-with` |
| `compare(string, string)` | −1, 0 or 1, by code point |
| `codepoint-equal(string, string)` | |
| `string-to-codepoints(string)`, `codepoints-to-string(sequence)` | `FOCH0001` for a number that is not an XML character |
| `encode-for-uri(string)`, `iri-to-uri(string)`, `escape-html-uri(string)` | Percent-encoding, of all but unreserved characters, of what a URI cannot contain, and of all but printable ASCII |
| `abs(number)` | |
| `round-half-to-even(number)`, `round-half-to-even(number, places)` | A negative `places` rounds to tens or hundreds |
| `min(sequence)`, `max(sequence)`, `avg(sequence)`, `sum(sequence)` | See [Aggregates](#aggregates) |
| `exists(node-set)`, `empty(node-set)` | |
| `string-join(sequence, separator)` | Joins the string values, in order |
| `tokenize(input, pattern)` | Splits on a regular expression, yielding a sequence |
| `tokenize(input, pattern, flags)` | |
| `distinct-values(sequence)` | Keeps the first equal atomic value with its type, in input order. XML nodes contribute strings. Numeric comparison uses promotion, all numeric NaNs compare equal here, and dates use the implicit timezone. |
| `index-of(sequence, value)` | Returns one-based `xs:integer` positions using typed value equality. The search argument must atomize to exactly one value. |
| `reverse(sequence)` | The items in reverse order |
| `subsequence(sequence, start)` | Items from one-based `start` to the end |
| `subsequence(sequence, start, length)` | Both positions rounded via `fn:round`'s rule, halves upward |
| `insert-before(sequence, position, inserts)` | Splices `inserts` before one-based `position`; out-of-range clamps to an end |
| `remove(sequence, position)` | Drops the item at `position`; out of range leaves the sequence unchanged |
| `unordered(sequence)` | Returns the sequence unchanged — order is implementation-defined, and this is a conformant, deterministic choice |
| `zero-or-one(sequence)` | Passes through a sequence of 0 or 1 items; raises otherwise |
| `one-or-more(sequence)` | Passes through a sequence of 1 or more items; raises on the empty sequence |
| `exactly-one(sequence)` | Passes through a sequence of exactly 1 item; raises otherwise |
| `data(sequence)` | Atomizes: a node becomes its string value, everything else passes through |
| `deep-equal(sequence, sequence)` | Structural equality requires equal lengths and deep-equal pairs. Unlike `eq`, different atomic types compare unequal. `NaN` deep-equals `NaN`. A node never deep-equals an atomic value. |
| `root()`, `root(node)` | The root of the tree that holds the node |
| `base-uri()`, `base-uri(node)` | The document's URI, changed by every `xml:base` on the way to the node; empty when neither exists |
| `document-uri(node)` | The document's URI, for a document node |
| `doc(uri)` | `document()` for one URI |
| `lang(language, node)` | Tests `node` instead of the context node |
| `error()`, `error(code)`, `error(code, description)` | Stops the validation with an error. `code` is text here, not an `xs:QName`. |
| `resolve-uri(relative)` | Resolves against the document's base URI; an error if it has none |
| `resolve-uri(relative, base)` | Resolves against an explicit base, per RFC 3986 §5.2 |
| `count`, `exists`, `empty` | Accept a sequence as well as a node-set |
| `current-date()`, `current-dateTime()`, `current-time()` | Stable for a whole validation run; see below |
| `year-from-date`, `month-from-date`, `day-from-date` | Components of a date |
| `year-from-dateTime`, `month-from-dateTime`, `day-from-dateTime` | Components of a dateTime |
| `hours-from-dateTime`, `minutes-from-dateTime`, `seconds-from-dateTime` | Components of a dateTime |
| `hours-from-time`, `minutes-from-time`, `seconds-from-time` | Components of a time |
| `xs:string()`, `xs:boolean()` | Atomic constructors using the same lexical conversion rules as `cast as` |
| `xs:integer()`, `xs:decimal()`, `xs:float()`, `xs:double()` | Numeric constructors; the result retains the named numeric type tag |
| `xs:untypedAtomic()` | The same as `xs:string()`, because this crate does not tell the two apart |
| `xs:long()`, `xs:int()`, `xs:short()`, `xs:byte()`, `xs:unsignedLong()`, `xs:unsignedInt()`, `xs:unsignedShort()`, `xs:unsignedByte()`, `xs:nonNegativeInteger()`, `xs:positiveInteger()`, `xs:nonPositiveInteger()`, `xs:negativeInteger()` | An `xs:integer` in the range of that type |
| `xs:date()`, `xs:dateTime()`, `xs:time()` | Constructors |
| `dateTime(date, time)` | Both in one value, in the timezone that either has; `FORG0008` when they differ |
| `xs:dayTimeDuration()`, `xs:yearMonthDuration()` | Duration constructors |
| `days-from-duration`, `hours-from-duration`, `minutes-from-duration`, `seconds-from-duration` | Components of a dayTimeDuration |
| `years-from-duration`, `months-from-duration` | Components of a yearMonthDuration |
| `timezone-from-date`, `timezone-from-dateTime`, `timezone-from-time` | The value's own timezone, as a dayTimeDuration, or the empty sequence |
| `implicit-timezone()` | The run's implicit timezone, as a dayTimeDuration |
| `adjust-date-to-timezone(value)`, `adjust-dateTime-to-timezone(value)`, `adjust-time-to-timezone(value)` | One-argument form: adjusts to the implicit timezone |
| `adjust-date-to-timezone(value, timezone)`, `adjust-dateTime-to-timezone(value, timezone)`, `adjust-time-to-timezone(value, timezone)` | Adjusts to `timezone` (`xs:dayTimeDuration?`, within ±14:00); `()` removes the timezone; converts the instant when `value` already had one, attaches directly when it didn't |

## Durations and date arithmetic

### Two duration types, not one

XPath 2.0 has `xs:duration`, and also splits it into two subtypes:

| Type | Lexical form | Holds |
|---|---|---|
| `xs:yearMonthDuration` | `P1Y6M` | A number of months |
| `xs:dayTimeDuration` | `P90DT12H30M` | A number of seconds |

The split exists because a general `xs:duration` is **not totally ordered**:
is one month longer than thirty days? It depends which month. XPath 2.0
therefore leaves `xs:duration` only partially ordered, and this crate
implements the two subtypes rather than the general type — comparing values
that cannot be compared is worse than not offering the type.

Both may be negative, written `-P1D`.

### What the arithmetic does

| Expression | Result |
|---|---|
| date − date, dateTime − dateTime, time − time | `xs:dayTimeDuration` |
| date + dayTimeDuration, date − dayTimeDuration | the same date type |
| date + yearMonthDuration, date − yearMonthDuration | the same date type |
| duration + duration, duration − duration | the same duration type |
| duration × number, number × duration, duration ÷ number | the same duration type |
| duration ÷ duration | a number: how many of the second fit in the first |

So the constraint a schema actually wants to write is now writable:

```xml
<assert test="xs:date(@end) - xs:date(@start) le xs:dayTimeDuration('P90D')">
  A contract may not run for more than ninety days.
</assert>
```

Adding months clamps the day rather than overflowing, which is what XML
Schema requires: 31 January plus one month is 28 February, or 29 February in
a leap year.

Scaling a year-month duration rounds the result to whole months with
`round()`. For example, dividing `-P3M` by two gives `-P1M`.

Mixing the two duration types in one operation is a **type error**, for the
same reason the types are separate. So is any other arithmetic, and `abs()` or
`round()`, on a date or a duration.

Times, dateTimes and day-time durations keep `xs:decimal` seconds through
parsing, comparison, formatting and arithmetic. `PT0.1S` plus `PT0.2S`
equals `PT0.3S`. Midnight minus `PT0.0000000000000001S` falls on the prior day.
A time or dateTime with more significant fractional digits than fit is rejected.

Comparing dates over 2^53 days from the epoch raises an evaluation error,
including in `min`, `max`, `index-of`, `deep-equal` and `distinct-values`.

## Type operators

### `castable as` is the one to reach for

A Schematron schema usually wants to *check* a value, not convert it. Before
`castable as`, asking whether an attribute held a date meant calling
`xs:date()` — which raises an error and stops the run when it does not:

```xml
<!-- aborts validation if @signed is not a date -->
<assert test="xs:date(@signed) lt current-date()">…</assert>

<!-- reports the bad value as a finding, which is what a schema is for -->
<assert test="@signed castable as xs:date">
  <value-of select="@signed"/> is not a date.
</assert>
<assert test="not(@signed castable as xs:date) or xs:date(@signed) lt current-date()">
  A contract cannot be signed in the future.
</assert>
```

That is the difference between a schema that reports a bad date and a
validation run that dies on one.

### The types

| Written | Matches |
|---|---|
| `item()` | Anything |
| `node()`, `element()`, `attribute()`, `text()`, `comment()`, `processing-instruction()`, `document-node()` | A node of that kind |
| `element(name)`, `attribute(name)` | A node of that kind with that name |
| `xs:string`, `xs:boolean` | An atomic value |
| `xs:date`, `xs:dateTime`, `xs:time` | A date or time |
| `xs:dayTimeDuration`, `xs:yearMonthDuration` | A duration |
| `xs:integer`, `xs:decimal`, `xs:float`, `xs:double` | See the note on numbers below |
| `xs:anyAtomicType` | Any atomic value; no node |
| `empty-sequence()` | Only the empty sequence |

An occurrence indicator may follow: `?` for zero or one, `*` for zero or
more, `+` for one or more. With none, the type matches exactly one item.

These are types, written after `instance of` and its companions. The same
kind tests also work as **node tests inside a path**:

| Written | Selects |
|---|---|
| `element()` | every element, on whatever axis the step uses |
| `element(b)`, `element(*)` | an element of that name; `*` means any, and `p:*` is a syntax error |
| `attribute()`, `attribute(id)` | an attribute, named or not |
| `document-node()` | the root node |

`element()` is not the same as `*`. A wildcard selects the axis's *principal*
node type — elements on `child`, attributes on `attribute` — while a kind test
names the kind outright, so `child::attribute()` correctly selects nothing.

One special rule comes with them, from XPath 2.0 section 3.2.1.1: a step whose
node test is an attribute kind test defaults to the **attribute** axis rather
than `child`. So `b/attribute()` means `b/attribute::attribute()`. Without
that rule the test could never match, because the child axis yields no
attributes. An axis written out is always respected.

Under an XPath 1.0 binding these are refused by name — "the `element()` kind
test is XPath 2.0 syntax" — rather than reported as an unknown function, which
would send the reader hunting for a typo.

`cast as` and `castable as` take a single type — an atomic type with an
optional `?` — because casting a sequence has no meaning.

### Casting is lexical

A cast checks the **lexical form** of the value, which is what XML Schema
specifies for untyped input and what a Schematron schema is nearly always
looking at:

| Expression | Result |
|---|---|
| `'2026-08-21' castable as xs:date` | true |
| `'2026-02-30' castable as xs:date` | false — not a real date |
| `'12' castable as xs:integer` | true |
| `'12.5' castable as xs:integer` | false |
| `'12.5' castable as xs:decimal` | true |
| `'x' castable as xs:double` | false |

An empty operand is `false` for `castable as`, and the empty sequence for
`cast as`. Only XML white space around a value is ignored.

A typed value casts by its type. A dateTime casts to its date or its time, and
a date to a dateTime at midnight, keeping the timezone; a date and a time do not
cast to each other. One duration type casts to the other as zero.

The types derived from `xs:integer` are cast targets with their ranges checked:
`xs:long`, `xs:int`, `xs:short`, `xs:byte`, their `unsigned` counterparts,
`xs:nonNegativeInteger`, `xs:positiveInteger`, `xs:nonPositiveInteger` and
`xs:negativeInteger`. So `'300' castable as xs:byte` is false. The result is an
`xs:integer`: the crate does not record which restriction a value was cast to,
so `instance of` and `treat as` refuse these types.

A type this crate cannot answer for, such as `xs:NCName`, is an error when the
schema compiles. So is a type whose prefix is not bound to the XML Schema
namespace. `xs` needs no declaration.

### Numbers, and what `instance of` reports

Under XPath 1.0 the crate holds every number as an IEEE 754 double, as
XPath 1.0 requires. Under XPath 2.0 and 3.0 a number also carries a
`xs:integer`/`xs:decimal`/`xs:float`/`xs:double` tag, tracked wherever XPath
2.0 defines it unambiguously and lexically: a numeric literal as written, and
the result of an explicit `cast as`/`castable as`, or the matching atomic
constructor function.

A literal's type is lexical, not by value: `1` is `xs:integer` because it has
no decimal point; `1.0` is `xs:decimal` even though it equals the integer
`1`. `xs:integer` derives from `xs:decimal` by restriction in XML Schema, so
an integer also matches `instance of xs:decimal`; `xs:float` and `xs:double`
are separate primitive types, related to neither `xs:decimal` nor each
other, so each matches only itself:

| Expression | Result |
|---|---|
| `1 instance of xs:integer` | true |
| `1 instance of xs:decimal` | true — integer derives from decimal |
| `1 instance of xs:double` | false |
| `1.0 instance of xs:integer` | false — a decimal literal, lexically |
| `1.5 instance of xs:decimal` | true |
| `'1.5' cast as xs:float instance of xs:float` | true |
| `'1' castable as xs:integer` | true |

### Text as a number

Under XPath 2.0 and 3.0, text becomes a number by the rules of `xs:double`:
`1e3`, `+5`, `INF` and `-INF` are numbers, as well as `1000` and `-1.5`. This
holds in `number()`, in arithmetic, in comparisons with a number, and in every
function that takes a number. Under XPath 1.0 those four are `NaN`, as XPath 1.0
requires. Text that is not a number is `NaN` under every version, except in an
[aggregate](#aggregates).

A one-item sequence converts as its item does, so
`number(xs:boolean('true'))` is 1.

### Empty operands

Under XPath 2.0 and 3.0, arithmetic with an empty operand gives the empty
sequence, as do unary minus, `abs()`, `floor()`, `ceiling()` and `round()` of
nothing. So `(@missing + 1) != 5` is false, and `<value-of select="@missing + 1"/>`
prints nothing. Date and duration arithmetic is the same. `number(())` is `NaN`,
as XPath 2.0 defines it. Under XPath 1.0 an empty node-set is `NaN`, so the
comparison is true.

### Aggregates

| Items | `sum()`, `avg()` | `min()`, `max()` |
|---|---|---|
| None | `sum()` is the integer 0, `avg()` is empty | Empty |
| Numbers | A number | A number |
| Nodes | Cast to `xs:double` | Cast to `xs:double` |
| Strings | Cast to `xs:double` | As numbers when all are numbers, otherwise as text by code point |
| Durations of one subtype | A duration | A duration |
| Booleans, dates, dateTimes or times | Error `FORG0006` | A value of that type |
| Different types | Error | Error `FORG0006` |

Nodes, strings and numbers may be mixed, and are then all numbers. A node or a
string that has to be a number and is not, an empty one included, is the error
`FORG0001`, which names the text. To leave such values out, select them away:
`sum(line/@qty[. castable as xs:double])`.

XPath 2.0 always compares strings as text and refuses to add them up. This crate
does not tell the untyped result of `data(@n)` from a string, so it reads
strings that are numbers as numbers: `max(('10', '9'))` is 10, where XPath 2.0
gives `'9'`.

For exact numbers, `min()` and `max()` preserve the selected item's type.
A rounding precision above the stored scale leaves an exact number unchanged.

### Exact decimal arithmetic

`xs:integer` and `xs:decimal` are exact. Each value of either type carries
an exact decimal beside its nearest double, using the
[`rust_decimal`](https://docs.rs/rust_decimal) representation: 96 bits of
coefficient and a scale of up to 28, so 28 or 29 significant digits, above
the 18 that XML Schema Part 2 requires of a conforming processor.
`xs:float` and `xs:double` stay IEEE 754 doubles.

Arithmetic follows XPath 2.0's numeric promotion (XPath 2.0 §B.2, F&O §6.2):

| Operands | `+` `-` `*` `mod` | `div` |
|---|---|---|
| integer and integer | `xs:integer`, exact | `xs:decimal`, exact to 28 places |
| integer or decimal, both exact | `xs:decimal`, exact | `xs:decimal`, exact to 28 places |
| either one `xs:float`, `xs:double`, or untyped | `xs:double`, IEEE 754 | `xs:double`, IEEE 754 |

An untyped operand, such as an attribute or element value, is converted to
`xs:double` as XPath 2.0 specifies for arithmetic. To keep exactness, cast it:
`xs:decimal(@price) * 3`. Unary minus keeps its operand's type.

| Expression | Result |
|---|---|
| `0.1 + 0.2 = 0.3` | true |
| `string(0.1 + 0.2)` | `"0.3"` |
| `(0.1 + 0.2) instance of xs:decimal` | true |
| `(1 + 1) instance of xs:integer` | true |
| `(4 div 2) instance of xs:decimal` | true; integer division yields a decimal |
| `string(1 div 3)` | `"0.3333333333333333333333333333"`, 28 places |
| `string(123456789012345678 + 1)` | `"123456789012345679"` |
| `(1 + xs:double(1)) instance of xs:double` | true; a double operand promotes |
| `(@n + 1) instance of xs:double` | true; an untyped operand is a double |

Division or `mod` by zero with two exact operands is an evaluation error
(`FOAR0001`), as XPath 2.0 requires. With a double operand it remains an
infinity or `NaN`. A result outside the representable range (about
±7.9 × 10^28) is an evaluation error (`FOAR0002`), never a silently rounded
double.

Exact values compare exactly in `=`, `!=`, `<`, `<=`, `>`, `>=`, `eq`, `ne`, `lt`,
`le`, `gt`, `ge` and `deep-equal()` when both sides are exact. Otherwise both are
compared as doubles. `sum()`, `avg()`, `min()`, `max()`, `abs()`, `floor()`,
`ceiling()` and `round()` keep an all-exact input exact: `sum()` of integers is an `xs:integer`, and `avg()` of exact values is
an `xs:decimal`. A `to` range yields `xs:integer` items, and exact endpoints are compared and
stepped as integers, never through a double. `count()`, `position()`, `last()`,
`string-length()` and the components of a date or a duration are `xs:integer`, but
seconds are `xs:decimal`.

`round()` preserves every representable exact integer, including the largest
and smallest. An exact decimal halfway between integers rounds toward
positive infinity.

A double converts to a string as XPath 2.0 defines it: in decimal notation from
0.000001 up to, and not including, 1000000, and otherwise with an exponent. So
`string(1e6)` is `"1.0E6"`, infinity is `"INF"`, and negative zero is `"-0"`.
`value-of` prints numbers in the same way. Under XPath 1.0 they are `1000000`,
`Infinity` and `0`.

An exact value converts to a string in its canonical form: no exponent, no
trailing fractional zeros, and no decimal point when it is integral, so
`string(1.50)` is `"1.5"` and `string(2.0)` is `"2"`. Casting a double to
`xs:decimal` or `xs:integer` reads the double's shortest string, so
`xs:decimal(xs:double('0.1'))` is exactly `0.1`.

A numeric literal is exact when it fits the representation. A longer
fractional part is rounded to 28 places. An integer or decimal literal
larger in magnitude than about 7.9 × 10^28 becomes an `xs:double`.

**XPath 1.0 is unchanged.** Under the `xslt` and `xpath` bindings every
number is a double, every literal included, so `string(123456789012345678)`
is still `"123456789012345680"` there, as XPath 1.0 requires.

Casting and `castable as` themselves are unaffected by any of this, because
they still read the lexical form rather than a tracked type — lexical is the
right reading for the untyped values a schema actually inspects.

The matching constructor functions use those same conversions. They accept
zero or one item: an empty argument stays empty, one item is converted, and a
sequence of two or more items is an evaluation error. For example,
`xs:decimal('10.50')` is tagged `xs:decimal`, while
`xs:integer('10.5')` is rejected rather than rounded.

## Node comparisons

Three operators that ask about nodes rather than values:

| Operator | True when |
|---|---|
| `A is B` | Both select the **same node** — identity, not equal content |
| `A << B` | `A` precedes `B` in document order |
| `A >> B` | `A` follows `B` in document order |

`is` is the one worth knowing. Two elements with identical content are equal
by `=` and are *not* the same node:

```xml
<!-- true: some b has the same string value as some c -->
<assert test="b = c">…</assert>

<!-- true only if they are literally the same element -->
<assert test="b is c">…</assert>
```

All three take exactly one node on each side. An empty operand yields the
empty sequence, so the comparison is false. More than one node, or anything
that is not a node, is a type error — the same strictness as the value
comparisons, for the same reason.

## Value comparisons

`=` and `eq` are not spellings of the same thing, and the difference is the
most useful part of XPath 2.0 for a schema author.

| | `=` (general) | `eq` (value) |
|---|---|---|
| Operands | Any number of items | Exactly one each |
| Question asked | Does *some* pair match? | Do *these two* match? |
| Several items | Existential, so `(1, 2) = 1` is true | **Type error** |
| Empty operand | False | The empty sequence, so false |
| Mismatched types | Coerced | **Type error** |

The reason to reach for `eq` is that it *fails* where `=` quietly succeeds:

```xml
<!-- true if ANY line has qty 1, which may not be what you meant -->
<assert test="line/@qty = 1">…</assert>

<!-- an error unless there is exactly one line, which is what you meant -->
<assert test="line/@qty eq 1">…</assert>
```

### Untyped operands are cast to string, not coerced

This is the rule that surprises people, and it is deliberate. A general
comparison casts an untyped operand to the *other* operand's type. A value
comparison casts it to `xs:string` and then requires the types to match:

| Expression, where `@n` is `"1"` | Result |
|---|---|
| `@n = 1` | true — `@n` is cast to a number |
| `@n eq "1"` | true — both are strings |
| `@n eq 1` | **type error** — string against number |
| `@d eq xs:date('2020-01-01')` | **type error** — string against date |

Everything in an XML document is untyped, so comparing an attribute to a
number with `eq` is an error. That is not a limitation to work around; it is
`eq` telling you the comparison you wrote is not the one you meant. Write
`number(@n) eq 1`, or use `=`.

`a eq b eq c` is a syntax error in XPath 2.0. Here it is `(a eq b) eq c`, which
fails at evaluation.

## Dates and times

### The types

`xs:date`, `xs:dateTime` and `xs:time`, in their XML Schema lexical forms:

```
2026-08-21              a date
2026-08-21Z             a date in UTC
2026-08-21+01:00        a date at an offset
2026-08-21T10:30:00     a dateTime
2026-08-21T10:30:00.5Z  a dateTime with fractional seconds
10:30:00                a time
```

The end-of-day spelling `24:00:00` represents midnight. As an `xs:time`,
it compares equal to `00:00:00` and has hour zero. As an `xs:dateTime`,
it advances the local date by one day and keeps the supplied timezone.
For example, `2024-02-28T24:00:00+05:30` becomes
`2024-02-29T00:00:00+05:30`. Any fractional digits in the end-of-day
spelling must be zero. [XML Schema dateTime and time](https://www.w3.org/TR/xmlschema11-2/#dateTime).

A value with no timezone is compared as if it were in the **implicit
timezone**, which defaults to UTC and can be set:

```rust
let options = ValidateOptions::new().with_implicit_timezone(-5 * 60);
```

XPath 2.0 takes the implicit timezone from the evaluation context, which for
most processors means the machine's local offset. Defaulting to UTC instead
makes a validation run reproducible on any machine — the same reason the clock
is captured once and can be supplied — while leaving the choice available to a
caller who needs local semantics.

### Comparing an untyped value to a date

The point of the feature. An attribute in an XML document is untyped, so
comparing it to a date casts it to a date first, exactly as XPath 2.0
specifies for untyped atomic operands:

```xml
<assert test="xs:date(@ContractDate) &lt; current-date()">
  A contract date must be in the past.
</assert>
```

and equally, without the constructor, because the untyped operand takes its
type from the other side:

```xml
<assert test="@ContractDate &lt; current-date()">
  A contract date must be in the past.
</assert>
```

An untyped value that does not parse as the other operand's type is an
**error naming the value**, not a silently false test. A date typo should fail
loudly; that is the whole reason for checking it.

### The clock is captured once, and can be supplied

`current-date()`, `current-dateTime()` and `current-time()` must return the
same instant throughout one validation, which XPath 2.0 requires and which
also stops a rule contradicting itself halfway down a document.

The instant is therefore read **once per validation run**, not per call. And
because a validator whose result depends on the wall clock cannot be tested
or reproduced, it can be supplied:

```rust
let options = ValidateOptions::new().with_current_time(fixed_instant);
```

With no instant supplied, the system clock is read once at the start of the
run, and used on every loading pass when `document()` fetches more documents.
`wasm32-unknown-unknown` (WebAssembly in a browser) has no clock: these three
functions are an error there until an instant is supplied.

## What is not implemented

Every one of these is a **hard error naming the construct or the function**, at
schema-compile time. None of them silently does something else.

| Construct | Why not |
|---|---|
| Schema-aware types — `element(name, type)`, `schema-element()` | Needs a schema processor, which is out of scope |
| The general `xs:duration` | Only partially ordered; see above |
| `trace()` | It would need somewhere to write to, which the evaluator does not have; returning the value and writing nothing would be misleading |
| `node-name()`, `QName()` and the other functions on `xs:QName` values | This crate has no `xs:QName` values. Use `name()`, `local-name()` and `namespace-uri()`. |
| `normalize-unicode()` | Needs the Unicode normalization tables |
| `nilled()`, `idref()` | Need a schema or a DTD |
| `collection()`, `doc-available()`, `static-base-uri()`, `default-collation()`, and collation arguments | Not written. Text always compares by code point. |
| `Q{uri}name(…)`, a function named by its namespace | Only names of nodes take this form |
| `xpath31`, `xslt31` bindings | Still refused; use `allow_unknown_query_binding`. `xslt3`/`xpath3` are supported — see `spec/xpath3/` |

## Divergences: where 2.0 still behaves like 1.0

**This is the part to read.** Under a 2.0 binding, expressions still evaluate
on the XPath 1.0 engine, so constructs shared by both languages keep 1.0
semantics. For untyped XML — which is every document Schematron validates,
since the crate does no schema-aware processing — the two agree in almost
every case. They do not agree here:

| Expression | XPath 1.0, and this crate | XPath 2.0 |
|---|---|---|
| A date with no timezone | Compared in the implicit timezone, which **defaults to UTC** rather than to the machine's local offset | Compared in the processor's implicit timezone |
| `1 + 'a'` | `NaN`, so the test is false | Type error |
| `'x' div 2` | `NaN` | Type error |
| `string(a)` where `a` selects several nodes | The first node's string value | Type error |
| `a = b` on node-sets | Existential over string values | Existential over atomized values |
| `'1' = 1` | Compared as numbers, because the crate does not tell a string from an atomized node such as `data(@n)` | Type error |
| `@a = 1` where `@a` is not a number | False | Error |
| `max(('10', '9'))`, `sum(('1', '2'))` | Strings that are numbers are read as numbers | `'9'`, and a type error |
| `string(@a) = true()` | Casts the string to `xs:boolean`; one that is not a boolean is an error | Type error |

The pattern: **where XPath 2.0 raises a type error, this crate mostly
produces `NaN` or picks the first node.** Aggregates, comparisons with a
boolean or a date, and arithmetic on a date or a duration are the exceptions, and
raise an error. A schema that depends on a type
error to fail an assertion will pass here instead.

If that matters to you, do not declare `xslt2`.

## Regular expressions

`matches()`, `replace()`, and `tokenize()` use the `regex` crate, whose syntax is close to
but not identical with the XML Schema regular expressions XPath 2.0
specifies.

Supported: character classes (including XML Schema character-class subtraction
such as `[a-z-[aeiou]]`), quantifiers, alternation, groups (`(…)`, and `(?:…)`
under either binding), anchors, `\d \w \s` and their negations, the
single-character escapes of XML Schema and `\$`, and the general categories of
Unicode via `\p{…}` and `\P{…}`.

- Outside a character class, `.` excludes carriage return and line feed,
  unless the `s` flag is set. An escaped dot matches a literal dot.
- `\s` and `\S` match or exclude only the four XML whitespace characters `#x20`,
  `#x09`, `#x0A`, and `#x0D`.
- `\w` is every character except punctuation, separators and "other"
  (`\p{P}`, `\p{Z}`, `\p{C}`), as XML Schema defines it. So it does **not** match
  `_`, which most other languages include, and it does match symbols such as `+`.
  Write `[\w_]` to accept an underscore.

Not supported, and an error rather than a wrong match:

- backreferences (`\1`), which XPath has and the `regex` crate does not;
- the XML Schema shorthands `\i` and `\c`;
- Unicode blocks such as `\p{IsGreek}`. Rust would match the *script* of that
  name instead;
- anything only Rust defines: inline flags `(?i)`, named groups, `\b`, `\A`, `\z`,
  `\x41`, a quantifier with no minimum such as `{,3}`, script names in `\p{…}`, and
  an escape XML Schema does not list, such as `\/`.

An unescaped `]` or `}` outside a character class is accepted as itself, which
XML Schema does not allow.

A **literal** pattern that does not compile is an error when the schema loads,
naming the pattern — the schema fails before it touches a document. A pattern
computed at runtime, as in `matches(@x, @pattern)`, cannot be checked that
early and is validated when it is evaluated. Either way it is an error, never
a silently false test.

An invalid pattern raises `FORX0002`, and an unknown flag raises `FORX0001`.
For `replace()` and `tokenize()`, a pattern that matches the empty string
with the supplied flags raises `FORX0003` at evaluation time. For example,
`matches('', 'a*')` returns true, and `tokenize('abc', 'a*')` raises the error.

With a valid separator, `tokenize()` returns an empty sequence for an empty
string or empty sequence input. In a nonempty input, leading, trailing, and
adjacent separators each leave empty tokens. For example, splitting
`',a,,'` on commas yields `('', 'a', '', '')`. [XPath 2.0 Functions and Operators, fn:tokenize](https://www.w3.org/TR/2010/REC-xpath-functions-20101214/#func-tokenize).

In a `replace()` replacement, `$0` inserts the whole match and `$1` onward
insert numbered captures. If the pattern has two groups, `$23` inserts group
2 followed by the literal digit 3. A missing single-digit group or a group
that did not participate inserts the empty string. Use `\$` for a literal
dollar and `\\` for a literal backslash. An invalid escape or a dollar
without a following ASCII digit raises `FORX0004` even when the input has
no match. [XPath 2.0 Functions and Operators, fn:replace](https://www.w3.org/TR/2010/REC-xpath-functions-20101214/#func-replace).

## Using it

```xml
<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
  <pattern>
    <rule context="invoice">
      <assert test="matches(@id, '^INV-[0-9]{4}$')">
        An invoice id must look like INV-0000.
      </assert>
      <assert test="if (@type = 'credit') then total &lt; 0 else total &gt;= 0">
        A credit note must have a negative total.
      </assert>
    </rule>
  </pattern>
</schema>
```

No feature flag and no option: declaring the binding is what enables it.
