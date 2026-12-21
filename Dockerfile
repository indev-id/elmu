FROM node:22-alpine AS web
WORKDIR /app/web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-fund --no-audit
COPY brand /app/brand
COPY web ./
RUN npm run build

FROM rust:1-slim AS server
# DuckDB, the engine for data files, is C++ built into Elmu. Each build job needs about 1 GB of memory:
# on a small machine, build with --build-arg JOBS=2. jemalloc, the memory allocator, is built with make.
RUN apt-get update && apt-get install -y --no-install-recommends g++ make && rm -rf /var/lib/apt/lists/*
ARG JOBS=4
ENV CARGO_BUILD_JOBS=$JOBS NUM_JOBS=$JOBS
WORKDIR /app
# Build the dependencies first, so a code change does not rebuild them.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && cargo build --release --locked && rm -rf src
COPY build.rs ./
COPY migrations ./migrations
COPY src ./src
COPY --from=web /app/web/dist ./web/dist
RUN touch src/main.rs && cargo build --release --locked

FROM debian:trixie-slim
RUN useradd --uid 10001 --no-create-home --shell /usr/sbin/nologin elmu \
 && install -d -o elmu -g elmu -m 700 /data /secrets
COPY --from=server /app/target/release/elmu /usr/local/bin/elmu
USER elmu
ENV ELMU_LISTEN=0.0.0.0:3568 ELMU_DATA_DIR=/data
EXPOSE 3568
HEALTHCHECK --interval=10s --timeout=4s --start-period=20s --retries=6 CMD ["elmu", "health"]
ENTRYPOINT ["elmu"]
CMD ["serve"]
