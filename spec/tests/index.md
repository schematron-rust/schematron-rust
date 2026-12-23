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
| E32 | Local CI specification matches four crates | The nextest path and the scope table name `schematron-core` |
