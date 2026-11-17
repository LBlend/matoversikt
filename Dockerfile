# syntax=docker/dockerfile:1

# ---- frontend
FROM node:22-alpine AS web
WORKDIR /web
RUN corepack enable
COPY frontend/package.json frontend/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY frontend/ ./
RUN pnpm build

# ---- backend (embeds the frontend build)
FROM rust:1-trixie AS build
WORKDIR /src/backend
# Build dependencies first so they are cached between code changes.
COPY backend/Cargo.toml backend/Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && cargo build --release && rm -rf src
COPY backend/ ./
COPY --from=web /web/dist /src/frontend/dist
RUN touch src/main.rs && cargo build --release

# ---- runtime
FROM debian:trixie-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends poppler-utils ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 1000 --home-dir /data matoversikt \
 && mkdir -p /data && chown matoversikt /data
COPY --from=build /src/backend/target/release/matoversikt /usr/local/bin/matoversikt
USER matoversikt
ENV DATA_DIR=/data BIND_ADDR=0.0.0.0:8080
VOLUME /data
EXPOSE 8080
ENTRYPOINT ["matoversikt"]
CMD ["serve"]
