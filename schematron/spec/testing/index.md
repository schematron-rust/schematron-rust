# Testing, benchmarking, and linting

The code is in [`schematron-core/`](../../../schematron-core/): paths below that begin
`src/`, `tests/`, `benches/` or `fuzz/` are relative to it (except
`tests/docs.rs`, which is here). Run those `cargo` commands from there.

## Layers

| Layer | Location | What it covers |
|---|---|---|
| Unit tests | `#[cfg(test)]` in each module | Lexer, parser, evaluator, model, one function at a time |
| Integration tests | `tests/` | Whole-crate behaviour through the public API |
| Document tests | `tests/documents.rs` | `document()`, cross-document node-sets, and the loading passes |
| Corpus tests | `tests/corpus/` | `.sch` + `.xml` + expected `.svrl` triples |
| Doc tests | rustdoc examples | Every public item's example actually runs |
| CLI tests | `../schematron-cli/tests/` | Arguments, exit codes, output formats and generated documents |
| Fuzz targets | `fuzz/` | Crash and panic freedom on hostile input |
| Differential | `tests/differential.rs` | Agreement with the ISO reference implementation |
| XPath reference | `tests/xpath_reference.rs`, `tests/xpath_recorded.rs` | Selected XPath 2.0 and 3.0 expression results against Saxon-HE |
| Generated XPath | `tests/xpath_generated.rs` | Random well-typed XPath 2.0 and 3.0 expressions against Saxon-HE |
| Benchmarks | `benches/` | Regression tracking with criterion |
| Coverage | `cargo llvm-cov` | Executed lines across the complete all-feature Rust suite |

Assertions use the `assertables` crate, matching the house style of the
sibling SixArm crates.

Coverage is a regression gate, not a substitute for the semantic layers
above. The all-feature suites of `schematron-core` and `schematron-cli` must cover every
function and every merged executable Rust source region. The suites of
`schematron-fake` and `schematron` must cover 99% of their
own crate's lines. LLVM can omit the wrapper entirely while its only source
contains just re-exports and their attributes. Accept zero executable lines
only after checking that condition. CI and `make test-coverage` both run `bin/test-coverage`,
which measures all four. Tests added to
preserve the threshold must assert observable behaviour or an invariant
rather than merely execute a line.

LLVM emits a separately instrumented copy of some Rust functions for the
unit-test crate and each integration-test crate. Its aggregate line summary
counts those code-generation copies independently, so a copy unused in one
test binary can lower that summary even when another binary exercises the
same source region. The gate therefore checks the JSON report's merged source
segments, which are the regions presented by LLVM's source report, and also
checks the function total. It does not exclude files or reduce the test suite.

The generated Saxon comparison checks integers and decimals exactly,
including values above 2^53. Its decimal divisions have terminating
quotients. Saxon may label a whole quotient as an integer, in which case
the digits must still match. Only doubles use a relative tolerance.

## Corpus tests

The corpus is the real conformance suite. Each case is a directory:

```
tests/corpus/<case>/
  schema.sch      the schema
  input.xml       the instance
  expected.txt    expected findings, one per line: KIND | location | text
  phase           optional: the phase to run
```

The runner discovers cases, runs each, and compares. Both the corpus and
reference comparisons collapse XML formatting whitespace in messages and
preserve nonbreaking spaces. Add a directory to add a case. The cases and
what each pins down follow.

| Case | Covers |
|---|---|
| `assert-polarity` | An `assert` fires on **false**, and is silent on true |
| `report-polarity` | A `report` fires on **true** — the opposite polarity |
| `first-rule-wins` | A broad rule claims a node, leaving a later narrow rule dead |
| `rule-alternatives` | The same mechanism used deliberately, as `else` branches |
| `patterns-are-independent` | One node matched separately by two patterns |
| `namespaces` | `ns` prefix bindings against a namespaced document |
| `node-kinds` | Rules matching attributes, text, comments, and PIs |
| `processing-instruction-locations` | PI locations name the target, so sibling PIs with different targets get distinct locations |
| `absolute-context` | `/root/a` is not searched across the whole document |
| `union-context` | `a \| b` as a rule context |
| `predicate-context` | `line[1]` means "first of its own parent" |
| `let-scopes` | Schema, pattern, and rule scopes resolving together |
| `let-phase-scope` | The phase scope, shadowing a schema-level binding |
| `let-shadowing` | Innermost binding wins across all scopes |
| `abstract-patterns` | `is-a` and `param`, including `$x` inside a string literal |
| `abstract-rules` | `extends`, transitive, spliced at its own position |
| `abstract-rules-elsewhere` | `extends` of an abstract rule in an earlier or a later pattern, and `p` in a rule |
| `include-fragment` | `include href="…#id"` splices the element; `extends href` splices its children |
| `node-set-boolean-comparison` | A node-set against a boolean converts rather than iterating, per XPath 1.0 section 3.4 |
| `following-axis-from-attribute` | `following` taken from an attribute node — a documented divergence from the reference |
| `namespaced-attribute-context` | `@x` and `@p:x` are different attributes — a second documented divergence |
| `namespaced-sibling-position` | A location counts position within its own namespace, not by local name alone |
| `xml-whitespace` | A French amount retains its nonbreaking spaces, and an ID list splits on XML whitespace in both forms of the XPath call |
| `message-inline-whitespace` | Whitespace between two inline elements in a message survives |
| `phase-default` | `@defaultPhase` applies when no phase is named |
| `phase-selection` | A named phase activating more patterns |
| `phase-all` | `#ALL` overrides the default and runs unlisted patterns |
| `diagnostics` | Multiple diagnostic references from one assertion |
| `message-interpolation` | `value-of`, `name`, and `name/@path` |
| `subject` | `@subject` on both rule and assert moving the location |
| `no-findings` | A clean document produces nothing at all |
| `rich-metadata` | Every optional attribute a finding can carry, so the SVRL round trip covers them |

Two things are deliberately **not** corpus cases, because the format has no
way to supply auxiliary files:

- `include` and nested includes — `tests/schema.rs`, using `MemoryResolver`.
- `pattern/@documents` — `tests/schema.rs`, using real temporary files.
- XPath `document()` — `tests/documents.rs`, using both.

## Differential testing

The strongest evidence available that this implementation is correct is that
it agrees with another one. `tests/differential.rs` compiles every corpus
schema with the **ISO Schematron reference implementation** — a set of XSLT
stylesheets run through `xsltproc` — and compares the findings.

It is `#[ignore]`d, because it needs `xsltproc` and the reference
stylesheets, and those are third-party: they carry their own licence and
release cadence, and a vendored copy here would rot. CI's `differential` job
installs `xsltproc`, fetches the stylesheets with the script below, and runs
the corpus and generated comparisons on every push and pull request.

```sh
cd schematron-core   # from the repository root
sh tests/differential/fetch-skeleton.sh /tmp/skeleton
SCHEMATRON_SKELETON=/tmp/skeleton cargo test --test main differential -- --ignored
```

The test reports agreements and checks the cases listed in
`KNOWN_DIVERGENCES` in both directions. Unexpected differences and newly
agreeing cases both fail the test. For a listed difference both SVRL documents
must parse and match the findings, fired rules and locations in the case's
`tests/differential/` fixture. Two shadowing cases can fail on some
libxslt releases. Only the expected global variable redeclaration in the
generated validator is accepted. See [conformance/](../conformance/index.md).

### XPath 2.0 and 3.0

`tests/xpath_reference.rs` compares selected expressions with Saxon-HE.
Run it with Java on your path and a fresh directory for the two test jars.
The download script verifies their SHA-256 checksums. CI runs this check
alongside the pinned ISO skeleton tests.

```sh
cd schematron-core   # from the repository root
jars=$(mktemp -d)
sh tests/differential/fetch-saxon.sh "$jars"
SCHEMATRON_SAXON="$jars" cargo test --test main xpath_ -- --ignored
```

`tests/xpath_recorded.rs` holds results that Saxon gave, with the type of each
item. Every test run checks this crate against them, without Java, and the
command above checks them against Saxon.

Both bindings check untyped values against booleans, atomized numbers,
empty operands, aggregates and Unicode word characters. Include errors
and empty results so a conversion to false, zero or an empty string cannot
pass as the expected result. An expected evaluation error must reach
evaluation. A failure to compile the schema fails the test. For recorded
[differences](../xpath2/index.md#divergences-where-20-still-behaves-like-10)
each engine has its own expected result.

`tests/xpath_generated.rs` builds expressions from a typed grammar, and compares
the type and the value of every item they give. A cast that needs one
attribute selects it from the fixture root, including inside predicates
where the context node changes. It leaves out the
[known divergences](../xpath2/index.md#divergences-where-20-still-behaves-like-10).
`SCHEMATRON_FUZZ_CASES` sets how many expressions each version gets, 2000 by
default, and `SCHEMATRON_FUZZ_SEED` the first seed. A difference is printed with
its seed.

This found that `<` compared two texts as numbers under XPath 2.0, which made
`@start <= @end` false for every pair of dates.

In `tests/xpath_reference.rs`, both engines evaluate the same expressions on the same element of the
`predicate-context` fixture. The test compares each scalar result from a
Schematron message with Saxon's text output in order. Cases cover decimal
promotion, sequences, predicates, dates, regular expressions, lexical
scope, map focus and higher-order functions. Each expression must produce
one scalar without line breaks. A missing result or execution error fails
the comparison.

### Rule dispatch

A rule that fires but whose assertions all hold produces no finding, so
comparing findings cannot see it at all. That is a large blind spot: whether
a schema's tests happen to pass or fail has nothing to do with how hard it
exercises **first-matching-rule-wins**, which is the semantic the whole
language turns on.

SVRL records each firing as `svrl:fired-rule`, so the two implementations'
dispatch is compared directly: how many times each rule fired, in what order,
under which pattern. SVRL has nowhere to record *which node* a rule fired on,
so it is the sequence that is compared, not the nodes.

Breaking first-matching-rule-wins so that the *last* matching rule claims a
node is caught here at the first firing, in cases where the findings alone
still matched.

### Generated cases

The curated corpus covers constructs one idea at a time. It cannot cover their
*combinations*, and XPath 1.0's conversion rules are exactly where a
disagreement hides: a node-set against a number, an empty node-set coerced to
a boolean, a string that is not a number fed to a relational operator.

So `generated_cases_agree_with_the_reference_implementation` builds schema and
document pairs from a grammar, runs both implementations, and requires
identical findings. Each case comes from a seed, and the seed alone reproduces
it:

```sh
SCHEMATRON_FUZZ_SEED=25 SCHEMATRON_FUZZ_CASES=1 \
  cargo test --test main differential::generated -- --ignored --nocapture
```

This found a real bug: node-set compared to boolean was being evaluated
existentially like the string and number cases, when XPath 1.0 section 3.4
requires a `boolean()` conversion. `missing >= false()` is true, and this
crate said false. See [xpath/](../xpath/index.md).

**The generator is only as good as its grammar, and this is measured rather
than assumed.** Deliberately breaking a comparison rule and checking that the
generated cases notice is how the grammar was found wanting the first time:
an earlier version compared node-sets of one node almost exclusively, agreed
on 3487 findings, and failed to notice either of two sabotaged comparison
rules. It now generates repeated sibling names, so node-sets hold several
nodes, and compares them against booleans. The default case count is set the
same way — 200 was not enough to catch a sabotaged existential rule, so the
default is 500.

Coverage here is probabilistic, so it supplements the curated corpus and the
unit tests rather than replacing them: anything the generator finds gets a
named case of its own.

What the grammar now reaches, each verified by sabotage rather than assumed —
break the feature, and generated cases must notice:

| Area | Sabotage that it catches |
|---|---|
| Node-set comparison | existential rule replaced by first-node |
| Node-set versus boolean | conversion replaced by iteration |
| Namespaces | (the reference's own defect found this one) |
| Comments | comment nodes dropped from the tree |
| CDATA | CDATA content dropped |
| Processing instructions | PI nodes dropped |
| Entity references | text left unescaped |
| `extends rule` | abstract rule splicing disabled |
| `is-a` and `param` | parameter substitution disabled |
| Phases and `active` | phase selection ignored, every pattern run |
| Schema-level `let` | the global bindings not bound |
| Assertion `@flag` | flag omitted from the SVRL |
| Assertion `@role` | role omitted from the SVRL |
| Diagnostics | diagnostic references omitted |
| Locations | sibling position off by one |
| Namespaced positions | siblings counted by local name alone |
| Rule dispatch | last matching rule wins instead of the first |
| `fired-rule` events | omitted from the SVRL |
| `include href="…#id"` | the include not resolved at all |
| Fragment identifiers | the `#id` ignored, whole document spliced |
| `extends href` | the element spliced instead of its children |
| `<name/>` in a message | contributes nothing |
| `<name path="…"/>` | the path ignored, always the context node |
| `emph`, `span`, `dir` | inline markup contributes nothing |

Assertion messages are generated as mixed content — `value-of`, `name`,
`name/@path`, and the inline markup `emph`, `span` and `dir` — because all of
it is instantiated into the message the comparison already checks. That covers
a whole element group for no extra comparison machinery.

Generated schemas are not flat either: they carry namespace declarations, a
schema-level `let`, abstract rules spliced in by `extends`, an abstract
pattern instantiated through `is-a` with `param` substitution, and a phase
that activates only some patterns. A second file, `lib.sch`, is written beside
the schema, which pulls parts out of it by fragment — `include` taking a whole
pattern and `extends href` taking a rule's children — so that relative
resolution against the schema's own location is exercised rather than assumed. Those exercise the compiler and expansion
passes rather than the XPath engine, which the expression grammar alone never
reaches.

Documents are generated with mixed content, comments, processing
instructions, CDATA, character references and whitespace, because a document
of bare elements never reaches the parser's interesting paths. Several of the
text pieces resolve to the same string by different routes — `foo`,
`&#102;oo`, `&#x66;oo`, `<![CDATA[foo]]>` — so a comparison against `'foo'`
tests resolution rather than only length.

## Fuzzing

`cargo-fuzz` targets, all built on `libfuzzer-sys`:

| Target | Input | Property |
|---|---|---|
| `fuzz_xml` | arbitrary bytes | The XML parser never panics; it returns `Ok` or `Err`. |
| `fuzz_xpath` | arbitrary UTF-8 | The XPath lexer, parser, and evaluator (1.0, 2.0, and 3.0) never panic. |
| `fuzz_schema` | arbitrary UTF-8 | Schema compilation never panics. |
| `fuzz_validate` | structured: schema + document | Full validation never panics and always terminates. |
| `fuzz_streaming` | structured: schema + document | Streaming validation never panics and always terminates; it never accepts a document whole-document parsing rejects, except past the namespace node cap; when the fuzzed schema happens to be streaming-eligible, its report matches whole-document validation's exactly. |
| `fuzz_svrl` | arbitrary UTF-8 | `Report::from_svrl` never panics; any parsed report renders cleanly to SVRL, text, and JSON and round-trips through `Report::from_svrl`. |

The invariant under test is the same for all six: **no panic, no hang, no
unbounded memory**. Recursion in the XPath parser and in include resolution is
depth-limited so that deeply nested input returns an error instead of blowing
the stack.

Each target also checks an invariant beyond "did not crash":

- `fuzz_xml` walks the parsed tree and asserts it is self-consistent — every
  child's parent points back, every subtree range contains its children.
- `fuzz_xpath` evaluates whatever parsed across XPath 1.0, 2.0, and 3.0, and
  converts the result to all three scalar types, so the conversions are
  exercised too.
- `fuzz_validate` asserts that SVRL this crate emits is XML this crate can
  read back.
- `fuzz_streaming` re-validates the same input through `Schema::validate_with`
  with a shared clock and no failure cap for multiple patterns. It compares complete reports — the property
  `tests/streaming.rs` states by hand, fuzzed instead of enumerated. When
  streaming accepts a document, it also asserts that `Document::from_bytes`
  accepts it, unless the whole document exceeds the namespace node cap that
  streaming applies only to the nodes it holds. See
  [streaming/](../streaming/index.md).
- `fuzz_svrl` asserts that any parsed SVRL document round-trips through
  `to_svrl()` and `Report::from_svrl()` with identical finding counts.

```sh
cargo +nightly fuzz run fuzz_xpath -- -max_total_time=60 -report_slow_units=30
```

Corpus seeds are copied from `tests/corpus/`, so the fuzzer starts from valid
input and mutates outward.

**Raise `-report_slow_units`.** A fuzz build carries a sanitizer and coverage
instrumentation, and runs roughly ninety times slower than release: a `to`
range at the documented limit takes 0.3 s release and **27 s** instrumented.
libFuzzer's default threshold is 10 s, so it files that legal, bounded
expression as a slow unit on every run, and the next person spends their time
re-deciding it is not a defect. Thirty seconds sits above the slowest input
the limits permit, so what gets reported is work that is genuinely unbounded.

Memory is worth a word too. `-rss_limit_mb` measures the **whole process**,
and the fuzzer's own corpus and coverage tables are most of it — 437 MB before
a single iteration for `fuzz_validate`. Setting a ceiling near that produces
OOM artifacts that reproduce in a millisecond using 44 MB. Leave the default,
or measure the baseline first.

**This has already paid for itself.** `fuzz_xpath` found, within seconds, that
`not()` with no arguments panicked: the function library indexed `args[0]` on
the strength of the schema compiler having checked arity, but `evaluate` is
public and that path never ran the check. The fix was to check arity in the
library itself; the regression test is
`xpath::eval::tests::wrong_arity_is_an_error_not_a_panic`. Since then the four
targets that existed at the time have run clean for roughly eight million
executions; `fuzz_streaming` joined later, when streaming validation did, and
is held to the same bar.

### What fuzzing found

The `not()` arity panic, and later a denial of service: nested ranges and
`for` expressions multiply, and a limit on *one* range cannot see it. Each
range in

```
for $i in 1 to 999 return for $j in 1 to 999 return for $k in 1 to 999 return $k
```

is comfortably inside the single-range limit, and together they ask for close
to a billion items — from a 79-byte expression. The fix is a budget shared by
every nested construct in one expression, so the product is what is bounded;
see [conformance/](../conformance/index.md) for both limits.

Later, a stack overflow: a few hundred `|` in a row parsed without error —
`MAX_RECURSION_DEPTH` bounds the parser's own call stack, and none of the
eight repeating binary-operator productions (`or`, `and`, the comparisons,
`||`, `+`/`-`, `*`/`div`/`mod`, `|`) spent any of that budget on how long a
chain of themselves ran, because each is parsed by a plain loop, not
recursion. But `evaluate` still walks the `Expr::Binary` tree the loop built
recursively, one nesting level per repetition — a location path's steps are
exempt from the same limit for exactly the opposite reason, because
`evaluate_path` walks those in a loop too. The first fix, `parse_binary_chain`
in `src/xpath/parser.rs`, charged one level per repetition, so a chain long
enough to reach `evaluate`'s actual stack limit — found empirically at a few
hundred repetitions in an unoptimised build — was a clean parse error naming
the depth. That was safe but refused legitimate input, such as a generated
`or` of 33 alternatives. The fix that replaced it, `parse_chain`, removes the
hazard instead of bounding it: `or`, `and`, `|` and `||` are grouped as a
balanced tree about log2(n) deep, and every other operator becomes one flat
`Expr::Chain` that evaluation folds in a loop. No tree as deep as a chain is
long is ever built, so a chain of any length is accepted, and
`no_chain_of_any_repeating_binary_operator_overflows_the_stack` and
`very_long_flat_chains_evaluate_without_overflowing_the_stack` keep it so.

libFuzzer reports a **slow unit** long before the crate's limits are reached,
because its threshold is measured against a microsecond budget. A range of
938,020 items is legal, documented, and takes about a third of a second — it
will be reported as slow every time, and that is not a defect. Read the input
before acting on it: what matters is whether the work is *bounded*, not
whether it is fast.

The same reasoning applies to memory, and turned up a real-looking **OOM**
while `!` was being written: a chain of eight nested `!`s, each mapping over
a `descendant-or-self`/`parent` path on a seven-node fixture document,
compounds roughly 7× per level — 1, 7, 49, …, 5,764,801 — comfortably inside
`MAX_SEQUENCE_WORK`'s ten-million-item budget, but with several
million-item `Vec`s alive at once across the nesting depth, unlike a flat
range's one. Reproducing it directly (not through the fuzzer) confirmed it:
0.16 s for a comparable single-level fan-out via `for-each`, 4.5 s for the
full eight-level chain in an ordinary release build, and — with
`-rss_limit_mb` raised well past the fuzzer's default — 55 s in the fuzz
build itself, completing every time rather than exhausting memory outright.
Legal, bounded, and slower under composition than any one construct alone
would suggest; not a defect, by the same test as the slow-unit case above.

A real one, though, while EQNames were being written: `refuses_absurd_nesting_instead_of_overflowing`
— an existing regression test, not `fuzz_xpath` itself, though the same
discipline of testing immediately after touching the evaluator is what
caught it — started genuinely overflowing the stack instead of returning
its expected clean parse error. `NameTest` gained one field for `Q{uri}local`,
held inline (not boxed) in several `Expr` variants, and that alone was
enough: `MAX_RECURSION_DEPTH`'s 64 had never actually been re-measured
against real recursion at that depth, only against the parser's own
counter correctly stopping *at* it, and the true stack-safe threshold on
this toolchain turned out to be in the low seventies — a margin of about
ten levels that one added field consumed entirely. `MAX_RECURSION_DEPTH`
is now 32, roughly half of the last-measured danger zone rather than just
under it, and its own doc comment in `src/xpath/parser.rs` records how to
re-measure if a future change needs to ask the same question again.

## Benchmarks

`criterion` benches in `benches/`:

| File | Measures |
|---|---|
| `bench_xml_parse` | Parsing 10 / 1 000 / 100 000 elements; deep nesting; namespaces declared again at every level; string values; document order |
| `bench_xpath` | Compiling expressions, evaluating them, each axis separately, and operations that must stay linear when run on every node |
| `bench_validate` | Schema compilation, end-to-end validation, compile-once-validate-many, fired-rule recording, report rendering, and many `pattern/@documents` targets |
| `bench_streaming` | Streaming vs. full validation throughput over a growing record count; see below for what it does *not* measure |

Save a baseline before a change and compare against it afterwards. Run
both commands in `schematron-core/` on the same machine. Select the
Criterion targets explicitly because Cargo also runs the library test
harness by default, and that harness rejects Criterion's baseline flags.

```sh
cargo bench --locked --bench '*' -- --save-baseline main
cargo bench --locked --bench '*' -- --baseline main
```

From the repository root, `bin/test-benchmarks` forwards its arguments to
Criterion. Use `bin/test-benchmarks --test` to exercise each benchmark once
without taking measurements. For two checkouts, set `CRITERION_HOME` to
the same absolute directory in both so the second can read the first run.

Three groups are particularly useful:

- **`compile_once_validate_many`** keeps the compiled-schema guarantee honest.
  Validating N documents must not re-parse each XPath expression N times, and
  if that regressed the gap between the two arms of this benchmark would close.
- **`validate` at 1 000 and 10 000 elements** is what caught a real quadratic:
  generating an SVRL location rescanned the parent's child list once per
  finding. Fixing it — by precomputing sibling positions and subtree ranges,
  see [xml/](../xml/index.md) — made the 10 000-element case fourteen times faster
  and restored linear scaling.
- **`bench_streaming` measures end-to-end throughput.** Both arms parse
  identical UTF-8 bytes inside the timer and disable fired-rule retention.
  Neither times schema compilation. A separate `orders_full_validate_only`
  baseline reuses an already parsed document to isolate validation costs.
  Streaming retains the wrapper and one
  direct child subtree. Findings and, by default, fired rules accumulate in
  the report. Measure peak memory separately with those settings recorded.

Indicative numbers on an M-series laptop:

| Benchmark | Time |
|---|---|
| `schema_compile` | ~19 µs |
| `validate/1000` | ~0.95 ms |
| `validate/10000` | ~10 ms |
| `report_render_1k/svrl` | ~120 µs |
| `parallel_patterns_100/sequential` | ~560 µs |
| `parallel_patterns_100/parallel` | ~670 µs — *slower*; threads cost more than they save here |
| `parallel_patterns_5000/sequential` | ~28 ms |
| `parallel_patterns_5000/parallel` | ~6.5 ms — about 4× faster |
| `cross_reference_200/with_key` | ~166 µs |
| `cross_reference_200/without_key` | ~7.7 ms |
| `cross_reference_1000/with_key` | ~785 µs |
| `cross_reference_1000/without_key` | ~189 ms — about **240× slower** |

The cross-reference pair measures a complexity difference rather than a
constant factor, and the scaling shows it. Going from 200 references to 1 000
— five times the data — the keyed version takes 4.7 times as long, and the
unkeyed one 24.6 times, which is 5². That is the whole justification for
[keys/](../keys/index.md), and it is measured rather than asserted.

The parallel pair is worth reading as a warning as much as a result: on a
small document, turning threading on makes validation slower. That is why
`parallel_patterns` is off by default and why the documentation says to
measure rather than assume.

## Lints

`clippy::pedantic` is enabled crate-wide in `Cargo.toml`:

```toml
[lints.clippy]
pedantic = { level = "warn", priority = -1 }
```

Individual pedantic lints are allowed only with a comment explaining why, at
the narrowest scope that works. `#![warn(missing_docs)]` is on and CI runs
`cargo doc` with `RUSTDOCFLAGS=-D warnings`, so every public item needs
documentation in practice: local `cargo doc` only warns, but CI fails without
it.

## Native runners and packaged features

Linux, macOS and Windows CI run the locked all-feature suite. The CLI file
encoding test uses a Unicode directory with spaces and checks identical
SVRL for UTF-8 and BOM-marked UTF-16 in either byte order.

The CLI tests run the [strict invoice example](../cli/index.md#text-output)
and compare the command and its full output with the specification. In the
monorepo, Playwright checks the rendered transcripts on the CLI, worked
example and reports pages against the same text. The standalone site can
build and run its other tests without a Rust checkout.

From the monorepo root, `python3 bin/test-packaged-features` runs
`cargo package --workspace` and checks each of the four archives against
its file list. It verifies the license files and the release profile in
the CLI's packaged manifest. Cargo applies the same exclusions to the list
and the archive, so the test also checks the wrapper archive against the
source tree for every Markdown specification page and every Rust, Schematron
and XML example.
Cargo patches point the packaged dependencies at the extracted archives.
The test checks the resolved lockfiles so a registry copy cannot stand in
for a workspace crate.

A fresh downstream application of `schematron` validates a packaged
example under all eight combinations of `serde`, `cli` and `fake`, including
the empty default set, and under the `full` alias. It compares the SVRL
across builds and checks Cargo's compiler artifacts for each build. JSON
support requires `serde`. Only `cli` brings in Clap and the command library.
Either `cli` or `fake` builds the generator, but only `fake` enables the
wrapper's generator API. The test also checks the command installed by
`schematron-cli` with and without `serde`.

`python3 bin/test-wasm` runs a validation on `wasm32-unknown-unknown` in Node.js,
where there is neither a clock nor threads.

## Commands

Run these in `schematron-core/`, which holds the code. The documentation audit is
in `schematron/tests/` and the command's tests in `schematron-cli/tests/`;
`bin/ci-local --fast`, from the repository root, covers all four crates.

```sh
cargo test                        # unit + integration + corpus + doc tests
cargo check --release --all-features # optimized configuration must compile
cargo clippy --all-targets -- -D warnings
cargo doc --no-deps               # must be warning-free
cargo bench
cargo +nightly fuzz run fuzz_validate
cargo +1.99 test --all-features   # the MSRV boundary; see ../rust-msrv-n-minus-2/
```

The last one has to run on the boundary toolchain itself. Testing on a newer
compiler proves nothing about the MSRV, because newer compilers accept
strictly more.
