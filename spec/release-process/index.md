# Release process

Normative for how a release of the `schematron` crate reaches `origin` and
crates.io: what has to be true before one happens, and who may decide it
should. "Reaches" is deliberately both destinations — pushing the landed
commit and tag to the public git remote, and publishing the crate itself —
because a release that is on crates.io but not visible in the public
history (or the reverse) is a release half done.

This is a repository-governance document — see [`spec/index.md`](../index.md)
for how this tree relates to [`schematron/spec/`](../../schematron/spec/index.md),
which is normative for the crate's *behavior* instead.

**In one sentence:** an agent working in this repository may work through
§§1–4 below, decide the release meets them, and carry out §5 itself — commit
and merge, push `main` and the release tag to `origin`, and publish to
crates.io — without the maintainer ticking every box personally first.

## 1. Preconditions

Every one of these has to hold before a release is ready, not just the
ones convenient in the moment. They are the release recipe's own gate,
detailed step by step in
[`schematron/agents/tasks.md`](../../schematron/agents/tasks.md#release)
and not duplicated here:

- The four package versions and the versions they require of one another
  agree. In 0.x, a breaking change requires a **minor** bump.
- `CHANGELOG.md` has an entry for it, leading with what changes for
  someone who already depends on the crate.
- `cargo package --list` shows nothing unwanted and confirms `spec/` and
  `examples/` are still included.
- The four-command gate passes: `cargo test --all-features`, `cargo
  clippy --all-targets --all-features -- -D warnings`, `cargo doc --no-deps
  --all-features`, `cargo +1.99 test --all-features`.
- The differential suite passes against the ISO reference implementation
  (`SCHEMATRON_SKELETON` set).
- `cargo bench` shows nothing that reads as a real regression rather than
  machine noise.
- `bin/check-release v<version>` checks the four package names, versions and
  sibling requirements in the selected commit's Cargo manifests, then
  verifies that commit's CI run on `main` succeeded. This works for older
  tags that predate the shared workspace. The release workflow builds that
  checked commit on every platform and verifies the binary's version
  against the tag before packaging.

## 2. Who may decide

As of 2026-09-02: **an AI agent (Claude Code) acting in this repository
may decide that a specific, already-landed change satisfies §1, and
therefore warrants a crates.io release**, without the maintainer
separately naming that release as an instruction first. Before that date,
publishing was a manual step a human ran outside any checklist an agent
executed; that is what changed, and this document is the record of it.

As of 2026-09-06, the same decision also covers committing, merging into
`main`, and pushing `main` and the release tag to `origin`: an agent that
has decided §1 is satisfied carries out the whole pipeline in §5, not
publish alone, without a separate instruction for the git side of it.
`AI_STATEMENT.md`'s §5 table names this the one **autonomous** row in an
otherwise directed practice.

## 3. Bounds

- **Only a live, human-started interactive session.** Never a scheduled
  job, an unattended run, or a CI trigger — the same environment every
  other agentic action in this repository already runs in, not a new,
  wider one.
- **Only the `cargo login` credential already configured on the
  maintainer's machine.** Never a separate credential provisioned for
  this purpose.
- **Bounded to *whether and when* to cut a release, not *what it
  claims*.** The `CHANGELOG.md` wording, the semver reasoning, and what a
  release says changed are still written following this project's
  existing conventions — this authorization is not a license to invent a
  claim §1's gates don't back.
- **Bounded to crates.io and to `origin`.** [`spec/trusted-publishing/`](../trusted-publishing/index.md)
  tracks that crates.io is currently the only real publish destination
  this repository has, and `origin` is the only git remote this repository
  pushes to — the same one CI already builds from on every push. Until
  2026-09-06 this bound named crates.io alone and said plainly that it did
  not automatically extend to anything else; it was widened on that date,
  at the maintainer's explicit direction, specifically to add pushing
  `main` and the release tag to `origin`, not to authorize a remote or a
  destination this sentence does not name. If either destination changes —
  a new remote, a second publish target — the bound does not automatically
  extend with it either.
- **Does not change accountability.** `AI_STATEMENT.md` §4 and §6 state
  that the maintainer remains accountable for every change and every
  release, whoever decided its timing.

## 4. Why the gates still matter here

`cargo publish` is not reversible the way a commit is: crates.io allows
**yanking** a bad release, not deleting it. That is exactly why this
authorization does not touch §1 — it removes the "ask a human first"
step, not the steps that make the answer to "is this ready" actually
checkable. Working through §§1–4 is not a formality on the way to §5; it
*is* the decision.

## 5. Execution

Once §§1–4 hold, carrying out the release means, in order: commit the
change (on its own branch, per this repository's standing workflow) and
merge it into `main`; push `main` to `origin`; `bin/check-release
v<version>`, which waits for CI; `cargo publish --dry-run`, then the real
`cargo publish`; then tag `v<version>` and push the tag to
`origin`. These are the same commands a human maintainer would run by
hand, in the same order — see
[`schematron/agents/tasks.md`](../../schematron/agents/tasks.md#release)
for the exact sequence.

## Downloading release archives

`bin/homebrew-formula`, `bin/winget-manifest`, `bin/chocolatey-package` and
the release mode of `bin/build-deb` accept a directory of previously
downloaded archives. Reuse complete files there. Download a missing archive
to a temporary file in the same directory and rename it into place only
after the transfer succeeds. A failed transfer must stop packaging and
allow a retry with the same directory.

All four fetch through `bin/fetch-release-archive`, which compares the
SHA-256 of every archive, cached or downloaded, with the digest GitHub
records for that release asset. The generators publish what they are given
as the official build, and a cache can hold a local build, a damaged copy or
another release. A mismatch, a missing digest or an unreadable release
description stops packaging. A download that fails the check is not cached;
a cached file that fails it is left in place for inspection. Reading the
digest needs the network, even when every archive is cached. Set `GH_TOKEN`
or `GITHUB_TOKEN` where the unauthenticated API rate limit is shared, as on
a hosted runner.

Before creating the Homebrew bottle directory, verify the executable in
each of the four source archives. The macOS archives must contain a
64-bit Mach-O executable for the advertised CPU. The Linux archives must
contain a 64-bit ELF executable for the advertised CPU with a loadable
segment and no dynamic loader. Install the command with mode `0755` in
every bottle. Apply the same Linux check to the released
musl binaries used by `bin/build-deb`. These checks run on the packaging
host without executing the downloaded programs.

Before writing any winget manifest or Chocolatey package, check both
Windows ZIPs, including cached copies. Each must pass the ZIP integrity
check and contain one `schematron.exe` at its root. Its Windows executable
header must identify the machine listed in the installer entry, x64 or
ARM64. The winget installer checksum covers the entire ZIP. The Chocolatey
package additionally refuses a dynamic `vcruntime140` dependency, embeds
both executables alongside `tools/LICENSE.txt` and `tools/VERIFICATION.txt`
(recording both archive and executable SHA-256 digests), and writes a
reproducible `.nupkg`. The Windows workflows also test installation.

## What the APT repository publishes

The published packages are the ones `.github/workflows/apt.yml` installs:
`bin/build-deb v<version>` wraps the released static musl binaries, and
`bin/cargo-dist-apt --deb-dir` publishes those files as they are, without
building anything. `make dist-apt TAG=v<version>` does both. The wrapper's
own bytes are written where it is packaged, so they can differ between
machines with different `dpkg` or `xz` versions; the command inside cannot.

A published version is permanent. In both modes, `bin/cargo-dist-apt` refuses
a package whose version and architecture are already published, under the
package name or the older crate name, with different bytes. It compares after
bringing `APT_DIR` up to date with the published `main`, and before it writes,
commits or pushes anything. Publish a new version instead.

Without `--deb-dir` it builds from source, which requires a Git checkout with
no uncommitted or untracked files and `HEAD` at tag `v<version>` (or
`--tag`). That build links against glibc, so it is not what CI tests and is
not used by the release recipe.

The 0.28.0 packages were published from such a source build: they are
dynamically linked, need glibc 2.30 or newer and declare `Depends: libc6`
without a version. They are published and stay as they are. The 0.27.0
packages are statically linked.

## APT upgrade compatibility

For a local source build, `bin/build-deb` takes the version and first
author from the CLI's Cargo `[package]` table. It must finish
`dpkg-shlibdeps` successfully before packaging and include the detected
runtime dependencies in the control file. When repackaging static musl
binaries, use the release tag for the version and omit `Depends`.

The APT publisher must preserve the repository identity already served
to users. Keep the previous `Origin`, `Label`, `Suite`, `Codename` and
`Version` fields, including absent fields. The flat repository for
0.27.0 has origin `schematron-rust`, label `schematron` and no suite or
codename. An existing client must be able to refresh its signed indexes
without accepting a change of release information.

Both architectures must have the same Debian package name and the exact
release version, matching the filenames. Start from the published
`main` tree so that older packages retain their bytes. Reject a staging
directory containing unpublished changes or belonging to another
repository before building. These checks do not extend §3.

## Open work

From the [2026-12-22 audit](../../tasks.md#audit-2026-12-22). Nothing here widens
the bounds in §3.

- **Decision for the maintainer.** The release recipe also pushes to the
  Homebrew tap, the APT repository (`schematron-rust/apt`), Chocolatey
  (`https://push.chocolatey.org/`), and the website repository, and opens a
  pull request to `microsoft/winget-pkgs`, none of which §3 names. Until that
  is decided, an agent needs an explicit instruction for those five steps.

## History

Adopted 2026-09-02, at the maintainer's direction, in the same session that
published `AI_STATEMENT.md` and the "Governance" note in
[`spec/trusted-publishing/`](../trusted-publishing/index.md) — this
document is now the fuller, normative version of that note, which points
here rather than repeating it.

Widened 2026-09-06, at the maintainer's explicit direction ("revise spec:
automate commit, merge into main, push, publish"), to cover the git side
of a release alongside the crates.io side: §2 and §3 above, and §5's
sequence, now name committing, merging into `main`, and pushing `main` and
the release tag to `origin` as part of the same decision this document
already authorized for `cargo publish` — not a second, separate
authorization someone has to look up. Before this date, an agent could
decide a release was ready and publish it, but pushing the commit and tag
that made it public was still outside what this document covered, which
§3's old wording said explicitly. `AI_STATEMENT.md` and
[`schematron/agents/tasks.md`](../../schematron/agents/tasks.md#release)
were updated in the same commit to match.
