# Testing and local CI optimizations

This specification defines the fast local CI loop, change-aware scope skipping, `cargo-nextest` profiles, clean-room compiler/runner sanitization, and 3-mirror `pre-push` hook deduplication for the `schematron-rust` monorepo.

## Scope and invariants

Local optimizations speed up developer feedback without relaxing any release, safety, or GitHub Actions CI guarantee:

- `-D warnings` remains mandatory for `cargo clippy` and `cargo doc` (`RUSTDOCFLAGS="-D warnings"`).
- The workspace keeps `overflow-checks = true` in `[profile.release]`, alongside `debug = "line-tables-only"` and `split-debuginfo = "unpacked"` in `[profile.dev]`.
- `retries = 0` is enforced in every `nextest` profile (`default`, `ci`, `smoke`) so flaky tests cannot pass by retry.
- `bin/test-packaged-features`, `bin/test-coverage` (100% merged source coverage of `schematron-core` and `schematron-cli`, 99% of the lines of the other two crates), MSRV verification (`1.99`), differential tests, and Playwright site tests remain unaltered.

## Configuration and scripts

### 1. `.config/nextest.toml`

Local and hosted CI check the four crates with `bin/check-crate-settings`.
Each dependency on a sibling must name the release version, including
optional dependencies. A path build can otherwise succeed with a stale
minimum version that lets downstream users select an older patch.
The root `Cargo.toml` holds every profile. `schematron-cli` alone repeats
`[profile.release]`, unchanged, so that `cargo install` of the published crate
keeps overflow checks; Cargo warns that it ignores that copy inside the
workspace. Shared lint policy stays aligned, and crate-specific allowances are
explicit.

The four libraries have distinct rustdoc output directories. The
`schematron` executable only calls `schematron_cli::run()`. Its
`[[bin]]` entry sets `doc = false` so it cannot overwrite the wrapper
library's `target/doc/schematron/index.html`. The CLI library remains
documented in `target/doc/schematron_cli/`.

`cargo nextest` reads this file from the workspace root. `bin/ci-local` uses it in `schematron-core/`, which holds the code and most tests, and tests the other three crates with `cargo test`:

| Profile | `fail-fast` | `retries` | `slow-timeout` | Output levels |
|---|---|---|---|---|
| `default` | `false` | `0` | `60s` | `status-level = "pass"`, `final-status-level = "slow"` |
| `ci` | `false` | `0` | `60s` | default |
| `smoke` | `true` | `0` | — | `status-level = "fail"`, `final-status-level = "slow"` |

`cargo-nextest` does not execute rustdoc tests, so `--fast` and `--full` explicitly run `cargo test --doc` after `cargo nextest run`.

### 2. `bin/ci-changes`

`bin/ci-changes` (POSIX `sh`) classifies changed repository paths (`--stdin`, `--base REF`, or staged + unstaged + untracked working-tree paths) and prints `--format=env` or `--format=human`:

| Scope | Matched paths |
|---|---|
| `rust` | `schematron/*`, `schematron-core/*`, `schematron-cli/*`, `schematron-fake/*`, `Cargo.toml`, `Cargo.lock`, `.cargo/*`, `.config/*`, `rust-toolchain.toml` |
| `site` | `schematron-rust.github.io/*` |
| `scripts` | `bin/*`, `Makefile`, `.githooks/*` |
| `ci` | `.github/*`, `.gitignore`, `Containerfile`, `.containerignore`, `dist-workspace.toml` |
| `docs` | root `*.md`, `spec/*`, `docs/*`, `llms.txt`, `llms.json`, skill directories, `LICENSES/*` |
| `other` | any unmatched path |

Changes strictly inside `docs`, `site`, `scripts`, or `ci` yield `rust=false`, causing `bin/ci-local --changed` to execute **0 Cargo invocations**.
This includes indirect calls from `dist plan`. Script and CI changes still
check the configured targets against `dist-workspace.toml`, and that it
configures no installers: `dist`'s installers download `<app>-<target>`
archives, which the versioned release names never match. Smoke, fast, full
and standalone self-tests also check the generated plan when `dist` is
installed.

A rename counts both its old and new path. Git can quote a whole path
because of one character in the filename. The directory still selects the
same checks. A missing base commit or a failure to list any group of paths
stops the run before it can report an empty or partial change set.

The documentation audit
(`schematron/tests/docs.rs`) also reads files outside `schematron/`, such as
`spec/`, the skill directories, workflows and the website's `package.json`, and
runs with the wrapper tests in every Rust gate, including `--smoke`.
`--changed` skips it when no Rust or unclassified paths changed.

### 3. `bin/ci-local`

`bin/ci-local` (POSIX `sh`) runs cheap checks first and fails fast by default.

The syntax checks also parse YAML in the root and website workflow directories
when Ruby is installed. A malformed reusable workflow can break a release
even when the main test workflow runs successfully.

The hosted crate job runs `bin/test-ci-local --no-cargo`, which includes
`bin/test-release` and `bin/test-container`, so the script tests are not only
local. A section that cannot run prints `SKIP:` with the reason, and the
script's last line lists every skipped section instead of saying that all
passed. With `--no-cargo` the generated `dist` plan is one of them.

`bin/test-release` runs in those self-tests.
It tests the selected Git commit with temporary manifests and simulated
CI responses. When Ruby is available, it also checks the release workflow's
checkout and target directory and runs its packaging step against two
stand-in binaries. Only the matching version may reach the archive.
The download fixture interrupts a transfer for each package generator,
then tests retry and cache reuse. A stand-in describes the release's assets:
a cached or downloaded file that differs from its digest, an asset without
one and a missing asset must be refused, and the winget, Chocolatey,
Homebrew and Debian generators must each reject a well-formed substitute
archive. Windows fixtures pair each installer URL
with its archive checksum, verify the reproducible Chocolatey `.nupkg`
archive and embedded license/verification digests, and exercise failures for
corrupt ZIPs, missing executables, dynamic `vcruntime140` imports and
mismatched architectures. These checks need neither a Cargo build nor a
connection to a forge.

- `--smoke` (default): fast Python/shell checks on `spec/`, `schematron/spec/`, relative Markdown links, `< 40,000`-byte budgets, `llms.txt`/`llms.json` synchronization, and script syntax; `bin/test-ci-local`; `cargo fmt --check`; single-pass `cargo clippy --all-targets -- -D warnings`; and `cargo nextest run --profile smoke --lib` (falling back to `cargo test --lib` when `CARGO_NEXTEST=0` or `cargo-nextest` is absent).
- `--changed [BASE]`: queries `bin/ci-changes` and runs only the gates required for changed scopes.
- Every mode that runs Rust checks also runs `fmt`, `clippy` and tests for `schematron-cli` and `schematron-fake`; `--fast` and `--full` add their warning-free docs.
- `--fast`: `--smoke` checks plus `cargo clippy --all-targets --all-features -- -D warnings`, `cargo nextest run --profile ci` + `cargo test --doc` across both `--all-features` and `--no-default-features`, `cargo check --locked --bins --manifest-path fuzz/Cargo.toml`, and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features`.
- `--full`: `--fast` plus `cargo check --release --locked --all-features`, `python3 bin/test-packaged-features`, `python3 bin/test-wasm` (skipped without its Rust target or Node.js), and `schematron-rust.github.io` `pnpm check`, `pnpm build`, and `pnpm test` when `pnpm` dependencies are installed.
- `--list` prints the execution plan without running checks; `--keep-going` reports all step failures before exiting non-zero.
- Clean-room sanitization unsets `RUSTC_WRAPPER`, `RUSTC_WORKSPACE_WRAPPER`, and any `CARGO_TARGET_*_RUNNER` referencing `kache` unless `CI_KEEP_CACHE=1`.

The Homebrew fixtures in `bin/test-ci-local` use Mach-O and ELF headers
for each target. They check the binary in each bottle byte for byte and
require swapped architectures to fail before the first bottle is created.

The APT fixture in `bin/test-cargo-dist-apt` runs in `bin/test-ci-local`
and the APT workflow. It uses a temporary key and a local Git remote.
It upgrades a repository made by `bin/apt-repo` with
`bin/cargo-dist-apt`. When APT is installed, it refreshes both repositories
at the same file URL with an isolated client cache and verifies both
versions. It also requires that republishing a version with different bytes,
and a source build from a dirty tree, a missing tag or past the tag, leave
the remote and the APT checkout untouched, and that `--deb-dir` publishes the
given packages without running `cargo`. To run that client on macOS, set `CI_APT_TEST_IMAGE` to a
local Debian or Ubuntu Podman image. The container runs offline.

### 4. `.githooks/pre-push` and `bin/install-hooks`

`bin/install-hooks` sets `git config core.hooksPath .githooks` and marks hook files executable. `origin` pushes to three mirrors (`github.com`, `gitlab.com`, `codefloe.com`), so `git push` invokes `.githooks/pre-push` three times.

`.githooks/pre-push` records the pushed object IDs and the arguments passed
to `bin/ci-local` in `$(git rev-parse --git-dir)/ci-local-pre-push.stamp`.
Mirrors can reuse a pass when both match. In `changed` mode this includes
the comparison commit, which can differ between mirrors.

- `ci-local` tests the working tree. The hook can reuse a pass only when
  every pushed ref resolves to `HEAD` and the tree is clean, including
  untracked files hidden by Git's display settings. It checks the tree and
  `HEAD` again before recording a pass. Starting a fresh check of the pushed
  tree invalidates the previous stamp, so a failed rerun cannot leave a
  reusable pass. A dry run leaves the stamp untouched.
- `changed` mode compares with the commit the remote already has. Only a
  new ref uses the merge base with `<remote>/main`. If the required commit
  is unavailable locally, the hook runs `--smoke`.
- A push that only deletes refs runs nothing.
- The hook and `bin/test-ci-local` unset git's repository variables, which git
  sets for hooks in linked worktrees; left set, the self-tests' temporary
  `git init` and `git commit` act on the real repository.

Supported environment variables:

- `CI_PRE_PUSH_MODE=smoke|changed|fast|full|off` (default `smoke`)
- `CI_PRE_PUSH_NO_CACHE=1` (bypass stamp reuse)
- `CI_PRE_PUSH_DRY_RUN=1` (print action without running `bin/ci-local` or writing the stamp)

### 5. `Makefile` targets

Root `Makefile` exposes `.PHONY` targets `smoke`, `test-changed`, `ci-fast`, `test-ci-local`, and `install-hooks` alongside existing publishing and verification targets.

## Measured timings

Measured on Apple Silicon (`aarch64-apple-darwin`, Rust `1.100.1`, `cargo-nextest 0.9.149`) with `/usr/bin/time -p`:

| Command | Real (s) | User (s) | Sys (s) | Notes |
|---|---|---|---|---|
| `cargo test` (baseline) | 45.58 | 91.95 | 7.30 | 507 unit + 6 bin + 536 integration (4 ignored) + 43 doctests |
| `cargo test --all-features` (baseline) | 40.94 | 80.57 | 5.11 | 507 unit + 6 bin + 536 integration (4 ignored) + 43 doctests |
| `cargo test --no-default-features` (baseline) | 44.95 | 92.19 | 6.59 | 506 unit + 500 integration (2 ignored) + 42 doctests |
| `cargo clippy --all-targets --all-features -- -D warnings` | 2.30 | 3.65 | 0.58 | Warm target cache |
| `cargo nextest run --profile smoke --lib` | 3.00 | 7.02 | 1.83 | 507 unit tests, clean-room env |
| `bin/ci-local --smoke` | 4.96 | 7.89 | 2.72 | Fast doc/link checks + `bin/test-ci-local` + `fmt` + `clippy` + `nextest smoke --lib` |
| `bin/ci-local --changed` | 6.79 | 10.67 | 2.61 | Mixed change set (`rust`, `site`, `docs`, `scripts`), including `pnpm check` |

## Deferred CI matrix

To keep `--smoke` under a few seconds locally, the following remain in `--fast`, `--full`, `Makefile`, or `.github/workflows/ci.yml`:

| Check | Where it runs |
|---|---|
| Integration suite (`tests/main.rs`), doctests, `--no-default-features`, `fuzz/` check, `cargo doc` | `bin/ci-local --fast`, CI `crate` job |
| `--release` check, `bin/test-packaged-features`, `bin/test-wasm`, full `pnpm` site build + Playwright | `bin/ci-local --full`, CI `crate` / `site` jobs |
| `cargo deny check` | CI `dependencies` job |
| Cross-OS (`macos-15-intel`, `windows-latest`) | CI `native` job, all four crates in one job for each system |
| Differential (`xsltproc` ISO skeleton + Saxon-HE) | CI `differential` job |
| Coverage of all four crates (`bin/test-coverage`) | `make test-coverage`, CI `coverage` job |
| MSRV boundary (`1.99` / `1.100`) | `make ci-minimum-supported-rust-version`, CI `msrv` job |
