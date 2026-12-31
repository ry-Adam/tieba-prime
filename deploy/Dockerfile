# syntax=docker/dockerfile:1

FROM node:22-slim AS web-builder
WORKDIR /src
RUN corepack enable && corepack prepare pnpm@12.14.0 --activate
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
COPY patches patches
COPY apps/web/package.json apps/web/package.json
COPY apps/desktop/package.json apps/desktop/package.json
COPY tests/e2e/package.json tests/e2e/package.json
RUN pnpm --filter @tieba-prime/web install --frozen-lockfile --config.allow-unused-patches=true
COPY apps/web apps/web
RUN pnpm --filter @tieba-prime/web build

FROM rust:1.94-bookworm AS rust-builder
WORKDIR /src
COPY Cargo.toml Cargo.lock* ./
COPY crates crates
COPY tests/fixtures tests/fixtures
COPY --from=web-builder /src/apps/web/dist /src/apps/web/dist
RUN cargo build --locked --release -p tieba-prime --bin tieba-prime

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -u 10001 tiebaprime \
    && mkdir -p /data /app/web && chown -R tiebaprime:tiebaprime /data /app/web

USER tiebaprime
WORKDIR /app
COPY --from=rust-builder /src/target/release/tieba-prime /app/tieba-prime
COPY --from=web-builder --chown=tiebaprime:tiebaprime /src/apps/web/dist /app/web

ENV TIEBA_PRIME_HOST=0.0.0.0 \
    TIEBA_PRIME_PORT=18765 \
    TIEBA_PRIME_MODE=cloud_server \
    TIEBA_PRIME_WEB_DIR=/app/web \
    TIEBA_PRIME_DATABASE_URL=sqlite:///data/tieba_prime.db?mode=rwc \
    RUST_LOG=info

EXPOSE 18765
VOLUME ["/data"]

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD curl -fsS "http://127.0.0.1:${TIEBA_PRIME_PORT:-18765}/api/health" >/dev/null || exit 1

ENTRYPOINT ["/app/tieba-prime"]
