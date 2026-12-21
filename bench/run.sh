#!/bin/sh
# Measures loading and asking on a large bucket: about 3 GB of Parquet (73 million rows), 3,000 CSV files and 40 small tables.
# Needs about 15 GB of disk for Docker. Removes everything it made when done, except the build cache.
set -e
cd "$(dirname "$0")"
dc() { docker compose -f compose.yaml "$@"; }
dc run --rm gen
dc up -d store
dc run --rm fill
dc run --rm test
dc run --rm -e STEP=grow gen
dc run --rm -e STEP=grow fill
dc run --rm -e ELMU_BENCH_PHASE=grow test
dc run --rm -e STEP=fix gen
dc run --rm -e STEP=fix fill
dc run --rm -e ELMU_BENCH_PHASE=fix test
# From an empty copy: what a question sees while the first load runs.
dc run --rm -e ELMU_BENCH_PHASE=cold test
[ "$KEEP" = 1 ] || dc down -v
