#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

case ${HOSTILE:-} in "" | 0 | false | no) hostile=false ;; *) hostile=true ;; esac
run_id=$(od -An -N4 -tx4 /dev/urandom | tr -d ' ')
docker compose up -d --wait lgtm qedact >/dev/null
docker compose run --rm --no-deps -e LOOP_SECONDS=0 -e HOSTILE=$hostile generator --run-id "$run_id"
docker compose run --rm --no-deps -e HOSTILE=$hostile -e LEAKCHECK_TIMEOUT="${LEAKCHECK_TIMEOUT:-120}" \
    leakcheck --run-id "$run_id"
