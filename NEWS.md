# News

Repository-level news — announcements about the project instead of the
crate's behavior. The crate's own release notes are
[`schematron/CHANGELOG.md`](schematron/CHANGELOG.md); this file covers
everything else that is worth a reader noticing, starting from when this file
was created.

## 2026-12-27

- **Debian and Ubuntu APT repository.** Install static `amd64` and `arm64`
  packages from `https://schematron-rust.github.io/apt` (repository
  `schematron-rust/apt`), signed with OpenPGP Ed25519 key
  `82BF111F447042D14B08AF68D2724C1A0E3153FD`. See the
  [command line install guide](https://schematron-rust.github.io/cli/#install).
- **`schematron` 0.27.0** fixes comparisons near midnight, checks XPath
  in titles and paragraphs, and corrects external rule coverage in generated
  data. The [changelog](schematron/CHANGELOG.md) describes the new
  `title_content` fields and the changes to container release checks.

## 2026-12-26

- **`schematron` 0.26.1** ships rootless Podman `FROM scratch` static musl
  containerization ([`spec/containerization-with-podman/`](spec/containerization-with-podman/index.md))
  with reproducible online/offline builds, Trivy `Cargo.lock` scanning,
  CycloneDX 1.5 SBOM, SLSA v1.0 provenance, OpenSSH Ed25519 bundle signing, and
  ephemeral loopback `zot` OCI registry verification. Validation behavior, the
  library API, and CLI options are unchanged from `0.26.0`.

## 2026-12-25

- **`schematron` 0.26.0** fixes checks that could miss repeated nodes,
  fractional seconds or carriage returns. The `fake` command validates each
  generated file with its destination path. Read the
  [changelog](schematron/CHANGELOG.md) for changes to existing schemas.

## 2026-12-24

- **`schematron` 0.25.0** compares two texts as text under `xslt2` and `xslt3`,
  so `@start <= @end` works for dates. It was false for every pair. Read the
  [changelog](schematron/CHANGELOG.md) before you upgrade: a test that compares
  two numeric attributes, such as `@min <= @max`, now needs `number()`. This
  version also adds XPath 2.0 and 3.0 syntax and functions, and
  `schematron fake` prints the seed that repeats a run.

## 2026-12-23

- **`schematron` 0.24.1** updates the XML parser's dependency and names an
  encoding it does not support. See the [changelog](schematron/CHANGELOG.md).
- The repository is mirrored to Codefloe instead of Codeberg.
- **`schematron` 0.24.0** fixes the rest of the 2026-12-22 audit. Read the
  [changelog](schematron/CHANGELOG.md) before you upgrade: ten changes can alter
  the result of an existing schema, or stop one from compiling. Most affect
  `xslt2` and `xslt3`, where `sum()` of an empty value is now an error.
- **`schematron` 0.23.0** fixes checks that could pass bad data. Under `xslt2`
  and `xslt3`, `@approved = true()` ignored the attribute's value. Upgrade, and
  read the [changelog](schematron/CHANGELOG.md): some schemas will report
  findings they missed before.

## 2026-12-22

- **`schematron` 0.22.0**: `schematron fake`, and the project split into
  `schematron`, `schematron-core`, `schematron-cli` and `schematron-fake`.
- Install with `brew install schematron-rust/tap/schematron`, which downloads
  a prebuilt binary. The binaries are also attached to each GitHub release.

## 2026-12-20

- **`schematron` 0.21.4**: dependency refresh and synchronized repository and
  agent skill documentation. See the [changelog](schematron/CHANGELOG.md).
- Local CI gates (`bin/ci-local`, `bin/ci-changes`) and 4-mirror `pre-push`
  deduplication, plus website upgrades to TypeScript 7.1, Lily Design System
  0.23, and Schema.org JSON-LD entity and FAQ metadata.

## 2026-12-15

- **`schematron` 0.21.2**, then **0.21.3**: document identity fixes (including
  `..` segments, `file://` URIs and `DirectoryResolver`), rejection of
  duplicate UTF-16 byte-order marks, incremental sequence item and string-byte
  limits in `tokenize()`, `data()` and `distinct-values()`, and `FOTY0013` on
  function items in `distinct-values()`. See the
  [changelog](schematron/CHANGELOG.md).
- CI now compares selected XPath 2.0 and 3.0 expressions with Saxon-HE.
  Both the CI and website workflows pin GitHub Actions to specific commits.

## 2026-12-10

- **`schematron` 0.21.0**, then **0.21.1** for a Windows `document()` fix:
  fixes from the 2026-12-07 audit, which change some results. See its [changelog](schematron/CHANGELOG.md).
- Faster CI: optimized test builds, smaller work-budget fixtures, and fewer
  site test navigations. The website has a Content Security Policy.

## 2026-12-05

- **`schematron` 0.20.0**: more audit fixes, and limits on the memory and work
  that a small input can ask for. See its
  [changelog](schematron/CHANGELOG.md).
- A [post-quantum cryptography](spec/post-quantum-cryptography/index.md) policy
  and inventory. The dependency policy now bans TLS and cryptography providers.
  This is not a claim of quantum safety.

## 2026-12-03

- **`schematron` 0.19.0**, a hardening release from a full audit. See its
  [changelog](schematron/CHANGELOG.md).
- The website moved to the `@lilydesignsystem` packages, which replace the
  deprecated unscoped names.
- Integration tests build as one binary, and CI type-checks the fuzz targets.

## 2026-11-24

- **Replaced `CC-BY-NC-SA-4.0` with `CC-BY-SA-4.0`.** The seven-way license
  grant now uses `CC-BY-SA-4.0` (ShareAlike without the NonCommercial
  restriction) alongside MIT, Apache-2.0, BSD-3-Clause, GPL-2.0-only,
  GPL-3.0-only, and OGL-UK-3.0. See [`LICENSE.md`](LICENSE.md) and
  [`spec/licenses/`](spec/licenses/index.md).

## 2026-11-21

- **License grant widened to seven licenses.** The crate and repository are
  now offered under any one of MIT, Apache-2.0, BSD-3-Clause, GPL-2.0-only,
  GPL-3.0-only, OGL-UK-3.0, or CC-BY-NC-SA-4.0, at the recipient's option; the
  previous grant was the first, second, fourth, and fifth. See
  [`LICENSE.md`](LICENSE.md) and [`spec/licenses/`](spec/licenses/index.md).

## 2026-09-06

- **The autonomous release decision widened to cover the git side, not
  crates.io alone.** Since 2026-09-02, an agentic tool could decide a
  landed, gate-passed change warranted a crates.io release and run
  `cargo publish` for it; pushing the resulting commit and tag to
  `origin` — the step that makes a release actually *visible* — was
  still outside that authorization, and
  [`spec/release-process/`](spec/release-process/index.md)'s bounds
  said so explicitly. At the maintainer's direction, that changed:
  the same decision now also covers committing, merging into `main`,
  and pushing `main` and the release tag to `origin`, so a release
  isn't decided in a way that leaves half of it for a human to finish.
  `AI_STATEMENT.md` moved to 1.2.0 to match. Exercised for the first
  time the same day, for `schematron` 0.15.0 — see
  [`schematron/CHANGELOG.md`](schematron/CHANGELOG.md) for what that
  release actually contains.

## 2026-09-02

- **AI_STATEMENT.md published.** This repository now discloses how AI tools
  are used to build it, who is accountable, and what is and isn't
  automated — reconciled with the same practice this maintainer's other
  Rust workspaces already follow, adapted to this repository's actual
  files rather than copied from theirs. See
  [`AI_STATEMENT.md`](AI_STATEMENT.md). The same document records a
  governance change adopted the same day: an agentic tool may now decide a
  landed, gate-passed change warrants a crates.io release and run `cargo
  publish` for it, bounded by
  [`spec/trusted-publishing/`](spec/trusted-publishing/index.md)'s
  "Governance" section.
- **Keep Co-Authored-By trailers, clarify the distinction.** `AI_STATEMENT.md`
  §4 originally prohibited a tool being "named as the author of, or a
  signer of," anything here without saying precisely what that meant —
  and a sibling workspace's own statement gets it wrong outright, banning
  "author, co-author, or signer" in a project whose own history carries
  `Co-Authored-By:` trailers. Corrected in 1.0.1: the trailer is
  disclosure and stays; what's prohibited is git's `Author:`/`Committer:`
  field itself, which is always the human. `CONTRIBUTING.md` gained a
  matching "Using AI tools" section so the conflation can't come back.

## 2026-08-29

- **GitHub Sponsors is live.** You can now sponsor the maintainer,
  [@joelparkerhenderson](https://github.com/sponsors/joelparkerhenderson),
  directly from this repository's GitHub page. See
  [`spec/free-open-source-funding/`](spec/free-open-source-funding/index.md)
  for the funding policy — what sponsorship does and does not change, and the
  Open Collective channel planned for companies that need an invoice.
