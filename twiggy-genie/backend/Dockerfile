# syntax=docker/dockerfile:1
FROM rust:1.88-slim-bookworm AS builder
WORKDIR /app

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config libssl-dev ca-certificates build-essential && \
    rm -rf /var/lib/apt/lists/*

COPY backend/Cargo.toml backend/Cargo.lock* ./backend/
WORKDIR /app/backend
RUN mkdir -p src/bin && \
    echo "fn main() {}" > src/main.rs && \
    echo "pub fn dummy() {}" > src/lib.rs && \
    echo "fn main() {}" > src/bin/evals.rs && \
    cargo build --release || true

COPY backend/src ./src
RUN touch src/main.rs src/lib.rs src/bin/evals.rs && \
    cargo build --release --bin twiggy-genie-backend

FROM debian:bookworm-slim AS runtime
WORKDIR /app

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates libssl3 curl && \
    rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/backend/target/release/twiggy-genie-backend /usr/local/bin/twiggy-genie-backend
COPY data /app/data

ENV PORT=8080
ENV DATA_DIR=/app/data
ENV DATABASE_PATH=/app/twiggy_genie.db
EXPOSE 8080

CMD ["twiggy-genie-backend"]
