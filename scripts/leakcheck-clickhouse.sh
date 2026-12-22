#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/shared.sh

container=${CLICKHOUSE_CONTAINER:-qedact-leakcheck-clickhouse}
image=${CLICKHOUSE_IMAGE:-clickhouse/clickhouse-server:26.12}
clickhouse_port=${CLICKHOUSE_PORT:-14797}
proxy_port=${CLICKHOUSE_PROXY_PORT:-14798}
otlp_port=${CLICKHOUSE_OTLP_PORT:-14799}
health_port=${CLICKHOUSE_HEALTH_PORT:-14800}
proxy=http://127.0.0.1:$proxy_port
clickhouse=http://127.0.0.1:$clickhouse_port
export CLICKHOUSE_USER=leakcheck CLICKHOUSE_PASSWORD=leakcheck-only

bazel build //apps/qedact //tools/clickhousecheck
docker run -d --rm --name "$container" --cpus 4 --memory 4g -p "127.0.0.1:$clickhouse_port:8123" \
    -e CLICKHOUSE_USER -e CLICKHOUSE_PASSWORD "$image" >/dev/null
qedact=
trap '[ -z "$qedact" ] || kill "$qedact" 2>/dev/null; docker rm -f "$container" >/dev/null 2>&1' EXIT
start_qedact "$otlp_port" "$health_port" QEDACT_CLICKHOUSE_LISTEN="127.0.0.1:$proxy_port" QEDACT_CLICKHOUSE_UPSTREAM="$clickhouse"
wait_until_answering "$proxy/readyz" "$proxy/ping"
./bazel-bin/tools/clickhousecheck/clickhousecheck --proxy "$proxy" --clickhouse "$clickhouse" "$@"
