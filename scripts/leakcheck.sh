#!/usr/bin/env bash
# Sends one batch with a fresh run id through qedact, then searches the backend for its canaries.
# Exits 0 only if the data arrived and no canary did.
# COLLECTOR_CONFIG=collector-passthrough.yaml runs it with the Collector's redaction off.
# HOSTILE=1 also sends hand-made protobuf that hides PHI from a naive proxy.
set -euo pipefail
cd "$(dirname "$0")/.."

case ${HOSTILE:-} in "" | 0 | false | no) hostile=false ;; *) hostile=true ;; esac
run=$(od -An -N4 -tx4 /dev/urandom | tr -d ' ')
docker compose up -d --wait lgtm collector qedact >/dev/null
docker compose run --rm --no-deps -e LOOP_SECONDS=0 -e HOSTILE=$hostile generator --run-id "$run"
docker compose run --rm --no-deps -e LEAKCHECK_TIMEOUT="${LEAKCHECK_TIMEOUT:-120}" leakcheck --run-id "$run"
