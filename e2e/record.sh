#!/bin/sh
# Records the GIFs in docs/images: a throwaway Elmu with the demo shop and the stand-in AI, filmed by record.mjs.
# Needs Docker and ffmpeg. Name scenes to record only those: sh e2e/record.sh connect ask
# ELMU_BUILD=--no-build uses the elmu:e2e image that is there.
set -eu
cd "$(dirname "$0")/.."
command -v ffmpeg >/dev/null || { echo "ffmpeg is needed." >&2; exit 1; }
compose="docker compose -p elmu-record -f e2e/compose.yaml"
trap '$compose down -v >/dev/null 2>&1' EXIT

$compose up -d --wait ${ELMU_BUILD:---build} elmu
$compose run --rm --no-deps tests sh -c "npm ci --no-audit --no-fund --silent && npx playwright test tests/01-setup.spec.ts && node record.mjs $*"

mkdir -p docs/images
for dir in e2e/test-results/record/*/; do
  name=$(basename "$dir")
  (cd "$dir" && ffmpeg -y -v error -f concat -i list.txt -vf "fps=12,scale=1040:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=200[p];[b][p]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle" "../$name.gif")
  mv "e2e/test-results/record/$name.gif" docs/images/
done
rm -rf e2e/test-results/record
ls -lh docs/images
