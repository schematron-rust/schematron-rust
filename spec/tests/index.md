# Repository testing and local CI

Repository-level test orchestration, change classification, and local CI gates live in [`bin/`](../../bin/ci-local) and [`.githooks/`](../../.githooks/pre-push). Crate-level testing layers, corpus cases, differential harnesses, fuzzing, benchmarks, and coverage requirements remain specified in [`schematron/spec/testing/`](../../schematron/spec/testing/index.md).

## Documents

| Document | Status | Covers |
|---|---|---|
| [Testing and local CI optimizations](optimizations/index.md) | Implemented | `nextest` profiles, `bin/ci-changes`, `bin/ci-local`, pre-push 4-mirror deduplication, baseline vs smoke timings, and the deferred CI matrix |

## Open work

From the [2026-12-22 audit](../../tasks.md#audit-2026-12-22):

| ID | Work | Done when |
|---|---|---|
| E20 | Coverage gate for all four crates | CI fails if `schematron-cli`, `schematron-fake` or the `schematron` binary falls below 99% of lines; `schematron-core` stays at 100% |
| E21 | Feature and package tests for all four crates | CI builds `schematron` with `fake` and with no default features, and tests each packaged archive |
| E22 | One documented contributor gate | A defect in `schematron-core` fails the commands in `CONTRIBUTING.md` |
| E25 | Scripts that do not depend on `PATH` order | `bin/test-coverage` and the MSRV script work, or name the cause, when another `cargo` comes before rustup's |
| E32 | Local CI specification matches four crates | The nextest path and the scope table name `schematron-core` |
