# AGENTS.md

Instructions for AI coding agents working at the `schematron-rust` monorepo root.

`CLAUDE.md` points to this file. Subprojects have their own more specific guides:

| Path | Role | Guide |
|---|---|---|
| `schematron/` | The published `schematron` crate: a thin wrapper over the others, with `spec/`, `examples/` and the changelog | [`schematron/AGENTS.md`](schematron/AGENTS.md) |
| `schematron-core/` | The implementation: `src/`, `tests/`, `benches/`, `fuzz/` | [`schematron/spec/`](schematron/spec/index.md) |
| `schematron-cli/` | The `schematron` command (`clap`) | [`schematron/spec/cli/`](schematron/spec/cli/index.md) |
| `schematron-fake/` | Fake data generation behind `schematron fake` | [`schematron-fake/README.md`](schematron-fake/README.md) |
| `schematron-rust.github.io/` | Public SvelteKit website | [`schematron-rust.github.io/AGENTS.md`](schematron-rust.github.io/AGENTS.md) |
| `spec/` | Repository-level governance and process specs | [`spec/index.md`](spec/index.md) |
| `bin/` | Local CI, coverage, MSRV, and packaging scripts | [`spec/tests/optimizations/index.md`](spec/tests/optimizations/index.md) |

## Repository rules

1. **Specification first.** `schematron/spec/` is normative for crate behaviour; root `spec/` is normative for repository process. Every directory directly under `spec/` must contain `index.md` and be linked from [`spec/index.md`](spec/index.md) (enforced by `schematron/tests/docs.rs`).
2. **Keep `llms.txt` and `llms.json` synced.** Updating root [`llms.txt`](llms.txt) or [`llms.json`](llms.json) requires updating [`schematron-rust.github.io/static/llms.txt`](schematron-rust.github.io/static/llms.txt) and [`schematron-rust.github.io/static/llms.json`](schematron-rust.github.io/static/llms.json) with absolute GitHub `blob/main/` links.
3. **Never weaken safety or CI invariants.** Keep `-D warnings` on `clippy` and `cargo doc`, `overflow-checks = true` in `[profile.release]` (the root `Cargo.toml`, repeated in `schematron-cli/Cargo.toml` for its published crate), `retries = 0` in `.config/nextest.toml`, and `bin/test-packaged-features`.
4. **Stage named files.** Never run `git add -A` or `git add .`, and never force-push.
5. **AI disclosure.** Follow [`CONTRIBUTING.md`](CONTRIBUTING.md) and [`AI_STATEMENT.md`](AI_STATEMENT.md).

## Local CI and git hooks

Run `bin/install-hooks` (or `make install-hooks`) once per clone so `git push` runs [`.githooks/pre-push`](.githooks/pre-push) with 3-mirror stamp deduplication across `origin`'s push URLs (`CI_PRE_PUSH_MODE=smoke|changed|fast|full|off`, `CI_PRE_PUSH_NO_CACHE=1`, `CI_PRE_PUSH_DRY_RUN=1`).

| Command | Purpose |
|---|---|
| `bin/ci-local --smoke` / `make smoke` | Fast fail-fast gate: docs/links/`llms.*` checks, `bin/test-ci-local`, `cargo fmt --check`, single-pass `clippy`, and `nextest --profile smoke --lib` |
| `bin/ci-local --changed [BASE]` / `make test-changed` | Scope-aware gate via `bin/ci-changes` (docs/site-only runs 0 Cargo invocations) |
| `bin/ci-local --fast` / `make ci-fast` | Full Rust local matrix (`--all-features` + `--no-default-features` nextest + doctests, `fuzz/` check, `cargo doc`) |
| `bin/ci-local --full` | Adds `--release` check, `bin/test-packaged-features`, `bin/test-wasm`, and site `pnpm` checks |
| `bin/test-ci-local` / `make test-ci-local` | Self-tests for `bin/ci-changes`, `bin/ci-local`, and 3-mirror `pre-push` deduplication |
| `make test-coverage` | Coverage via `bin/test-coverage [CRATE ...]`: exactly 100% of merged source for `schematron-core` and `schematron-cli`, at least 99% of lines for the other two |
| `make ci-minimum-supported-rust-version` | MSRV (`1.99`) and `N-1` verification |
| `make dist-plan` / `make dist-build` | Inspect the `cargo-dist` plan and build archives and SHA-256 checksums (`dist-workspace.toml`) |
| `make dist-apt TAG=v1.2.3` | Package the released static binaries (`bin/build-deb`), preserve multi-version history, sign with GPG, and push `schematron-rust/apt` (`bin/cargo-dist-apt --deb-dir`) |
| `make container-test-independence` | Rootless Podman build, locked-down checks, Trivy scan, offline `--network=none` rebuild, reproducibility check, signed bundle verification, and loopback `zot` test (`bin/container`) |
