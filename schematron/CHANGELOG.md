# Changelog

Releases of the `schematron` crate. Earlier entries than 0.4.0 are in the
git history; this file starts where the first output-affecting change did.

## 0.29.1 - 2027-01-01

- **Behaviour change:** `schematron` with no arguments prints the help and
  exits 0, where it reported a usage error and exited 2. Installers, including
  winget's validation, run the bare command to check that it starts.

## 0.29.0 - 2027-01-01

Fixes from the [2026-12-31 audit](../docs/audits/2026-12-31.md). **Several of
these change validation results, or stop a schema from compiling.**

Schemas that could report a clean result for an invalid document:

- `current()` in a rule `context` or `key/@match` is now a schema error. It was
  the document root there, so a context such as `r[current()/@n = '1']` matched
  nothing. Write `r[@n = '1']`.
- **Breaking:** binding one variable name twice within a rule is now a schema
  error, counting the bindings that `extends` brings in. The last binding was
  used by every assertion. A base rule's `let` can now use a variable bound
  before the `extends`.
- **Breaking:** an assertion that reads a name which an `extends` below it binds
  is now a schema error. It was given the extended rule's value, where ISO means
  the outer variable.
- Under `xslt2` and `xslt3`, `matches()`, `replace()` and `tokenize()` stop with
  `XPTY0004` when the pattern, flags or replacement is an empty sequence.
  `matches(@v, @pattern)` was true without `@pattern`.

Report size:

- **Breaking:** a report may now hold 256 MiB at most. A run that would make a
  larger one fails with `Error::ReportTooLarge`, and the command exits 3.
  Raise it with `ValidateOptions::with_max_report_bytes` or
  `--max-report-size`.

Other changes under `xslt2` and `xslt3`:

- With the `i` flag, `\p{…}` and `\P{…}` no longer ignore case.
- `deep-equal()` no longer joins text split by a comment or processing
  instruction.
- With the `m` flag, `^` no longer matches after a final newline.
- A fractional bound of `to` is an error. It was truncated.
- `sum()` accepts a second argument, the value for an empty sequence.
- The compiled size limit for a regular expression is 32 MiB, up from 10.
- `current-date()`, `current-dateTime()` and `current-time()` use the implicit
  timezone set with `with_implicit_timezone`.

Parsing, limits and the command line:

- A malformed `DOCTYPE`, including a lowercase `<!doctype>`, is rejected.
- A parse error in a file loaded by `document()`, `@documents` or an include
  names that file.
- A large external document no longer overflows the stack. Namespace URIs use
  less memory, and schema and phase variables run under the work limit. The
  include limit no longer counts the schema's own nodes.
- A failed write no longer replaces an earlier exit code 3 or 4 with 2.
  `--max-failures 0` is a usage error (exit 2).

Distribution:

- Releases no longer include shell or PowerShell installers, which could not
  download the release archives.
- APT packages are built from the released static binaries. The published
  0.28.0 packages are linked against glibc 2.30 or newer and are not replaced.

## 0.28.0 - 2026-12-29

- **Breaking:** `cargo install schematron` no longer installs the command. Use
  `cargo install schematron-cli`; the command is still named `schematron`.
- **Breaking:** no feature of `schematron` is on by default. Add
  `features = ["serde"]` for serialization and `Report::to_json`, or `"cli"`
  for `schematron::cli`. The new `full` feature turns on `serde`, `cli` and
  `fake`.
- **Breaking:** `SvrlOptions` and `TextOptions` are now `#[non_exhaustive]`.
  Build them with `SvrlOptions::new()`, `SvrlOptions::findings_only()`,
  `TextOptions::new()`, or `TextOptions::verbose()` and the `with_*` methods
  rather than struct literals.
- Raised the MSRV to Rust 1.99 (current stable 1.101 minus two).
- `--portability` now warns when `following::` starts at an attribute
  matched by a rule, including in predicates, inline messages, and XPath
  2.0/3.0 expression steps.
- `schematron fake` can now place text before, between and after child
  elements. It can generate values for `matches()` with constant or
  computed patterns and flags. It reuses the validator's `id()` and
  `key()` indexes to fill references, including a single path inside
  `concat()`, and can copy values from documents loaded by `document()`.
- Keeping the best generated document no longer reads its external
  files a second time. Repairs and subtree copies now respect the initial
  limit of 200 elements beneath the root.
- `schematron fake` reports an unknown phase with exit code 3 even if
  the schema names no element to generate.
- The repository is now one Cargo workspace with a single lockfile.
  `schematron-cli` repeats the release profile, so `cargo install` of it keeps
  overflow checks.

## 0.27.0 - 2026-12-27

- Fixed false validation successes near midnight. XPath now keeps decimal
  seconds through time parsing, comparisons and date arithmetic.
- Comparing dates outside the supported instant range now raises an
  evaluation error. This also applies to functions that compare dates.
- Bundle export now requires a new destination directory and preserves
  existing files and links.
- The CLI keeps an earlier document error (exit 4) when validation stops
  at an unknown phase (exit 3).
- Titles retain mixed content. The new `title_content` field on `SchemaModel`
  and `Pattern` requires updating exhaustive struct literals. The existing
  `title` field still provides plain text. Invalid XPath in titles and
  paragraphs now fails schema compilation.
- `Schema::validate_with_pattern_indices` identifies the source pattern for
  each run. Fake data generation uses it to track unnamed external patterns
  separately and avoid false warnings about unfired rules.
- Container release checks now verify source revision, embedded lockfile,
  registry digests, scan coverage and invoice report contents.

## 0.26.1 - 2026-12-26

Validation behavior, the library API, and CLI options are unchanged from
0.26.0.

- Added rootless Podman `FROM scratch` static musl container packaging
  (`Containerfile`, `.containerignore`, `bin/container`, reproducible
  online/offline builds, Trivy `Cargo.lock` scanning, CycloneDX 1.5 SBOM,
  SLSA v1.0 provenance, OpenSSH Ed25519 signing, and loopback `zot` OCI
  registry verification) with native Linux rootless user-namespace fixes.
- Updated repository documentation, agent skills, `llms.txt`/`llms.json`, and
  the companion website for Podman container usage and `0.26.1`.

## 0.26.0 - 2026-12-25

These fixes can change validation results under `xslt2` and `xslt3`.

- A path such as `(i,i)/string()` now visits every input in sequence order.
  A step returning nodes still removes duplicates and sorts in document order.
  Filters in XPath 3.0 simple maps also work on atomic values.
- An empty `sum()` returns integer zero. Exact `min()` and `max()` keep the
  selected value's type. Large positive rounding precisions preserve the value.
- Day-time duration totals use the precision and range of `xs:decimal`, so a
  nanosecond survives addition to 365 days. Totals outside that range fail.
- In regular expressions, `.` excludes CR and LF unless the `s` flag is set.
- Comparing two sequences of strings with `<`, `<=`, `>` or `>=` takes
  linear time, including after `data()`.
- `fake` validates with each output file's path, rejects a zero count and
  distinguishes rules with the same context in different patterns when
  reporting coverage and resolving variables.

## 0.25.0 - 2026-12-24

A new comparison with Saxon-HE evaluates thousands of generated XPath 2.0 and 3.0
expressions in both. **The first three changes can change the result of an existing
schema.** They affect only `xslt2` and `xslt3` schemas.

- **`<`, `<=`, `>` and `>=` between two texts, such as two attributes, compare them
  as text**, as XPath 2.0 requires. They were converted to numbers, so
  `@start <= @end` was false for every pair of dates: an `assert` failed on valid
  documents, and a `report` never fired. **Check tests that compare two numeric
  attributes**: `@min <= @max` is now false for 9 and 10. Write
  `number(@min) <= number(@max)`. A comparison with a number, such as
  `@qty > 0`, is numeric as before.
- **Large and small doubles print as XPath 2.0 defines**: `1.0E6` from a million
  up, `INF` and `-0`. They printed as `1000000`, `Infinity` and `0`. Integers and
  decimals print as before.
- **`count()`, `position()`, `last()`, `string-length()` and functions such as
  `year-from-date()` give an `xs:integer`**, and `seconds-from-…()` an
  `xs:decimal`. They gave an `xs:double`, so `count(a) div 3` had fewer digits.
- **New syntax**: a path step can be an expression, as in `line/name()`,
  `a/(b | c)` and `sum(line/(@qty * @price))`. Comments `(: … :)`, `*:name`, numbers
  such as `1e3`, a `+` before a value, and predicates after `..` also work.
- **`fn:` and `xsd:` prefixes work**: `fn:exists(a)`, and `xsd:date(@d)` where the
  schema declares `xsd`. They were unknown functions.
- **New XPath 2.0 functions**: `compare`, `codepoint-equal`,
  `string-to-codepoints`, `codepoints-to-string`, `round-half-to-even`,
  `encode-for-uri`, `iri-to-uri`, `escape-html-uri`, `root`, `base-uri`,
  `document-uri`, `doc`, `dateTime`, `error`, `lang` with a node, and
  constructors for the types derived from `xs:integer`.
- **New XPath 3.0 functions**: `head`, `tail`, `has-children`, `innermost`,
  `outermost`, `round` with a number of places, and `string-join` without a
  separator. `generate-id` works under every binding.
- A standard function that this crate does not have is named as such, where the
  error said that it is unknown.

- `schematron fake` without `--seed` takes a random seed and prints it on standard
  error, as in `note: repeat this run with --seed 6011706257012083342`. The seed
  came from the clock and was not shown, so a run could not be repeated. The
  documents for a given `--seed` are the same as before.

## 0.24.1 - 2026-12-23

- A document in an encoding other than UTF-8 or UTF-16, such as `ISO-8859-1`, is
  refused with an error that names the encoding. Without `--stream` it said only
  that the bytes were not UTF-8.
- `quick-xml` is updated to 0.43. The crate already refused the documents that
  this version newly refuses, so the same documents parse. Some XML error messages
  say "ill-formed XML" instead of "ill-formed document".

## 0.24.0 - 2026-12-23

More fixes from the 2026-12-22 audit. **The first ten can change the result of
an existing schema, or stop one from compiling.** The first seven of those affect
only `xslt2` and `xslt3` schemas.

- **`sum()`, `avg()`, `min()` and `max()` refuse a value that is not a number**,
  such as an empty attribute, with an error that names it. They gave `NaN`. To
  skip such values, write `sum(@qty[. castable as xs:double])`. `min()` and
  `max()` now also work on strings, booleans, dates and times, and all four work
  on durations.
- **Arithmetic on a missing value gives nothing instead of `NaN`**, so
  `(@missing + 1) != 5` is false. It was true. `-`, `abs()`, `floor()`,
  `ceiling()` and `round()` do the same.
- **Atomized values compare with numbers as numbers**: `data(@n) = 1` is true for
  `n="1.0"`. `1e3`, `+5` and `INF` are read as numbers, and
  `number(xs:boolean('true'))` is 1.
- **`\w` no longer matches `_` in regular expressions**, and matches symbols
  such as `+`, as XML Schema defines it. `\W` is the reverse. Write `[\w_]` to
  accept an underscore.
- **Regular expression syntax that only Rust defines is an error**: `(?i)`, named
  groups, `\b`, `\x41`, `{,3}`, script names such as `\p{Greek}`, and escapes
  XML Schema does not list, such as `\/`. `\p{IsGreek}` is refused too: it names
  a block, and matched the script.
- **Arithmetic on a date or a duration that has no meaning is an error**, as in
  `xs:date(@d) * 2` or `round()` of a duration. It gave `NaN`.
- **Seconds are decimals, and dates and times cast to each other.** `PT0.1S` plus
  `PT0.2S` equals `PT0.3S`. A dateTime casts to a date or a time, and a date to a
  dateTime, as in `xs:date(xs:dateTime(@t))`; `castable as` said they could not. A
  no-break space around a date makes it invalid, and `element(p:*)` is a syntax
  error instead of matching nothing.
- **A schema whose patterns are all abstract is refused.** It checked nothing and
  passed every document. `--lint` reports an abstract pattern that nothing uses.
- **Two more mistakes in a schema are refused**: a `<param>` name given twice, of
  which the last won, and a syntax error in an abstract rule that nothing extends.
- **`href` is read as a URI reference**: `my%20rules.sch` is the file
  `my rules.sch`. For a file whose name holds `%20` itself, write `%2520`. This
  applies to `include`, `extends`, `pattern/@documents` and `document()`.
- **With several documents, one that cannot be checked no longer stops the
  command.** The others are still validated and reported, and the exit code is the
  highest that applies: 4, then 3, then 1. Messages name the document.
- `union`, `intersect`, `except` and `idiv` work under `xslt2` and `xslt3`.
  They were syntax errors. `BinaryOp` has three new variants.
- `--flag` says on standard error how many failed assertions it left out because
  they have no flag. `--flag error` can exit 0 when one of those fails.
- `<extends rule="…"/>` finds an abstract rule in another pattern. `<p>` is
  allowed in a rule, and text in `<active>`. `schema::Rule` has a new
  `paragraphs` field.
- The limit of 100,000 items copied from abstract rules now covers the whole
  schema, and counts copies of abstract patterns. It restarted for each rule,
  so a schema of a few kilobytes could use close to a gigabyte. The text that
  abstractions and includes copy is limited too, to 16 MiB and 64 MiB.
- `schematron fake` satisfies more schemas: those that cast a value, as in
  `xs:date(@d)`, which ended in exit code 3, and those with contexts such as
  `line/@qty` and `Q{uri}name`. When every attempt raises an error, the exit
  code is 1. It also follows `let` variables, `some` and `every`, and rules on
  `/`, which it could not build a document for. The same seed gives a different
  document than before for some schemas.
- An included library is read and parsed once, not once for each fragment.
- An XML error is reported at its own line and column: an illegal character where
  it stands, and an attribute's error at the attribute. Both were given the start
  of the text or element around them, and `--stream` gave its end. Columns count
  characters, not bytes, and text that is not valid UTF-8 has a position too.
- `DirectoryResolver` gives one message for a missing file and a refused one. The
  two messages told which files exist outside its root.
- Validation works on `wasm32-unknown-unknown`, WebAssembly in a browser. Every
  run panicked there, because it read the system clock. `current-date()` and its
  companions need `ValidateOptions::with_current_time` on that target.
- The command no longer panics when nothing reads its standard error, nor
  `schematron fake` on a very large `string-length()` limit.
- Three kinds of XPath operation take linear time over a document instead of quadratic:
  `id()`; a step with a number as its first predicate, such as
  `following-sibling::*[1]`; and comparing two node-sets with `=`, `!=`, `<` or `>`.
  Evaluating `id(@ref)` on each of 4,000 elements is over 200 times faster.
- Validating many `pattern/@documents` targets, and parsing XML that declares
  the same namespaces at every level, take linear time instead of quadratic. A
  target named more than once is loaded once.

## 0.23.0 - 2026-12-23

Fixes from the 2026-12-22 audit. **Three of these can change the result of an
existing schema.**

- **`@a = true()` now reads the attribute under `xslt2` and `xslt3`.** It asked
  only whether `@a` exists, so `<assert test="@approved = true()">` passed for
  `approved="false"`. A value that is not a boolean is now an evaluation error.
  `xslt` (XPath 1.0) schemas are unchanged. To test for existence, write
  `exists(@a)`.
- **`castable as xs:byte` and the other types derived from `xs:integer` check
  the range**, so `'300' castable as xs:byte` is false. `instance of` and
  `treat as` refuse those types when the schema compiles, as does any type
  operator given a type this crate does not support or an undeclared prefix.
- **XML whose attributes are not separated by white space is refused**, as in
  `<a b='1'c='2'/>`, in documents and schemas, streamed or not.
- Chained includes and long chains of closures return an error. Both could
  overflow the stack and abort the process.
- A cast to `xs:boolean` no longer trims characters that are not XML white
  space, such as U+00A0.
- The links in the README work on crates.io.

## 0.22.0 - 2026-12-22

- **The implementation moved to the new `schematron-core` crate.**
  `schematron` is now a thin wrapper that re-exports it under the same paths,
  so `use schematron::…` code needs no change. Features: `serde` and `cli`
  (both default, as before) and `fake`.
- **New: `schematron fake`** writes XML documents that satisfy a schema,
  through the new `schematron-fake` crate (`schematron::fake` with the
  `fake` feature).
- The command line lives in the new `schematron-cli` crate.
  `cargo install schematron` still installs the `schematron` command.
- Now also installable with Homebrew.
- **Fixes a wrong-document read introduced in 0.21.3.** `document()` and
  `pattern/@documents` could return the instance in place of another file of
  the same spelling: a path with `..` after a symlink, or a relative instance
  path under a `DirectoryResolver` whose root holds a file of that name.

## 0.21.4 - 2026-12-20

- Updated locked dependencies (`serde` 1.0.230, `indexmap` 2.15.0) and
  synchronized repository and agent skill documentation. No public API or
  validation behavior changes.

## 0.21.3 - 2026-12-15

- `tokenize()`, `data()` and `distinct-values()` enforce the documented
  sequence-item (`1,000,000`) and sequence string-byte (`128 MiB`) limits
  incrementally before materializing oversized sequences, and the remaining
  sequence-returning built-ins check the item limit on oversized node-sets.
- Passing a function item to `distinct-values()` includes the `FOTY0013`
  error code, matching the other atomizing built-ins.
- A primary document opened through `..` segments, a `file://` URI, or a
  relative base URI under `DirectoryResolver` keeps its node identity when
  referenced by `document()` or `pattern/@documents`.

## 0.21.2 - 2026-12-15

- A file opened through a redundant `./` path segment keeps its node identity
  when referenced by `document()` or `pattern/@documents`. A pattern target
  no longer reuses an unrelated external document when the resolver supplies
  no identity or returns different text under the same name.
- UTF-16 input with a second byte-order mark is rejected. The extra mark
  could hide a mismatched encoding declaration.
- The portability warning for a shadowed variable now explains that rejection
  depends on the version of libxslt.

## 0.21.1 - 2026-12-10

- **Windows: `document()` on the instance's own file reuses its root.** A
  document opened with `Document::from_path` kept backslashes in its base
  URI while the resolver spells paths with forward slashes, so 0.21.0 loaded
  the instance a second time on Windows (`document('in.xml')/r is /r` was
  false). Both spellings now compare equal.
- The differential tests fetch the reference implementation at a pinned
  commit, and accept a case that some libxslt releases can run.

## 0.21.0 - 2026-12-10

Fixes from the 2026-12-07 audit and the review of 0.20.0. Some schemas and
documents that 0.20.0 accepted, or answered wrongly, are now rejected or
answered differently, so check yours against it. The public API only gains
items.

### Behaviour that changes

- **XML encoding declarations are checked.** A declared `encoding` must match
  the bytes: UTF-8 without a byte-order mark, or UTF-16 with one. Any other
  encoding, such as `ISO-8859-1`, is a parse error rather than being read as
  UTF-8.
- **Regular expressions follow XML Schema more closely.** Character-class
  subtraction (`[a-z-[aeiou]]`) works, `\s` and `\S` mean the four XML
  whitespace characters only, and an empty class, an unescaped `[` inside a
  class, or `\s` as a range endpoint is `FORX0002`.
- `function-lookup#2` counts as a possible call to `document()`, so the file
  it names is loaded rather than read as empty.
- An operator keyword after a wildcard is an operator: `* and @id` and
  `* * 2` compile.
- `max_failures` is honoured before a later pattern's missing document is
  discovered, instead of that document being reported as an error.
- Dates, times and durations keep fractions of a second below a microsecond
  when compared, subtracted, added to, printed and deduplicated.
- Under the simple map operator `!`, a path from the root, an axis step, `id()`
  and `key()` need the context item to be a node (`XPTY0020`, `XPTY0004`,
  `XTDE1270`). They read the rule's document before.
- A function item passed to an operation that atomizes it (`contains()`,
  `string-join()`, unary minus, arithmetic, `to`, `pattern/@documents` and
  the other built-in functions) is `FOTY0013`, not an empty string.
- `to` ranges compare exact endpoints before narrowing, so a descending
  range beyond the 64-bit integer range is empty, not one item.
- XPath names and abstract-pattern parameter names follow the XML name
  productions, including non-ASCII names and prefixed parameter names.
- The lint no longer reports a key as unused when it is looked up through
  `function-lookup` or `key#2`.
- An unknown Schematron element inside `diagnostics`, `properties`, `title`
  (other than `dir`) or an element that takes no children (`ns`, `key`,
  `let` with `@value`, `active`, `param`, `extends`, `value-of`, `name`) is
  a schema error.
- Under XPath 2.0 and later, a doubled quote inside a string literal (`'It''s'`)
  stands for one quote. Under XPath 1.0 it is a schema error.
- Duplicate inline function parameter names are `XQST0039`.
- In a general comparison with a duration, a node is read as a duration of the
  same kind, and any other type is `XPTY0004`.
- `for`, `some`, `every` and `let` take several comma-separated bindings.
- Streaming accepts a UTF-8 byte-order mark split across reads, and refuses a
  duplicate one, as whole-document parsing does.
- `insert-before()`, `data()` and `fold-left()`/`fold-right()` are held to
  the sequence item and string limits.
- Streaming shares one work allowance per pattern between the document
  element and the records.
- A document loaded by `document()` or `pattern/@documents` that is the
  instance itself, or one already loaded, shares its root instead of being
  copied.

### Added

- `TextOptions::with_fired_rules` and `TextOptions::with_diagnostics`, so
  every `TextOptions` field, like every `SvrlOptions` field, has a builder.

## 0.20.0 - 2026-12-05

Fixes from the 2026-12-03 audit, and resource limits left open by the
2026-11-30 audit. Some schemas and documents that 0.19.0 accepted, or answered
wrongly, are now rejected or answered differently, so check yours against it.
The public API only gains items.

### Resource limits

New errors for input that could exhaust memory or time. See Limits in
`spec/conformance/`.

- A document with more than 1,000,000 namespace nodes plus one per byte is a
  parse error. `xml::MAX_NAMESPACE_NODES` is the fixed part.
- An expression that places more than 128 MiB of strings into sequences is an
  error.
- A pattern that asks for more than 100,000,000 items of XPath work, plus
  10,000 for each node of the document, is an error.

### Behaviour that changes

- **Stricter XML.** Names that are not XML names (`<1invoice/>`, a prefix or a
  processing-instruction target starting with a digit), literal characters XML
  forbids and a malformed XML declaration are parse errors in both readers.
- `min()`, `max()` and `avg()` of nothing are the empty sequence, not NaN, so
  `exists(avg(@amount))` is false where `@amount` is absent.
- The regular expression flag `x` follows XPath: `#` is literal and whitespace
  inside a character class is kept.
- Two abstract rules or abstract patterns with one `@id` are a schema error.
  The earlier declaration was silently dropped.
- An element that Schematron does not define, inside a message, is a schema
  error. It was skipped, with the value it was meant to insert.
- General comparisons of durations (`=`, `>` and the others) agree with `eq`,
  `gt` and the others.
- `to` ranges keep integer endpoints beyond 2^53 exact.
- In a `pattern/@documents` pattern, a retained node of the instance resolves
  `document(uri, node)` against the instance and finds its own keys.
- Two requests for one external document give one root, so `count()` of their
  union is 1.
- A missing document named only in a branch that is not taken no longer stops
  validation.

### Faster

- A repeated expression is parsed once. Compiling 8,000 identical assertions
  went from 54 ms to 15 ms on the maintainer's Mac.

## 0.19.0 - 2026-12-03

A hardening release from a full audit. The public API only gains items, but
some input that 0.18.0 accepted, or answered wrongly, is now rejected or
answered differently, so check your schemas and documents against it.

### Behaviour that changes

- **Stricter XML.** Illegal character references (`&#0;`, other control
  characters, `&#xFFFE;`), unescaped `<` in attribute values, `]]>` in text,
  empty or `xml` processing-instruction targets, a misplaced XML declaration,
  a second DOCTYPE, empty or malformed qualified names, and reserved or
  unbinding namespace declarations are parse errors.
- **Stricter schemas.** Duplicate `phase`, `diagnostic` or `property` ids,
  conflicting `ns` prefixes, empty parameter names, and exponential `extends`
  or include expansion are rejected.
- **Corrected results under XPath 2.0 and 3.0.** Sequences now work in
  general comparisons (`NaN` no longer equals `NaN`), predicates, paths,
  unions, `document()`, `pattern/@documents`, `@subject` and `name/@path`.
  `if` no longer swallows a following comma, unary `-` binds tighter than the
  type operators, context functions see the item inside `!`, and dates, times
  and `dateTime`s no longer compare with one another.
- **`--max-failures 0` is rejected** (`Error::InvalidOption`). With
  `--stream` it reported an invalid document as valid.
- **`document()` and `pattern/@documents`.** Schema and phase variables are
  visible in `@documents`, targets keep their own base URI, `key()` stays
  within the current document, and `function-lookup('document', 1)` loads.
- **CLI.** Combining schema-only flags with each other or with documents is a
  usage error. `--list-phases` and `--explain` honour `-o` and `-q`.
- **SVRL** escapes carriage returns, so they survive a round trip.

### Security and robustness

- XPath 3.0 recursive inline functions, huge `to` bounds, and string or
  sequence doubling now stop at a limit instead of overflowing the stack,
  looping or exhausting memory.
- Namespace-heavy XML and long streams no longer cost quadratic time or
  unbounded memory.
- `HTTP://` is refused like `http://`, and relative includes inside a
  `file://` schema resolve.

### Added

- `DirectoryResolver`, which confines file access to one directory. Use it for
  untrusted schemas or documents; the default `FileResolver` can read any
  local file they name.

## 0.18.0 - 2026-11-27

- **Operator chains of any length compile.** A chain of more than 32 operands,
  such as a 33-way `@x = 'a' or @x = 'b' or …` or a 40-term sum, was refused as
  "nested deeper than the limit of 32". The limit was a guard against a stack
  overflow (found by fuzzing) in code that recurses once per level of a tree as
  deep as the chain was long. No such tree is built any more. `or`, `and`, `|` and
  `||` are associative, so a chain is grouped as a balanced tree about log2(n)
  deep, with the operands in the same order and the same short-circuiting.
  Every other operator (`+`, `-`, `*`, `div`, `mod`, the comparisons, `!`) is held
  as one flat `Expr::Chain` and folded from the left in a loop, so
  floating-point results and `a = b = c` are exactly what they were. A chain now
  costs a constant number of levels plus the nesting inside its operands.
  Public API: `Expr` gains an `Expr::Chain` variant (`Expr` is
  `#[non_exhaustive]`). A union of operands that are not node-sets now reports a
  different pair of types in its error.
- **Exact `xs:integer` and `xs:decimal` under XPath 2.0 and 3.0** (issue #28).
  These two types now hold an exact decimal (28 digits, via the new
  `rust_decimal` dependency) beside the nearest double. Arithmetic follows XPath
  2.0's numeric promotion: `0.1 + 0.2 = 0.3`, `1 + 1` is an `xs:integer`,
  `4 div 2` is an `xs:decimal`, and `string(123456789012345678 + 1)` is exact.
  Comparisons, `sum`/`avg`/`min`/`max`, `abs`/`floor`/`ceiling`/`round`, `to`
  ranges (now `xs:integer`), and number-to-string conversion follow suit. Exact
  division or `mod` by zero is now the error `FOAR0001` rather than an infinity,
  and exact overflow is `FOAR0002`. `xs:decimal('1e3')`, which is not a decimal
  literal, and values too large to hold exactly are refused. XPath 1.0 bindings
  are unchanged. Breaking for 0.x: `NumericType::Integer` and
  `NumericType::Decimal` now carry a `Decimal`, which `schematron::xpath`
  re-exports.
- **`--flag` with `--max-failures` no longer passes invalid documents.** The cap
  counted every failed assertion before `--flag` filtered the report, so an
  earlier warning could use it up and the CLI printed `no findings` and exited 0
  despite a failing error assertion. The new `ValidateOptions::failure_flags`
  (`with_failure_flags`) limits what counts toward the cap, and the CLI sets it
  from `--flag`.
- **Schema-level variables are no longer re-read from `pattern/@documents`
  targets.** A schema- or phase-level `let` bound to nodes of the instance was
  read as the nodes at the same positions in the external document, so a
  cross-document assertion could pass using the wrong value. Each target is now
  merged beside the instance, as `document()` already did, and rules, `/`,
  `key()` and locations are scoped to the target.
- **XML 1.0 conformance in both readers.** A repeated attribute name, or two
  attributes with the same namespace and local name, is now a parse error (exit
  4 from the CLI). Literal CR LF and lone CR become LF (§2.11), and literal tab,
  CR and LF in attribute values become spaces (§3.3.3). Character references
  keep their characters. Findings on such documents can change. They now match
  other XML processors.
- **Processing-instruction locations name the target.** `<?a?><?b?>` gave both
  PIs the location `processing-instruction()[1]`. They are now
  `processing-instruction('a')[1]` and `processing-instruction('b')[1]`. This
  is an output change for SVRL, JSON and text reports on PIs.
- **The simple map operator sets the context position and size.**
  `(10, 20, 30) ! position()` was `(1, 1, 1)` and `last()` was always `1`. Each
  item now has its position in the sequence and the sequence's length, per
  XPath 3.0 §3.14. Found by mutation testing.
- **XPath syntax errors show an excerpt of a long expression.** The message
  shows at most 60 characters either side of the error, with `…` marking each
  cut, so a 200 KB expression no longer floods the terminal.
  `Error::XPathSyntax::expression` still holds the whole source.
- **`-f svrl` and `-f json` refuse several documents.** Two inputs were written as
  two concatenated reports, which no XML or JSON reader accepts. This is now a
  usage error (exit 2). Run once per document, or use text output or `--quiet`.
- **License change.** CC-BY-NC-SA-4.0 replaced by CC-BY-SA-4.0 in the license
  options; the other six licenses are unchanged.
- **Invalid options are refused** (RCA-IN-4). A supplied `implicit_timezone` outside
  -840..=840 minutes or a non-finite `current_time` now makes `validate_with` and
  `validate_streaming` return the new `Error::InvalidOption` before any work; only
  an absent option takes its documented default (UTC, the system clock).
- **Checked arithmetic** (`spec/rust-checked-arithmetic`). No `saturating_*`, no
  unchecked numeric `as`, and no panicking operator on the date and duration
  figures. Breaking for 0.x: `add_months`, `add_seconds`, `adjust_to_timezone`
  and `from_unix_seconds` return `Option<Temporal>`, and `Temporal::to_seconds`
  and `to_seconds_in` return `Option<f64>`, where the date is too far from the
  epoch to be an exact `f64` (it was a wrapped or panicking day count). A
  duration with a fractional or overflowing year or month count is now rejected
  by `Duration::parse` rather than truncated. A timezone designator that splits
  a multibyte character is malformed, no longer a panic. `insert-before()` with a
  `NaN` position is an error. A scale in `xs:double` formatting that cannot be
  expanded keeps its exponential form. `[profile.release]` turns on
  `overflow-checks`.

## 0.17.1

- Add the XPath 2.0 atomic constructors `xs:string()`, `xs:boolean()`,
  `xs:integer()`, `xs:decimal()`, `xs:float()`, and `xs:double()`, using the
  same lexical conversions and numeric type tags as `cast as`.
- Exercise every function and merged executable source region in the complete
  all-feature test suite, and enforce exact source coverage in CI.

## 0.17.0

- **MSRV raised to 1.98** (current stable 1.100 minus two, up from 1.96).
  This is a breaking change for 0.x, hence the minor bump. Verified with
  `cargo +1.98 test --all-features`. Dependencies refreshed; no behavior change.

## 0.16.1

Maintenance release; no behavior change. Dependencies refreshed
(`clap` 4.6.7, `thiserror` 2.0.21, and the fuzz crate's `arbitrary` 1.5), and
`clippy::assert_is_empty` is allowed crate-wide so the `-D warnings` gate
passes on current toolchains.

## 0.16.0

### Added

- **Streaming validation.** `Schema::validate_streaming` and the CLI's
  `--stream` validate one repeating record at a time — the document
  element's direct children, e.g. `<order>` under `<orders>` — parsed,
  matched, fired, and discarded before the next is parsed, so peak memory
  stays bounded by a thin ancestor chain plus one record instead of
  growing with the document. Only for a schema whose active patterns are
  provably local to one record's own subtree: any `<key>`, `key()`,
  `id()`, `document()`, `following::`/`preceding::`/`following-sibling::`
  anywhere in any expression, or a schema-, phase-, or pattern-scoped
  `<let>` (each evaluated once against the document root, before any
  record exists, even one using only safe axes), refuses streaming by
  name rather than approximating it — a silent fallback to full
  materialization could exhaust the memory someone specifically asked to
  avoid using. `--stream` cannot be combined with `--parallel`, for the
  same reason. See `spec/streaming/`.
  - The arena (`Document`, `src/xml/document.rs`) needed no redesign for
    this: `NodeId` stays a plain index, and each record is parsed into
    the same arena slot the previous one occupied, truncated back to the
    skeleton before the next record starts. Verified with a counting
    global allocator, not assumed: live bytes at the end of a run are
    identical at 10,000, 100,000, and 1,000,000 records — see
    `spec/testing/`'s benchmarks section for what a first, more naive
    memory check got wrong (resident set, not live bytes) and why.
  - `Document::finalize_subtree` — already load-bearing for
    `document()`'s cross-document merge — is reused unchanged per record;
    the one correctness trap this found is that a record's own
    `sibling_position` needs the *true* cumulative count, not "1st of 1,"
    since a reused arena slot's parent only ever has one child attached
    at finalize time. `/orders/order[42]` still means the 42nd order.
  - Found while designing this, not by implementing it: pattern-scoped
    `<let>` has the exact same too-early-evaluation problem as
    schema-scoped and phase-scoped `<let>`, which an earlier draft of
    this feature's own plan had wrongly called safe.

## 0.15.0

### Added

- **EQNames, `Q{uri}local`, for node name tests.** `Q{http://example.com/ns}foo`
  names the same expanded name a declared prefix would
  (`<ns prefix="p" uri="http://example.com/ns"/>` plus `p:foo`), without
  needing that prefix declared — usable anywhere a node name test is
  written: `Q{uri}local`, `@Q{uri}local`, `child::Q{uri}local`, and so on.
  `Q{}local` — an empty braced URI literal — means no namespace, the same
  as writing `local` unprefixed. Recognized whatever the query binding, so
  a 1.0/2.0 schema that writes one gets a compile-time refusal naming
  "an EQName," not a confusing parse error about a stray `{`.
  - Deliberately scoped to node name tests, not variable names, type
    names, or function references, which real XPath 3.0 also allows an
    EQName to name. Node matching already resolved a prefix to a URI and
    compared by URI, so accepting a URI directly was a small, contained
    change; `Variables` keys a binding by the lexical spelling of its
    name, not by resolved URI, so making `$Q{uri}local` interchangeable
    with every prefixed spelling of the same expanded name would mean
    reworking that keying everywhere variables are bound — not worth that
    risk for a syntax real schemas essentially never write.

### Fixed

- **A stack-overflow regression in `MAX_RECURSION_DEPTH`'s safety margin.**
  Found by fuzzing immediately after EQNames were written, in `NameTest`
  — the type they extended — not in EQNames themselves: adding one field
  held inline in several `Expr` variants was enough to push the parser's
  already-thin margin above the real stack-overflow threshold negative,
  turning `refuses_absurd_nesting_instead_of_overflowing`'s expected clean
  parse error into a genuine crash. The true threshold on the toolchain
  this was measured on turned out to be in the low seventies, against a
  limit of 64 — a margin of about ten levels that one field consumed
  entirely. `MAX_RECURSION_DEPTH` is now 32, roughly half the
  last-measured danger zone rather than just under it; see its doc
  comment in `src/xpath/parser.rs` for how to re-measure if a future
  change needs to ask the same question again.

See [spec/xpath3/](spec/xpath3/index.md) and
[spec/testing/](spec/testing/index.md#what-fuzzing-found).

## 0.14.0

### Added

- **XPath 3.0 phase 4: the simple map operator, plus `let`.**
  - `E1 ! E2`: evaluates `E2` once per item of `E1`, with that item as the
    context item, and concatenates the results. `EvalContext` gained an
    optional `context_item` field for the one case a node can't represent
    — an atomic value or a function item — read in exactly one place, to
    resolve a bare `.`; anything wanting a real axis from a non-node item
    is a dynamic error naming what the item actually is. `EvalContext`
    gave up `Copy` for `Clone` to hold this, a cost paid only when `!` is
    mapping over a non-node item, not on the ordinary node-based path.
  - `let $v := E return E`: binds `E`'s whole value to `$v` — no
    iteration, unlike `for`. Found as a real gap while writing this
    release's own documentation (new to XPath 3.0's grammar, not its
    function library), not part of the original plan for this release,
    and fixed in the same sitting since it needed nothing `for` had not
    already built.
  - Two further gaps are now named rather than left implicit:
    `Q{uri}local` names (EQNames) and union types in casts and function
    signatures are real XPath 3.0 additions this crate does not implement.

`!` joins the eight repeating binary operators already sharing
`parse_binary_chain` (0.12.0's fix for a stack overflow), so its own chain
(`a ! b ! c`) is bounded the same way theirs are, with no new parser work
needed.

See [spec/xpath3/](spec/xpath3/index.md) for both additions in full, and
[spec/testing/](spec/testing/index.md#what-fuzzing-found) for a
real-looking OOM that fuzzing `!` turned up and that investigation showed
was legal, bounded work under the existing per-expression budget — not a
defect, and not fixed.

## 0.13.0

### Added

- **XPath 3.0 phase 3: the rest of the higher-order sequence functions,
  and function-item introspection.**
  - `filter(sequence, predicate)`: keeps the items `predicate`'s effective
    boolean value holds for.
  - `fold-left(sequence, zero, f)` and `fold-right(sequence, zero, f)`:
    combine a sequence into one value from the left or the right
    respectively — genuinely different, not mirror images written the
    same way: `fold-left`'s running value is `f`'s first parameter,
    `fold-right`'s is its second, and `zero` need not be a single item,
    so it is threaded through as a whole value.
  - `for-each-pair(sequence1, sequence2, f)`: applies `f` to corresponding
    items of both sequences and concatenates the results, stopping at the
    shorter one — a length mismatch is not an error.
  - `function-lookup(name, arity)`, `function-arity(f)`,
    `function-name(f)`: introspect a function item. `function-lookup` is
    the dynamic counterpart to `name#arity` — a computed name checked at
    call time, returning the empty sequence rather than an error when
    nothing matches, since F&O treats a dynamic lookup finding nothing as
    an ordinary outcome to test for, not a broken schema.
  - `filter`, `fold-left`, `fold-right`, and `for-each-pair` are
    multiplying constructs exactly like `for-each()`, and share its
    budget, not one of their own: a `filter` nested inside a `for-each` is
    bounded the same way two nested `for-each`es already are.
  - Not in this phase: the simple map operator `!`, still blocked on the
    same context-item foundation phase 2 recorded. `sort` is not listed
    as a gap at all: real XPath 3.0 F&O has no `fn:sort` — it is new in
    3.1, alongside maps and arrays, and was a factual error inherited
    from phase 1's own accounting, corrected here. See
    [spec/xpath3/](spec/xpath3/index.md).

## 0.12.0

### Added

- **XPath 3.0 phase 2: the arrow operator and string concatenation.**
  - `E => f(…)`: pipes `E` in as `f`'s first argument, ahead of whatever
    arguments are written — `'a-b-c' => tokenize('-')` means
    `tokenize('a-b-c', '-')`. Chainable (`E => f() => g()` means
    `g(f(E))`). The target can be a named function, a variable holding a
    function item (`E => $f(…)`), or a parenthesized expression
    evaluating to one (`E => (expr)(…)`).
  - `E || E`: string concatenation, atomizing each side the way
    `concat()`'s arguments already do, and rejecting a function item
    explicitly rather than silently stringifying it to nothing.
  - Both are pure syntax: `=>` desugars at parse time into an ordinary
    function call or dynamic call (a new `Expr::Arrow` exists only so a
    1.0/2.0 binding can reject the operator by name), and `||` is an
    ordinary `BinaryOp`. Neither needed new evaluation machinery.
  - Not in this phase: the simple map operator `!`. Unlike `for-each()`,
    whose action binds the mapped-over item to a named parameter, `!`'s
    right side can only see its item through `.` — and this crate's
    `EvalContext` holds a context *node*, not a context *item*, so
    implementing it needs that foundation to change first, not one more
    operator. See [spec/xpath3/](spec/xpath3/index.md).

### Fixed

- **A stack overflow in eight repeating binary operators.** `or`, `and`,
  the comparisons, `+`/`-`, `*`/`div`/`mod`, and `|` are each parsed by a
  loop, so a long chain of the same operator — `a|a|a|…` — cost the
  parser's own recursion budget nothing, but still built a left-degenerate
  `Expr::Binary` tree that `evaluate` walks recursively, one stack frame
  per repetition. Found by fuzzing `fuzz_xpath`: a few hundred `|` in a row
  crashed. Every one of the eight now shares a `parse_binary_chain` helper
  that counts a chain the same way a dynamic call's or the new arrow
  operator's own chaining already did, so this is a clean "nested deeper
  than the limit" parse error instead — see
  [spec/testing/](spec/testing/index.md#what-fuzzing-found).

## 0.11.0

### Added

- **XPath 3.0 phase 1: function items.** New `xslt3`/`xpath3` query
  bindings (`XPathVersion::V3`, a superset of `V2` the way `V2` is of
  `V1`). Adds inline function expressions (`function($x) { … }` —
  genuine closures, capturing the environment where written, not where
  called), named function references (`name#arity`), dynamic calls
  (`$f(1, 2)`, chainable), and `for-each($sequence, $action)` — the
  function all of the above exists for, previously misfiled as an
  unwritten XPath 2.0 sequence function.
  - A function item (`Item::Function`, publicly `FunctionItem`) is not
    atomizable: `string()`, `number()`, `concat()`, and every comparison
    operator (`=`, `eq`, `<`, …) reject one explicitly, naming it — not a
    silent empty string or `NaN`.
  - A closure's captured environment is owned, not borrowed
    (`FunctionItem::Inline`'s `Arc<Expr>` body and cloned `Variables`), so
    a function item survives being passed to `for-each()`, bound to a
    variable, or crossing opt-in parallel pattern evaluation's thread
    boundary — `Arc` rather than `Rc` is why.
  - `for-each()` is a genuine multiplying construct and shares the same
    budget nested `for`/`to`-ranges already do, so `for-each` inside
    `for-each` inside `for-each` is bounded the same way.
  - Not in this phase: the arrow operator `=>`, string concatenation
    `||`, the simple map operator `!`, the rest of the higher-order
    function library (`filter`, `fold-left`, `fold-right`, `sort`, …),
    and maps and arrays — XPath 3.1, which stays behind the still-refused
    `xpath31`/`xslt31` bindings. Each is a hard error naming the
    construct. See [spec/xpath3/](spec/xpath3/index.md).

## 0.10.0

### Added

- **XPath 2.0 phase 9: `adjust-date-to-timezone()`, `adjust-dateTime-to-timezone()`,
  and `adjust-time-to-timezone()`.** One function
  (`temporal::adjust_to_timezone`) serves all three types. Converts the
  instant a value denotes when it already has a timezone — which can roll
  a date to the adjacent day — or simply attaches the given timezone when
  it doesn't. Verified against the F&O reference material's own worked
  examples. See [spec/xpath2/](spec/xpath2/index.md).

## 0.9.0

### Added

- **XPath 2.0 phase 8: `resolve-uri()`.** RFC 3986 URI-reference
  resolution, implemented by hand (`src/xpath/uri.rs`) rather than adding
  a dependency, and verified against the RFC's own worked examples. The
  one-argument form falls back to the document's own base URI and errors,
  naming what's missing, when the document has none. See
  [spec/xpath2/](spec/xpath2/index.md).

## 0.8.0

### Added

- **XPath 2.0 phase 7: `deep-equal()`.** Structural equality over
  sequences: atomic items compare by value (`NaN` deep-equals `NaN`, and a
  mismatched type is simply unequal — both unlike `eq`, which errors on
  the second and treats `NaN` as never equal), and nodes compare
  recursively by kind, expanded name, an order-independent attribute set,
  and same-order children. This crate does not atomize for `deep-equal`: a
  node never compares equal to an atomic value. See
  [spec/xpath2/](spec/xpath2/index.md).

## 0.7.0

### Added

- **XPath 2.0 phase 6: the cardinality assertions and atomization** —
  `zero-or-one()`, `one-or-more()`, `exactly-one()`, and `data()`. The first
  three were an oversight rather than a deliberate gap: unlike every other
  unimplemented XPath 2.0 function, they weren't named anywhere the crate
  could say so, and calling one reported "unknown function" — indistinguishable
  from a typo. `data()` atomizes a node to its typed value, which this
  schema-unaware crate always takes to be untyped atomic, represented as a
  plain string like every other untyped value in this engine. See
  [spec/xpath2/](spec/xpath2/index.md).

## 0.6.0

### Changed

- **`Value::Number` and `Item::Number` gained a second field**, a
  `NumericType` tag (`Integer`, `Decimal`, `Float`, or `Double`). Both enums
  were already `#[non_exhaustive]`; this changes the shape of an existing
  variant, so any code constructing or matching `Value::Number(n)` /
  `Item::Number(n)` directly needs the tag added — `NumericType::Double`
  reproduces the old behaviour everywhere except numeric literals and casts.

### Added

- **XPath 2.0 phase 4: the numeric type hierarchy.** `instance of` and its
  companions now recognize `xs:integer`, `xs:decimal` and `xs:float` as well
  as `xs:double`. The type is tracked lexically for numeric literals (`1` is
  an integer, `1.0` a decimal, even though they are numerically equal) and
  for the result of an explicit `cast as`/`castable as`; `xs:integer`
  matches `instance of xs:decimal` too, since it derives from `xs:decimal`
  by restriction in XML Schema. Arithmetic, every function in the library,
  and `for`'s `to` ranges are deliberately left untracked and still produce
  `xs:double`, so `(1 + 1) instance of xs:integer` is `false` — this crate
  does not implement full XPath 2.0 numeric type promotion. See
  [spec/xpath2/](spec/xpath2/index.md).
- This also **corrects a documentation mistake**: `spec/xpath2/` previously
  recorded `1 instance of xs:double` as agreeing with real XPath 2.0. It
  does not — `1` is an `xs:integer`, which does not derive from `xs:double`
  — and both the documentation and the crate's behavior now say `false`.
- **XPath 2.0 phase 5: the remaining sequence-manipulating functions** —
  `reverse()`, `subsequence()`, `insert-before()`, `remove()`, and
  `unordered()`. See [spec/xpath2/](spec/xpath2/index.md).
- This also **corrects a misclassification**: `for-each()` was listed
  alongside these as merely unwritten, but it is not part of XPath 2.0 at
  all — it needs a function item, an XPath 3.0 feature this crate does not
  implement. It now reports that instead of "needs a sequence."

## 0.5.1

### Changed

- **MSRV raised to 1.96** (current stable minus two, up from minus three).
  Routine maintenance per
  [spec/rust-msrv-n-minus-2/](spec/rust-msrv-n-minus-2/index.md); not a
  breaking change. Verified with `cargo +1.96 test --all-features` on the
  boundary toolchain itself.

## 0.5.0

### Changed

- **`Documents::insert`, `lookup` and `missing` take a base URI.** A request
  for a document is now the pair of the URI as written and what to resolve it
  against, because `document('a.xml')` and `document('a.xml', $node)` may name
  different files. Only affects code driving the XPath engine directly; a
  schema is unaffected.

### Added

- **`document(uri, base)`**, the two-argument form. A relative URI resolves
  against the base URI of the second argument's first node, per XSLT 1.0
  section 12.1, so a document that has itself been loaded can name its own
  neighbours. This closes the last gap against ISO/IEC 19757-3: every element
  of the standard is now implemented under the XPath 1.0 binding.
- **XPath 2.0 kind tests as path node tests** — `element()`, `element(name)`,
  `attribute()`, `attribute(id)`, `document-node()`. A kind test names the
  kind outright, so unlike `*` it does not depend on the axis. A step whose
  test is an attribute kind test defaults to the attribute axis, per XPath 2.0
  section 3.2.1.1. Under an XPath 1.0 binding these are refused by name.
- **`--portability`**, and `Schema::portability()`: constructs that behave
  differently under other Schematron processors. These are **not mistakes** —
  they are correct, and this crate implements them as the standard describes —
  so they are kept out of `--lint`, which exists to report likely errors. Each
  of the seven checks is backed by a divergence in
  [spec/conformance/](spec/conformance/index.md), established by running this
  crate and the ISO reference implementation against the same schema.

### Fixed

- **A denial of service in XPath 2.0 ranges and loops.** A limit on a single
  `to` range cannot see that nesting multiplies: each range in
  `for $i in 1 to 999 return for $j in 1 to 999 return for $k in 1 to 999
  return $k` is well inside it, and together they ask for close to a billion
  items — from a 90-byte expression. Found by fuzzing. A budget is now shared
  across every nested construct in one expression, so the product is bounded;
  both limits are in [spec/conformance/](spec/conformance/index.md).

### Performance

Each of these was found by profiling and is covered by a benchmark.

- **Building a report location is linear in the node's depth**, not quadratic.
  It recursed to the root and re-copied the whole ancestor prefix at every
  level, and a finding pays that once per location: 11.5 ms to 2.1 ms for 300
  findings on a 300-deep document, and 23–33% on flat ones.
- **Rule claims are a vector indexed by node**, not a map keyed by one.
  `NodeId` is a dense arena index, so hashing it bought nothing: SipHash and
  its `RandomState` were above the XPath evaluation itself in the profile.
  10–19% off validation at every document size.
- **A rule context of a bare name or wildcard takes a fused walk.** Evaluated
  generically it materialises every node in the document and then filters,
  once per rule. Per-rule cost on a 20,000-element document fell from 1.33 ms
  to 0.26 ms. A debug assertion compares the fast path against the evaluator
  on every rule context, so the test suite and every generated differential
  case check that the two agree.

## 0.4.0

### Changed

Two changes alter what you see for a schema that worked before.

- **Report locations are now valid XPath 1.0.** They were written
  `/*:invoice[1]/*:line[3]`, which uses the XPath 2.0 `*:local` wildcard —
  syntax an XPath 1.0 engine rejects outright, and SVRL's consumers are XPath
  1.0 engines. A location a consumer cannot evaluate cannot do the one job it
  has. Names in no namespace are now written plainly, `/invoice[1]/line[3]`,
  and namespaced names as
  `*[local-name()='line' and namespace-uri()='urn:example'][3]`, which needs
  no prefix bound by the reader. This affects both the text output and SVRL's
  `@location`. See [spec/validation/](spec/validation/index.md).

- **A misspelled variable is an error when the schema loads**, rather than
  when the expression using it is first evaluated. `$naem` for `$name` used to
  abort a validation part-way through; it now fails at compile time, before
  any document is read.

### Added

- `<sch:key>` and the `key()` function, turning a quadratic cross-reference
  check into a linear one. A non-ISO extension — see [spec/keys/](spec/keys/index.md).
- `Report::from_svrl`, making SVRL bidirectional: reports can be read back,
  not only written.
- `extends href`, and fragment identifiers on both it and `include`:
  `lib.sch#dates` selects one element, `#dates` one from the document being
  read. `include` splices the element, `extends` its children.
- Six lints: unreferenced keys, unused variables, rules with no assertions,
  patterns with no rules, duplicate assertion tests, and phases that activate
  nothing. See [spec/linting/](spec/linting/index.md).

### Fixed

- A node-set compared to a boolean was evaluated existentially like the string
  and number cases. XPath 1.0 section 3.4 requires converting the node-set with
  `boolean()`, so `missing >= false()` is true — `0 >= 0` — where this crate
  said false.
- `sum()` over an empty node-set returned negative zero, so `1 div sum(none)`
  was `-Infinity` instead of `Infinity`. Rust's `Sum` for `f64` starts from
  `-0.0`, which is the correct additive identity and the wrong answer here.
- Comments containing `--`, and comments ending `--->`, were accepted. XML 1.0
  section 2.5 forbids both, and every other XML tool rejects them.
- `Report::from_svrl` silently lost diagnostics written as bare character data
  rather than a nested `svrl:text` — which is the shape the ISO reference
  implementation writes.
- The rule-shadowing lint reported a false positive: a rule on `@*` was treated
  as claiming every node, so an element rule after it was called unreachable
  although both fire. Shadowing is now decided by pairwise subsumption, which
  also catches cases the old check missed, such as `a` before `a[@x]`.

### Testing

- Differential testing against the ISO reference implementation, both over the
  curated corpus and over generated schema and document pairs. It found the
  first two fixes above, and the divergences it turned up are recorded in
  [spec/conformance/](spec/conformance/index.md) — several of them cases where the
  reference is the one in the wrong. See [spec/testing/](spec/testing/index.md).
