# AGENTS.md

Instructions for AI agents working in this repository. Humans: this is a
useful orientation too, but [`index.md`](index.md) is the friendlier door.

`CLAUDE.md` is a pointer to this file. This file is the single source of
truth for agent instructions; do not duplicate its content elsewhere.

## Specification Driven Development

**The `spec/` directory is the source of truth.** 
- Before doing anything read all files inside the `spec/` directory using your file-reading tools.
- Treat all files inside `spec/` as strict requirements. Where any file disagrees with the spec, the spec wins: fix the file, or change the spec on purpose and bring the other files into line in the same commit. 
- Do not improvise structure, style, or citation practice.

## What this repository is

`schematron` — a **pure Rust** implementation of ISO/IEC 19757-3 Schematron:
rule-based XML validation. No `libxml2`, no XSLT processor, no C toolchain,
no FFI, no `unsafe`. The crate contains its own XML parser, its own XPath 1.0
engine, and its own validator.

The specification lives in [`spec/`](spec/) and is **normative**. If code and
spec disagree, that is a defect in one of them — decide which, fix it, and say
which you changed.

## Before you change anything

Read, in this order:

1. [`spec/index.md`](spec/index.md) — what the project is and is not
2. [`agents/architecture.md`](agents/architecture.md) — the four layers and why they are separate
3. [`agents/invariants.md`](agents/invariants.md) — **the things that must never break**
4. [`agents/conventions.md`](agents/conventions.md) — how code here is written
5. [`agents/testing.md`](agents/testing.md) — how to prove a change works
6. [`agents/tasks.md`](agents/tasks.md) — recipes for the common jobs

## The commands that gate a change

Every one of these must pass before you claim a change is done:

```sh
cd ../schematron-core                         # the code lives here
cargo test --all-features                     # unit, integration, corpus, doc tests
cargo clippy --all-targets --all-features -- -D warnings
cargo doc --no-deps --all-features            # must be warning-free
cargo +1.99 test --all-features               # the MSRV boundary
```

The documentation audit, the command and the fake data are tested in the other
three crates. `bin/ci-local --fast`, from the repository root, covers all four.

Faster local runs with cargo-nextest (optional; `.config/nextest.toml` at the repository root):

```sh
cargo nextest run --all-features    # one process per test
cargo test --doc --all-features     # nextest skips doctests
cargo nextest run --all-features --test main --run-ignored only differential   # the ignored differential tests
```

The `cargo test` gate above is unchanged, and `bin/test-coverage` still uses
`cargo llvm-cov`. `fuzz/` is outside the workspace and is not run by nextest.
Retries are off so a flaky test is never hidden.

CI also enforces two quick checks, so run them before pushing:

```sh
cargo fmt --check                             # formatting
cargo deny check                              # advisories, licenses, sources; see deny.toml
```

Slower, run when relevant:

```sh
cargo bench                                   # criterion; see agents/testing.md
cargo +nightly fuzz run fuzz_validate -- -max_total_time=60 -report_slow_units=30

# Agreement with the ISO reference implementation, curated and generated.
# Needs xsltproc and the skeleton; see spec/testing/.
SCHEMATRON_SKELETON=/path/to/skeleton cargo test --test main differential -- --ignored

# Selected XPath 2.0 and 3.0 expressions against Saxon-HE (Java required).
jars=$(mktemp -d)
sh tests/differential/fetch-saxon.sh "$jars"
SCHEMATRON_SAXON="$jars" cargo test --test main xpath_reference -- --ignored
```

If a command fails for a reason unrelated to your change, say so explicitly
rather than working around it silently.

## Releasing

The recipe is [`agents/tasks.md`](agents/tasks.md#release); it is not
repeated here. What's worth stating in this file specifically: an agent
working here may decide that a specific, already-landed, gate-passed
change warrants a release, and run the real `cargo publish` for it —
not only prepare one and wait to be told. The same decision also covers
committing, merging into `main`, and pushing `main` and the release tag to
`origin` — the whole pipeline, not publish alone — and to every other release
channel. That authorization is
bounded by [`../spec/release-process/`](../spec/release-process/index.md);
it does not relax the recipe's own gates, and it does not extend to
deciding what a release *claims*. See [`../AI_STATEMENT.md`](../AI_STATEMENT.md)
for the full disclosure this is part of.

## The one domain rule to internalise

> Within a single Schematron pattern, each node is processed by **at most one**
> rule: the first whose context matches it.

Rules in one pattern compete like the arms of a match expression; rules in
different patterns do not. Almost every confusing Schematron result traces
back to this, or to a missing namespace prefix. See
[`spec/validation/`](spec/validation/index.md).

## Non-negotiables

These are in [`agents/invariants.md`](agents/invariants.md) with reasoning.
The short version:

- **No `unsafe`.** The crate is `#![forbid(unsafe_code)]`.
- **No C dependencies, no FFI, no XSLT.** That is the whole point of the crate.
- **No external entity resolution, ever.** XXE must stay structurally
  impossible, not merely disabled.
- **No implicit network access.** The default resolver refuses `http(s)`.
- **An evaluation error is never silently a false assertion.** That would let
  a broken schema report a clean bill of health.
- **A malformed input is an error, never a panic.** Six fuzz targets enforce
  this.
- **Every XPath expression is parsed once, at schema compile time.**

## How to write here

Match the surrounding code. Specifically:

- Comments explain **why**, never what. If a comment restates the code,
  delete it. See [`agents/conventions.md`](agents/conventions.md).
- Every public item has a rustdoc comment; `missing_docs` is a warning and
  `cargo doc` must stay clean.
- Errors name what failed **and where**. A message reading only "invalid
  XPath" costs the reader more time than the crate saved them.
- Prefer a test that fails on the real defect over a test that passes.

## Scope discipline

- The code is in [`schematron-core/`](../schematron-core/): paths below that begin
  `src/`, `tests/`, `benches/` or `fuzz/` are relative to it (except
  `tests/docs.rs`, which is here). Run those `cargo` commands from there.

- The specification is the contract. Changing behaviour means changing
  `spec/` in the same edit, not later.
- Do not add dependencies without a stated reason, and list each new direct
  one in the [cryptography inventory](../spec/post-quantum-cryptography/inventory.md).
  The workspace currently depends
  on `quick-xml`, `thiserror`, `regex` (XPath 2.0's `matches()` and
  `replace()`), and `rust_decimal` (exact `xs:decimal` and `xs:integer`), plus `serde`/`serde_json` behind the `serde` feature (`default = []` on `schematron`, enabled by default on `schematron-core` and `schematron-cli`). `clap` belongs to
  `../schematron-cli/` and `regex-syntax` belongs to `../schematron-fake/`. The `schematron` crate itself is a thin wrapper:
  logic goes in `schematron-core`.
- Do not "fix" XPath 1.0's surprising semantics. Existential node-set
  comparison, NaN-yielding conversions, and the no-exponent number format are
  correct and deliberate.
- Do not raise the MSRV outside its policy. See
  [`spec/rust-msrv-n-minus-2/`](spec/rust-msrv-n-minus-2/index.md).

## Where facts live

Single source of truth, enforced by `tests/docs.rs` and
`../schematron-cli/tests/cli.rs`:

| Fact | Lives in | Enforced by |
|---|---|---|
| MSRV | the four `Cargo.toml` files | `every_crate_has_the_same_version_and_msrv`, `the_msrv_spec_agrees_with_cargo_toml` |
| CLI flags | `schematron-cli/src/lib.rs` | `every_cli_flag_is_documented_and_every_documented_flag_exists` |
| Exit codes | `schematron-cli/src/lib.rs` | `every_documented_exit_code_is_described_consistently` |
| XPath functions | `src/xpath/functions.rs` | `the_xpath_function_list_in_the_spec_matches_the_engine` |
| Schema examples | the `.sch` and Markdown files | `every_documented_schema_compiles` |
| Conformance | `spec/conformance/` | reviewed by hand |

If you add a fact that appears in two places, add a test tying them together.
