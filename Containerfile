# Rootless Podman OCI image for the static `schematron` CLI binary.
# Policy and supply-chain inventory: spec/containerization-with-podman/
#
# Base image: Fedora 45 multi-arch OCI index (amd64, arm64, ppc64le, s390x).
# Non-Docker, non-Google registry. Verify digest updates with:
#   bin/container check-digests
ARG BASE_IMAGE=registry.fedoraproject.org/fedora:45@sha256:d6fed9d867dfa666f09fb8b1a2447b8e80bc63fefd59c6b2e1860232f19605e3
ARG RUSTUP_VERSION=1.29.4
ARG RUST_VERSION=1.100.1
ARG TOOLCHAIN_IMAGE=toolchain
ARG OCI_VERSION=0.26.1
ARG OCI_REVISION=unknown
ARG CARGO_OFFLINE=false

# Stage 1: pinned builder toolchain (Fedora 45 signed RPMs + SHA-256 verified rustup-init).
FROM ${BASE_IMAGE} AS toolchain

ARG RUSTUP_VERSION
ARG RUST_VERSION

ENV RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

RUN dnf install -y --nodocs --setopt=install_weak_deps=False \
        gcc \
        binutils \
        ca-certificates \
    && dnf clean all \
    && rm -rf /var/cache/dnf /var/log/dnf*

RUN set -eux; \
    arch="$(uname -m)"; \
    case "${arch}" in \
        x86_64) \
            host_triple="x86_64-unknown-linux-gnu"; \
            musl_target="x86_64-unknown-linux-musl"; \
            rustup_sha256="dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13"; \
            ;; \
        aarch64) \
            host_triple="aarch64-unknown-linux-gnu"; \
            musl_target="aarch64-unknown-linux-musl"; \
            rustup_sha256="62688ed6e38d7331725d3d7d6029811188350be85d74f07f6edf22929a8a9125"; \
            ;; \
        *) \
            echo "unsupported architecture: ${arch}" >&2; \
            exit 1; \
            ;; \
    esac; \
    url="https://static.rust-lang.org/rustup/archive/${RUSTUP_VERSION}/${host_triple}/rustup-init"; \
    curl --proto '=https' --tlsv1.3 -fsSL "${url}" -o /tmp/rustup-init; \
    echo "${rustup_sha256}  /tmp/rustup-init" | sha256sum -c -; \
    chmod 0755 /tmp/rustup-init; \
    /tmp/rustup-init -y --no-modify-path --profile minimal \
        --default-toolchain "${RUST_VERSION}" \
        -t "${musl_target}"; \
    rm -f /tmp/rustup-init; \
    rustc --version; \
    cargo --version

# Stage 2: compile static musl binary and verify zero dynamic dependencies.
FROM ${TOOLCHAIN_IMAGE} AS builder

ARG RUST_VERSION
ARG CARGO_OFFLINE

WORKDIR /src
COPY . /src

RUN set -eux; \
    if [ -e /src/.git ] || [ -e /src/schematron-core/target ] || [ -e /src/schematron-cli/target ]; then \
        echo "error: .containerignore leaked .git or target/ into build context" >&2; \
        exit 1; \
    fi; \
    arch="$(uname -m)"; \
    case "${arch}" in \
        x86_64) musl_target="x86_64-unknown-linux-musl" ;; \
        aarch64) musl_target="aarch64-unknown-linux-musl" ;; \
        *) echo "unsupported architecture: ${arch}" >&2; exit 1 ;; \
    esac; \
    offline_flag=""; \
    remap_flags="--remap-path-prefix=/src=/build"; \
    if [ "${CARGO_OFFLINE}" = "true" ]; then \
        mkdir -p /src/.cargo; \
        cp /src/.container-cache/cargo-config.toml /src/.cargo/config.toml; \
        offline_flag="--offline"; \
        remap_flags="${remap_flags} --remap-path-prefix=/src/.container-cache/vendor=/cargo-src"; \
    else \
        RUSTUP_TOOLCHAIN="${RUST_VERSION}" \
            cargo fetch --locked \
            --manifest-path schematron-cli/Cargo.toml \
            --target "${musl_target}"; \
        for reg_dir in /usr/local/cargo/registry/src/*; do \
            if [ -d "${reg_dir}" ]; then \
                remap_flags="${remap_flags} --remap-path-prefix=${reg_dir}=/cargo-src"; \
            fi; \
        done; \
    fi; \
    RUSTFLAGS="${remap_flags}" \
        CARGO_PROFILE_RELEASE_STRIP=symbols \
        RUSTUP_TOOLCHAIN="${RUST_VERSION}" \
        cargo build --release --locked ${offline_flag} \
        --manifest-path schematron-cli/Cargo.toml \
        --target "${musl_target}"; \
    bin="/src/schematron-cli/target/${musl_target}/release/schematron"; \
    if readelf -l "${bin}" | grep -q 'INTERP'; then \
        echo "error: binary has a dynamic loader (INTERP)" >&2; \
        readelf -l "${bin}" >&2; \
        exit 1; \
    fi; \
    if readelf -d "${bin}" | grep -q '(NEEDED)'; then \
        echo "error: binary has dynamic library dependencies (NEEDED)" >&2; \
        readelf -d "${bin}" >&2; \
        exit 1; \
    fi; \
    mkdir -p /rootfs/usr/bin /rootfs/usr/share/licenses/schematron /rootfs/usr/share/doc/schematron /rootfs/etc /rootfs/work; \
    install -m 0755 "${bin}" /rootfs/usr/bin/schematron; \
    install -m 0644 /src/LICENSE.md /rootfs/usr/share/licenses/schematron/LICENSE.md; \
    cp -R /src/schematron-cli/LICENSES /rootfs/usr/share/licenses/schematron/LICENSES; \
    find /rootfs/usr/share/licenses/schematron/LICENSES -type d -exec chmod 0755 {} +; \
    find /rootfs/usr/share/licenses/schematron/LICENSES -type f -exec chmod 0644 {} +; \
    install -m 0644 /src/schematron-cli/Cargo.lock /rootfs/usr/share/doc/schematron/Cargo.lock; \
    printf 'schematron:x:65532:65532:schematron:/work:/sbin/nologin\n' > /rootfs/etc/passwd; \
    printf 'schematron:x:65532:\n' > /rootfs/etc/group; \
    chmod 0644 /rootfs/etc/passwd /rootfs/etc/group; \
    chmod 0555 /rootfs/work

# Stage 3: minimal static runtime with no shell, compiler, package manager, or network client.
FROM scratch AS runtime

ARG OCI_VERSION
ARG OCI_REVISION

LABEL org.opencontainers.image.title="schematron" \
      org.opencontainers.image.description="Pure Rust ISO/IEC 19757-3 Schematron validator CLI (static musl binary)" \
      org.opencontainers.image.version="${OCI_VERSION}" \
      org.opencontainers.image.revision="${OCI_REVISION}" \
      org.opencontainers.image.url="https://schematron-rust.github.io" \
      org.opencontainers.image.source="https://github.com/schematron-rust/schematron-rust" \
      org.opencontainers.image.licenses="MIT OR Apache-2.0 OR BSD-3-Clause OR GPL-2.0-only OR GPL-3.0-only OR OGL-UK-3.0 OR CC-BY-SA-4.0"

COPY --from=builder /rootfs/ /

WORKDIR /work
USER 65532:65532
ENTRYPOINT ["/usr/bin/schematron"]
