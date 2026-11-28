# One Dockerfile for every Rust service. Build: docker build --build-arg PACKAGE=mandate-api-gateway -t moe/api-gateway .
# (run from the repo root:  docker build -f deploy/Dockerfile ...)
# Contract for service binaries: listen on $MOE_LISTEN (default 0.0.0.0:$PORT), answer GET /healthz with 200,
# read secrets from files named by *_FILE env vars. No secrets are ever baked into an image.
FROM rust:1.97-bookworm AS build
WORKDIR /src
ARG PACKAGE
ARG BIN=${PACKAGE}
RUN test -n "$PACKAGE" || (echo "pass --build-arg PACKAGE=<cargo package>" && exit 1)
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p "$PACKAGE" --bin "$BIN" \
 && install -D "target/release/$BIN" /out/service \
 && cargo build --release --manifest-path deploy/probe/Cargo.toml --target-dir /probe-target \
 && install -D /probe-target/release/moe-probe /out/moe-probe

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /out/service /app/service
COPY --from=build /out/moe-probe /app/moe-probe
USER 10001:10001
ENV PORT=8080 RUST_BACKTRACE=0
EXPOSE 8080
ENTRYPOINT ["/app/service"]
