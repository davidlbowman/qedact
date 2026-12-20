#!/usr/bin/env bash
# Sends one batch with a fresh run id through the Collector and qedact, then searches the backend
# for every PHI value it planted. Exits 0 only if the data arrived and none of the PHI did.
# QEDACT_MODE=flag runs qedact in flag mode, which reports and doesn't redact: expect it to fail.
# HOSTILE=1 also sends hand-made protobuf that hides PHI from a naive proxy.
set -euo pipefail
cd "$(dirname "$0")/.."

case ${HOSTILE:-} in "" | 0 | false | no) hostile=false ;; *) hostile=true ;; esac
run=$(od -An -N4 -tx4 /dev/urandom | tr -d ' ')
docker compose up -d --wait lgtm presidio qedact collector >/dev/null
docker compose run --rm --no-deps -e LOOP_SECONDS=0 -e HOSTILE=$hostile generator --run-id "$run"
docker compose run --rm --no-deps -e HOSTILE=$hostile -e LEAKCHECK_TIMEOUT="${LEAKCHECK_TIMEOUT:-120}" \
    leakcheck --run-id "$run"
