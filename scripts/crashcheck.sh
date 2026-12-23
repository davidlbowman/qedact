#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/shared.sh

seconds=${CRASH_SECONDS:-30}
queue=${CRASH_QUEUE:-disk}
otlp_port=${CRASH_PORT:-19518}
upstream_port=$((otlp_port + 1))
health_port=$((otlp_port + 2))

bazel build //apps/qedact:qedact //tools/crashcheck:crashcheck 2>/dev/null
work=$(mktemp -d)
mkdir "$work/queue"
sed '/^\[\[detect.models\]\]/,$d' apps/qedact/qedact.toml >"$work/policy.toml"
trap 'kill -KILL $qedact $checker 2>/dev/null || true; rm -rf "$work"' EXIT

start() {
    start_qedact "$otlp_port" "$health_port" QEDACT_UPSTREAM="http://127.0.0.1:$upstream_port" QEDACT_QUEUE="$queue" QEDACT_QUEUE_DIR="$work/queue" \
        QEDACT_POLICY="$work/policy.toml" QEDACT_RETRY_INITIAL=0.2 QEDACT_RETRY_MAX_INTERVAL=1 QEDACT_RETRY_MAX_ELAPSED=off
    wait_until_answering "http://127.0.0.1:$health_port/readyz"
}

checker=
start
./bazel-bin/tools/crashcheck/crashcheck --qedact "http://127.0.0.1:$otlp_port" --listen "127.0.0.1:$upstream_port" --seconds "$seconds" --settle "${CRASH_SETTLE:-60}" &
checker=$!
kills=0
stop_at=$((SECONDS + seconds - 1))
while ((SECONDS < stop_at)); do
    sleep "0.$((RANDOM % 900 + 100))"
    kill -KILL "$qedact"
    wait "$qedact" 2>/dev/null || true
    kills=$((kills + 1))
    start
done
echo "killed qedact $kills times"
wait "$checker"
