---
name: schematron-rust-maintainer-skill
description: Work on the schematron-rust repository itself — the four crates of the pure Rust ISO/IEC 19757-3 Schematron validator, and the companion website. Covers the spec-first workflow, the four-command gate every change must pass, the invariants that must never break, task recipes for common changes (add an XPath function, add a lint, fix a fuzz crash, bump MSRV, release), and repository/testing conventions. Use when the user asks to implement a feature, fix a bug, add or change XPath/Schematron behavior, add a lint, review an invariant, or otherwise change code, tests, or spec/ in this repository.
---

# Maintaining schematron-rust

You're changing **this repository's own source** — its four crates, its
website, or the repository-level `spec/`. If the user instead wants help
*using* Schematron or the crate as a dependency, use `schematron-skill`.

## Repository shape

A monorepo of four crates and a website, plus repository-level governance:

| Path | What it is |
|---|---|
| `schematron-core/` | The code: pure Rust ISO/IEC 19757-3 Schematron — own XML parser, own XPath engine, own validator — with its `tests/`, `benches/` and `fuzz/`. `#![forbid(unsafe_code)]`. No `libxml2`, no XSLT processor, no C toolchain, no FFI. |
| `schematron/` | The library crate people depend on: a thin wrapper that selects features, with `spec/`, `agents/`, `examples/`, `CHANGELOG.md` and the documentation audit. |
| `schematron-cli/` | The `schematron` command. |
| `schematron-fake/` | Fake data generation, behind `schematron fake`. |
| `schematron-rust.github.io/` | The public site, a SvelteKit project deployed to GitHub Pages; see its own `AGENTS.md`. |
| `spec/` (repo root) | Normative for the **repository**: governance, funding, publishing policy — not XPath semantics. |
| `schematron/spec/` | Normative for the **crates**: every behavior. If code and spec disagree, that's a defect in one of them — decide which, fix it, say which you changed. |

Almost all code changes are in `schematron-core/`, with their specification in
`schematron/spec/`. The guide in `schematron/` is authoritative and more
specific than anything here or in the root `CONTRIBUTING.md`:
**read `schematron/AGENTS.md` before changing code** (`schematron/CLAUDE.md`
just points to it — don't duplicate it, and don't trust a copy of it that
isn't that file, including this skill's summary below if the two ever
disagree).

## Repo-level tooling

The root `Cargo.toml` is one workspace with one lockfile, `target/` and set of profiles; the gates run `cargo` inside each crate directory (currently `0.29.1`, MSRV 1.99, all four alike). The code, `fuzz/` and `benches/` are in `schematron-core/`; `schematron/` is the feature-flag wrapper holding `spec/`, `examples/` and `CHANGELOG.md`; `schematron-cli/` and `schematron-fake/` sit on the core. Root `Makefile` targets: `smoke`, `test-changed`, `ci-fast`, `test-ci-local`, `install-hooks`, `test-coverage`, `ci-minimum-supported-rust-version`,
`test-benchmarks`, `github-pages` / `publish` (push the site subtree), `dist-plan`, `dist-build` (`cargo-dist`, `dist-workspace.toml`), `dist-apt TAG=vX.Y.Z` (`bin/build-deb`, then `bin/cargo-dist-apt --deb-dir`), `container-build`, `container-test`, `container-test-registry`, `container-scan`, `container-bundle`, `container-test-independence`. Scripts in `bin/`: `ci-local`, `ci-changes`, `container`, `install-hooks`, `test-ci-local`, `make-ci-minimum-supported-rust-version`,
`make-github-pages`, `test-benchmarks`, `test-coverage`, `test-packaged-features`, `test-wasm`, `check-release` (run before `cargo publish`), `homebrew-formula`, `winget-manifest`, `chocolatey-package`, `build-deb`, `apt-repo`, `cargo-dist-apt`, plus `.githooks/pre-push` (3-mirror stamp deduplication). Repo-level `spec/` holds governance and policy
(`release-process`, `trusted-publishing`, `rust-msrv-n-minus-2`, `rust-checked-arithmetic`, `dependabot`, `agent-skills`, `tests`, ...); CI is in
`.github/workflows/`. Plan and backlog: `plan.md`, `tasks.md`. Governance/contribution: `MAINTAINERS.md`, `CONTRIBUTING.md`, `SECURITY.md`,
`AI_STATEMENT.md`.

## Before changing anything, read (in this order)

1. `schematron/spec/index.md` — what the project is and is not
2. `schematron/agents/architecture.md` — the four layers and why they're separate
3. `schematron/agents/invariants.md` — **the things that must never break**
4. `schematron/agents/conventions.md` — how code here is written
5. `schematron/agents/testing.md` — how to prove a change works
6. `schematron/agents/tasks.md` — recipes for the common jobs

## The gate — every change, no exceptions

Run from the repository root, because the code is not in `schematron/`:

```sh
bin/ci-local --fast                      # all four crates: format, lints, tests, docs
make test-coverage                       # 100% of core and CLI, 99% of lines of the rest
make ci-minimum-supported-rust-version   # the MSRV boundary, Rust 1.99
```

Do not report a change as done on a partial run. If a gate fails for a
reason unrelated to your change, say so explicitly — don't describe the work
as complete or work around it silently.

All integration tests are one binary: a new `tests/*.rs` file needs a `mod`
line in `tests/main.rs`. CI also type-checks the fuzz crate
(`cargo check --locked --bins --manifest-path fuzz/Cargo.toml`).

Slower, run when relevant: `cargo bench` (criterion), `cargo +nightly fuzz
run <target> -- -max_total_time=60`, and the differential suite against the
ISO reference implementation (needs `xsltproc` and a skeleton; see
`schematron/spec/testing/index.md`).

## Non-negotiables

`schematron/AGENTS.md`'s own "Non-negotiables" section, verbatim in
substance (full reasoning and tests for each are in
`schematron/agents/invariants.md` — read it, don't rely on this compressed
list, and don't let this list itself drift from `AGENTS.md`'s):

- **No `unsafe`, ever.** The crate is `#![forbid(unsafe_code)]`.
- **No C dependencies, no FFI, no XSLT transpilation.** That's the point of
  the crate.
- **External entities are never resolved.** XXE must stay *structurally*
  impossible, not merely switched off — don't add DTD entity support "for
  convenience."
- **No implicit network access.** The default resolver refuses `http(s)`,
  including through `document()`.
- **An evaluation error is never silently a false assertion.** Downgrading a
  broken schema to "the test was false" can turn a real defect into a clean
  bill of health — the single most dangerous failure mode for a validator.
- **Malformed input is an error, never a panic.** Depth is bounded
  everywhere (XPath parser, XML parser, includes, `extends` chains); six
  fuzz targets enforce this.
- **Every XPath expression is parsed once, at schema compile time.**

## Other invariants worth knowing

Not on `AGENTS.md`'s "Non-negotiables" list itself, but stated elsewhere in
`AGENTS.md`/`agents/invariants.md` and just as easy to break by accident:

- **A finding is not an error**, and **a successful `report` is not a
  failure** — keep `assert`/`report` and `Err`/`Report` semantics distinct.
- **First matching rule wins**, within a pattern — "the one domain rule to
  internalise," per `AGENTS.md`; patterns never compete with each other.
- **`castable as` reports, `cast as` raises** — same check, different
  failure behavior, deliberately.
- **Don't "fix" XPath 1.0's surprising-but-correct semantics** — existential
  node-set comparison, NaN-yielding conversions, the empty-node-set-vs-
  boolean case, `sum()`'s positive zero, no-exponent number formatting.
  Each is deliberate, tested, and matches every other conformant processor;
  "simplifying" one makes the engine wrong, not cleaner.

## Task recipes

`schematron/agents/tasks.md` has step-by-step recipes for: adding a
Schematron semantics test (almost always a corpus case, not Rust — see
below), adding an XPath function, adding a new XPath *syntax* construct — an
operator or expression form, not a function, which touches more of the
codebase and has its own recipe — adding a CLI flag, adding a Schematron
element/attribute, changing validation behavior, fixing a fuzz crash, adding
a lint, investigating "this schema does nothing," bumping the MSRV, adding a
dependency, and the release checklist. Use them rather than improvising the
shape of a change.

**The release recipe is the one with standing governance behind it, not
just a checklist.** [`spec/release-process/`](../spec/release-process/index.md)
(repo root) authorizes an agent working in this repository to decide, on
its own, that a landed, gate-passed change warrants a release — and to
carry out the whole thing: commit, merge into `main`, push `main` and the
release tag to `origin`, and `cargo publish`. That is bounded — a live
interactive session only, the existing `cargo login` credential and the
`origin` remote only, never inventing what a release *claims* — read the
document's §§1–4 before relying on it, don't just skim this paragraph.
`AI_STATEMENT.md` (repo root) discloses this as the one **autonomous** row
in an otherwise directed practice.

## Testing shape

`schematron/agents/testing.md` covers the layers and which to reach for.
The one most contributors miss: a new Schematron **semantics** test is
almost always a corpus case under `schematron-core/tests/corpus/` — one
directory, three files (schema, document, expected report), no Rust — not a
new `#[test]` function. Reach for Rust tests for engine internals (XPath
evaluation, parsing, lexing) instead.

## Where facts live (don't duplicate a fact across two places)

Enforced by `schematron/tests/docs.rs` and `schematron-cli/tests/cli.rs` (run as `--test main`) — if you add a fact that
exists in two places, add a test tying them together, the way these already
are:

| Fact | Lives in | Enforced by |
|---|---|---|
| MSRV | the four `Cargo.toml` files | `every_crate_has_the_same_version_and_msrv`, `the_msrv_spec_agrees_with_cargo_toml` |
| CLI flags | `schematron-cli/src/lib.rs` | `every_cli_flag_is_documented_and_every_documented_flag_exists` |
| Exit codes | `schematron-cli/src/lib.rs` | `every_documented_exit_code_is_described_consistently` |
| XPath functions (1.0/2.0/3.0) | `schematron-core/src/xpath/functions.rs` | `the_xpath_function_list_in_the_spec_matches_the_engine` and its `_two_`/`_three_` counterparts |
| Schema examples | the `.sch`/Markdown files | `every_documented_schema_compiles` |
| Conformance | `schematron/spec/conformance/` | reviewed by hand |

## Scope discipline

- Changing behavior means changing the relevant `schematron/spec/` document
  in the **same commit** as the code — not a follow-up.
- Don't add a dependency without a stated reason (today: `quick-xml`,
  `thiserror`, `regex`, `regex-syntax` (the case folding behind `regex`'s `i`
  flag; `schematron-fake` uses it too), `rust_decimal`, plus
  `serde`/`serde_json` behind the `serde` feature; `clap` belongs to
  `schematron-cli`).
- Don't raise the MSRV outside its policy —
  `schematron/spec/rust-msrv-n-minus-2/index.md`.
- Comments explain **why**, never what; a comment restating the code gets
  deleted, not kept. Every public item gets a rustdoc comment (`missing_docs`
  is a warning; `cargo doc` must stay clean).
- When a change is risky or touches an engine invariant (numeric
  representation, the fast-path/evaluator agreement in `matched_nodes`, rule
  claim storage), prefer the narrowest change that closes the actual gap
  over a more "complete" one that puts a proven invariant at risk — see how
  `schematron/spec/roadmap/index.md`'s "Next" section reasons about
  trade-offs it has deliberately not taken.

## Style precedent worth copying

The commit that lands a feature typically: implements it across
`ast.rs`/`lexer.rs`/`parser.rs`/`eval.rs` (or the relevant layer), adds
integration tests in the matching `tests/*.rs` file, updates the
`schematron/spec/` document(s) for the behavior, adds a `CHANGELOG.md` entry
naming what changed for someone who already depends on the crate, and states
its SemVer reasoning explicitly (in 0.x, a breaking change is a **minor**
bump) plus a verification line naming what was run. Look at a recent feature
commit's message before writing your own.
