#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# Local development/test database (PostGIS 16), used by integration tests.
#
#   scripts/dev-db.sh up      start (or restart) the dev database
#   scripts/dev-db.sh down    stop and remove it
#   scripts/dev-db.sh url     print the DATABASE_URL
#
# Integration tests expect:
#   DATABASE_URL=postgres://grangehall:grangehall@localhost:5433/grangehall

set -euo pipefail

NAME=grangehall-dev-db
URL="postgres://grangehall:grangehall@localhost:5433/grangehall"

case "${1:-up}" in
  up)
    podman rm -f "$NAME" >/dev/null 2>&1 || true
    podman run -d --name "$NAME" \
      -e POSTGRES_USER=grangehall \
      -e POSTGRES_PASSWORD=grangehall \
      -e POSTGRES_DB=grangehall \
      -p 5433:5432 \
      docker.io/postgis/postgis:16-3.4 >/dev/null
    for _ in $(seq 1 60); do
      if podman exec "$NAME" pg_isready -U grangehall -d grangehall >/dev/null 2>&1; then
        echo "dev db ready: $URL"
        exit 0
      fi
      sleep 1
    done
    echo "dev db failed to become ready" >&2
    exit 1
    ;;
  down)
    podman rm -f "$NAME" >/dev/null 2>&1 || true
    ;;
  url)
    echo "$URL"
    ;;
  *)
    echo "usage: $0 {up|down|url}" >&2
    exit 2
    ;;
esac
