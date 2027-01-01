# schematron

**Schematron in pure Rust.** Rule-based XML validation to ISO/IEC 19757-3,
with no `libxml2`, no XSLT processor, no C toolchain, no FFI, and no `unsafe`.

[![crates.io](https://img.shields.io/crates/v/schematron.svg)](https://crates.io/crates/schematron)
[![docs.rs](https://docs.rs/schematron/badge.svg)](https://docs.rs/schematron)
[![license](https://img.shields.io/crates/l/schematron.svg)](#license)
[![website](https://img.shields.io/badge/website-schematron--rust.github.io-8b3a1f)](https://schematron-rust.github.io/)

<https://schematron-rust.github.io/> is the same material as this README and
`spec/`, in a form you can link someone to: a
[worked example](https://schematron-rust.github.io/example/) of one schema and
two documents with the real output at each step, the
[report formats](https://schematron-rust.github.io/reports/) side by side, and
the [conformance table](https://schematron-rust.github.io/conformance/).

Every other route to Schematron in Rust goes through C: bind to `libxml2`, or
shell out to Saxon, or compile the schema into XSLT and find an XSLT engine to
run it. This crate does none of that. It contains its own XML parser, its own
XPath engine — a complete XPath 1.0 implementation plus documented XPath 2.0
and 3.0 subsets — and its own validator, and it *interprets* a schema
directly rather than transpiling it.

---

## What Schematron is for

DTD, XML Schema, and RELAX NG describe the **shape** a document may take.
Schematron describes the **conditions** a document must satisfy, written as
XPath expressions — so it can express what a grammar cannot:

- co-occurrence rules — "if `@type` is `invoice`, then `total` is required"
- value relationships — "`end` must not precede `start`"
- cross-references between distant parts of a document
- cardinality that depends on content rather than position

Schematron is normally layered *on top of* a grammar, not used instead of one.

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

Read that as: *for every `invoice` element, assert that it has a `total`
child.* `assert` fires when its test is **false**; `report` fires when its
test is **true**.

---

## Install

```sh
cargo add schematron                    # the library
cargo add schematron --features serde   # plus serialization and JSON reports
```

Or the command line tool:

```sh
cargo install schematron-cli                        # Rust, any platform
brew install schematron-rust/tap/schematron         # Homebrew: macOS and Linux
sudo apt install schematron                         # APT: Debian and Ubuntu (after setup below)
choco install schematron                            # Chocolatey: Windows
winget install schematron                           # winget: Windows
```

Debian and Ubuntu (`amd64` and `arm64`), signed with OpenPGP Ed25519 key
`82BF111F447042D14B08AF68D2724C1A0E3153FD`:

```sh
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL https://schematron-rust.github.io/apt/schematron.asc | sudo tee /etc/apt/keyrings/schematron.asc >/dev/null
sudo chmod 644 /etc/apt/keyrings/schematron.asc

cat <<SOURCES | sudo tee /etc/apt/sources.list.d/schematron.sources >/dev/null
Types: deb
URIs: https://schematron-rust.github.io/apt
Suites: ./
Signed-By: /etc/apt/keyrings/schematron.asc
SOURCES

sudo apt update
sudo apt install schematron
```

The 0.28.0 packages are dynamically linked and need glibc 2.30 or newer, which
they do not declare. On an older system, use Cargo or the static binary from
the [latest release](https://github.com/schematron-rust/schematron-rust/releases/latest).
Releases after 0.28.0 are published from those static binaries.

The [Chocolatey package](https://community.chocolatey.org/packages/schematron)
is on the Chocolatey Community Repository: `choco install schematron`. A new
version appears there once it passes moderation; 0.28.0 is approved, and 0.29.1
is awaiting moderation. The winget package is not available yet: Microsoft's
validation reported an executable error for earlier submissions, and
[the 0.29.1 submission](https://github.com/microsoft/winget-pkgs/pull/524932)
is awaiting review.
Windows users can also use Cargo or download a zip from the
[latest release](https://github.com/schematron-rust/schematron-rust/releases/latest).

After `brew tap schematron-rust/tap` and
`brew trust --formula schematron-rust/tap/schematron`, plain
`brew install schematron` works too.

---

## Library

```rust
use schematron::{Document, Schema};

fn main() -> schematron::Result<()> {
    // Compiling is the expensive step: it resolves includes, expands
    // abstractions, and parses every XPath expression in the schema.
    let schema = Schema::from_path("rules.sch")?;
    let document = Document::from_path("data.xml")?;
    let report = schema.validate(&document)?;

    if report.is_valid() {
        println!("valid");
    } else {
        for failure in report.failures() {
            println!("{}: {}", failure.location, failure.text);
        }
    }
    Ok(())
}
```

A report is **data**, not formatted text, so one run renders three ways:

```rust
let svrl = report.to_svrl();   // SVRL, for other Schematron tooling
let json = report.to_json().unwrap();  // JSON (requires the serde feature)
let text = report.to_text();   // for a person
```

It can also be queried directly, instead of scraped back out of text:

```rust
report.is_valid();                  // no assert failed
report.count_failures();            // how many did
report.with_flag("error").count();  // findings the schema flagged as errors
report.count_fired_rules();         // zero here means NO context matched
```

Patterns are independent, so a schema with several of them can evaluate them
on separate threads. The report is identical either way — this is a
performance switch, not a behaviour switch:

```rust
let options = ValidateOptions::new().with_parallel_patterns(true);
let report = schema.validate_with(&document, &options)?;
```

Measure before turning it on: on a small document the threads cost more than
they save. See [spec/validation/](spec/validation/index.md).

`Schema` is immutable and `Send + Sync`. Compile once, validate in parallel:

```rust
use std::sync::Arc;

let schema = Arc::new(Schema::from_path("rules.sch")?);

for path in paths {
    let schema = Arc::clone(&schema);
    std::thread::spawn(move || {
        let document = Document::from_path(path)?;
        schema.validate(&document)
    });
}
```

---

## Command line

`schematron fake` writes documents that satisfy a schema, for test fixtures.
The [parts example](spec/cli/index.md#fake-data) generates a part code
and an order line that refers to it.
From Rust, enable the `fake` feature; see
[`examples/fake_data.rs`](examples/fake_data.rs).

This crate is a thin wrapper over
[`schematron-core`](../schematron-core/) (the implementation),
[`schematron-cli`](../schematron-cli/) (feature `cli`) and
[`schematron-fake`](../schematron-fake/) (feature `fake`). No feature is on by
default; `serde` adds serialization and JSON reports, and `full` turns on all
three.

```sh
schematron --schema rules.sch data.xml
schematron -s rules.sch -p strict -f svrl -o report.svrl data.xml
schematron -s rules.sch --flag error docs/*.xml
cat data.xml | schematron -s rules.sch -
schematron fake -s rules.sch          # an XML document that satisfies it
```

| Exit code | Meaning |
|---|---|
| 0 | every document valid |
| 1 | at least one failed assertion |
| 2 | usage error |
| 3 | schema error |
| 4 | document error |

Two flags worth knowing when a schema is misbehaving:

```sh
schematron -s rules.sch --explain          # what the compiled schema will do
schematron -s rules.sch --verbose data.xml # which rules actually fired
```

Full option list, including `schematron fake`: [spec/cli/](spec/cli/index.md).

Rootless Podman (`FROM scratch` static musl image, non-root `65532:65532`):

```sh
make container-build
podman run --rm --network=none --read-only --cap-drop=ALL \
  --security-opt=no-new-privileges --user 65532:65532 \
  -v "$PWD:/work:ro" localhost/schematron-rust/schematron:0.29.1 \
  -s /work/rules.sch /work/data.xml
```

See the [Podman containerization policy](https://github.com/schematron-rust/schematron-rust/blob/main/spec/containerization-with-podman/index.md).

---

## The one rule to internalise

> Within a single pattern, each node is processed by **at most one** rule: the
> first whose context matches it.

Rules in one pattern compete like the arms of a match expression. This is a
feature — it is how you write "otherwise" branches:

```xml
<pattern>
  <rule context="line[@type='discount']">
    <assert test="number(@amount) &lt; 0">A discount must be negative.</assert>
  </rule>
  <rule context="line">
    <assert test="number(@amount) &gt;= 0">A normal line must not be negative.</assert>
  </rule>
</pattern>
```

— and it is also the most common way to write a schema that silently does
nothing:

```xml
<pattern>
  <rule context="*">…</rule>
  <rule context="invoice">…</rule>  <!-- never runs: * claimed everything -->
</pattern>
```

To apply independent checks to the same node, put them in **separate
patterns**. Patterns do not compete; each gets its own pass over the document.

The second-most common cause of a schema that does nothing is a missing
namespace prefix. XPath 1.0 has no default namespace, so an unprefixed name
matches elements in *no* namespace. Declare a prefix with `<ns>` and use it
everywhere. `--verbose` shows an empty list of fired rules when this is what
has happened.

---

## What is implemented

A summary. [spec/conformance/](spec/conformance/index.md) is authoritative, and
states the limits and deliberate divergences in full.

| Area | Status |
|---|---|
| `schema`, `pattern`, `rule`, `assert`, `report` | Full |
| `ns`, `let`, `phase`, `active`, `include`, `extends` | Full |
| Abstract patterns (`abstract`, `is-a`, `param`) | Full |
| Abstract rules (`rule/@abstract` + `extends`) | Full |
| `diagnostics`, `properties`, `value-of`, `name`, `emph`, `span`, `dir` | Full |
| `@flag`, `@role`, `@subject`, `@see`, `@icon`, `@fpi` | Full |
| `pattern/@documents` | Full |
| `key` and `key()` | Full, as a non-ISO extension — see [spec/keys/](spec/keys/index.md) |
| Phases, `#ALL`, `#DEFAULT`, `@defaultPhase` | Full |
| SVRL output | Full |
| XPath 1.0 — 13 axes, 27 core functions, exact conversion semantics | Full |
| XPath `document()`, with cross-document node-sets | Full |
| XPath 2.0 sequences, dates, durations, type operators, value and node comparisons, `for`, `some`, `every`, ranges, regular expressions | Subset — see [spec/xpath2/](spec/xpath2/index.md) |
| XPath 3.0 function items, `=>`, `\|\|`, `!`, `let`, `Q{uri}local`, `for-each()`, `filter`, `fold-left`, `fold-right`, `for-each-pair`, `function-lookup`/`-arity`/`-name` | Subset — see [spec/xpath3/](spec/xpath3/index.md) |
| `queryBinding="xslt"`, `"xpath"`, or absent | Supported |
| `queryBinding="xslt2"`, `"xpath2"` | Partly — see [spec/xpath2/](spec/xpath2/index.md) |
| `queryBinding="xslt3"`, `"xpath3"` | Partly — see [spec/xpath3/](spec/xpath3/index.md) |
| `queryBinding="xpath31"` and later | Refused by default |
| `extends rule` and `extends href`, with `#fragment` identifiers | Full |
| `document(uri, base)` | Full — resolves against the second argument's first node |
| Streaming validation (`--stream`) | Non-ISO extension for record-local rules. See [streaming limits](spec/streaming/index.md#limits). |
| XPath 2.0 kind tests as node tests — `element()`, `attribute(id)`, `document-node()` | Full, under an `xslt2` binding |

Beyond the standard, the crate lints a schema for constructs that are legal
but almost certainly wrong — a rule shadowed by an earlier one in the same
pattern, an unprefixed name in a namespaced schema, a variable or key nothing
uses, a rule that reports nothing — starting with the two ways a Schematron
schema silently does nothing:

```sh
schematron --schema rules.sch --lint
```

See [spec/linting/](spec/linting/index.md).

A separate check asks a different question — **will this schema behave the
same under another Schematron processor?**

```sh
schematron --schema rules.sch --portability
```

These constructs work here. Some libxslt releases reject a `let` shadowing
an outer one when running the ISO reference implementation. The reference
also skips rules on `comment()` and drops a rule's `@flag`. Each check has a
divergence in [spec/conformance/](spec/conformance/index.md), established by
running both implementations against the same schema. Kept out of `--lint`,
because a linter that reports correct code gets switched off.

XPath 2.0 is a different language, not XPath 1.0 with extra functions. The
crate implements a documented subset of it — regular expressions,
conditionals, and the string and numeric functions schemas actually use — and
makes everything outside that subset a **hard error naming the construct**,
never a wrong answer. [spec/xpath2/](spec/xpath2/index.md) is explicit about what
is in, what is out, and the handful of places where a `xslt2` schema still
evaluates with XPath 1.0 semantics.

---

## Correctness

The differential tests compare the whole corpus with the **ISO Schematron
reference implementation**. The [conformance guide](spec/conformance/index.md#measured-against-the-reference-implementation)
records differences and the cases that depend on your libxslt version.
A [separate comparison](spec/testing/index.md#xpath-20-and-30) checks
XPath 2.0 and 3.0 expressions against Saxon-HE.

```sh
cd schematron-core  # from a checkout of the repository
sh tests/differential/fetch-skeleton.sh /tmp/skeleton
SCHEMATRON_SKELETON=/tmp/skeleton cargo test --test main differential -- --ignored
```

## Security

The XML parser never resolves an external entity and never processes a DTD's
entity declarations. XXE is therefore **structurally impossible** here rather
than merely switched off; a reference to a DTD-declared entity is an error.

The default resolver reads local files and refuses `http:` and `https:` URIs.
Network access is something an application opts into by supplying its own
`Resolver`, never something the library does behind your back. For untrusted
schemas or documents, `DirectoryResolver` confines resolution to a single
canonicalized root directory and `MemoryResolver` disables filesystem access
entirely.

Parse depth, include depth, and expression nesting are all bounded, and
exceeding a bound returns an error rather than exhausting the stack. Six
`cargo-fuzz` targets exist to keep that true.

---

## Performance

Every XPath expression is parsed **once**, when the schema is compiled, and
the compiled schema is reused across documents and across threads. Rule
contexts are evaluated once per document rather than tested node by node, so
matching is linear rather than quadratic in document size. Patterns can
optionally evaluate in parallel.

For a document too large to comfortably hold fully in memory —
`--stream`/`Schema::validate_streaming` — validates one repeating record at
a time instead, for schemas whose rules are local to a record's own
subtree. Use whole-document validation when a wrapper rule reads its
children or a record needs data from another record. Streaming checks the schema first and checks wrapper
expressions when their rule fires. See [spec/streaming/](spec/streaming/index.md).

Indicative figures, and the benchmarks that produce them, are in
[spec/testing/](spec/testing/index.md#benchmarks). Run them yourself with
`cargo bench` — the numbers in any README are somebody else's hardware.

---

## Documentation

[`index.md`](index.md) is the full map. [`AGENTS.md`](AGENTS.md) is the
contributor and agent guide.

The specification is in [`spec/`](spec/), is **normative**, and is written to
be read:

| Document | What it covers |
|---|---|
| [spec/index.md](spec/index.md) | Overview and design principles |
| [spec/tutorial/](spec/tutorial/index.md) | **Start here** — eighteen steps from first rule to real schema |
| [spec/data-model/](spec/data-model/index.md) | Every Schematron element and its Rust type |
| [spec/validation/](spec/validation/index.md) | The validation algorithm, exactly |
| [spec/streaming/](spec/streaming/index.md) | Record-at-a-time streaming validation (`--stream`) |
| [spec/xpath/](spec/xpath/index.md) | The XPath 1.0 engine |
| [spec/xpath2/](spec/xpath2/index.md) | The XPath 2.0 subset, and its limits |
| [spec/xpath3/](spec/xpath3/index.md) | The XPath 3.0 subset: function items, `=>`, `\|\|`, `!`, `let`, `Q{uri}local`, the higher-order sequence functions |
| [spec/xml/](spec/xml/index.md) | The XML parser and data model |
| [spec/parsing/](spec/parsing/index.md) | The five compilation passes |
| [spec/svrl/](spec/svrl/index.md) | The SVRL report format, read and written |
| [spec/keys/](spec/keys/index.md) | Keys, and why a cross-reference check needs one |
| [spec/linting/](spec/linting/index.md) | Catching schemas that silently do nothing |
| [spec/api/](spec/api/index.md) | Library API |
| [spec/cli/](spec/cli/index.md) | Command line interface |
| [spec/errors/](spec/errors/index.md) | Error taxonomy |
| [spec/conformance/](spec/conformance/index.md) | Limits and divergences, stated up front |
| [spec/testing/](spec/testing/index.md) | Tests, fuzzing, benchmarks, lints |
| [spec/rust-msrv-n-minus-2/](spec/rust-msrv-n-minus-2/index.md) | MSRV policy: current stable minus two |
| [spec/roadmap/](spec/roadmap/index.md) | What is next |

If the code and the specification disagree, that is a defect in one of them.

Runnable examples:

```sh
cargo run --example validate_file        # the shortest useful program
cargo run --example report_formats --features serde # include JSON
cargo run --example embedded_schema      # includes served from memory
cargo run --example parallel_validation  # one schema, eight threads
cargo run --example streaming_validation # bounded memory, one record at a time
cargo run --example xpath_engine         # the XPath engine on its own
```

---

## Development

From the root of the repository, whose code is in `schematron-core`:

```sh
bin/ci-local --fast                      # all four crates: format, lints, tests, docs
make test-coverage                       # 100% of core and CLI, 99% of lines of the rest
make ci-minimum-supported-rust-version   # the MSRV boundary, Rust 1.99
```

Slower, run in `schematron-core` when relevant: `cargo bench`, and
`cargo +nightly fuzz run fuzz_validate` (needs `cargo-fuzz`).

The conformance suite lives in `tests/corpus/`. Each case is a directory
holding `schema.sch`, `input.xml`, and `expected.txt`; adding a case means
adding a directory, with no Rust to change.

The documentation is machine-checked: `tests/docs.rs` compiles every schema
shown in the docs, resolves every relative link, and ties duplicated facts —
the MSRV, the CLI flags, the XPath function list — back to their single
source. See [agents/testing.md](agents/testing.md).

### Releases

An AI coding agent may decide a specific, already-landed, gate-passed
change warrants a release, and run the actual `cargo publish` for it — not
only prepare one for a human to run. The same decision also covers
committing, merging into `main`, and pushing `main` and the release tag to
`origin`, bounded by
[`../spec/release-process/`](../spec/release-process/index.md) and
disclosed in [`../AI_STATEMENT.md`](../AI_STATEMENT.md). The maintainer
remains accountable either way; see both documents for exactly what that
does and does not mean.

---

## License

Licensed under any of:

- [MIT License](LICENSES/mit/index.md)
- [Apache License, Version 2.0](LICENSES/apache-2.0/index.md)
- [BSD 3-Clause License](LICENSES/bsd-3-clause/index.md)
- [GNU General Public License version 2 only](LICENSES/gpl-2.0-only/index.md)
- [GNU General Public License version 3 only](LICENSES/gpl-3.0-only/index.md)
- [UK Open Government Licence v3.0](LICENSES/ogl-uk-3.0/index.md)
- [Creative Commons Attribution Share Alike 4.0 International](LICENSES/cc-by-sa-4.0/index.md)

at your option.
