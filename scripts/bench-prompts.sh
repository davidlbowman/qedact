#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/shared.sh

proxy_port=${PROMPT_BENCH_PROXY_PORT:-14792}
mock_port=${PROMPT_BENCH_MOCK_PORT:-14793}
otlp_port=${PROMPT_BENCH_OTLP_PORT:-14794}
health_port=${PROMPT_BENCH_HEALTH_PORT:-14795}
proxy=http://127.0.0.1:$proxy_port
mock=http://127.0.0.1:$mock_port

bazel build //apps/qedact //tools/mock-llm:mock_llm //tools/promptload
mock_llm= qedact=
trap 'kill $qedact $mock_llm 2>/dev/null' EXIT
MOCK_LISTEN=127.0.0.1:$mock_port ./bazel-bin/tools/mock-llm/mock_llm >/dev/null &
mock_llm=$!
start_qedact "$otlp_port" "$health_port" QEDACT_PROMPT_LISTEN="127.0.0.1:$proxy_port" QEDACT_PROMPT_UPSTREAM="$mock/api/v1" \
    QEDACT_PROMPT_KEY=62656e63682d6b65792d6e6f742d736563726574
wait_until_answering "$proxy/readyz"
./bazel-bin/tools/promptload/promptload --proxy "$proxy" --mock "$mock" "$@"
