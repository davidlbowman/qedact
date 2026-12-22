#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

container=${CLICKHOUSE_CONTAINER:-qedact-leakcheck-clickhouse}
image=${CLICKHOUSE_IMAGE:-clickhouse/clickhouse-server:26.12}
clickhouse_port=${CLICKHOUSE_PORT:-14797}
proxy_port=${CLICKHOUSE_PROXY_PORT:-14798}
otlp_port=${CLICKHOUSE_OTLP_PORT:-14799}
health_port=${CLICKHOUSE_HEALTH_PORT:-14800}
export CLICKHOUSE_USER=leakcheck CLICKHOUSE_PASSWORD=leakcheck-only

bazel build //apps/qedact //tools/clickhousecheck
docker run -d --rm --name "$container" --cpus 4 --memory 4g -p "127.0.0.1:$clickhouse_port:8123" \
    -e CLICKHOUSE_USER -e CLICKHOUSE_PASSWORD "$image" >/dev/null
qedact=
trap '[ -z "$qedact" ] || kill "$qedact" 2>/dev/null; docker rm -f "$container" >/dev/null 2>&1' EXIT
QEDACT_UPSTREAM=http://127.0.0.1:9 QEDACT_QUEUE=off QEDACT_NO_FINDING_LOGS=1 QEDACT_METRICS_INTERVAL=off \
    QEDACT_LISTEN=127.0.0.1:$otlp_port QEDACT_GRPC_LISTEN=off QEDACT_HEALTH_LISTEN=127.0.0.1:$health_port \
    QEDACT_POLICY=apps/qedact/qedact.toml QEDACT_MODELS=models \
    QEDACT_CLICKHOUSE_LISTEN=127.0.0.1:$proxy_port QEDACT_CLICKHOUSE_UPSTREAM=http://127.0.0.1:$clickhouse_port \
    ./bazel-bin/apps/qedact/qedact >/dev/null 2>&1 &
qedact=$!
for _ in $(seq 240); do
    curl -sf "http://127.0.0.1:$proxy_port/readyz" >/dev/null && curl -sf "http://127.0.0.1:$proxy_port/ping" >/dev/null && break
    sleep 0.5
done
./bazel-bin/tools/clickhousecheck/clickhousecheck --proxy "http://127.0.0.1:$proxy_port" --clickhouse "http://127.0.0.1:$clickhouse_port" "$@"
