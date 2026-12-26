# schematron-rust

Pure Rust ISO/IEC 19757-3 Schematron: rule-based XML validation, with no libxml2, no XSLT processor, no C toolchain, no FFI, and no `unsafe`.

This repository is a monorepo holding the `schematron` crates and the companion website.

## Start here

- [Crate README](schematron/README.md): what Schematron is, install, library and CLI usage, and the feature list
- [Repository map](schematron/index.md): routes to the right document
- [Production readiness assessment](plan.md) and [prioritized tasks](tasks.md)
- [Contributing](CONTRIBUTING.md) and [Code of Conduct](CODE_OF_CONDUCT.md)

## Install the command

```sh
cargo install schematron                            # Rust, any platform
brew install schematron-rust/tap/schematron         # Homebrew: macOS and Linux
winget install schematron                           # winget: Windows
```

The winget package is waiting for [Microsoft's review](https://github.com/microsoft/winget-pkgs/pull/515173).
Until that is done, Windows users can use Cargo or download a zip from the
[latest release](https://github.com/schematron-rust/schematron-rust/releases/latest).

After `brew tap schematron-rust/tap` and
`brew trust --formula schematron-rust/tap/schematron`, plain
`brew install schematron` works too.

Or build and run the static `FROM scratch` container image with rootless Podman
(see [`spec/containerization-with-podman/`](spec/containerization-with-podman/index.md)):

```sh
make container-build
podman run --rm --network=none --read-only --cap-drop=ALL \
  --security-opt=no-new-privileges --user 65532:65532 \
  -v "$PWD:/work:ro" localhost/schematron-rust/schematron:0.26.0 \
  -s /work/rules.sch /work/data.xml
```

## Layout

| Path | What it is |
|---|---|
| [`schematron/`](schematron/) | The `schematron` crate: a thin wrapper with feature flags, plus the specification and examples |
| [`schematron-core/`](schematron-core/) | The implementation |
| [`schematron-cli/`](schematron-cli/) | The `schematron` command |
| [`schematron-fake/`](schematron-fake/) | Fake documents that satisfy a schema: `schematron fake` |
| [`schematron-rust.github.io/`](schematron-rust.github.io/) | The public website |
| [`spec/`](spec/) | Repository-level specification: governance, funding, publishing policy |

The crate's own specification, `schematron/spec/`, is normative for its behavior.
