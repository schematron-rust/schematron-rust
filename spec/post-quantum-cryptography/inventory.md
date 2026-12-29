# Cryptography inventory for this repository

The project-specific half of [the guidance](index.md). Taken 2026-12-04 from
this checkout and from one macOS workstation. No cryptographer or security
officer has reviewed it. It makes no claim that the project is quantum-safe.

## Summary

The crate and the site's source implement no cryptography and the crate opens
no network connection: the default resolver reads local files and refuses
`http:` and `https:`. There is no TLS, token, password, key or stored
signature to change, and no database. What is left is the tooling around the
repository, mostly run by other organisations.

## Uses

| Use | Where | Algorithm seen | At risk | Owner of the other end |
|---|---|---|---|---|
| Push and fetch over SSH | the three `origin` hosts and the Pages remote | key exchange: see below; host keys `ssh-ed25519` | Host keys: later | GitHub, GitLab, Codefloe |
| Registry, documentation and site over HTTPS | crates.io, docs.rs, npm, GitHub, Pages | TLS: see below | Key exchange, now, where classical | Each service |
| Commit signing | maintainer's git configuration | SSH signature, Ed25519 | Later | Maintainer |
| APT repository signing | `bin/cargo-dist-apt`, `bin/apt-repo`, `schematron-rust/apt` (`InRelease`, `Release.gpg`, `schematron.asc`, key `82BF111F447042D14B08AF68D2724C1A0E3153FD`) | OpenPGP Ed25519, SHA-512 | Later | Maintainer |
| Release tags | `v0.19.0` is annotated and unsigned | none | No signature to forge or replace | Maintainer |
| Published crate and npm package integrity | `Cargo.lock`, `pnpm-lock.yaml` checksums | SHA-256, SHA-512 | No | crates.io, npm |
| CI, Pages deployment, package registries | `.github/workflows/` | theirs | Theirs | GitHub and the registries |

Everything carried here is public source code, so recorded traffic matters
mainly for the credentials inside it (for example a publishing token).

## Measured key exchange

Measured 2026-12-04 from the maintainer's workstation with OpenSSH 10.6 and
OpenSSL 4.1.0. It shows what each **server** accepts from these clients. It
does not show what `cargo`, `pnpm`, a browser or a CI runner negotiates.

| Host | SSH | HTTPS |
|---|---|---|
| github.com | `mlkem768x25519-sha256` | **Classical only** (X25519); also api.github.com |
| gitlab.com | `mlkem768x25519-sha256` | `X25519MLKEM768` |
| codefloe.com | `sntrup761x25519-sha512@openssh.com` (a hybrid, not ML-KEM) | `X25519MLKEM768` |
| crates.io, index.crates.io, static.crates.io, docs.rs | | `X25519MLKEM768` |
| schematron-rust.github.io | | `X25519MLKEM768` |
| registry.npmjs.org | | **Classical only**, and TLS 1.2 |

The two classical rows are on the services' side. Nothing in this repository
can change them; measure again at the yearly review.

To repeat:

```sh
ssh -v -o BatchMode=yes git@github.com exit 2>&1 | grep 'kex: algorithm'
openssl s_client -connect crates.io:443 -tls1_3 -groups X25519MLKEM768 </dev/null 2>&1 | grep -i group
```

## Direct dependencies

Each was added for the purpose shown, and none is used here for cryptography.
A new direct dependency fails the test until it is listed.

| Dependency | Purpose |
|---|---|
| `quick-xml` | XML tokenizing |
| `thiserror` | Error types |
| `serde`, `serde_json` | Report serialization |
| `clap` | Command line (`schematron-cli`) |
| `schematron-core`, `schematron-fake`, `schematron-cli` | Path dependencies between this project's own crates |
| `regex` | XPath 2.0 regular expressions |
| `regex-syntax` | Parse the validator's translated patterns for fake XML generation |
| `rust_decimal` | Exact decimals |
| `assertables`, `criterion` | Tests and benchmarks |
| `Saxon-HE`, `xmlresolver` | External XPath comparison only. The test script verifies the two Maven Central jars with SHA-256. |
| `libfuzzer-sys`, `arbitrary`, `schematron` | Fuzz targets |
| `@lilydesignsystem/svelte-headless`, `@lilydesignsystem/svelte-share-picker`, `@lilydesignsystem/svelte-text-size-picker`, `@lilydesignsystem/svelte-theme-picker`, `@playwright/test`, `@sveltejs/adapter-static`, `@sveltejs/kit`, `@sveltejs/ts-content-mapper`, `@sveltejs/vite-plugin-svelte`, `@types/node`, `svelte`, `svelte-check`, `typescript`, `vite` | Website build, checks and components |

## What keeps this current

- `the_cryptography_inventory_names_every_dependency_it_must`, in
  [`tests/docs.rs`](../../schematron/tests/docs.rs), fails when a direct
  dependency, or a known cryptographic package at any depth in a lockfile, is
  not in a table row here, in backticks. Its list of known packages cannot be complete.
- [`deny.toml`](../../schematron-core/deny.toml) refuses `ring`, other TLS and
  cryptography providers, in the crate's dependency graph.
- If the crate ever needs TLS, follow the Rust section of
  [the guidance](index.md#rust): `rustls` with `aws-lc-rs`, and change the ban
  and this page in the same edit.
- Review yearly (next: December 2027), and when a dependency, a host or a
  signing method changes.

## Open items

- Signatures (commit signing) stay on Ed25519 until git hosts verify a
  post-quantum SSH signature. APT repository signing (`OpenPGP Ed25519`, key
  `82BF111F447042D14B08AF68D2724C1A0E3153FD`, expires `2028-12-26`) stays on
  Ed25519 until `apt` in supported Debian and Ubuntu releases verifies
  post-quantum OpenPGP signatures. Re-check at the review.
- The guidance's rules on hybrid encryption, tokens, key re-wrapping and
  column sizes have nothing to apply to here.
