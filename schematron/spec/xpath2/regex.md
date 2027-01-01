# Regular expressions

Part of the [XPath 2.0 support](index.md) specification, and the same under 3.0.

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

Only the input of the three functions may be empty. An empty pattern,
replacement or flags argument, as in `matches(@v, @pattern)` on an element with
no `pattern`, raises `XPTY0004`.

The `i` flag folds letters and leaves `\p{…}` and `\P{…}` alone, as F&O
requires: `matches('abc', '^\p{Lu}+$', 'i')` is false. In a class the letters
fold and the categories do not, and a negation or subtraction applies after the
folding: `[^\p{Lu}a]` with `i` matches neither `a` nor `A`. Case here is
Unicode simple case folding. F&O's definition also makes the dotless `ı` a case
of `i`, through their shared uppercase `I`; this crate does not.

Under the `m` flag, no line starts after a newline that ends the input, so
`matches(@v, '^$', 'm')` is false for a value of one line and a final newline.
One contrived pattern differs: `\n^`, which consumes that final newline and
then asks for the start of a line, matches here and not under XPath 2.0.

A pattern may compile to at most 32 MiB, which admits `^\w{1,1000}$`. A larger
one is a `FORX0002` error naming the limit.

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
