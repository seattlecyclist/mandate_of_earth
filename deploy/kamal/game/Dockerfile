# The game image: moe-server (match server, API gateway, OAuth, /mcp), the
# pii-vault service, the country maps and the built MCP App views. Built in
# CI and pushed to ghcr; deploys use --skip-push --version <sha>.
# docker build -f deploy/kamal/game/Dockerfile -t moe-game .   (from the repo root)
FROM node:22-bookworm-slim AS views
WORKDIR /views
COPY web/mcp-apps/package.json web/mcp-apps/package-lock.json ./
RUN npm ci --ignore-scripts
COPY web/mcp-apps ./
RUN npm run build

FROM rust:1.97-bookworm AS build
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p mandate-server --bin moe-server -p mandate-pii-vault --bin mandate-pii-vault \
 && install -D target/release/moe-server /out/moe-server \
 && install -D target/release/mandate-pii-vault /out/pii-vault \
 && install -d -o 10001 -g 10001 /out/data

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /out/moe-server /out/pii-vault /app/
COPY --from=build --chown=10001:10001 /out/data /data
COPY data/maps/us.json data/maps/brazil.json /app/maps/
COPY --from=views /views/dist /app/views
USER 10001:10001
ENV MOE_LISTEN=0.0.0.0:8080 MOE_MAPS_DIR=/app/maps MOE_MCP_VIEWS=/app/views RUST_BACKTRACE=0
EXPOSE 8080
CMD ["/app/moe-server"]
