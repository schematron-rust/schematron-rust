---
name: schematron-skill
description: Understand and use Schematron — the rule-based XML validation language — and its pure-Rust implementation in this repository (the `schematron` crate and CLI). Covers core concepts (pattern, rule, assert/report, phases, keys, abstract patterns), writing a schema, the library API, and the command line tool. Use when the user asks what Schematron is, how it differs from a grammar (DTD/XML Schema/RELAX NG), how to write or debug a schema, how to use the `schematron` crate or CLI, or asks about terms like assert/report/pattern/rule/phase/key/diagnostic.
---

# Schematron, and the `schematron` crate

You're helping someone **use** Schematron — write schemas, understand
results, or call the `schematron` crate/CLI. This is not the maintainer
skill for working on the crate's own source; see
`schematron-rust-maintainer-skill` for that.

## What Schematron is

DTD, XML Schema, and RELAX NG describe the **shape** a document may take.
Schematron describes the **conditions** a document must satisfy, written as
plain XPath expressions — so it expresses what a grammar structurally
cannot:

- co-occurrence rules ("if `@type` is `invoice`, `total` is required")
- value relationships ("`end` must not precede `start`")
- cross-references between distant parts of a document
- cardinality that depends on content, not position

Schematron is normally layered **on top of** a grammar, not used instead of
one. This repository's implementation is pure Rust: no `libxml2`, no XSLT
processor, no C toolchain, no FFI — it contains its own XML parser, its own
XPath engine, and its own validator, and interprets a schema directly rather
than transpiling it to XSLT.

## The shape of a schema

```xml
<schema xmlns="http://purl.oclc.org/dsdl/schematron">
  <pattern>
    <rule context="invoice">
      <assert test="total">An invoice must have a total.</assert>
      <report test="count(line) &gt; 100">This invoice has an unusual number of lines.</report>
    </rule>
  </pattern>
</schema>
```

Core vocabulary:

- **`pattern`** groups related rules; every pattern gets its own independent
  pass over the document (patterns never compete with each other).
- **`rule context="…"`** is an XPath expression selecting the nodes the rule
  applies to. Within one pattern, each node is processed by **at most one**
  rule — the first whose context matches. This is the single rule that
  explains almost every "why didn't my rule fire" surprise; rules in one
  pattern compete like the arms of a `match`, rules in different patterns do
  not.
- **`assert test="…"`** fires — reports a problem — when its test is
  **false**. A document breaking a rule.
- **`report test="…"`** fires when its test is **true**. An *observation*,
  not itself a failure — don't confuse the two; only failed `assert`s make a
  document invalid.
- **`let name="…" value="…"`** binds a variable, at schema, phase, pattern,
  or rule scope (innermost wins).
- **`phase`** selects which patterns run for a given validation, so the same
  schema can offer, say, a strict phase and a lenient one.
- **`key`** declares a named index (`<sch:key name="…" match="…" use="…"/>`)
  so a cross-reference check (`key('name', @ref)`) is linear instead of the
  quadratic cost of scanning the whole document per node.
- **Abstract patterns/rules** (`abstract="true"`, `is-a`, `param`) let a
  rule set be written once and instantiated with different parameters.

For the full eighteen-step walkthrough — namespaces, diagnostics, phases,
abstract patterns, dates, `=` vs `eq`, cross-references and keys, using the
library — see `schematron/spec/tutorial/index.md` in the crate (or
<https://schematron-rust.github.io/> for the same material as a website).

## XPath support: know which binding you're in

The default query binding is **XPath 1.0**, the standard's original target
and where the whole engine's semantics are proven. Schemas that declare
`queryBinding="xslt2"` or `"xpath2"` get a **subset** of XPath 2.0 layered on
top — sequences, `for`/`some`/`every`, dates/times/durations, value
comparisons (`eq`/`ne`/…), `instance of`/`cast as`/`castable as`, exact
`xs:integer` and `xs:decimal` arithmetic (`0.1 + 0.2 = 0.3`), and a numeric
type hierarchy for `instance of` — but XPath 2.0 is a different
language with a different type system, not 1.0 plus extra functions, and the
crate is explicit about exactly where 2.0 still behaves like 1.0 (an
untyped-comparison quirk, the implicit timezone default, and a few others).
Anything genuinely unsupported is a **hard compile-time error naming the
construct**, never a silent wrong answer. See `schematron/spec/xpath2/index.md` before
relying on anything beyond the 1.0 core, and read its divergences section —
it's short and it matters.

Two comparison forms to know when writing `xslt2` schemas: `=` is
*existential* over node-sets/sequences ("does *some* pair match?") and
coerces an untyped value to the other operand's type; `eq` compares
*exactly one* value on each side and is stricter (comparing an untyped
attribute to a number with `eq` is a type error — that's `eq` telling you
`=` or `number(@n) eq 1` is what you meant).

`queryBinding="xslt3"` or `"xpath3"` gets everything XPath 2.0 provides,
plus a subset of XPath 3.0 layered on top: **function items** — inline
function expressions (`function($x) { … }`, genuine closures), named
function references (`name#arity`), and dynamic calls (`$f(1, 2)`) — the
arrow operator (`$x => f()`, sugar for piping a value in as a function's
first argument), string concatenation (`||`), the simple map operator
(`E1 ! E2`, evaluating `E2` once per item of `E1` with that item as the
context item), the `let $v := E return E` expression, EQNames
(`Q{uri}local`, naming an element or attribute by namespace URI directly —
node name tests only, not variables, types, or function references), and
the higher-order sequence functions (`for-each`, `filter`, `fold-left`,
`fold-right`, `for-each-pair`, `function-lookup`, `function-arity`,
`function-name`). Same discipline as 2.0: anything outside the documented
subset is a hard error naming the construct. `sort`, maps, and arrays are
XPath 3.1, not 3.0, and stay unsupported (`xpath31`/`xslt31` bindings are
refused by default); union types in casts and signatures were never
actually XPath 3.0 syntax to begin with. See `schematron/spec/xpath3/index.md`.

## Install

```sh
cargo install schematron-cli  # the `schematron` CLI, including `schematron fake`
brew install schematron-rust/tap/schematron   # the same, with Homebrew (macOS, Linux)
sudo apt-get install schematron               # the same, with APT (Debian, Ubuntu) from https://schematron-rust.github.io/apt
choco install schematron     # the same, with Chocolatey (Windows; pass --version 0.28.0 while moderation finishes)
winget install schematron    # not available yet: microsoft/winget-pkgs#515173 failed Microsoft's validation
cargo add schematron         # the library (version 0.29.0; MSRV 1.99)
```

No feature is on by default: `serde` adds JSON reports, `cli` adds `schematron::cli`, `fake` adds
`schematron::fake`, and `full` turns on all three. The engine itself
uses `quick-xml`, `thiserror`, `regex` and `rust_decimal`, all pure Rust. Runnable examples live
in `schematron/examples/`; the crate README (`schematron/README.md`) is the quickstart.

## Using it

Library:

```rust
use schematron::{Document, Schema};

let schema = Schema::from_path("rules.sch")?;
let document = Document::from_path("data.xml")?;
let report = schema.validate(&document)?;

if !report.is_valid() {
    for failure in report.failures() {
        println!("{}: {}", failure.location, failure.text);
    }
}
```

A `Report` is data, not formatted text — render it as SVRL
(`report.to_svrl()`), JSON (`report.to_json()`), or human-readable text
(`report.to_text()`). See `schematron/spec/api/index.md`.

Command line:

```sh
schematron --schema rules.sch data.xml
```

The default `FileResolver` lets `include`, `document()` and
`pattern/@documents` read any local file they name. For untrusted schemas or
documents, compile with `DirectoryResolver` (confined to one directory) or
`MemoryResolver` (no filesystem).

Phase selection, output format, and flag filtering are all CLI options; see
`schematron/spec/cli/index.md` for the full flag reference.

For a document too large to comfortably hold fully in memory, `--stream`
(or `Schema::validate_streaming`) validates one repeating record at a
time — the document element's direct children, e.g. `<order>` under
`<orders>` — instead of materialising the whole tree. Only for a schema
whose rules can evaluate one record in isolation. Use ordinary validation
when a wrapper rule reads its children or a rule needs another record.
The eligibility check detects some cross-record dependencies, including
sibling axes. See `schematron/spec/streaming/index.md`.

## When a schema seems to do nothing

Reach for `schematron --schema rules.sch --lint` (or `Schema::lint()`) first — it catches the
mistakes the model makes easy without needing a document at all: a rule shadowed
by an earlier rule in the same pattern, an unprefixed name in a namespaced
schema, an empty message, a constant test, an unused variable, a phase that
activates nothing, a key that's declared but never looked up (or looked up
but never declared — the latter is a compile error naming it, not a
silently empty result). See `schematron/spec/linting/index.md`. The other common cause
is the "first matching rule wins" rule above: a later rule you expected to
fire never gets the chance because an earlier one in the same pattern
already claimed the node.

## Where the authoritative detail lives

This skill is a map, not the territory — the crate's `schematron/spec/` directory is
**normative**; if anything here and `schematron/spec/` disagree, trust `schematron/spec/`.

| Want to | Read |
|---|---|
| Learn by example, step by step | `schematron/spec/tutorial/index.md` |
| Every element and attribute | `schematron/spec/data-model/index.md` |
| The validation algorithm, exactly | `schematron/spec/validation/index.md` |
| The XPath 1.0 engine | `schematron/spec/xpath/index.md` |
| The XPath 2.0 subset and its limits | `schematron/spec/xpath2/index.md` |
| The XPath 3.0 subset and its limits | `schematron/spec/xpath3/index.md` |
| SVRL, read and written | `schematron/spec/svrl/index.md` |
| Keys and cross-references | `schematron/spec/keys/index.md` |
| Streaming validation, and what disqualifies it | `schematron/spec/streaming/index.md` |
| Why a schema does nothing | `schematron/spec/linting/index.md` |
| Library API | `schematron/spec/api/index.md` |
| CLI flags and exit codes | `schematron/spec/cli/index.md` |
| Errors vs. findings | `schematron/spec/errors/index.md` |
| Limits and stated divergences | `schematron/spec/conformance/index.md` |

If the question is instead about *changing the crate's own source* — adding
an XPath function, fixing a fuzz crash, the release process — use
`schematron-rust-maintainer-skill`.
