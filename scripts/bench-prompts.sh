#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

proxy_port=${PROMPT_BENCH_PROXY_PORT:-14792}
mock_port=${PROMPT_BENCH_MOCK_PORT:-14793}
otlp_port=${PROMPT_BENCH_OTLP_PORT:-14794}
health_port=${PROMPT_BENCH_HEALTH_PORT:-14795}
bazel build //apps/qedact //tools/mock-llm:mock_llm //tools/promptload
MOCK_LISTEN=127.0.0.1:$mock_port ./bazel-bin/tools/mock-llm/mock_llm >/dev/null &
mock=$!
QEDACT_UPSTREAM=http://127.0.0.1:9 QEDACT_QUEUE=off QEDACT_NO_FINDING_LOGS=1 QEDACT_METRICS_INTERVAL=off \
    QEDACT_LISTEN=127.0.0.1:$otlp_port QEDACT_GRPC_LISTEN=off QEDACT_HEALTH_LISTEN=127.0.0.1:$health_port \
    QEDACT_POLICY=apps/qedact/qedact.toml QEDACT_MODELS=models \
    QEDACT_PROMPT_LISTEN=127.0.0.1:$proxy_port QEDACT_PROMPT_UPSTREAM=http://127.0.0.1:$mock_port/api/v1 \
    QEDACT_PROMPT_KEY=62656e63682d6b65792d6e6f742d736563726574 ./bazel-bin/apps/qedact/qedact >/dev/null 2>&1 &
qedact=$!
trap 'kill $qedact $mock 2>/dev/null' EXIT
for _ in $(seq 240); do
    curl -sf "http://127.0.0.1:$proxy_port/readyz" >/dev/null && break
    sleep 0.5
done
./bazel-bin/tools/promptload/promptload --proxy "http://127.0.0.1:$proxy_port" --mock "http://127.0.0.1:$mock_port" "$@"
