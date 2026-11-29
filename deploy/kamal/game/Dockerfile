# The game image: moe-server (match server, API gateway, OAuth, /mcp), the
# pii-vault service, the moe operator CLI, the country maps and the built MCP App views. Built in
# CI and pushed to ghcr; deploys use --skip-push --version <sha>.
# docker build -f deploy/kamal/game/Dockerfile -t moe-game .   (from the repo root)
FROM node:22-bookworm-slim AS views
# The views reuse the site's board renderer and data, so web/site sits beside them.
WORKDIR /w/web/mcp-apps
COPY web/mcp-apps/package.json web/mcp-apps/package-lock.json ./
RUN npm ci --ignore-scripts
COPY web/site /w/web/site
COPY web/mcp-apps ./
RUN npm run build

FROM rust:1.97-bookworm AS build
WORKDIR /src
# The git sha, recorded in signed match logs and `event=end` log lines (CI and moe-kamal pass it).
ARG MOE_BUILD=dev
ENV MOE_BUILD=$MOE_BUILD
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p mandate-server --bin moe-server -p mandate-pii-vault --bin mandate-pii-vault -p mandate-cli --bin moe \
 && install -D target/release/moe-server /out/moe-server \
 && install -D target/release/mandate-pii-vault /out/pii-vault \
 && install -D target/release/moe /out/moe \
 && install -d -o 10001 -g 10001 /out/data

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /out/moe-server /out/pii-vault /out/moe /app/
COPY --from=build --chown=10001:10001 /out/data /data
COPY data/maps/us.json data/maps/brazil.json data/maps/canada.json data/maps/germany.json data/maps/france.json \
     data/maps/italy.json data/maps/poland.json data/maps/turkey.json data/maps/thailand.json data/maps/peru.json /app/maps/
COPY --from=views /w/web/mcp-apps/dist /app/views
USER 10001:10001
ENV MOE_LISTEN=0.0.0.0:8080 MOE_MAPS_DIR=/app/maps MOE_MCP_VIEWS=/app/views RUST_BACKTRACE=0
EXPOSE 8080
CMD ["/app/moe-server"]
