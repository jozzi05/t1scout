# syntax=docker/dockerfile:1

# Toolchain versions must stay in sync with mise.toml and Cargo.toml
# (scripts/check-dockerfile-versions.sh verifies this in `mise run test:tooling`).
# Base image tags are written literally in FROM lines (not via ARG) so Dependabot can update them.
ARG PNPM_VERSION=12.30.1

# Stage 1: build the web UI natively on the build host (output is static JS/CSS/HTML).
FROM --platform=$BUILDPLATFORM node:26.15.1-trixie-slim@sha256:a74d637856659a6f5bb7e8e815a0c9c0be1901711ae0d0279c1e8a53e8d0c27e AS web
ARG PNPM_VERSION
WORKDIR /src/web

RUN npm install -g "pnpm@${PNPM_VERSION}"

COPY web/package.json web/pnpm-lock.yaml ./
RUN --mount=type=cache,id=t1scout-pnpm-store,target=/root/.local/share/pnpm/store \
    pnpm install --frozen-lockfile --store-dir /root/.local/share/pnpm/store

COPY web/ ./
RUN if [ -e public/assets ]; then \
      echo 'web/public/assets/ is reserved for hashed build output (docs/process/ui.md)' >&2; \
      exit 1; \
    fi && \
    pnpm build

# Stage 2: build the static musl Rust binary with the web UI embedded.
# Runs natively per TARGETARCH (via QEMU when building a non-host architecture).
FROM rust:1.100.1-trixie@sha256:d8efef4176c256ac3b3a94cb964ce570e37906df5a818b4e8a0993a886b5932f AS server
ARG TARGETARCH
WORKDIR /src

# musl-tools provides musl-gcc for linking musl targets and compiling C dependencies (e.g. libsqlite3-sys).
RUN apt-get update && \
    apt-get install -y --no-install-recommends musl-tools && \
    rm -rf /var/lib/apt/lists/* && \
    case "${TARGETARCH}" in \
      amd64) rust_target="x86_64-unknown-linux-musl" ;; \
      arm64) rust_target="aarch64-unknown-linux-musl" ;; \
      *) echo "unsupported TARGETARCH: ${TARGETARCH}" >&2; exit 1 ;; \
    esac && \
    rustup target add "${rust_target}"

COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY --from=web /src/web/dist web/dist

RUN --mount=type=cache,id=t1scout-cargo-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=t1scout-cargo-git,target=/usr/local/cargo/git \
    --mount=type=cache,id=t1scout-cargo-target-${TARGETARCH},target=/src/target \
    case "${TARGETARCH}" in \
      amd64) rust_target="x86_64-unknown-linux-musl" ;; \
      arm64) rust_target="aarch64-unknown-linux-musl" ;; \
      *) echo "unsupported TARGETARCH: ${TARGETARCH}" >&2; exit 1 ;; \
    esac && \
    cargo build --release --locked -p t1scout --features embed-ui --target "${rust_target}" && \
    cp "target/${rust_target}/release/t1scout" /tmp/t1scout && \
    mkdir -p /tmp/data && \
    chown 65532:65532 /tmp/data

# Stage 3: minimal static distroless image (CA certificates, tzdata, nonroot uid/gid 65532).
FROM gcr.io/distroless/static-debian13:nonroot@sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5

LABEL org.opencontainers.image.title="t1scout" \
      org.opencontainers.image.description="Drop-in replacement for Nightscout" \
      org.opencontainers.image.source="https://github.com/jozzi05/t1scout" \
      org.opencontainers.image.licenses="AGPL-3.0-or-later"

COPY --from=server /tmp/t1scout /usr/local/bin/t1scout
COPY --from=server --chown=65532:65532 /tmp/data /data

VOLUME /data
USER 65532:65532
EXPOSE 1337

ENV T1SCOUT_BIND_ADDRESS=0.0.0.0 \
    T1SCOUT_DATA_DIR=/data

# Keep --timeout (5s) strictly greater than HEALTHCHECK_DEADLINE (3s) in
# crates/t1scout/src/healthcheck.rs so the binary exits cleanly before Docker kills it.
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --start-interval=2s --retries=3 \
    CMD ["/usr/local/bin/t1scout", "healthcheck"]

ENTRYPOINT ["/usr/local/bin/t1scout"]
