#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/shared.sh

is_on() {
    case $1 in "" | 0 | false | no | off) return 1 ;; esac
}

hostile=false
if is_on "${HOSTILE:-}"; then hostile=true; fi
if is_on "${STRICT:-}"; then
    mkdir -p dist
    write_strict_policy dist/qedact-strict.toml
    export QEDACT_POLICY_FILE=./dist/qedact-strict.toml
fi
run_id=$(od -An -N4 -tx4 /dev/urandom | tr -d ' ')
docker compose up -d --wait lgtm qedact >/dev/null
docker compose run --rm --no-deps -e LOOP_SECONDS=0 -e HOSTILE=$hostile generator --run-id "$run_id"
docker compose run --rm --no-deps -e HOSTILE=$hostile -e LEAKCHECK_TIMEOUT="${LEAKCHECK_TIMEOUT:-120}" \
    leakcheck --run-id "$run_id"
