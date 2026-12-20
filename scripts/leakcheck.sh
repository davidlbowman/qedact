#!/usr/bin/env bash
# Sends one batch with a fresh run id through qedact, then searches the backend for its canaries.
# Exits 0 only if the data arrived and no canary did.
# COLLECTOR_CONFIG=collector-passthrough.yaml runs it with the Collector's redaction off.
set -euo pipefail
cd "$(dirname "$0")/.."

run=$(od -An -N4 -tx4 /dev/urandom | tr -d ' ')
docker compose up -d --wait lgtm collector qedact >/dev/null
docker compose run --rm --no-deps -e LOOP_SECONDS=0 generator --run-id "$run"
docker compose run --rm --no-deps leakcheck --run-id "$run"
