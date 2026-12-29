# Rust MSRV — current N-2

This repository's **Minimum Supported Rust Version (MSRV)** is **the current
stable Rust release minus two**: if the current stable release is `1.N`, the
MSRV is `1.(N-2)`.

This is a project policy that governs the Rust toolchain the code in this
repository may assume.

## The rule

- Let `1.N` be the latest stable Rust release published by the Rust project.
- The MSRV MUST be `1.(N-2)`.
- The four crates, their tests, benchmarks and examples MUST compile with the
  MSRV toolchain. A language or standard-library feature stabilized after the
  MSRV MUST NOT be used.
- Only the minor version is pinned. Any patch release of the MSRV minor
  version (`1.(N-2).x`) is acceptable, and the recorded value names the minor
  version only (`"1.99"`, not `"1.99.0"`), matching how `cargo` itself treats
  `rust-version`.
- Pre-release channels (beta, nightly) are never the MSRV and MUST NOT be
  required by any target this policy covers.

## Where the MSRV is recorded

This repository has four Rust crates in one Cargo workspace. They do not inherit
this value from it, so each published manifest states it. Each declares the same
value:

| Location                       | Form                                    |
| ------------------------------ | --------------------------------------- |
| `schematron-core/Cargo.toml`   | `[package] rust-version = "1.(N-2)"`    |
| `schematron-fake/Cargo.toml`   | the same                                |
| `schematron-cli/Cargo.toml`    | the same                                |
| `schematron/Cargo.toml`        | the same                                |
| `.github/workflows/ci.yml`     | an `msrv` job that reads the first pin  |

`cargo` refuses to build a crate with an older toolchain than its
`rust-version`, and downstream consumers see the value in the published
metadata. The four must be equal: the test
`every_crate_has_the_same_version_and_msrv` in `schematron/tests/docs.rs`
fails otherwise. CI and `bin/make-ci-minimum-supported-rust-version` keep no
copy of their own. Both read `schematron-core/Cargo.toml` when they run.

`schematron-core/fuzz/` is a separate package that no crate depends on. It
is nightly-only (`cargo-fuzz` requires nightly), so this policy does not apply
to it.

## Maintenance

When a new stable Rust release `1.N` appears, the MSRV becomes `1.(N-2)`
**in the same change** that observes the release:

1. Set `rust-version` in all four `Cargo.toml` files to `1.(N-2)`.
2. Run `make ci-minimum-supported-rust-version` from the repository root and fix anything the older toolchain rejects — the MSRV is a floor the
   code must meet, not a ceiling on what the code may need.
3. Nothing needs updating in CI: the `msrv` job reads the value set in step 1.

Raising the MSRV is therefore routine and expected, not a breaking change to
be avoided. Lowering it below N-2 to support an older consumer would be a
deliberate exception to this policy, not a convenience, and should be
justified in the commit that does it.

## CI enforcement

CI MUST verify the MSRV, not merely declare it. The `msrv` job installs the
exact toolchain named by `schematron-core/Cargo.toml`'s `rust-version` and runs
the tests of all four crates with it and the next minor release, including
the wrapper's feature-gated examples (`cargo check` is enough to prove the
MSRV question — "does this compile" — but this job runs the full test suite
so a toolchain-specific behavior difference cannot slip through either).

The `msrv` job is separate from the `crate` job (which tests, lints, and
builds docs on current stable) so a failure names the cause directly: `crate`
red means a regression on the toolchain the code is actually developed
against, `msrv` red means the code started requiring a newer toolchain than
the policy allows.

## Local verification

From the repository root, `make ci-minimum-supported-rust-version` checks
all targets of `schematron-core` and `schematron` with all features, then runs the tests of all
four crates, on each of the two older supported Rust minors. It uses the workspace's committed lockfile and
accepts rustup host toolchains installed by minor or by patch version.
A missing toolchain or failed check makes the command fail.

The crate records the release numbers in its [MSRV specification](../../schematron/spec/rust-msrv-n-minus-2/index.md).
