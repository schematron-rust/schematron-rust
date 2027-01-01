# Production readiness tasks

## Remaining work (as of 2027-01-01)

Check each channel's current state before acting on it; reviews and
moderation move on their own.

### Releases and channels

- [ ] **Verify the Homebrew install.** From an account that can write to
  `/opt/homebrew`, run `brew update && brew upgrade
  schematron-rust/tap/schematron`; it must say `Pouring`.
- [ ] **Chocolatey moderation of 0.29.1.** Submitted, pending. 0.28.0 and
  0.29.0 are approved.
- [ ] **Installation notes.** `README.md`, `llms.txt`, `llms.json`, both crate
  READMEs, the website's copies and its CLI page say 0.28.0 is the approved
  Chocolatey version; 0.29.0 has since been approved. Update them, together
  with the winget wording once a submission is merged, then `make publish`.
- [ ] **winget.** [524932](https://github.com/microsoft/winget-pkgs/pull/524932)
  (0.29.1) awaits review. The older submissions 515173, 517372, 518228 and
  524774 are still open; the recommendation is to close them, since their
  executables exit 2 when run with no arguments. Closing them is the
  maintainer's call. After a merge, verify `winget install schematron`.
- [ ] **Container image.** Decide the registry destination and who holds the
  signing key; no release has published an image.

### Release process

- [ ] **Publish-age rule.** The maintainer's Cargo configuration refuses
  dependencies newer than 2 days, so publishing `schematron-fake`,
  `schematron-cli` and `schematron` right after `schematron-core` fails. For
  0.29.0 and 0.29.1 the agent set
  `CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow` for those three, after
  checking that each dry run's lockfile had no version missing from the
  committed `Cargo.lock`. Decide whether that is acceptable and, if so, write
  it into `spec/release-process/`.
- [ ] **Hung SSH connections.** One `make publish` push and one `git fetch`
  stalled until stopped (the first for over an hour). Consider
  `GIT_SSH_COMMAND` with `ConnectTimeout` and `ServerAliveInterval` in the
  `publish` target.

### Quality

- [ ] **Benchmarks.** Compare against `v0.28.0` on a quiet machine. The run
  for 0.29.0 was too noisy to show a regression or rule one out.
- [ ] **Flaky CLI test.** `a_standard_output_that_cannot_be_written_is_a_usage_error`
  got exit 0 instead of 2 once, under coverage, then passed 20 runs alone.
  Unconfirmed guess: on macOS another test's child process inherits the pipe's
  read end before it is closed, so the write succeeds.
- [ ] **Flaky website test.** "TextSizePicker offers four sizes" failed once
  and passed on rerun.

## Release 0.29.1 handoff (2027-01-01)

`schematron` with no arguments now prints the help and exits 0.

- [x] Published all four crates `0.29.1` to crates.io, pushed `main`
  (`1c29e9a`) and tag `v0.29.1` to all three `origin` mirrors, and published
  the [release archives](https://github.com/schematron-rust/schematron-rust/releases/tag/v0.29.1)
  ([run](https://github.com/schematron-rust/schematron-rust/actions/runs/53175677617),
  including the winget, Chocolatey and APT package tests).
- [x] **Homebrew 0.29.1.** Bottles and formula (`9ee2618`) published.
- [ ] **Check Homebrew 0.29.1 installs** and says `Pouring`, from an account
  that can write to `/opt/homebrew`.
- [x] **APT 0.29.1.** Published (`schematron-rust/apt` `5de0571`).
- [x] **Chocolatey 0.29.1.** Pushed; awaiting moderation.
- [ ] **winget 0.29.1.** [Pull request 524932](https://github.com/microsoft/winget-pkgs/pull/524932)
  awaits review. Once one submission is merged, close the others (515173,
  517372, 518228, 524774).
- Benchmarks were not rerun: the only code change is how the command reads an
  empty argument list.

## Release 0.29.0 handoff (2027-01-01)

- [x] Published all four crates `0.29.0` to crates.io, pushed `main`
  (`f8c33ed`) and tag `v0.29.0` to all three `origin` mirrors, verified
  [CI](https://github.com/schematron-rust/schematron-rust/actions/runs/53157448970)
  and published six
  [release archives](https://github.com/schematron-rust/schematron-rust/releases/tag/v0.29.0).
  The winget, Chocolatey and APT package tests in the
  [release run](https://github.com/schematron-rust/schematron-rust/actions/runs/53158611755)
  passed.
- [x] **Publish Homebrew 0.29.0.** Four bottles in
  [`schematron-0.29.0`](https://github.com/schematron-rust/homebrew-tap/releases/tag/schematron-0.29.0),
  formula commit `4544a35`. The downloaded bottles match the formula's digests.
- [x] **Check Homebrew 0.29.0 installs.** Superseded by 0.29.1. `brew upgrade
  schematron-rust/tap/schematron` must say `Pouring`. The agent's account
  cannot write to `/opt/homebrew`.
- [x] **Publish APT 0.29.0.** `amd64` and `arm64` packages of the released
  static binaries (`schematron-rust/apt` `2b04cba`). A live `apt install` on
  Debian 13 reported `schematron 0.29.0`.
- [x] **Publish Chocolatey 0.29.0.** Pushed; awaiting moderation. 0.28.0 has
  been approved.
- [x] **winget 0.29.0.** Superseded by 0.29.1. Submitted as
  [pull request 524774](https://github.com/microsoft/winget-pkgs/pull/524774);
  awaiting review. The earlier submissions (515173, 517372, 518228) are still
  open with `Validation-Executable-Error`; close them once one is merged.
- [ ] **Container image 0.29.0.** Not published: the registry destination and
  signing key custody are still undecided.
- Benchmarks against `v0.28.0` ran on a heavily loaded machine (load average
  36–150), too noisy to show a regression or rule one out. Instruction counts
  of the two release binaries on five workloads showed no increase above
  0.1%. Repeat the benchmarks on a quiet machine.

## Release 0.28.0 handoff (2026-12-29)

- [x] Published all four crates (`schematron-core`, `schematron-fake`,
  `schematron-cli`, `schematron`) `0.28.0` to crates.io, pushed `main`
  (`a01b80f`) and tag `v0.28.0` to all three `origin` mirrors (GitHub, GitLab,
  Codefloe), verified hosted GitHub Actions CI
  ([run `52598487496`](https://github.com/schematron-rust/schematron-rust/actions/runs/52598487496)),
  and published all six [release archives](https://github.com/schematron-rust/schematron-rust/releases/tag/v0.28.0)
  ([`release.yml` run `52601302346`](https://github.com/schematron-rust/schematron-rust/actions/runs/52601302346)).
- [x] **Deploy website 0.28.0.** Deployed `schematron-rust.github.io`
  (`22062c6`) via `make publish`.
- [x] **Publish Homebrew 0.28.0.** Published all four bottles to
  [`schematron-0.28.0`](https://github.com/schematron-rust/homebrew-tap/releases/tag/schematron-0.28.0)
  and updated `Formula/schematron.rb` in
  [`schematron-rust/homebrew-tap`](https://github.com/schematron-rust/homebrew-tap)
  (`6e5e3d9`).
- [x] **Publish APT 0.28.0.** Published signed `amd64` and `arm64` packages
  (preserving `0.27.0` — 4 entries total) to
  [`schematron-rust/apt`](https://github.com/schematron-rust/apt) (`f0f0065`)
  via `make dist-apt`, signed with OpenPGP Ed25519 key
  `82BF111F447042D14B08AF68D2724C1A0E3153FD`. These packages were built from
  source: they link glibc (2.30 or newer) and are not the ones CI tested. They
  stay published; later releases use
  [the released static binaries](spec/release-process/index.md#what-the-apt-repository-publishes).
- [x] **Publish Chocolatey 0.28.0.** Added `bin/chocolatey-package` (verifying
  both Windows release ZIPs and PE/COFF headers, refusing `vcruntime140`
  imports, embedding statically linked `x64` and `ARM64` executables alongside
  all seven full license texts in `tools/LICENSE.txt` and SHA-256 archive and
  executable digests in `tools/VERIFICATION.txt`, and writing a reproducible
  `.nupkg`), `.github/workflows/chocolatey.yml` (wired into `release.yml`), and
  self-tests in `bin/test-release`, and published
  [`schematron` `0.28.0`](https://community.chocolatey.org/packages/schematron/0.28.0)
  to `https://push.chocolatey.org/`. The package awaits moderation.
  `.github/workflows/chocolatey.yml` first ran after publication, on
  2026-12-31, and [passed on Windows](https://github.com/schematron-rust/schematron-rust/actions/runs/52950049029).
- [x] **Submit winget 0.28.0.** Superseded by the 0.29.0 submission. The [Windows winget job](https://github.com/schematron-rust/schematron-rust/actions/runs/52601302346/job/162807481203)
  passed manifest validation, local installation, version checking, and
  uninstall, and `bin/winget-manifest v0.28.0` verified both `x64` and `arm64`
  ZIPs and PE/COFF headers. Submission to `microsoft/winget-pkgs` remains
  blocked on the pull request access issue noted under 0.27.0 below.

## Branch handoff (2026-12-29)

1. [x] **Resolve the streaming timing result first.** Ran the Criterion
   `bench_streaming` `'100000$'` `--sample-size 20` comparison in a separate
   worktree of `37bc89d` vs this branch with a shared `CRITERION_HOME`.
   `orders_streaming_parse_validate/100000` measured `359.61 ms` on this branch
   vs `978.92 ms` on `37bc89d` (−63.3%), while the unchanged whole-document
   benchmarks swung 1.4×–2.5× from host load. Confirmed zero runtime changes to
   streaming or whole-document validation between `37bc89d` and `HEAD`.
2. [x] **Review recent agent work, fix defects, raise MSRV to 1.99 (N-2), and
   verify the 0.28.0 release candidate.** Fixed BMP surrogate sampling and
   unchecked numeric casts in `schematron-fake/src/pattern.rs`, wildcard/child
   `matches()` repair in `schematron-fake/src/search.rs`, XPath 2.0/3.0
   expression steps in `schematron-core/src/lint.rs::selects_attribute`,
   swallowed `git rev-parse --local-env-vars` failures under `set -e`, PE COFF
   header bounds in `bin/winget-manifest`, and stale dependency prose (`4f8d4de`).
   Raised MSRV from `1.98` to `1.99` (`N-2` for stable Rust `1.101.0`) and
   verified with Rust `1.101.0` Clippy and `make ci-minimum-supported-rust-version`
   (`5c1acca`).
3. [ ] **Keep distribution follow-up separate.** The prepared winget 0.27.0
   manifests matched the published ZIPs. Pull request access is still the
   blocker recorded [below](#release-0270-handoff-2026-12-27). For 0.28.0,
   check the [release bounds](spec/release-process/index.md#3-bounds)
   before external publication (Homebrew tap, `schematron-rust/apt`, website
   repo, `microsoft/winget-pkgs`, OCI registry). The APT upgrade must retain
   all prior versions.

## Release 0.27.0 handoff (2026-12-27)

- [x] Published and verified the four crates, six [release archives](https://github.com/schematron-rust/schematron-rust/releases/tag/v0.27.0),
  [website](https://schematron-rust.github.io/) and four [Homebrew bottles](https://github.com/schematron-rust/homebrew-tap/releases/tag/schematron-0.27.0).
  The macOS ARM64 bottle passed installation and the formula test.
- [x] **Publish APT 0.27.0.** Published signed `amd64` and `arm64` packages
  to [`schematron-rust/apt`](https://github.com/schematron-rust/apt)
  (`1cc1371`), served over HTTPS at `https://schematron-rust.github.io/apt` and
  signed with OpenPGP Ed25519 key `82BF111F447042D14B08AF68D2724C1A0E3153FD`.
  Verified live `apt-get update`, `apt-get install`, `schematron --version`,
  `invoice-good.xml` validation, and removal on Debian 13.
- [x] **Submit winget 0.27.0.** Superseded by later submissions. GitHub denied pull request creation for
  `joelparkerhenderson` in `microsoft/winget-pkgs`. After resolving access,
  [open the prepared pull request](https://github.com/microsoft/winget-pkgs/compare/master...joelparkerhenderson:winget-pkgs:schematron-rust.schematron-0.27.0?expand=1).
  The [fork commit](https://github.com/joelparkerhenderson/winget-pkgs/commit/151900eee99653c2f8c93d6d8a468281e8deeba6)
  adds only the three manifests. The [Windows job](https://github.com/schematron-rust/schematron-rust/actions/runs/52040856374/job/160915109518)
  passed validation, local manifest installation, version checking and uninstall.
  After Microsoft merges it, verify installation from the public catalog and
  update the installation notes listed below.

## Audit 2026-12-31

See the [reproductions and fix plan](docs/audits/2026-12-31.md).

- [x] **B01–B05, B11–B18** Fixed with a failing test first. Released in 0.29.0.
- [x] **B06, B07, B10, B19–B22** Fixed in the scripts, workflows and documents.
  The new CI steps pass on GitHub, including container builds on the new Fedora
  pin. The weekly `Base image pins` job has not run yet.
- [x] **B08** The `main` ruleset now requires
  `Coverage (100% of core and CLI, 99% of lines of the rest)`, the job's name.
- [x] **B09** `chocolatey.yml` [passed on Windows](https://github.com/schematron-rust/schematron-rust/actions/runs/52950049029) for 0.28.0.

A second pass on 2027-01-01 tried to break those fixes. Fixed and released in 0.29.0:

- [x] A `current()` function item made elsewhere and called from a match
  pattern is an error. A computed `function-lookup` name that finds another
  function works again.
- [x] `pattern/@documents` runs under a work budget.
- [x] A negated or subtracted class with `\p{…}` works with the `i` flag, and a
  class with very wide ranges no longer takes seconds to compile.
- [x] An assertion, or its diagnostics or properties, that reads a name which a
  later `extends` binds is a schema error.

Limits that remain:

- [x] Report size: 256 MiB by default, changed with `--max-report-size` or
  `max_report_bytes`.
- With the `m` flag, `matches('a\n', '\n^', 'm')` is true. Rust's `regex` has no
  look-ahead to express "not after the final newline".
- `ı` is not a case of `i` under the `i` flag.
- When standard output is closed, Rust's startup opens `/dev/null` in its
  place, so the report is lost. The exit status is still the validation result.

## Audit 2026-12-26

See the [reproductions and expected results](docs/audits/2026-12-26.md).

### P0 · Data loss and incorrect validation

- [x] **A01** Bundle export creates a new directory exclusively. The
  `bin/test-ci-local` fixtures cover existing files, directories, symlinks
  and an unsuccessful Podman save.
- [x] **A02** Kept decimal seconds through parsing, arithmetic, comparisons,
  component extraction and formatting. Tested both sides of midnight in
  whole-document and streaming validation under `xslt2` and `xslt3`.
- [x] **A03** Reported a range error for unrepresentable date comparisons.
  Covered all twelve comparison operators and five functions that compare
  dates. Numeric NaN semantics are unchanged.

### P1 · Verification and correctness

- [x] **A04** Require clean build inputs and verify the archived image's
  revision, platform, version and embedded CLI lockfile before signing.
- [x] **A05** Compare all three raw manifests with their pins and require the
  loopback registry digest header. Refreshed the verified Fedora 45 pin.
- [x] **A06** Check every locked package name and version, apply the release
  policy including known exploitation, and document the lockfile scan scope.
- [x] **A07** Check the fired invoice rule and nested assertion results for
  valid and invalid documents. Reject missing report structure.
- [x] **A08** Compare complete reports at one fixed time in the streaming
  fuzzer, including multi-pattern runs without a failure cap.
- [x] **A09** Time parsing and validation with identical input and retention
  settings. Keep a separate baseline for already parsed documents.
- [x] **A10** Match the expected differences for each of seven ISO cases.
  Reject unrelated changes, including errors in place of valid results.
- [x] **A11** Track source pattern indices across external runs, including
  two unnamed patterns with the same target and rule context.
- [x] **A12** Retain title markup and compile title and paragraph expressions
  at every scope. Cover inherited parameters and streaming eligibility.
- [x] **A13** Match each exit code with the description on its own row.
  Test swapped schema and document codes as a negative control.

### P2 · Edge cases and documentation

- [x] **A14** Preserve the highest observed exit when an unknown phase stops
  a batch. Test both input orders (introduced in `89a6325`).
- [x] **A15** Document direct-child subtree retention, accumulated report
  data and the four supported binding scopes.
- [x] **A16** Record results for all 32 cases, with 23 agreements on macOS
  and 25 on Ubuntu. Distinguish reference limitations and divergences.
- [x] **A17** Link the audit directory from the specification index.

## Review of Claude co-authored changes (2026-12-27)

The review covered December 12–26. Commit trailers identify participation.
The audit above covers the whole repository. A14 is tracked there once.

- [x] **XPath results.** Preserve repeated path inputs and their order, and
  handle large positive rounding precision (E40 and E45, introduced in
  `3f36dfd`, fixed in `c51f4e0`).
- [x] **Reference tests.** Reject different exact integers and decimals in
  the Saxon comparison, including adjacent integers above 2^53 (E49,
  fixed in `c51f4e0`). Include a negative control for each tolerance change.
- [x] **CLI coverage.** Restored 100% function and merged-region checks for
  the CLI after the crate split (`cb37772`, `b7512cc`). Retained the core gate.
- [x] **Review size.** Added contribution guidance on independently testable
  changes with regression tests. Split these fixes by concern in response
  to the 31-file change in `3f36dfd`.
- [x] **Configuration drift.** Added `bin/check-crate-settings` to local CI
  to compare profiles, lints and shared dependency versions across the
  four independently packaged crates.
- [x] **Coverage-driven changes.** Replaced the exponent fallback in
  `shift_point` (`08f8929`) with explicit nonfinite handling. Tested finite
  extremes, signed zero, infinities and NaN.

## Next, in priority order (2026-12-28)

1. [x] **G08** Made `SvrlOptions` and `TextOptions` `#[non_exhaustive]`
   (recorded as a breaking change under `## Unreleased` in
   `schematron/CHANGELOG.md`; builders and `compile_fail` doctests cover it).
2. [x] **Sync the three `origin` mirrors.** On December 28, `git ls-remote`
   returned `6674d66` for `refs/heads/main` on GitHub, GitLab and Codefloe.
3. [x] **Verify the root workspace and APT changes in `6674d66`.**
   `make dist-plan` and `bin/test-ci-local` passed. The APT fixture now
   republishes a legacy version under the Debian package name, verifies the
   old key URL, and checks both architectures across two versions. Local
   `cargo deb --no-build` packages contained the exact GNU dist binaries.
   Fixed the APT workflow indentation that
   [blocked Dependabot](https://github.com/schematron-rust/schematron-rust/actions/runs/52370361528).
   Local CI parses workflow YAML when Ruby is available. A docs-only
   fixture now catches indirect Cargo calls from `dist plan`.
   The CLI executable no longer overwrites the wrapper library's rustdoc
   page in a workspace build. `bin/check-crate-settings` checks the target.
   `bin/test-packaged-features` now uses all four Cargo archives. A local
   0.28.0 rehearsal packaged and resolved the four crates offline. The
   check rejected a CLI archive with release overflow checks disabled.
   Local and hosted CI also check all sibling version requirements,
   including optional dependencies that can resolve to older releases.
4. [ ] **Release `0.28.0` and publish multi-version APT packages (`make dist-apt`).**
   Once the queued `## Unreleased` breaking changes in
   `schematron/CHANGELOG.md` settle, run the release recipe in
   `schematron/agents/tasks.md` including `make dist-apt`
   (`bin/cargo-dist-apt --gpg-key-id 82BF111F447042D14B08AF68D2724C1A0E3153FD`)
   and verify `0.28.0` + `0.27.0` retention in `schematron-rust/apt`.
5. [x] **Extend `FollowingFromAnAttribute` to attribute rule contexts.**
   The [portability check](schematron/spec/linting/index.md#portability)
   follows the context through predicates, union branches and self steps.
   With two `a` children and one later sibling, both `following::a` and
   `self::node()/following::a` from `@x` counted three here and one in the
   ISO skeleton. Both counted one after `..` (Divergence 4, seed `70753`).
6. [ ] **Publish from CI with OIDC** remains subject to the
   [all-forges requirement](spec/trusted-publishing/index.md).
7. [ ] **Container registry destination and signing key custody.** Choose the
   production replaceable OCI registry (for example a self-hosted `zot` instance
   or forge OCI registry), provision a maintainer-controlled OpenSSH Ed25519
   signing key outside the repository and a public `allowed_signers` location,
   add that key to the
   [cryptography inventory](spec/post-quantum-cryptography/inventory.md), and
   decide whether [release bounds](spec/release-process/index.md) widen beyond
   `crates.io` and git `origin` to cover `bin/container push`.
8. [ ] **Multi-architecture OCI image index and release bundle publishing.**
   Once a registry and signing key exist, combine the per-architecture
   `linux/amd64` and `linux/arm64` images into a signed multi-architecture OCI
   image index (`podman manifest create` / `push`) and attach the portable
   `.oci.tar`, CycloneDX SBOM, SLSA provenance, `release-manifest.json`, and
   `.sig` bundles to tagged releases.
9. [x] **Evaluate signed distro musl packages or an `mmdebstrap` builder rootfs.**
   Verified `2026-12-28` against the pinned Fedora 45 image: `rust`/`cargo`
   `1.100.1-1.fc45` and `musl-gcc`/`musl-libc-static` `1.2.6-2.fc45` are
   available, while `rust-std-static-{x86_64,aarch64}-unknown-linux-musl` are
   not. Stage 1 therefore keeps SHA-256-verified `rustup-init` (cached offline
   by `bin/container cache`), and the drop-in Debian `mmdebstrap` Stage 1
   replacement recipe is documented in
   [the container supply-chain inventory](spec/containerization-with-podman/inventory.md).
10. [ ] **Finish winget onboarding once Microsoft merges the initial package.**
   The 0.27.0 submission is blocked as described in the release handoff above.
   Submissions are open for 0.23.0
   ([`microsoft/winget-pkgs#515173`](https://github.com/microsoft/winget-pkgs/pull/515173)),
   0.26.0
   ([`microsoft/winget-pkgs#517372`](https://github.com/microsoft/winget-pkgs/pull/517372)),
   and 0.26.1
   ([`microsoft/winget-pkgs#518228`](https://github.com/microsoft/winget-pkgs/pull/518228)).
   On 2026-12-31 all three were open and labelled
   `Validation-Executable-Error`; 515173 was also `Needs-Attention`.
   Once Microsoft merges the package into `winget-pkgs`, close any superseded
   older open submissions, remove the "not available yet" note from
   `README.md`, `schematron/README.md`, `schematron-cli/README.md`,
   `schematron-skill/SKILL.md`, `llms.txt` and `llms.json` (both root and
   `schematron-rust.github.io/static/` copies), and
   `schematron-rust.github.io/src/routes/cli/+page.svelte`, and republish the
   website (`make publish`).

## Release workflow review (2026-12-29)

- [x] Verify the [release archive downloads](spec/release-process/index.md#downloading-release-archives).
  Interrupted transfers left partial files in the caches for Homebrew,
  Debian and winget. All three now retry with a clean destination.
  The winget generator rejected swapped Windows binaries and corrupt ZIPs.
  With the published 0.27.0 ZIPs, all three manifests matched the prepared
  fork commit `151900e` byte for byte. Submission remains pending.
- [x] Verify the macOS and Linux archives before bottling. Substituting
  the other architecture for each 0.27.0 archive stopped all four trials
  before the first bottle was written. The correct inputs reproduced the
  previous generator's formula, four bottles and two static Debian packages
  byte for byte. A separate source-build fixture checks the Debian control
  fields and stops the build when dependency discovery fails.
- [x] Verify the [benchmark commands](schematron/spec/testing/index.md#benchmarks).
  The library test harness rejected Criterion's baseline flags. Selecting
  the four benchmark targets let all 79 cases save a baseline on `37bc89d`
  and compare against it on this branch. Short samples under heavy load
  verified the commands. A 20-sample follow-up at 100,000 records flagged
  slower streaming. In four alternating runs per revision the estimates
  ranged from 230 to 400 ms on `37bc89d` and 258 to 715 ms on this branch
  as machine load rose. Repeat on an idle machine before drawing conclusions
  about release performance.
- [x] Check the wrapper archive independently of Cargo's file list. A local
  package that excluded `examples/parts.sch` and `spec/streaming/index.md`
  used to pass. The check now reports both omissions and, with those files
  restored, detects an unintended Serde dependency in the default build.
  The [downstream test](schematron/spec/testing/index.md#native-runners-and-packaged-features)
  now includes each pair of optional features.
- [x] Check the selected commit's TOML package names, versions and sibling
  requirements before looking up CI. The previous check accepted a
  metadata version in place of the package version and missed stale
  requirements. Cover renamed, target-specific and optional dependencies.
- [x] Build the commit that passed the check. Set the output directory
  explicitly so the workflow can rebuild tags from before the workspace
  migration. The Apple Silicon builds of `v0.27.0` and the working tree
  both passed the workflow's smoke and archive steps. A mismatched
  binary version failed before packaging.
- [x] Rehearse `0.28.0` in a temporary copy with Cargo offline. The
  extracted macOS ARM64 binary reported the expected version and
  validated its generated order. All four crate archives passed the
  downstream checks for six library feature sets and both CLI builds.
  Local fixtures simulated the CI response. Hosted release checks and
  publication remain pending.

## CLI and website review (2026-12-29)

- [x] Restore the discount error in the [strict invoice transcript](schematron/spec/cli/index.md#text-output).
  The CLI tests check the transcript against the binary. Playwright compares
  all three pages with the specification. All 37 website tests passed.
- [x] Validate generated [part references](schematron/examples/parts.sch)
  through standard input. Distinguish the 0.27.0 feature defaults from
  the checkout and enable `serde` when demonstrating JSON reports.
- [x] Resolve phases before inferring element names in `schematron fake`.
  A wildcard-only schema now returns 3 for an unknown phase and 1 when
  the selected phase gives the generator no element name to use.

## APT upgrade rehearsal (2026-12-29)

- [x] Preserve the repository identity of the [published flat repository](https://github.com/schematron-rust/apt/blob/1cc1371/Release).
  Debian 13 refused the change of label and codename with status 100.
  Debian 13 and Ubuntu 24.04 now refresh a signed fixture at one URL,
  select the new version and download both versions for amd64 and arm64.
- [x] Pass the release version to `cargo deb` explicitly. Both 0.27.0
  GNU packages report the exact version and contain the dist binaries
  byte for byte. Check package name, version and architecture before indexing.
  In offline Debian 12 amd64 and Debian 13 arm64 containers, both packages
  installed, accepted the valid invoice, rejected the invalid one with
  exit 1, generated a valid invoice and uninstalled cleanly.
- [x] Fast-forward a clean staging checkout before building. Test that
  older packages retain their bytes and that ignored local packages,
  an unrelated Git remote or mismatched architecture stop publication.

## Containerization with Podman (2026-12-26)

See [`spec/containerization-with-podman/`](spec/containerization-with-podman/index.md)
and its [supply-chain inventory](spec/containerization-with-podman/inventory.md).

- [x] **Rootless `FROM scratch` static musl image.** Added `Containerfile`
  (Fedora 45 pinned by SHA-256 digest, SHA-256 verified `rustup-init`, static
  `*-unknown-linux-musl` binary verified with `readelf` for no `INTERP` and no
  `(NEEDED)`, non-root `65532:65532`, executable-form `ENTRYPOINT`) and a
  default-deny `.containerignore` with explicit `**/target` exclusion.
- [x] **Portable tooling and policy enforcement.** Added `bin/container`
  (`check-policy`, `cache`, `build`, `test`, `test-registry`, `scan`,
  `release-bundle`, `verify-bundle`, `check-digests`, `push`,
  `test-independence`), Makefile targets, `docs.rs` digest/policy audit,
  negative policy self-tests in `bin/test-ci-local`, and dual-arch
  `.github/workflows/container.yml` + `.github/dependabot.yml`.
- [x] **Reproducible offline rebuilds and loopback `zot` verification.** Enabled
  deterministic `--timestamp` builds with `cargo vendor --versioned-dirs` and
  `--remap-path-prefix`, Trivy `Cargo.lock` scanning via non-Google
  `ghcr.io/aquasecurity/trivy-db:2`, CycloneDX 1.5 SBOM and SLSA v1.0
  provenance generation, OpenSSH Ed25519 bundle signing/verification, and
  ephemeral loopback `zot` OCI Distribution Spec `1.1.1` push/pull-by-digest
  verification.
- [x] **Native Linux rootless user-namespace compatibility.** Fixed
  subordinate-UID `chmod`/`rm` handling in `bin/container` so
  `ubuntu-latest` and `ubuntu-24.04-arm` runners pass cleanly, and forced the
  pinned Trivy container image by default.

## Audit 2026-12-25

See the [reproductions and measurements](docs/audits/2026-12-25.md).

- [x] **E40–E42** Preserve path input order and duplicates, return integer zero
  for an empty sum and exclude both line endings from regex dot.
- [x] **E43, E47, E52, E53** Validate generated files at their destination URI,
  track coverage and bindings per rule, and require a positive count.
- [x] **E44–E46** Keep decimal duration totals, handle large rounding precision
  and filter sequences in an atomic map context.
- [x] **E48–E49** Compare string sequences in linear time and compare exact
  integer results with Saxon without floating-point tolerance.
- [x] **E50–E51** Exercise both older Rust minors, feature-gated examples and
  core without defaults in CI. Check the streaming table against the compiler.

## Audit 2026-12-22

Source: [`docs/audits/2026-12-22.md`](docs/audits/2026-12-22.md), which gives
the evidence, location and advice for each number. An item is done when a test
fails without the change, the specification matches the code, and the
[gates](schematron/AGENTS.md#the-commands-that-gate-a-change) pass.

### First: wrong clean results and crashes

- [x] **E01 Untyped against boolean under XPath 2.0.** `@approved = true()` must
  fail for `approved="false"` under `xslt2` and `xslt3`. XPath 1.0 results must
  not change. Compare with Saxon-HE and lead the changelog with it.
- [x] **E02 Nested closures.** A long chain of captured closures returns an error
  or a value, and never aborts, in debug and release builds.
- [x] **E03 Include nesting.** An expanded schema deeper than 1024 elements is a
  schema error, for same-document and multi-file chains.
- [x] **E04 Attribute separators.** Both XML readers refuse attributes with no
  whitespace between them.
- [x] **E05 Derived integer types.** Check ranges, or refuse the types when the
  schema compiles. Refuse unknown type names and undeclared prefixes there too.

### Second: XPath 2.0 results and resource limits

- [x] **E06 Atomized values** compare with numbers numerically.
- [x] **E07 Number conversion** of one-item sequences, infinities and exponents.
- [x] **E08 Empty operands and aggregates**: empty in, empty out; no silent `NaN`
  from `min`, `max` or `sum` over values that are not numbers.
- [x] **E09 Regular expressions**: `\w` as XML Schema defines it, and an error for
  Rust-only syntax.
- [x] **E10 Expansion cap** counted once for the whole schema, `is-a` included.
- [x] **E39 Expansion text** (found while fixing E10): cap the text that `is-a` and
  `extends` copy, not only the items. Substituting one long `param` many times in
  a 50 KB schema used 800 MB.
- [x] **E11 `pattern/@documents`** in linear time, with a benchmark.
- [x] **E12 Namespace scoping** in linear time, with a benchmark.
- [x] **E35 Saxon-HE comparisons** for each of E01 and E06 to E09.
- [x] **Saxon-HE follow-up.** Recorded typed results and errors for all
  five areas above, with separate expectations for two documented
  differences. Fixed seed 71102 by rooting singleton attribute paths
  in the fixture so changing the predicate focus preserves cardinality.

### Third: ISO conformance and the command line

- [x] **E13 `extends rule`** finds an abstract rule in another pattern.
- [x] **E14 `<p>` in `<rule>`** and rich text in `<active>` are accepted.
- [x] **E15 Schemas with only abstract patterns** are refused, and an abstract
  pattern nothing uses is linted.
- [x] **E16 Several documents**: findings are still reported when another file
  cannot be read; exit 4.
- [x] **E17 `fake`** recovers when a trial value makes an expression raise.
- [x] **E18 `--flag`** documentation covers assertions with no flag.
- [x] **E19 WebAssembly**: validation without a clock works, or the website claim
  is qualified.
- [x] **E26 Panics** in `fake` and on a closed stderr.
- [x] **E27 `fake` names and escapes**: EQNames, attribute contexts, line breaks
  and the note for shadowed rules.

### Fourth: tests, CI and project

- [x] **E20 Coverage** of at least 99% for `schematron-cli`, `schematron-fake` and
  the `schematron` binary, held by CI. They were at 98.91%, 89.43% and 0% of
  lines.
- [x] **E21 Feature and package tests**: `schematron` with `fake`, no default
  features, and the archives of all four crates.
- [x] **E22 Contributor gate** runs where the code is, in `CONTRIBUTING.md`, the
  maintainer skill and `schematron/README.md`.
- [x] **E23 crates.io links**: set `repository` to the plain URL before the next
  release.
- [x] **E24 GitHub settings**: Dependabot alerts, secret scanning and required
  checks on `main`. See the [Dependabot specification](spec/dependabot/index.md).
- [x] **E25 Toolchain on `PATH`**: the coverage and MSRV scripts work, or explain
  themselves, when Homebrew's `cargo` comes first.
- [x] **E31 Release workflow**: `bin/check-release` compares the tag with the
  crate versions and requires a green commit. Published files are never replaced.
- [x] **E36 Green CI** Two consecutive runs on `main` passed on the first
  attempt. See the [December 25 audit](docs/audits/2026-12-25.md#coverage-and-ci).
- [x] **E37 Codeberg mirror**: replaced by Codefloe. Its push URL is removed, and
  the documents and the website name the three mirrors in use.
- [x] **E38 Self-tests and commit signing**: `bin/test-ci-local` passes when the
  contributor signs commits and the key is locked.

### When next in the area

- [x] **E28** XPath 2.0 details: decimal seconds, casts between dates and times,
  `union`, `intersect`, `except` and `idiv`, and white space.
- [x] **E29** Schema details: repeated `param`, unused abstract rules, include files
  read once, `%20` in `href`, and the messages of `DirectoryResolver`.
- [x] **E30** XML errors reported at their own line and column, streamed or not.
- [x] **E32** Documents that described one crate, and two specifications that
  disagreed with the code. A test checks that the paths documents name exist.
- [x] **E33** Website: the tutorial's last command, a 404 page that works without
  JavaScript, keyboard focus for what scrolls, and callouts that are not alerts.
- [x] **E34** `id()`, `following::`, sibling axes and node-set comparison in
  linear time, each with a benchmark.

### Decisions for the maintainer

- [x] Refuse a malformed `DOCTYPE`: done with B16 of the 31 December audit.
- [ ] Whether an unknown `--phase` exits 2 rather than 3. `--max-failures 0`
  now exits 2 (B17 of the 31 December audit).
- [x] An agent may release to any channel at any time, decided 2027-01-01; see
  [the release process](spec/release-process/index.md#3-bounds).

## Command line and fake data crates (2026-12-21)

- [x] **Four crates**: `schematron` (wrapper with feature flags),
  `schematron-core`, `schematron-cli` and `schematron-fake`, released as 0.22.0
  ([recipe](schematron/agents/tasks.md#release)).
- [x] **Homebrew.** `brew install schematron-rust/tap/schematron`, from the
  formula `bin/homebrew-formula` writes. It installs the binaries that the
  release workflow attaches to each GitHub release, from bottles attached to the
  tap repository's releases, so it needs no developer tools. `0.27.0` bottles
  are published on `schematron-rust/homebrew-tap` (`schematron-0.27.0`).
- [x] **Chocolatey package.** `bin/chocolatey-package` embeds the released
  statically linked `x64` and `ARM64` Windows executables alongside
  `tools/LICENSE.txt` and `tools/VERIFICATION.txt` in a reproducible
  `schematron.<version>.nupkg`. `.github/workflows/chocolatey.yml` tests it on
  Windows (both direct `.nupkg` install and `choco pack`). Published `0.28.0` to the Chocolatey Community Repository
  ([`community.chocolatey.org/packages/schematron/0.28.0`](https://community.chocolatey.org/packages/schematron/0.28.0)).
- [ ] **winget package.** The release workflow builds Windows binaries, and
  `bin/winget-manifest` writes the manifest. `winget install` works once
  Microsoft merges one of the open initial package submissions:
  [`#515173`](https://github.com/microsoft/winget-pkgs/pull/515173) (`0.23.0`),
  [`#517372`](https://github.com/microsoft/winget-pkgs/pull/517372) (`0.26.0`),
  or [`#518228`](https://github.com/microsoft/winget-pkgs/pull/518228) (`0.26.1`).
  All three failed Microsoft's validation with
  `Validation-Executable-Error` (read 2026-12-31). Then close any superseded
  older open submissions and remove the note that says it is not available yet
  from the install directions: the three READMEs, the skill,
  `llms.txt` and `llms.json` (two copies each) and the website's command line
  page.
- [x] **Debian package.** `bin/build-deb` packages the released static musl
  `amd64` and `arm64` binaries reproducibly (`-Zxz`, root/root ownership, ELF
  architecture and static checks, no `Depends:`) and keeps local source builds.
  `bin/apt-repo` builds `Packages`, `Packages.gz`, and `Release` without
  `apt-ftparchive`, exports `schematron.asc`, signs `InRelease` and
  `Release.gpg` with SHA-512 using OpenPGP Ed25519 key
  `82BF111F447042D14B08AF68D2724C1A0E3153FD` (recorded in the
  [cryptography inventory](spec/post-quantum-cryptography/inventory.md)), and
  self-verifies in a clean `GNUPGHOME`. `make dist-apt TAG=v<version>`
  publishes these packages with `bin/cargo-dist-apt --deb-dir`, which refuses
  to replace a published version. Hosted at `schematron-rust/apt`
  (`https://schematron-rust.github.io/apt`). `.github/workflows/apt.yml`
  tests installation on Ubuntu. Getting into Debian itself still needs a package
  sponsor.
- [x] **`cargo-dist`.** Added root `dist-workspace.toml` (targeting
  `cargo:schematron-cli`, no installers since `dist`'s cannot download the
  versioned release archives, the 8 release
  target triples including `x86_64-unknown-linux-gnu` and
  `aarch64-unknown-linux-gnu`, `.tar.gz`/`.zip` archives, SHA-256 checksums,
  and `msvc-crt-static = true`), `[profile.dist]` and `[package.metadata.deb]`
  in `schematron-cli/Cargo.toml`, `bin/cargo-dist-apt`, `make dist-plan` /
  `make dist-build` / `make dist-apt`, DEB822 `.sources` install docs, and
  `bin/ci-local` validation while keeping `.github/workflows/release.yml` as
  the authoritative release workflow.
- [x] **Coverage gate** for the other three crates: 99% of lines, as E20
  [above](#fourth-tests-ci-and-project).
- [x] **ISO comparison, seed 70753.** Fixed in `schematron-core/tests/differential.rs`:
  `generate_path` now avoids `following::` not only after `@x` steps but also
  when the enclosing rule `@context` can bind an attribute node (including
  abstract rules, `lib.sch#libr`, abstract patterns, and attribute-preserving
  `node()` steps), verified by
  `generated_attribute_contexts_avoid_following_axis_divergence` and the
  ignored `xsltproc` comparison.
- [x] **Fake data for simple lookups and mixed content.** Reuse existing
  identifiers for direct `id()` and simple attribute-based `key()` assertions.
  Allow a leading text node before child elements, with no added whitespace.
  The [generator tests](schematron-fake/tests/generate.rs) revalidate seeded output.
- [x] **Generate values for constant `matches()` constraints.** Sample
  the validator's translated patterns with bounded work. The former
  twelve-digit failure case now passes within its original 60 attempts.
- [x] **Reuse validation indexes and external documents during generation.**
  Filtered, computed and multi-valued keys can supply references, including
  in comparisons. The search can copy values from documents already loaded
  by `document()`. Local references only use targets in the instance.
- [x] **Generator reach.** Direct `matches()` assertions can use computed
  patterns and flags. The search can invert `concat()` around one writable
  reference. Numbered and sibling text tests can place text between and
  after children without introducing formatting whitespace.
- [x] **Generator bounds.** Keep the findings of the original validation
  when saving a candidate. A changing catalog tests one read per attempt.
  Count every element added during repairs and subtree copies against
  the same limit as the initial tree.

## Review of 0.21.3, 0.21.4 and local CI (2026-12-21)

- [x] **Wrong document read (0.21.3 regression).** `document()` and
  `pattern/@documents` could return the instance for another file: `..` after a
  symlink, or a relative instance path under a `DirectoryResolver`. An existing
  instance file must now also match on disk
  (`schematron/src/schema/resolver.rs`, `schematron/tests/documents.rs`).
  Unreleased.
- [x] **Local CI gates.** A push from a linked worktree rewrote the real
  repository from the self-tests; `changed` pre-push mode and a bad base ref
  checked nothing and passed; script syntax errors were ignored; a pass was
  stamped for commits that were not tested. All covered in
  `bin/test-ci-local`.

## Maintenance and dependency review (2026-12-20)

- [x] **Cargo, npm, and GitHub Actions updates.** Updated `schematron/Cargo.lock`
  and `schematron/fuzz/Cargo.lock` (`serde` 1.0.230, `indexmap` 2.15.0,
  `toml_edit` 0.25.22+spec-1.1.0, `cc` 1.14.0, `autocfg` 1.5.2,
  `find-msvc-tools` 0.1.18, `jobserver` 0.1.36 in fuzz), pinned
  `taiki-e/install-action` (`8ec25d6c...`, v2.91.5) and
  `actions/upload-pages-artifact` (`184611a9...`, v5.0.1), and updated all
  website npm dependencies including `@lilydesignsystem/svelte-headless` 0.23.0
  (upstream fix for `CodeBlock` `<pre>` indentation in 0.18.0),
  `@lilydesignsystem/svelte-text-size-picker` 0.4.1 (tooltip positioning docs),
  `@sveltejs/kit` 3.5.3, `svelte-check` 4.8.1, `@playwright/test` 1.66.1,
  `svelte` 5.61.1, `vite` 8.4.4, and `@types/node` 26.6.12. Supersedes
  Dependabot PRs #37–#43.
- [x] **TypeScript 7 on the website.** Upgraded to `typescript` 7.1.2 with
  `@sveltejs/ts-content-mapper` 0.2.1 (`contentMappers` in `tsconfig.json`),
  listed in [`spec/post-quantum-cryptography/inventory.md`](spec/post-quantum-cryptography/inventory.md).
  `svelte-check` reports 0 errors and 0 warnings.
- [x] **Schema.org JSON-LD entity and FAQ markup.** Added
  `schematron-rust.github.io/src/lib/schema-org.ts` deriving `WebSite`,
  `SoftwareApplication`, `SoftwareSourceCode`, and `WebPage` JSON-LD from
  `src/lib/site.ts` across all routes, plus `FAQPage` JSON-LD matching the
  `<Details>` items on `/` and `/help/`. Playwright verifies JSON-LD validity,
  version sync, FAQ counts, zero page errors, and zero CSP violations.
- [x] **Issue #35 confirmation, notifications, and PVR.** Reporter confirmed
  `cargo test --test main xpath2::` passes on issue #35; cleared repo
  notifications and enabled GitHub private vulnerability reporting on
  `schematron-rust.github.io` (already enabled on `schematron-rust`).
- [x] **Docs, skills, and `llms.*` sync.** Updated `AI_STATEMENT.md` (1.3.1),
  `schematron-rust.github.io/AGENTS.md`, `schematron-rust-maintainer-skill/SKILL.md`
  (local CI scripts and targets), and all four `llms.{txt,json}` files.

## Review of 0.21.1 and backlog (2026-12-15)

- [x] **Document identity.** Reproduced duplicate roots for a path containing
  `./` and incorrect pattern targets when a custom resolver supplied no
  identity or returned different documents under one name. Compare file
  aliases through the resolver, preserve literal memory keys and index each
  arena root once. See [document tests](schematron/tests/documents.rs).
- [x] **UTF-16.** Rejected a duplicate byte-order mark that could mask an
  encoding mismatch, with tests in both byte orders.
- [x] **G06.** The ISO skeleton was already pinned in `24c27c4`. Limit
  the two libxslt exceptions to the expected redeclarations and keep
  nonbreaking spaces significant in message comparisons. Added
  [XPath 2.0 and 3.0 comparisons](schematron/spec/testing/index.md#xpath-20-and-30)
  with Saxon-HE, including the decimal expressions in #35.
- [x] **Playwright on a fresh runner.** The [site job with `--only-shell`](https://github.com/schematron-rust/schematron-rust/actions/runs/48545615383/job/149148835947)
  passed in 46 s (14 s browser install, 11 s tests). The
  [earlier site job](https://github.com/schematron-rust/schematron-rust/actions/runs/47513903463/job/145655073900)
  took 65 s (21 s install, 21 s tests). The tests and other steps changed
  too, so these runs do not isolate the effect of the install flag.
- [x] **Action pins.** Pinned the CI and Pages workflows and added a
  [documentation audit](schematron/tests/docs.rs) for the
  [pinning policy](spec/dependabot/index.md#github-actions).

Local verification passed on Rust 1.98, 1.99 and 1.100.1, including the
all-feature tests on each. The current toolchain also passed formatting,
Clippy, rustdoc, exact merged coverage, the packaged feature checks and
both reference suites. Both lockfiles passed `cargo deny`. The site passed
typechecking, static build and Playwright. The changed workflows passed
local linting. See the hosted runs for [CI](https://github.com/schematron-rust/schematron-rust/actions/workflows/ci.yml)
and [Pages](https://github.com/schematron-rust/schematron-rust.github.io/actions/workflows/deploy.yml).

### Follow-up review of 0.21.0–0.21.2 (2026-12-15)

- [x] **Document identity across `..`, `file://`, and `DirectoryResolver`.**
  Normalized `file://` schemes and `.`/`..` segments in `same_location`,
  resolving relative primary base URIs via `resolver.rebase(primary, None)`
  while keeping `MemoryResolver` keys literal (`schematron/src/schema/resolver.rs`,
  `schematron/tests/documents.rs`).
- [x] **Sequence item and byte limits in `tokenize`, `data`, and `distinct-values`.**
  Enforced `MAX_SEQUENCE_ITEMS` and incremental `MAX_SEQUENCE_BYTES` before
  full sequence allocation, checked item limits on sequence-returning path/list
  built-ins, and added `FOTY0013` to `distinct-values()` function-item errors
  (`schematron/src/xpath/{eval,functions}.rs`, `schematron/tests/resource_limits.rs`,
  `schematron/tests/audit_fixes_2026_12_07.rs`).
- [x] **Spec, skills, conventions, and workflow-pin sync.** Aligned
  `schematron/spec/xpath2/index.md` duration general-comparison `XPTY0004` prose
  with `compare_durations`, updated `schematron-skill/SKILL.md` (`0.21.2`,
  exact decimals, `--lint` scope) and `schematron/agents/conventions.md`
  (five crate-wide allowed Clippy lints), and enforced skill versions,
  allowed lints, action `#` comments, and cross-workflow SHA parity in
  `schematron/tests/docs.rs`.

## Audit 2026-12-07 and 0.20.0 review (fixed in 0.21.0)

Sources: `docs/audits/codex/2026-12-07.md` (`C01`–`C15`, assessed and all
confirmed), `docs/audits/codex/testing.md` (CI and test runtime), and our
review of `0.20.0` (`R01`–`R08`). Regression tests are in
[`audit_fixes_2026_12_07.rs`](schematron/tests/audit_fixes_2026_12_07.rs);
the gates (100% coverage, clippy, doc, MSRV 1.98/1.99, packaged features,
`cargo deny` for both lockfiles) pass. The audit files have been removed;
this section is the record.

### Advice

- C01–C03 could let the CLI exit 0 on a wrong check: they were the release
  blockers, and are fixed together.
- The g03 work-budget tests now run at a scaled internal allowance; one
  end-to-end refusal stays at the shipped settings, so a change to the
  shipped numbers must update the pinned-defaults test on purpose.
- The C05 `missing().is_empty()` guard was shown to be redundant by mutation;
  the removed discovery pass is the fix the test covers.

### Fixed

- [x] **C01 XML declaration encoding mismatch.** `xml::lexical` and
  `xml::parser` now verify any declared `encoding` against the detected BOM or
  UTF-8 transport (`spec/xml/index.md`).
- [x] **C02 / R02 XPath regex character-class subtraction and escapes.**
  `translate_xpath_regex` handles `[a-z-[aeiou]]`, XML `\s`/`\S`, invalid
  class rejection, and `x`-flag class tracking in `xpath::functions`
  (`spec/xpath2/index.md`).
- [x] **C03 `function-lookup` in `calls_document_function`.**
  `schema::compile` now treats both `document` and `function-lookup` calls and
  `NamedFunctionRef`s as potential external document loaders.
- [x] **C04 Operator keywords after wildcard `*`.** `xpath::lexer` removes
  `TokenKind::Star` from the non-operator-preceding set so expressions such as
  `* and b` lex `*` as wildcard followed by the `and` operator.
- [x] **C05 `validate_loading_documents` with `max_failures`.** Removed the
  extra uncapped discovery pass in `validate::engine` and guarded non-streaming
  `max_failures` early stops with `run.documents.missing().is_empty()`.
- [x] **C06 / R03 Sub-microsecond temporal and duration precision.** Preserved
  sub-microsecond fractions in `Temporal` comparison, arithmetic, formatting,
  and `distinct-values`, and formatted `Duration::to_lexical` without
  scientific notation (`xpath::temporal`, `xpath::eval`, `xpath::functions`,
  `tests/audit_fixes_2026_11_30.rs`).
- [x] **C07 Non-node simple-map `!` focus.** Distinguishes `.`
  (`NodeTest::ContextItem`) from `/` and real axis steps (`XPTY0020`), `id()`
  (`XPTY0004`), and `key()` (`XTDE1270`) when `context_item.is_some()`
  (`spec/xpath3/index.md`, `tests/xpath3.rs`).
- [x] **C08 Function-item atomization rejection.** Raises `FOTY0013` across
  atomizing built-in functions, unary `-`, arithmetic, `to` ranges, and
  `pattern/@documents` (`xpath::value`, `xpath::eval`, `xpath::functions`,
  `validate::engine`, `spec/xpath3/index.md`).
- [x] **C09 / R04 Exact decimal and mixed `to` range bounds.** `evaluate_range`
  checks exact `Decimal` and mixed `Exact`/`f64` bounds before `i64` narrowing.
- [x] **C10 Unicode XML Name parsing.** `xpath::lexer` and `schema::expand`
  reuse `xml::{is_name_start, is_name_char}` for Unicode QNames and pattern
  parameters.
- [x] **C11 `looks_up_key` dynamic calls.** `lint` tracks `function-lookup`,
  `key#2`, `function-lookup#2`, and `Expr::DynamicCall`.
- [x] **C12 / R05 Reject unknown Schematron children in containers, titles, and leaf elements.**
  `schema::parse` rejects unknown Schematron-namespace child elements in
  `<diagnostics>`, `<properties>`, `<title>` (allowing `<dir>`), and leaf
  elements (`<ns>`, `<key>`, `<let value=...>`, `<active>`, `<param>`,
  `<extends>`, `<value-of>`, `<name>`).
- [x] **C13 Doubled quote escapes in XPath 2.0+ string literals.**
  `xpath::lexer`/`parser` support `""`/`''` escapes and `schema::compile`
  refuses them under XPath 1.0 (`spec/xpath2/index.md`).
- [x] **C14 Duplicate inline function parameters.** `xpath::parser` rejects
  duplicate parameter names in inline function definitions with `XQST0039`
  (`spec/xpath3/index.md`).
- [x] **R01 Variable & sequence memory bounds.** `Variables` stores `Arc<Value>`,
  `fold-left`/`fold-right` run inside `ByteScope`, and `insert-before` and
  `data` enforce `MAX_SEQUENCE_ITEMS` and `MAX_SEQUENCE_BYTES`.
- [x] **R06 Streaming wrapper work budget and `max_failures`.**
  `validate_streaming` shares each pattern's work budget across the skeleton
  wrapper pass and record passes and checks `max_failures` between wrapper
  patterns.
- [x] **R07 Shared document roots.** Primary and external document roots share
  arena entries via `Documents::root_for_origin` without duplicate trees or
  double-indexed keys in `validate_loading_documents` and `Target::merge`.

### Completed with this batch

- [x] **Regression tests, gates, and audit cleanup.** Add
  `schematron/tests/audit_fixes_2026_12_07.rs` (registered in
  `schematron/tests/main.rs`) covering `C01`–`C14`, `R01`–`R07`, `G04`, and
  `G05`; pass `bin/test-coverage` (100% functions & merged regions), `clippy`,
  `cargo doc`, MSRV `1.98`, and `bin/test-packaged-features`; remove
  `docs/audits/codex/2026-12-07.md` and `docs/audits/codex/testing.md`.
  Done: 22 regression tests added; coverage 100% (dead branches removed, unit tests for internal edges, `bin/test-coverage` now disables `RUSTC_WRAPPER`), clippy, doc, fmt, MSRV 1.98/1.99 and packaged features pass. The audit files were removed on 2026-12-10.
- [x] **C15 Document `--max-failures` sequential behavior.** Done: validation spec, CLI spec `--parallel` row and site CLI table now say a cap keeps evaluation sequential and `--parallel` is ignored. Align
  `schematron/spec/validation/index.md` and
  `schematron-rust.github.io/src/routes/cli/+page.svelte` with
  `ValidateOptions::is_parallel` (`max_failures` runs patterns sequentially).
- [x] **R08 Documentation & `llms.{txt,json}` sync.** Done, plus a sweep: corpus differential count (22 of 31), site README routes/tests, `schematron/index.md` source map, `fuzz_svrl`, `rust_decimal` in `agents/tasks.md`. Add `rust_decimal` to
  dependency lists (`schematron/AGENTS.md`, `schematron/spec/api/index.md`,
  `schematron-rust-maintainer-skill/SKILL.md`), update "Five" to "Six" fuzz
  targets (`spec/conformance/index.md`, `agents/testing.md`), add
  `spec/post-quantum-cryptography/` to `llms.{txt,json}` and
  `schematron-rust.github.io/static/llms.{txt,json}`, add `--test main` to
  `schematron-rust.github.io/src/routes/conformance/+page.svelte`, and mention
  EQNames `Q{uri}local` in `schematron-rust.github.io/src/lib/site.ts`.
- [x] **CI & test runtime (`docs/audits/codex/testing.md`).** Done: CI
  `crate`/`native`/`msrv` tests use opt-level 1, Playwright installs
  `--only-shell`; `g03_*` run under a scaled `#[doc(hidden)]` work allowance
  (0.01 s each) plus one shipped-settings refusal (3.6 s) and pinned defaults;
  `site.spec.ts` makes 25 navigations, not 82, via `test.step`/`expect.soft`. Pass
  `--config 'profile.test.package.schematron.opt-level=1'` to `cargo test` in
  CI `crate`/`native`/`msrv` jobs (keeping `coverage` and local `cargo test`
  unoptimized), speed up `g03_*` fixtures in
  `schematron/tests/resource_limits.rs`, and consolidate repeated route
  navigations in `schematron-rust.github.io/tests/site.spec.ts`
  (`playwright install --with-deps chromium` and Dependabot `/schematron-rust.github.io`
  are already in place).
- [x] **G06, G07, and non-breaking G08 builders** (`TextOptions::with_fired_rules`
  and `TextOptions::with_diagnostics`), tracked below. G08 builders done:
  both added with doc tests; `SvrlOptions` already has a builder per field.

## Audit 2026-11-30, re-assessed 2026-12-05

`doc/audits/antigravity.md` (Antigravity, dated 2026-11-30, against 0.18.0 at
`e9872de`). Most of it was fixed and released in 0.19.0; the audit recorded
those fixes itself, and they have tests in
[`audit_fixes_2026_11_30.rs`](schematron/tests/audit_fixes_2026_11_30.rs).
Re-checked here with CLI probes of a release build of the working
tree, plus reading CI and the site. This sampled the findings; it did not
re-verify every one. The audit file has been removed; this section is the
record.

The samples of the crash (C1), range hang (C2), geometric growth (C3), schema
expansion bomb (H1), XPath, temporal, XML namespace and `--max-failures 0`
findings all behaved as fixed. The items below were still open. Three of them
the audit's remediation notes had counted as handled (G01–G03).

### Advice

- G01–G03 are fixed in 0.20.0 (2026-12-05). The tests
  are in
  [`resource_limits.rs`](schematron/tests/resource_limits.rs). They add errors,
  which the changelog records as a change of behaviour. They are limits on memory and work,
  not a time limit: for untrusted input, still bound the process.
- G08 is a breaking change, so decide it before 1.0, not in a patch release.
- Every fix needs a test that fails without it, and a `spec/` edit where
  behaviour or a limit changes.

### P1: resource limits

- [x] **G01 Namespace nodes multiply memory** (H2, partly fixed). With 10,000
  empty children, a 59 KB document declaring 1,000 prefixes on the root peaked
  at 2.6 GB. Capped on 2026-12-05 at 1,000,000 namespace nodes plus one per
  byte: that document is now refused, at 264 MB. Nodes are still built for
  every element, so an accepted document can use that much (100 prefixes:
  281 MB); sharing them or building them on demand would need new node
  identifiers.
- [x] **G02 No limit on the total size of strings** (C3, partly fixed). 400
  copies of a 1 MiB string peaked at 809 MB. Now an error past 128 MiB of
  strings placed into sequences by one expression (137 MB peak).
- [x] **G03 The work budget restarts for each context node** (H12, partly
  fixed). Each pattern now also has an allowance for the whole document:
  100,000,000 items plus 10,000 per node. `count(//e[count(1 to 1000000) gt
  0])` on 2,000 elements is refused after 3 s. **The bound grows with the
  document**: on 100,000 elements it was still running when stopped at 20 s.
  The per-node part is that generous so code-list lookups are not refused.
  Decided on 2026-12-05: it stays at 10,000. The 3.5 GB peak seen earlier is macOS
  keeping freed blocks: with `MallocLargeCache=0` the same kind of run peaked
  at 117 MB.

### P2: correctness and verification

- [x] **G04 Streaming rejects a byte-order mark split across reads** (L1).
  Piping `EF`, then a second later `BB BF <r/>…`, into `--stream` previously
  exited 4 with "character data outside the document element".
  Fixed in working tree: `StreamingReader::open` now buffers 3 bytes across
  split reads for UTF-8 BOM detection and rejects duplicate BOMs
  (`xml/streaming.rs`, `spec/streaming/index.md`).
- [x] **G05 `for`, `some` and `every` take one binding only; so does `let`**
  (found while re-checking, not in the audit). `for $a in x, $b in y return …`
  is standard XPath 2.0, and `let $a := 1, $b := 2 return …` is standard 3.0.
  Fixed in working tree: `xpath/parser.rs` accepts comma-separated
  multi-binding clauses for `for`, `let`, `some`, and `every`, desugaring to
  nested expressions with recursion-depth accounting (`spec/xpath2/index.md`,
  `spec/xpath3/index.md`).
- [x] **G06 Verification gaps** (H13, M12). Done: `fuzz_streaming` panics when
  streaming accepts what `Document::from_bytes` rejects (namespace cap
  excepted); CI `differential` job (xsltproc + fetched skeleton); `cargo
  deny` matrix adds `schematron/fuzz` (`fuzz/deny.toml`); site job runs
  `pnpm audit`. XPath 2.0/3.0 comparisons added in the 2026-12-15 review.

### P3: polish

- [x] **G07 Site metadata** (M13). Done: `description` in each `+page.ts`, layout writes `meta description` + `og:description`; `kit.csp` hash mode in `vite.config.ts` (theme bootstrap moved to `static/assets/theme-init.js`); `spec-sync.spec.ts` checks all four `llms.*`. No `og:description` and no Content Security
  Policy, and `spec-sync.spec.ts` does not check `llms.json` or `llms.txt`.
- [x] **G08 `SvrlOptions` and `TextOptions` are `#[non_exhaustive]`** (L4).
  Adopted under `## Unreleased` in `schematron/CHANGELOG.md`: every field of
  both has a builder, and `compile_fail` doctests reject external struct
  literals.

### Advised against, or tracked elsewhere

- CLI paths as `PathBuf`, and a separate exit code for output errors (L3):
  no reported need. A broken pipe now gives a message and exit 2, not a panic.
- Reviewing the seven-way license grant: the maintainer's decision, and not a
  defect.
- `value-of` on a sequence writes the first item only (seen while probing). For
  node-sets this is a documented divergence in `spec/conformance/`; it was not
  changed here.
- Action pins are in place. The all-forges requirement still blocks OIDC
  publishing. See "Audit backlog (assessed 2026-11-30)" below.

## Audit 2026-12-03 (fixed in 0.20.0)

Assessed 2026-12-04 against `ffa7621` (crate 0.19.0; the audit reviewed
`425527f`, and only a spec page was added between them). All 14 findings
hold: 1–10, 12 and 14 were reproduced with the built CLI or a Make dry run,
11 and 13 were confirmed in the source. The audit file has been removed; this
section is the record. All 14 are fixed in 0.20.0
(2026-12-05). The advice below was written before any fix.

### Advice

- **Treat D01–D04 and D06 as release blockers.** Each can report a clean or
  plausible result that is wrong. Release them as one patch release.
- **Do D05 before the next `make publish`**, with D11 in the same edit. Until
  then, run it with `FORCE` unset (check the environment too).
- Do D03, D07 and D08 together: one cross-document suite, one test per
  failure, run sequentially and in parallel.
- D01, D02, D06, D07, D08 and D12 reject or report differently from 0.19.0.
  Say so in `CHANGELOG.md`.
- Every task needs a test that fails without the change, and a `spec/` edit
  in the same change where behaviour moves.

### P0: silent wrong results, or lost history

- [x] **D01 Both readers accept malformed XML.** `<1invoice/>`, a prefix
  starting with a digit, `<?1ok data?>`, an XML declaration without a version
  and a literal U+0001 all exit 0, whole-document and `--stream` (expected
  4). Copied into SVRL, such text makes SVRL that `xmllint` rejects. Check
  names (XML 1.0 fifth edition productions), declaration contents and literal
  characters in the shared reader,
  [`xml/parser.rs`](schematron/src/xml/parser.rs). Accept: paired fixtures for
  both readers, with valid non-ASCII names as controls.
  Done in `xml/lexical.rs`, used by both readers. Covered by `d01_*`.
- [x] **D02 `min`, `max` and `avg` of nothing return NaN.**
  `exists(avg(@amount))` passes on `<r/>` under `xslt2`. Return the empty
  sequence before choosing the exact or floating path
  ([`xpath/functions.rs`](schematron/src/xpath/functions.rs)). Accept: absent
  attribute, `()` and a nonempty control. The existing
  `deep-equal(avg(()), avg(()))` test cannot tell NaN from empty.
  Done. Covered by `d02_*` in `tests/audit_fixes_2026_12_03.rs`.
- [x] **D03 A `pattern/@documents` target changes what a primary node means.**
  With `<let name="primary" value="/r"/>`, `document('ref.xml', $primary)`
  reads the file beside the target, and `count($primary[key('k', @id)])` is 0
  (expected 1). Keep a base URI and key index for each document root that a
  variable can reach
  ([`validate/engine.rs`](schematron/src/validate/engine.rs), `document` and
  `key` in `xpath/functions.rs`). Accept: the target's own lookups and
  primary-scoped ones in one run.
  Done. The arena records a base URI per document, and a target indexes the
  instance too. That index is rebuilt for each target. Covered by `d03_*`.
- [x] **D04 Regex flag `x` has the wrong meaning.** `matches('ab', '^a#b$', 'x')`
  is true and `matches(' ', '^[a b]$', 'x')` is false; both should be the
  reverse. Do not use Rust's extended mode: remove XML whitespace outside
  character classes ourselves and keep `#` literal. Accept: both cases through
  `matches`, `replace` and `tokenize`.
  Done: `remove_pattern_whitespace`, in the shared regex builder. Covered by `d04_*`.
- [x] **D05 `make publish FORCE=0` force-pushes.** So does `FORCE=false`.
  Force only on the literal `1`, and stop on any other nonempty value before
  Git runs ([`Makefile`](Makefile)). Accept: dry-run output checked for unset,
  `0`, `false` and `1`.
  Done. Checked in a throwaway repository with a local bare remote and a diverged
  head: unset, `0`, `false` and `1x` did not overwrite it; `1` did. No test in CI.
- [x] **D06 A duplicate abstract rule ID drops a check.** Two abstract rules
  `m`, the first `false()`, the second `true()`: exit 0. Abstract patterns are
  built the same way. Refuse duplicates on the source model before expansion
  (exit 3, [`schema/expand.rs`](schematron/src/schema/expand.rs)). Accept: both
  orders, rules and patterns, and a single-declaration control.
  Done. Covered by `d06_*`.

### P1: narrower wrong results and workflow defects

- [x] **D07 `document()` discovery follows a branch not taken.**
  `if (document('dir.xml')/catalog) then true() else exists(document('old.xml'))`
  exits 3 on the missing `old.xml`. A pending document looks empty, so the
  fallback runs. Suspend and retry an evaluation that depends on a pending
  document; report a missing file only when the resolved flow needs it.
  Accept: this case and its inverse with a real fallback.
  Done. A failed load is held until a pass loads nothing new. Covered by `d07_*`.
- [x] **D08 One external document gets two roots.**
  `count(document('catalog.xml') | document('catalog.xml', .))` is 2, as is the
  `./catalog.xml` spelling (expected 1). Keep request aliases for discovery
  and reuse the root by resolved identity
  ([`xpath/context.rs`](schematron/src/xpath/context.rs)). Accept: both aliases,
  and one relative name that resolves to two real files.
  Done. Requests the resolver names alike, with the same text, share a root.
  Covered by `d08_*`.
- [x] **D09 Large integer range endpoints are rounded.**
  `9007199254740993 to 9007199254740993` yields `…992`, and the descending
  range down to `…992` is not empty. Compare and iterate as `i64`, keeping the
  length guard ([`xpath/eval.rs`](schematron/src/xpath/eval.rs)). Accept: odd
  endpoints on both sides of zero, and a descending case.
  Done. Covered by `d09_*`.
- [x] **D10 General comparison of durations is wrong.** `P2D > P1D` is false
  while `gt` is true; `P0M = PT0S` across the two subtypes is false while `eq`
  is true. Use the typed comparison for duration pairs, keeping any-pair
  semantics. Accept: equality, inequality and ordering with both families.
  Done. Covered by `d10_*`.
- [x] **D11 Publishing deletes a local `_split_site` branch** before it has done
  anything, losing unmerged work on that name. Push the commit ID that
  `git subtree split --prefix=…` prints and create no branch. Accept: in a
  disposable repository with that branch and a rejected push.
  Done, checked in the same throwaway repository: the branch survived a
  successful and a rejected push. No test in CI.
- [x] **D12 An unknown element in a message is skipped.**
  `Invalid <value-off select="@ref"/>` reports just `Invalid`. Refuse unknown
  Schematron-namespace elements, naming the element and its container; keep
  foreign markup working ([`schema/parse.rs`](schematron/src/schema/parse.rs)).
  Done. Only names outside the Schematron vocabulary are refused; a known element
  out of place still keeps its text. Covered by `d12_*`.

### P2: low priority

- [x] **D13 Repeated expressions are parsed each time.** `compile` calls
  `compile_one` before looking in the source-keyed map
  ([`schema/compile.rs`](schematron/src/schema/compile.rs)). Cache the parse,
  keep the per-use match-pattern checks. Not benchmarked, so measure first.
  Done. Measured with 8,000 identical assertions: 53.5 ms before, 14.8 ms
  after (release, best of 7). `d13_*` guards the per-use checks, not the speed.
- [x] **D14 A documented expression does not compile.**
  `xs:decimal(0.1e0)` in [`spec/xpath2/`](schematron/spec/xpath2/index.md) fails
  at `e0`. Use `xs:decimal(xs:double('0.1'))` (checked: it compiles) and add it
  to the documentation checks. Decide exponent literals separately.
  Done. Covered by `d14_*`.

### Not covered by the audit

Remote publishing, hosted CI, fuzzing, cross-platform runs and the site's
Playwright tests were outside it. This assessment did not run them either.

## Completed in this assessment

- [x] Preserve nonbreaking spaces in XPath `normalize-space()` and `id()`.
  Exercise XML whitespace and multilingual text in the [shared corpus case](schematron/tests/corpus/xml-whitespace/schema.sch).
- [x] Accept both empty-wrapper spellings in streaming mode. Reject a second
  document element, misplaced CDATA and non-XML whitespace outside the root
  through both readers. Cover legal epilog content in the [streaming tests](schematron/tests/streaming.rs).
- [x] Refuse `preceding-sibling::` in streaming rules. Earlier records have
  already been discarded when a later record is evaluated.
- [x] Repair the root MSRV target and use Cargo's binary path in the
  differential harness so the reference comparison works with alternate
  test build layouts.
- [x] Return a named streaming error for wrapper child reads, cross-record
  parent paths and positional match contexts. Keep attribute-only wrapper
  checks and per-record child rules working. Cover an explicit single-pattern
  phase when a failure cap is set.
- [x] Keep recycling record storage after reaching a failure cap. Compare
  peak live arena slots and capacity for 10 and 10,000 trailing records.
  Verify that malformed trailing XML still produces a parse error and CLI
  exit 4.
- [x] Use one decoder for whole-document file loading. Compare UTF-8,
  UTF-16LE and UTF-16BE through schema compilation, a relative fragment,
  an external instance and CLI SVRL output. Check path-bearing decoding
  errors for truncated input.
- [x] Exercise a consumer of the crate archive with defaults, no defaults,
  `serde` only and `cli` only. Compare SVRL across all four. Run the shipped
  binary in its default and CLI-only builds. [Packaged feature test](bin/test-packaged-features)
- [x] Add native Windows and macOS CI alongside Linux and exercise paths
  containing spaces and non-ASCII characters. Let Rust choose the native
  debug-information format on each platform.
- [x] Use the toolchain installed by CI for tests, Clippy and docs. The
  hosted failure occurred when the checkout pin selected a different
  toolchain from the one on which setup had installed Clippy.
- [x] Measure peak CLI memory for full SVRL, findings-only SVRL and capped
  findings. Skip retaining passing rule firings when output omits them.
  [Streaming measurements](schematron/spec/streaming/index.md#measured-peak-memory)
- [x] Run the locked all-feature crate suite, Clippy and documentation
  checks locally on macOS and ARM64 Linux.
- [x] Measure line coverage across the complete all-feature Rust suite, add
  behavior-focused CLI tests for standard input and incompatible execution
  modes, and enforce a 95% minimum locally and in hosted CI.
- [x] Raise the complete all-feature suite to exact source coverage. Exercise
  every function and merged executable region, document LLVM's duplicate
  Rust code-generation accounting, and enforce the 100% gate locally and in
  hosted CI without excluding files or narrowing the suite.
- [x] Confirm the Linux, Windows and macOS hosted jobs on the readiness
  revision, including the non-ASCII path fixture. All jobs passed in
  [hosted run 44513735145](https://github.com/schematron-rust/schematron-rust/actions/runs/44513735145).
- [x] Enforce repository specification discoverability from the existing
  documentation audit. Require every root `spec/*/` directory to contain an
  `index.md` linked from `spec/index.md`, while allowing the published crate
  archive to omit monorepo governance documents.
- [x] Close GitHub issue #25 by adding the XPath 2.0 atomic constructor
  functions already supported through `cast as`, including empty-sequence,
  cardinality, invalid lexical form, type-tag and XPath 1.0 refusal tests.
- [x] Finish the SvelteKit 3 migration audit. Confirm `page.url` is only read,
  confirm the site does not require cross-origin development assets, clear all
  migration markers, and pass typecheck, static build, and browser tests.
- [x] Close the disclosed repository-governance gaps with complete license
  texts included in crate archives, a root license index, a formal maintainer
  record, and a private vulnerability-reporting policy.
- [x] Remove website metadata drift: synchronize the displayed crate version
  with `Cargo.toml`, enforce it in the monorepo site tests, and publish
  canonical Open Graph title and URL metadata for share crawlers.

## Audit backlog (assessed 2026-11-30)

A second full audit found crash, hang and memory-exhaustion paths, silent
wrong results and XML conformance gaps. They are fixed in 0.19.0, with
regression tests in
[`audit_fixes_2026_11_30.rs`](schematron/tests/audit_fixes_2026_11_30.rs). The
[changelog](schematron/CHANGELOG.md) records the behaviour that changed.

- [x] **Pin GitHub Actions to commit SHAs.** Done for CI and Pages in the
  2026-12-15 review.
- [ ] **Publish from CI with OIDC.** Blocked by the all-forges condition in
  [`spec/trusted-publishing/`](spec/trusted-publishing/index.md).

## Maintenance (2026-12-03)

Follow-up from the 0.19.0 release.

- [x] **Decide on the audit report.** `doc/audits/antigravity.md` was
  re-assessed on 2026-12-05 (section at the top) and deleted.
- [x] **Review the old stash.** `stash@{0}` in the maintainer's checkout held
  unfinished XPath lexer and parser work from an earlier session (`716fb4c`).
  Verified superseded by `f60d599` (EQNames) and dropped on 2026-12-07.
- [x] **Refresh `pin-project-lite`.** 0.2.18 was yanked, and the release-age
  rule resolved this transitive dev dependency back to 0.2.6. Run
  `cargo update -p pin-project-lite` now that 0.2.19 is old enough.
  Done on 2026-12-04: 0.2.6 to 0.2.19, released with 0.20.0.
- [x] **Answer [issue #35](https://github.com/schematron-rust/schematron-rust/issues/35).**
  It reports a failing test, `decimal_arithmetic_is_inexact_and_yields_a_double`,
  that is not in any commit, tag or published crate from 0.16.0 to 0.18.0. The
  behaviour it describes as correct is what the crate does. Replied on
  2026-12-15.

  Reply (2026-12-15)

  > Thanks for the report. I couldn't find
  > `decimal_arithmetic_is_inexact_and_yields_a_double` in the repository
  > history. On v0.21.2 the integration tests share one binary. From
  > `schematron/`, run `cargo test --test main xpath2::`. The exact decimal
  > and XPath 1.0 double tests both pass here. Could you share the output
  > of `git rev-parse HEAD` and any local changes to `tests/xpath2.rs` so
  > we can identify the checkout that produced the failure?

- [x] **Axis predicates are slower in 0.19.0.** The `xpath_axes_500`
  benchmarks ran 11–18% slower than 0.18.0, about 1–2 ns per node tested.
  Fixed in working tree: `EvalContext::focus` copies `Copy` fields without
  `.clone()` (`xpath/context.rs`) and `filter_by_predicate` fast-paths empty
  node lists and numeric literal `[N]` predicates (`xpath/eval.rs`).
  Measured with `cargo bench --bench bench_xpath -- xpath_axes_500 --warm-up-time 1 --measurement-time 2 --sample-size 20`:
  `child::*` 4.11 µs → 0.89 µs, `descendant::*` 15.72 µs → 5.61 µs,
  `descendant-or-self::node()` 16.60 µs → 5.69 µs,
  `line[1]/following-sibling::*` 27.41 µs → 3.10 µs,
  `line[250]/following::*` 23.84 µs → 7.01 µs,
  `line[250]/preceding::*` 29.70 µs → 7.26 µs,
  `line[250]/sku/ancestor::*` 18.10 µs → 1.89 µs.
- [x] **TypeScript 7 on the website.** Completed 2026-12-20 with
  `typescript` 7.1.2, `svelte-check` 4.8.1, `@sveltejs/kit` 3.5.3, and
  `@sveltejs/ts-content-mapper` 0.2.1.
- [x] **Report to Lily Design System.** `CodeBlock` puts its template
  indentation inside the `<pre>`, and the picker tooltips shift their own
  buttons unless the consumer positions them. The site works around both in
  `static/assets/style.css`. Sent upstream for fixing on 2026-12-15.

  Reproduction notes for the two reports (sent 2026-12-15)

  - In `@lilydesignsystem/svelte-headless` 0.13.1 render
    `<CodeBlock><code>one</code></CodeBlock>` with native `pre` whitespace.
    Compare the rendered indentation with the child text. The site applies
    `white-space: normal` to the wrapper and `white-space: pre` to the child.
  - In a horizontal header hover the theme, text-size or share picker
    without the site's absolute tooltip positioning. Check whether showing
    the tooltip moves the trigger away from the pointer before the click.
    Document the out-of-flow positioning requirement for consumers.

## Audit backlog (assessed 2026-11-26)

Sources: the GPT-6.2 Astra (high) production audit and the Mistral Medium 3.5
(high) improvement list. Each finding below was checked against this checkout
before it was recorded. The audit files have been removed; this section is
the record.

### Confirmed defects, in order

- [x] **A01 (P0) `--flag` with `--max-failures` approved invalid documents.**
  The cap counted every failed assertion before `--flag` filtered the report,
  so an earlier warning used it up. The CLI then printed `no findings` and
  exited 0. `ValidateOptions::failure_flags` now limits what counts toward
  the cap, and the CLI sets it from `--flag`. Covered by
  `tests/cli.rs::max_failures_counts_only_the_flags_being_reported` and
  `tests/validation.rs::failure_flags_limit_what_counts_toward_the_cap`.
- [x] **A02 (P0) Schema-level variables are re-read from `pattern/@documents`
  targets.** `<let name="v" value="/doc/item"/>` on the schema, read in a
  pattern with `documents="'ext.xml'"`, yields the external document's
  `/doc/item` ("external"), not the primary one's ("primary"). Bind
  schema-level and phase-level `let` once against the instance document and
  keep those values across targets. Acceptance: a passing and a failing
  cross-document corpus case and a differential case against the skeleton.
  Fixed by merging each target beside the instance in one arena, as
  `document()` does, and scoping the walk, `/`, keys and locations to the
  target root. Covered (sequential and parallel) by
  `tests/schema.rs::schema_variables_keep_the_instance_nodes_inside_a_documents_pattern`.
  A differential case still needs the skeleton (`SCHEMATRON_SKELETON`), which
  is not installed locally.
- [x] **A03 (P1) Duplicate attributes are accepted.** `<d a="1" a="2"/>`
  parses and `count(@*)` is 2. XML 1.0 WFC "Unique Att Spec" makes this a
  parse error (exit 4). Fix both the tree and streaming readers.
- [x] **A04 (P1) Attribute-value normalization is missing.** A literal tab in
  `a="x<TAB>y"` survives (`contains(@a, '&#9;')` is true). XML 1.0 §3.3.3
  replaces literal tab, CR and LF in attribute values with a space, but a
  character reference such as `&#9;` is kept as written. Test both forms in both readers.
- [x] **A05 (P1) End-of-line handling is missing.** `<d>a CR LF b</d>` has
  `string-length(.)` of 4. XML 1.0 §2.11 normalizes CRLF and lone CR to LF
  before parsing (3). Check text, attributes, comments, PIs and CDATA, and confirm
  locations (line numbers) still agree.
  A03–A05 are fixed in the shared `Builder`/`handle_event` used by both
  readers. Covered by
  `tests/streaming.rs::xml_conformance_is_the_same_in_both_readers`.
  Line numbers are unchanged because normalization applies to values, not to
  the positions in the source.
- [x] **A06 (P1) Distinct processing instructions share one SVRL location.**
  `<d><?a x?><?b y?></d>` reports both PIs at
  `/d[1]/processing-instruction()[1]`. Count the position among PI siblings
  (preferably `processing-instruction('a')[1]`). Check comments and text
  nodes for the same defect.
  Fixed: positions were already counted per target, but the step omitted
  the target. Comments and text have no name and were already correct. The
  `processing-instruction-locations` corpus case checks every location
  with `count(LOCATION) = 1`.
- [x] **A07 (P1) Multi-document CLI runs emit invalid SVRL/JSON.** Two inputs
  with `-f svrl` produce two concatenated XML documents (two XML
  declarations). JSON concatenates the same way. Choose one machine-readable shape per
  invocation, for example a JSON array and an SVRL wrapper element, or refuse
  more than one document for `svrl`/`json`. Specify it in `spec/cli/`, then
  test that standard readers parse the output.
  Resolved by refusal: with more than one document, `svrl` and `json` exit 2
  unless `--quiet` is given (`spec/cli/#several-documents`). A wrapper format
  (a JSON array, an SVRL container) remains possible later if users ask for
  one-run batch reports. Covered by
  `tests/cli.rs::machine_readable_reports_refuse_several_documents`.

The GPT audit said it recorded 12 tasks, but the file held only the summary
above, so A02–A07 are the confirmed findings it summarized. Its stated
mitigations for existing deployments still apply until each fix lands. Omit
the cap when filtering by flag (fixed now), emit one machine report per
invocation, and qualify cross-document rules against known passing and failing
inputs.

### Open GitHub issue

- [x] **#28 Exact `xs:decimal`.** Under XPath 2.0, `0.1 + 0.2 = 0.3` is false
  because decimals are tagged `f64`. This is a representation change across
  arithmetic, comparison, `sum()`/`avg()` and formatting, not a local patch.
  Specify it in `spec/xpath2/` before writing code.
  Done on branch `exact-decimal`, using `rust_decimal` (28 digits) and
  specified in "Exact decimal arithmetic" in `spec/xpath2/`. Under xslt2,
  `0.1 + 0.2 = 0.3`, and 18-digit integers print exactly. XPath 1.0 output
  is unchanged, and `xpath_one_numbers_are_still_doubles` checks it.

### Engineering gaps worth doing (from the Mistral list, verified absent)

- [x] **Format check in CI.** `.github/workflows/ci.yml` does not run
  `cargo fmt --check`.
  Done: the crate was reformatted in one mechanical sweep (49 files), and the
  `Format` step runs first in the crate job.
- [x] **Dependency audit in CI.** There is no `cargo deny` or `cargo audit`
  step. Dependabot (`.github/dependabot.yml`) covers updates but not license
  or advisory gating.
  Done: `schematron/deny.toml` and the `Dependency policy (cargo deny)` CI job.
  Locally it reports advisories, bans, licenses and sources all ok. Removing
  `Unicode-3.0` from the allow list rejects `unicode-ident`, so the license
  policy is live. Hosted run 45911111453 on `audit-fixes-2026-11` passed every
  job, the new Format step and cargo deny job included.
- [x] **Mutation testing (`src/validate`, `src/xml`).** Coverage is 100% by execution, and
  `cargo-mutants` would show whether the assertions catch changed behavior.
  Run it on `src/xpath` and `src/validate`, and record the survivors as tasks
  instead of gating on a score.
  First run (cargo-mutants 27.1, `-f 'src/validate/**' -f 'src/xml/**'`, 403
  mutants in 15 min at `-j 6`): 310 caught, 7 timeouts, 68 unviable, 18
  missed. Eleven tests now close 14 of the misses: parallel chunk offsets
  with 100 patterns, streaming with `record_fired_rules(false)` and a cap
  inside a record, the `simple_descendant_test` fast path,
  `count_fired_rules`, namespace and attribute order in a merged document,
  `is_descendant_of` on itself, namespace scope at an end tag, and the exact
  nesting limit. The four survivors are equivalent mutants, with no
  observable effect:
  - `engine.rs` `validate_streaming` `>=` → `<`. The break follows the
    only active pattern, because a cap with several patterns is refused.
  - `engine.rs` `validate_once` `active.len() > 1` → `<`. Parallel and
    sequential reports are identical by contract.
  - `document.rs` `subtree_capacity` → `0` or `1`. It is only a
    `Vec` capacity hint.

  The copied tree omits the repository root, so run with
  `-- --all-features -- --skip every_relative_link_resolves`, because that
  docs test checks links outside the crate.
- [x] **Mutation testing (`src/schema`).** 386 mutants in 27 min: 318
  caught, 5 timeouts, 33 unviable, 30 missed. New tests close 26 of the misses:
  - the kind-test name in a 1.0 error, and the `replace()` literal-regex check;
  - `document()` detection inside if, range, for, let, quantified, a named
    function reference and a dynamic call;
  - streaming refusals for a union, `text()`, `resolve-uri#1` and the pattern
    label, plus a wrapper comparison with a child;
  - parameter name characters, include fragments matching only by id, foreign
    elements in messages, `lang` without `xml:`, the exact extends depth limit,
    and `MemoryResolver::rebase`.

  The four survivors are equivalent:
  - `expand.rs` `substitute`: the early return (`||` → `&&`) is only a
    shortcut, and `index < len` → `<=` stops at the same place, because
    `is_char_boundary(len)` is true.
  - `include.rs` `next_order` → `0` or `1`: the rebuilt schema tree is
    read through child lists, never by document order.
- [x] **Mutation testing (`src/xpath`).** 1,745 mutants, run as one shard
  and then `--iterate` passes, about 2.5 hours at `-j 6`. Over 100 survivors
  were triaged.
  - **One real bug.** `E1 ! E2` set the context position and size to 1. It
    now follows XPath 3.0 section 3.14 (fixed in `c65ebd8`).
  - **One design limit.** Flat chains longer than 32 operands are refused;
    see "Found while mutation testing" below.
  - **Test gaps, now covered.** Equality precedence; temporal and duration
    arithmetic across offsets, minutes, seconds and the 2100 and 2400
    calendar boundaries; `xs:time` lexical forms; `deep-equal`, `data()`,
    `max`/`min` with NaN, `id()` and `lang()`; range bounds and the budget
    reset; `following`/`preceding` where a subtree ends in text; exact
    position predicates; number formatting without exponents; `>>`/`<<` at
    any offset; parser depth release for groups, arrows and dynamic calls;
    error offsets; the public keyword, registry and name-list helpers.

  The 25 survivors left are equivalent:
  - multiplication or division by a sign that is always ±1 (`temporal_arithmetic`,
    `duration_component`, `Duration::parse`, `offset_minutes`);
  - guards an earlier check makes unreachable (the version guards in
    `call_known` and `call_v2_rest`, the name guard and the non-negative
    arity guard in `parse_primary`, `minutes < 0` after `Some(0)`);
  - typed-argument arms whose fallback re-parses the same lexical value;
  - clamps that land on the same index (`insert-before`);
  - `+= 1` → `*= 1` before a loop that consumes the same character class
    (`consume_qname`, `lex_eqname`);
  - an off-by-one in the sequence budget, which needs a 10-million-item
    evaluation to observe;
  - `format_number` thresholds that both render the same text, because Rust
    never writes a capital `E`;
  - `-0.0` versus `0.0` from `i64_to_f64`, which XPath renders identically;
  - the first comparison in the `preceding` filter, which the second
    already implies.
- [x] **Bound the echoed expression in errors.** An XPath nesting error prints
  the entire offending expression (200 KB for a hostile schema). Truncate it
  around the caret position. Done: 60 characters either side, with `…` at each cut.
  The full source stays in `Error::XPathSyntax::expression`.

### Found while mutation testing

- [x] **Flat operator chains longer than 32 operands are refused.** Fixed first for
  `or`, `and`, `|` and `||` with a balanced tree, then for every other
  operator (next item). `parse_binary_chain` charged one of the 32
  levels of `MAX_RECURSION_DEPTH` per operand, because it built a left-leaning
  tree that the evaluator, the walkers and `Drop` recurse through (the stack
  overflow found by fuzzing, `spec/roadmap/`). So a generated enumeration
  `@x = 'a' or @x = 'b' or …` with 33 alternatives failed to compile as "nested
  too deeply". These four operators are associative, so the parser now builds
  a balanced tree (`parse_associative_chain`): operands keep their order, so
  short-circuiting and results are unchanged, and the height is
  about log2(n). The limit now counts that height plus the deepest nesting inside
  any operand. 50 000 operands parse, clone, compare, drop and evaluate in an
  unoptimised build. Covered by `associative_chains_do_not_overflow_the_stack`,
  `the_limit_counts_a_chain_s_height_plus_the_nesting_inside_it` (in
  `parser.rs`) and
  `tests/validation.rs::very_long_associative_chains_evaluate_without_overflowing_the_stack`.
  A union chain whose operands are not node-sets now names a different pair of
  types in its error, because the pairs are grouped differently.
- [x] **Flat chains of `+`, `-`, `*`, `div`, `mod`, the comparisons and `!`
  longer than 32 operands.** Fixed, for security as well as convenience: no
  chain length can any longer be used to approach the stack limit, and no
  legitimate one is refused. They are not associative in general (floating
  point, mixed `+ -`, `a = b = c`), so they are not regrouped. Three or more
  operands are held as one flat `Expr::Chain` and folded from the left in a
  loop (`evaluate_chain`). This needed an arm for the new node in every walker
  over `Expr`, including the streaming-safety, `document()`, variable and
  version checks, where a missing arm would have let a construct in a later
  operand through. `agents/invariants.md` records the rule, and the tests it
  names fail if an arm is missing. 50 000 operands of every operator parse, and
  of `+ - * div mod =` evaluate, in an unoptimised build.
  Along the way a test caught a real bug in the first draft: an operand was
  dropped from chains of three or more.

### Already in place, or not actionable here (Mistral items not carried forward)

- Already done in this checkout: SECURITY.md and private reporting, coverage
  gating (100%), Linux/macOS/Windows CI plus MSRV, differential testing
  against the ISO skeleton, five fuzz targets, criterion benchmarks, a tutorial
  and "why" pages on the site, crates.io keywords and categories,
  contribution and maintainer guides, and XXE being structurally impossible.
  Both input-nesting limits exist (1024 XML levels, 32 XPath levels) and were
  confirmed with hostile inputs. XPath iteration has a shared budget.
- Already deferred with a recorded prerequisite: `no_std` (see
  [plan.md](plan.md)).
- Outside the repository, so the maintainer has to decide: awesome-list and Reddit
  submissions, social accounts, a chat server, workshops, videos, a logo or
  press kit, testimonials, analytics and download dashboards.
- Possible later, needing a design decision first: a WASM build and browser
  playground, property-based tests that complement the fuzzers, and
  XPath 3.1 maps and arrays (see `spec/xpath3/`).

## Handoff from Claude (2026-12-28)

Codex was editing this repository at handoff; its uncommitted changes were left as they were.

- [x] Workspace migration and `bin/cargo-dist-apt` sync committed as `6674d66`; CI and Container passed. GitLab accepts pushes again and all three mirrors received it.
- [x] Ran `bin/container build` and `bin/container test` on a clean checkout
  of `37bc89d`. The ARM64 Linux image passed all local smoke tests.
- [x] Fixed the indentation of the DEB822 heredoc in `.github/workflows/apt.yml`
  and added a workflow parsing regression test.
- [x] The [Dependabot failure](https://github.com/schematron-rust/schematron-rust/actions/runs/52370361528)
  reported `dependency_file_not_parseable` for that same workflow.
- [x] Release 0.28.0; it also carries the release-profile fix to `cargo install`.
