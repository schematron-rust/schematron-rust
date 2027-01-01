# schematron-cli

The `schematron` command: validate XML documents against a
[Schematron](https://schematron-rust.github.io) schema, and generate fake
documents that satisfy one.

```sh
cargo install schematron-cli
brew install schematron-rust/tap/schematron   # macOS and Linux
sudo apt install schematron                   # Debian and Ubuntu (after setup below)
choco install schematron                      # Chocolatey: Windows
winget install schematron                     # winget: Windows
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

The `schematron-cli` crate installs the `schematron` command.
The [Chocolatey package](https://community.chocolatey.org/packages/schematron)
is on the Chocolatey Community Repository: `choco install schematron`. A new
version appears there once it passes moderation; 0.28.0 is approved, and 0.29.1
is awaiting moderation. The winget package is not available yet: Microsoft's
validation reported an executable error for earlier submissions, and
[the 0.29.1 submission](https://github.com/microsoft/winget-pkgs/pull/524932)
is awaiting review.

```sh
schematron --schema rules.sch data.xml
schematron -s rules.sch -p strict -f svrl -o report.svrl data.xml
schematron fake -s rules.sch                              # one document
schematron fake -s rules.sch -n 100 --output-dir fixtures # many
schematron fake -s rules.sch --seed 7                     # repeat a run exactly
```

Each `fake` run uses a random seed and prints it on standard error, so that you can
repeat the run with `--seed`.

| Exit code | Meaning |
|---|---|
| 0 | every document valid |
| 1 | at least one failed assertion |
| 2 | usage error, or output that cannot be written |
| 3 | schema error |
| 4 | document error |

The full option list is the
[command line specification](https://github.com/schematron-rust/schematron-rust/blob/main/schematron/spec/cli/index.md).

Run in rootless Podman (`FROM scratch` static musl image, non-root `65532:65532`):

```sh
make container-build
podman run --rm --network=none --read-only --cap-drop=ALL \
  --security-opt=no-new-privileges --user 65532:65532 \
  -v "$PWD:/work:ro" localhost/schematron-rust/schematron:0.29.1 \
  -s /work/rules.sch /work/data.xml
```

See the [Podman containerization policy](https://github.com/schematron-rust/schematron-rust/blob/main/spec/containerization-with-podman/index.md).
