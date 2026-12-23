#!/bin/sh
# Installs Elmu with Docker, or updates it when run again:
#
#   curl -fsSL https://raw.githubusercontent.com/indev-id/elmu/main/install.sh | sh
#
# Settings, all optional:
#   ELMU_DIR      where Elmu's files go (default: ~/elmu). Its data stays in Docker volumes.
#   ELMU_VERSION  a release such as v0.2.0 (default: the latest release)
#   ELMU_PORT     the port on this machine (default: 3568)
#   ELMU_DEMO=1   also start the demo shop: a Postgres, a MongoDB and a bucket of files to try
set -eu

REPO=indev-id/elmu
IMAGE=ghcr.io/$REPO
DIR=${ELMU_DIR:-$HOME/elmu}

say() { printf '%s\n' "$*"; }
fail() { printf 'Elmu was not installed: %s\n' "$*" >&2; exit 1; }

command -v curl >/dev/null 2>&1 || fail "curl is needed."
command -v tar >/dev/null 2>&1 || fail "tar is needed."
command -v docker >/dev/null 2>&1 || fail "Docker is needed. Install it from https://docs.docker.com/get-docker/ and run this again."
docker compose version >/dev/null 2>&1 || fail "Docker Compose v2 is needed (the 'docker compose' command). Update Docker and run this again."
docker info >/dev/null 2>&1 || fail "Docker is not running, or this user may not use it. Start Docker (or use sudo) and run this again."

# The release to install: the one asked for, else the latest, else the newest code.
version=${ELMU_VERSION:-}
if [ -z "$version" ]; then
  version=$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" 2>/dev/null | sed -n 's/^ *"tag_name": *"\([^"]*\)".*/\1/p' | head -n 1) || true
fi
if [ -n "$version" ]; then
  source="https://github.com/$REPO/archive/refs/tags/$version.tar.gz"
  image="$IMAGE:${version#v}"
  say "Installing Elmu $version in $DIR"
else
  source="https://github.com/$REPO/archive/refs/heads/main.tar.gz"
  image="$IMAGE:latest"
  say "Installing Elmu from its newest code in $DIR"
fi

# Unpacked beside the old files, then swapped in, so a failed download changes nothing. .env is kept.
# A folder with other things in it is never emptied.
if [ -d "$DIR" ] && [ -n "$(ls -A "$DIR")" ] && ! grep -qs '^name: elmu$' "$DIR/compose.yaml"; then
  fail "$DIR already holds other files. Choose an empty folder with ELMU_DIR=/path/to/folder."
fi
mkdir -p "$DIR"
new=$(mktemp -d "${TMPDIR:-/tmp}/elmu.XXXXXX")
trap 'rm -rf "$new"' EXIT
curl -fsSL "${ELMU_SOURCE:-$source}" | tar -xz -C "$new" --strip-components 1 || fail "could not download $source"
[ -f "$new/compose.yaml" ] || fail "the download has no compose.yaml"
[ -f "$DIR/.env" ] && cp "$DIR/.env" "$new/.env"
find "$DIR" -mindepth 1 -maxdepth 1 ! -name .env -exec rm -rf {} +
cp -R "$new/." "$DIR/"
cd "$DIR"

# Settings for this copy, in .env: the image of this release, and anything passed in.
set_env() { touch .env; grep -v "^$1=" .env > .env.new || true; printf '%s=%s\n' "$1" "$2" >> .env.new; mv .env.new .env; }
set_env ELMU_IMAGE "${ELMU_IMAGE:-$image}"
[ -n "${ELMU_PORT:-}" ] && set_env ELMU_PORT "$ELMU_PORT"
port=$(sed -n 's/^ELMU_PORT=//p' .env | tail -n 1)
port=${port:-3568}

profile=""
[ "${ELMU_DEMO:-}" = 1 ] && profile="--profile demo"

image=$(sed -n 's/^ELMU_IMAGE=//p' .env | tail -n 1)
# shellcheck disable=SC2086 # $profile is one option or none
if docker pull --quiet "$image" >/dev/null 2>&1; then
  say "Starting Elmu"
  docker compose $profile pull --quiet --ignore-buildable
  docker compose $profile up -d --no-build
else
  say "There is no ready-made image of this version for this machine, so Elmu is built here. This takes about 15 minutes."
  docker compose $profile up -d --build
fi

say "Waiting for Elmu to start"
tries=0
until [ "$(docker inspect -f '{{.State.Health.Status}}' "$(docker compose ps -q elmu)" 2>/dev/null)" = healthy ]; do
  tries=$((tries + 1))
  [ "$tries" -le 90 ] || fail "Elmu did not start within 3 minutes. See what it said with: cd $DIR && docker compose logs elmu"
  sleep 2
done

link=$(docker compose logs elmu 2>/dev/null | sed -n 's|.*\(http[^ ]*/setup#[^ ]*\).*|\1|p' | tail -n 1)
say ""
if [ -n "$link" ]; then
  say "Elmu is running. Open this link to create the first admin. It holds a one-time code, so keep it to yourself:"
  say ""
  say "  $link"
else
  say "Elmu is running at http://localhost:$port"
fi
say ""
say "Files and settings: $DIR (change settings in $DIR/.env, then run this again)"
[ -n "$profile" ] && say "The demo shop is running too. Its logins: https://github.com/$REPO/blob/main/docs/getting-started.md#try-it-with-the-demo-shop"
say "Update later by running the same command again. Your data is kept."
