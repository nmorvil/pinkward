# syntax=docker/dockerfile:1

# Front end: Vite build of web/ (the API serves web/dist).
FROM node:22-bookworm-slim AS web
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
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo build --release --locked -j "${CARGO_BUILD_JOBS}"
COPY src ./src
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    touch src/main.rs \
    && cargo build --release --locked -j "${CARGO_BUILD_JOBS}" \
    && cp target/release/pinkward /src/pinkward

# Small runtime image: the binary, the built front, and the editable SQL/TOML folders.
FROM debian:bookworm-slim AS runtime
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
RUN mkdir -p /app/data && chown -R pinkward:pinkward /app/data
USER pinkward
ENV RIOT_API_KEY_FILE=/run/secrets/riot_api_key
VOLUME ["/app/data"]
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s --retries=3 \
    CMD curl -fsS -u ":${PINKWARD_PASSWORD:-}" http://127.0.0.1:8080/api/health > /dev/null || exit 1
ENTRYPOINT ["/app/pinkward"]
CMD ["run"]
