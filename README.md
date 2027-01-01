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
cargo install schematron-cli                        # Rust, any platform
brew install schematron-rust/tap/schematron         # Homebrew: macOS and Linux
sudo apt install schematron                         # APT: Debian and Ubuntu (after setup below)
choco install schematron                            # Chocolatey: Windows
winget install schematron                           # winget: Windows
```

Debian and Ubuntu (`amd64` and `arm64`), signed with OpenPGP Ed25519 key
`82BF111F447042D14B08AF68D2724C1A0E3153FD`:

```sh
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL https://schematron-rust.github.io/apt/schematron.asc | sudo tee /etc/apt/keyrings/schematron.asc >/dev/null
sudo chmod 644 /etc/apt/keyrings/schematron.asc

cat <<SOURCES | sudo tee /etc/apt/sources.list.d/schematron.sources >/dev/null
Types: deb
URIs: https://schematron-rust.github.io/apt
Suites: ./
Signed-By: /etc/apt/keyrings/schematron.asc
SOURCES

sudo apt update
sudo apt install schematron
```

The 0.28.0 packages are dynamically linked and need glibc 2.30 or newer, which
they do not declare. On an older system, use Cargo or the static binary from
the [latest release](https://github.com/schematron-rust/schematron-rust/releases/latest).
Releases after 0.28.0 are published from those static binaries.

The [Chocolatey package](https://community.chocolatey.org/packages/schematron)
is on the Chocolatey Community Repository: `choco install schematron`. A new
version appears there once it passes moderation; 0.28.0 is approved, and 0.29.0
is awaiting moderation. The winget package is not available yet: Microsoft's
validation reported an executable error for earlier submissions, and
[the 0.29.0 submission](https://github.com/microsoft/winget-pkgs/pull/524774)
is awaiting review.
Windows users can also use Cargo or download a zip from the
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
  -v "$PWD:/work:ro" localhost/schematron-rust/schematron:0.29.1 \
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
