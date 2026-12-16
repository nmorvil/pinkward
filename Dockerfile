# syntax=docker/dockerfile:1

# Front end: Vite build of web/ (the API serves web/dist).
FROM node:26-bookworm-slim AS web
WORKDIR /web
ENV PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1
COPY web/package.json web/package-lock.json ./
COPY web/vendor ./vendor
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# Rust release binary (DuckDB is compiled from source: expect a long first build).
FROM rust:bookworm AS build
WORKDIR /src
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential cmake ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && printf 'fn main() {}\n' > src/main.rs
ARG CARGO_BUILD_JOBS=6
# A changed Cargo.lock rebuilds only what changed, not DuckDB's C++ (20 minutes): the build directory of the last
# dependency build is kept in a cache between builds, restored before and saved after (same path, so cargo reuses it),
# and stays in the layer for a builder without that cache (CI).
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/cache/target,id=pinkward-target \
    mkdir -p target && cp -a /cache/target/. target/ \
    && cargo build --release --locked -j "${CARGO_BUILD_JOBS}" \
    && cp -a target/. /cache/target/
COPY src ./src
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    touch src/main.rs \
    && cargo build --release --locked -j "${CARGO_BUILD_JOBS}" \
    && cp target/release/pinkward /src/pinkward

# Small runtime image: the binary, the built front, and the editable SQL/TOML folders.
FROM debian:bookworm-slim AS runtime
LABEL org.opencontainers.image.source=https://github.com/nmorvil/pinkward \
      org.opencontainers.image.licenses=AGPL-3.0-only \
      org.opencontainers.image.description="Open source scouting lab for League of Legends SoloQ"
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl libgcc-s1 libstdc++6 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home-dir /app --create-home pinkward
WORKDIR /app
COPY --from=build /src/pinkward /app/pinkward
COPY --from=web /web/dist /app/web/dist
COPY transforms ./transforms
COPY metrics ./metrics
COPY ratings ./ratings
COPY i18n ./i18n
COPY pinkward.toml ./pinkward.toml
COPY LICENSE NOTICE ./
RUN mkdir -p /app/data && chown -R pinkward:pinkward /app/data
USER pinkward
ENV RIOT_API_KEY_FILE=/run/secrets/riot_api_key
VOLUME ["/app/data"]
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s --retries=3 \
    CMD curl -fsS -u ":${PINKWARD_PASSWORD:-}" http://127.0.0.1:8080/api/health > /dev/null || exit 1
ENTRYPOINT ["/app/pinkward"]
CMD ["run"]
