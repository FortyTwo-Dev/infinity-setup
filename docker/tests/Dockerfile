# syntax=docker/dockerfile:1

# Build args must be declared globally so they are usable in the second FROM.
ARG BASE_IMAGE
ARG INSTALL_SUDO

# Build the binary on a Debian bookworm base so it links against a glibc old
# enough to run on every target distribution (fedora/debian/ubuntu/arch).
FROM rust:1-bookworm AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release

# The final image is a target distribution with the binary, the templates and
# a test manifest. `sudo` is installed so `apply` works when running as root.
FROM ${BASE_IMAGE}

ARG INSTALL_SUDO
RUN sh -c "$INSTALL_SUDO"

COPY --from=builder /src/target/release/infinity-setup /usr/local/bin/infinity-setup
COPY templates /infinity-setup/templates
COPY docker/tests/test.isetup /infinity-setup/test.isetup

WORKDIR /infinity-setup
ENTRYPOINT ["infinity-setup"]
