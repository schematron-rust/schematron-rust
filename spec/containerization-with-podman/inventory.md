# Containerization supply-chain inventory

The repository-specific inventory for [Containerization with Podman](index.md).
No cryptographer, security officer, or legal reviewer has audited this document.

## Scope

Only the `schematron` command line binary (`schematron-cli/`) is packaged as an
OCI container image. The library crates (`schematron/`, `schematron-core/`,
`schematron-fake/`) are consumed as Rust dependencies, and
`schematron-rust.github.io/` is a static prerendered website served by static
file hosting.

The runtime image starts from `FROM scratch` and holds a single statically
linked `*-unknown-linux-musl` ELF binary verified with `readelf` (no `INTERP`
program header, no `(NEEDED)` dynamic library entries), license notices,
`Cargo.lock` for scanner visibility, minimal `/etc/passwd` and `/etc/group`
records for UID/GID `65532:65532`, and an empty read-only `/work` directory.
CA certificates and timezone data are omitted because the `schematron` CLI
opens no network connections and evaluates UTC/explicit offsets without OS
timezone files.

## Dependency inventory

| Component | Source / Pinned reference | Human version | Purpose | How to replace / Docker or Google flag |
|---|---|---|---|---|
| Builder base OS | `registry.fedoraproject.org/fedora:45@sha256:a9fff024d83be7e39627b060c3cc7884501576eb46d6ac33357b8ebe71dba8a3` | Fedora 45 (multi-arch OCI index: `amd64`, `arm64`, `ppc64le`, `s390x`; read from the registry `2026-12-31`, no image built on it yet) | Build stage OS and signed RPM packages (`gcc`, `binutils`, `ca-certificates`) | Replace with a minimal Debian filesystem built via `mmdebstrap` or an Alpine minirootfs. No Docker or Google service required. |
| `rustup-init` | `https://static.rust-lang.org/rustup/archive/1.29.4/<triple>/rustup-init` (SHA-256 `dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13` `x86_64`; `62688ed6e38d7331725d3d7d6029811188350be85d74f07f6edf22929a8a9125` `aarch64`) | `1.29.4` | Installs pinned Rust compiler and musl target over TLS 1.3 | Checked `2026-12-28`: Fedora 45 ships `rust`/`cargo` `1.100.1-1.fc45` and `musl-gcc`/`musl-libc-static` `1.2.6-2.fc45`, but omits `rust-std-static-{x86_64,aarch64}-unknown-linux-musl`. Replace with a musl-native distro toolchain (Alpine signed `rust`/`cargo` APK packages matching `rust-toolchain.toml`) or build `library/std` from Fedora's `rust-src` RPM; `bin/container cache` removes network access for offline rebuilds. |
| Rust toolchain | `rust-toolchain.toml` (`channel = "1.101.0"`) | `1.101.0` | Compiles `schematron-cli` (`overflow-checks = true`) | Pre-build and cache stage 1 via `bin/container cache` for offline rebuilds. |
| Rust dependencies | `Cargo.lock` (`crates.io` SHA-256 checksums) | Locked per `Cargo.lock` | Pure Rust XML, XPath, Schematron, CLI, and generator crates | Mirror or vendor offline with `cargo vendor --locked` (automated by `bin/container cache`). |
| Vulnerability scanner | `ghcr.io/aquasecurity/trivy:0.77.0@sha256:6c905f47039ccead7e05e9c452b9a880e02d5a410d7eb6b70fa71fd9f7f54a36` (or host `trivy` binary) | `0.77.0` | Scans the exported OCI archive and catalogs locked Rust packages (including dev dependencies) from `usr/share/doc/schematron/Cargo.lock` | **Flag:** Trivy's upstream default DB mirror list includes `mirror.gcr.io` (Google). `bin/container scan` overrides this with `--db-repository ghcr.io/aquasecurity/trivy-db:2`. Replace completely with `cargo deny check advisories` (RustSec advisory database) or `grype`. |
| Vulnerability database | `ghcr.io/aquasecurity/trivy-db:2` | DB schema v2 | Advisory feed for Trivy scans | Use `CONTAINER_OFFLINE=1 bin/container scan` with a pre-fetched DB cache, or `cargo deny check advisories`. |
| Release signing & identity | OpenSSH Ed25519 (`ssh-keygen -Y sign` / `verify`, namespace `schematron-rust.container`) | Host OpenSSH | Signs `release-manifest.json` with independently controlled keys and verifies against a separate `allowed_signers` file | No Sigstore, Fulcio, Rekor, or Google OIDC dependency. Replaceable with `gpg` or hardware-backed SSH keys. |
| Exploitation status | [CISA KEV](https://www.cisa.gov/known-exploited-vulnerabilities-catalog) | JSON | Check reported vulnerabilities against known exploited CVEs | Supply a current local copy via `CONTAINER_KEV_FILE` for offline scans. |
| OCI registry | `ghcr.io/project-zot/zot-minimal:v2.1.15@sha256:346cefc8dd90c6ffe1e714460ba4bb5f867eacae9b40ca87da3c2e7e034ad31a` (self-hosted `zot`, OCI Distribution Spec `1.1.1`) or any replaceable OCI registry | `v2.1.15` | Optional distribution target for verified releases and loopback push/pull-by-digest testing via `bin/container test-registry` | Portable `.oci.tar` archives plus SBOM, provenance, `release-manifest.json`, and `.sig` restore offline without any registry. |
| Local and CI automation | `Containerfile`, `.containerignore`, `bin/container` | In-repo | Reproducible build, smoke testing, scanning, bundling, and verification | Pure POSIX shell, Python 3, Podman, and OpenSSH; runnable on any CI provider. |

## Security update ownership and publishing bounds

- **Security updates:** The repository maintainer (see [`MAINTAINERS.md`](../../MAINTAINERS.md)) owns digest updates, Fedora 45 rebuilds, `rustup-init`/Rust version bumps, and triage of `exceptions.json`.
- **Exception policy:** [`exceptions.json`](exceptions.json) starts empty. Any exception for an unfixed high or critical finding must record `id`, `reason`, `owner`, `mitigation`, and an unexpired ISO date `expires`. `bin/container check-policy` rejects expired or incomplete entries.
- **Publishing authorization:** [`spec/release-process/index.md`](../release-process/index.md) §3 restricts autonomous publishing to `crates.io` and git `origin`. Pushing container images via `bin/container push` requires explicit maintainer action or an authorized release job.

## Runtime privilege defaults

Every smoke check in `bin/container test` runs under:

- `--network=none`
- `--read-only`
- `--cap-drop=ALL`
- `--security-opt=no-new-privileges`
- `--pids-limit=64`
- `--memory=256m`
- `--cpus=1`
- `--user 65532:65532`
- No exposed ports, no shell, no compiler, no package manager, no secrets, and no host engine socket.

When generating fake documents with `schematron fake -o`, mount either a `tmpfs` scratch path (`--tmpfs /tmp:rw,noexec,nosuid,nodev,size=64m,mode=1777`) or an explicit writable output directory (`-v /host/dir:/out:rw`).

## Drop-in Debian `mmdebstrap` Stage 1 recipe

On `2026-12-28`, querying the then-pinned Fedora 45 image
(`sha256:e8f557c53f9cf21c1d1ee7a48630a1ab719ce43e3d3685b3c09ece33954eae8e`)
via `dnf -q list --available '*musl*' 'rust-std-static*' rust cargo` confirmed:

- Present: `rust` (`1.100.1-1.fc45`), `cargo` (`1.100.1-1.fc45`), `musl-gcc`,
  `musl-clang`, `musl-devel`, `musl-filesystem`, `musl-libc`, and
  `musl-libc-static` (`1.2.6-2.fc45`), plus `rust-std-static-*` subpackages for
  `wasm32-unknown-unknown`, `wasm32-wasip1`, `aarch64-unknown-none-softfloat`,
  `aarch64-unknown-uefi`, `x86_64-unknown-none`, `x86_64-unknown-uefi`,
  `i686-pc-windows-gnu`, and `x86_64-pc-windows-gnu`.
- Absent: `rust-std-static-x86_64-unknown-linux-musl` and
  `rust-std-static-aarch64-unknown-linux-musl`.

Because Fedora RPMs do not ship prebuilt static Linux musl standard libraries,
Stage 1 retains the SHA-256-verified TLS 1.3 `rustup-init` download. Removing
`static.rust-lang.org` requires either switching Stage 1 to a musl-native
distribution's signed `rust` and `cargo` packages (such as Alpine Linux when
its release matches `rust-toolchain.toml`) or compiling `library/std` from
Fedora's `rust-src` RPM.

To eliminate `registry.fedoraproject.org` as the Stage 1 base OS, build a
minimal Debian `trixie` rootfs from signed Debian packages with `mmdebstrap` and
pass it into Stage 2 via `Containerfile`'s `TOOLCHAIN_IMAGE` build argument:

```sh
# 1. Build a minimal signed Debian rootfs tarball (no container registry pull).
mmdebstrap --variant=minbase \
    --include=gcc,libc6-dev,binutils,ca-certificates,curl \
    trixie toolchain-rootfs.tar https://deb.debian.org/debian

# 2. Import the rootfs into rootless Podman.
podman import toolchain-rootfs.tar localhost/schematron-rust/debian-minbase:trixie

# 3. Build Stage 1 using the Debian base (or install rust/cargo into that image
#    with the same SHA-256-verified rustup-init step from Containerfile).
podman build --target toolchain \
    --build-arg BASE_IMAGE=localhost/schematron-rust/debian-minbase:trixie \
    -t localhost/schematron-rust/toolchain-debian:1.101.0 -f Containerfile .

# 4. Build the static FROM scratch runtime image directly against Stage 2.
podman build \
    --build-arg TOOLCHAIN_IMAGE=localhost/schematron-rust/toolchain-debian:1.101.0 \
    -t localhost/schematron-rust/schematron:debian-stage1 -f Containerfile .
```

The final Stage 3 image remains `FROM scratch` and identical in runtime
contents; only the builder OS layer changes. Because `Containerfile` Stage 1
invokes `dnf`, step 3 above applies after replacing that `RUN dnf install` line
with the pre-installed `gcc`, `libc6-dev`, `binutils`, `ca-certificates`, and
`curl` packages from step 1.

## Rebuild and offline verification

```sh
# 1. Policy check, deterministic build (--timestamp / SOURCE_DATE_EPOCH), locked-down checks, Trivy scan
bin/container check-policy
bin/container build
bin/container test
bin/container scan

# 2. Cache pinned toolchain + vendored crates and rebuild with --network=none
bin/container cache
bin/container build --offline
bin/container test

# 3. Verify push and pull-by-digest against an ephemeral loopback zot registry
bin/container test-registry

# 4. Export signed release bundle and verify offline on another host
CONTAINER_SIGNING_KEY=/path/to/release_ed25519 bin/container release-bundle --out-dir target/container/bundle
bin/container verify-bundle target/container/bundle /path/to/allowed_signers release@schematron-rust.internal

# Run all independence checks end-to-end (including digest reproducibility and loopback zot)
bin/container test-independence
```

## Measured independence verification

The base image pin has moved since this measurement and the queries above. The
image has not been built or measured on the current Fedora 45 digest; the
Container workflow does that once the pin is pushed.

Measured `2026-12-26T12:01:06Z` on Apple Silicon (`linux/arm64` via rootless Podman `6.2.1`) by running `bin/container test-independence`:

| Metric | Value |
|---|---|
| Version | `0.26.1` |
| Host architecture | `linux/arm64` |
| Reproducible OCI manifest digest | `sha256:8a31d4060b57d1be9baf962d4ae8c3809fdda792eb5ae1962df70e8a1be21ca6` |
| Reproducible online/offline OCI digest match | `true` (`--timestamp`, `cargo vendor --versioned-dirs`, `--remap-path-prefix`) |
| Runtime image size (`FROM scratch`) | `2,762,244` bytes (~2.63 MiB) |
| Trivy cataloged Cargo packages | `85` name/version pairs, `78` names (`0` blocking high/critical findings) |
| CycloneDX 1.5 SBOM components | `85` |

Passed checks:

- `check-policy`: zero Docker/Google/Sigstore image references across all non-comment lines, SHA-256 pinned digests, `FROM scratch` final stage, non-root `65532:65532`, executable-form `ENTRYPOINT`, `curl` TLS 1.3 + `sha256sum -c`, default-deny `**` `.containerignore` with explicit `**/target` exclusion and no bare crate-directory negations.
- Rootless Podman build with build-context leak check (no `.git` or `target/`) and static musl ELF verification (no `INTERP`, no `(NEEDED)`).
- Locked-down runtime checks (`--network=none`, `--read-only`, `--cap-drop=ALL`, `--security-opt=no-new-privileges`, `--pids-limit=64`, `--memory=256m`, `--cpus=1`, no shell, `--tmpfs` scratch output, durable mounted output and re-validation).
- Trivy `0.77.0` vulnerability scan using non-Google `--db-repository ghcr.io/aquasecurity/trivy-db:2` with a historical package-name check. The current gate compares every locked name and version.
- Offline rebuild (`--no-cache --network=none --timestamp`) from the cached toolchain stage and versioned vendored Cargo crates, isolated from `rust-toolchain.toml`, producing a byte-identical OCI manifest digest matching the online build.
- OpenSSH Ed25519 signing of `release-manifest.json`, isolated transfer copy, signature/checksum/provenance/OCI-digest verification, offline `podman load`, and full runtime checks against the loaded image.
- Self-hosted loopback `zot` (`v2.1.15`, OCI Distribution Spec `1.1.1`) push, `Docker-Content-Digest` verification, pull by immutable `@sha256` digest, and locked-down `--version` execution.

Skipped locally:

- `linux/amd64` runtime execution on the single-architecture workstation (covered by the dual-architecture matrix in `.github/workflows/container.yml`).
- DNS and TLS runtime probes (not applicable: the `schematron` CLI opens no network sockets).

Remaining provider dependencies:

- `registry.fedoraproject.org` (Fedora 45 builder base image and signed RPMs; replaceable with Debian `mmdebstrap` or Alpine minirootfs).
- `static.rust-lang.org` (SHA-256 verified `rustup-init` and Rust toolchain; Fedora 45 DNF check on `2026-12-28` confirmed `rust`/`cargo` `1.100.1-1.fc45` and `musl-gcc` `1.2.6-2.fc45` exist without `rust-std-static-*-unknown-linux-musl`, so replacement requires a musl-native distro toolchain such as Alpine or building `std` from Fedora's `rust-src` RPM; `bin/container cache` removes network access for offline rebuilds).
- `crates.io` (`Cargo.lock` SHA-256 checksummed crates; replaceable offline with `cargo vendor`).
- `ghcr.io/aquasecurity/trivy-db:2` (Trivy vulnerability DB override avoiding Google `mirror.gcr.io`; replaceable with `cargo deny check advisories` / RustSec).
- `ghcr.io/project-zot/zot-minimal:v2.1.15` (self-hosted OCI registry test image; replaceable with any OCI Distribution Spec registry).
