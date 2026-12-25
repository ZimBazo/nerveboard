# syntax=docker/dockerfile:1
FROM rust:1.100.1-slim-trixie AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY vendor/y-octo/ vendor/y-octo/
COPY apps/ apps/
ARG CARGO_BUILD_JOBS
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo build --locked -p nerveboard-server --release

FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /build/target/release/nerveboard-server /usr/local/bin/nerveboard-server
USER 10001:10001
ENV NERVEBOARD_BIND=0.0.0.0:8787
EXPOSE 8787
HEALTHCHECK --timeout=10s --start-period=30s CMD ["curl", "-fsS", "http://127.0.0.1:8787/health"]
STOPSIGNAL SIGINT
ENTRYPOINT ["/usr/local/bin/nerveboard-server"]
