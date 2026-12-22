#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

bazel build //apps/playground //apps/qedact //tools/generator //tools/leakcheck //tools/mock-llm:mock_llm //tools/promptcheck //tools/promptload
mkdir -p dist/state/queue
for binary in apps/playground/playground apps/qedact/qedact tools/generator/generator tools/leakcheck/leakcheck tools/promptcheck/promptcheck tools/promptload/promptload; do
    install -m 0755 "bazel-bin/$binary" "dist/$(basename "$binary")"
done
install -m 0755 bazel-bin/tools/mock-llm/mock_llm dist/mock-llm
host_ca_bundle=${CA_BUNDLE:-/etc/ssl/certs/ca-certificates.crt}
install -m 0644 "$host_ca_bundle" dist/ca-certificates.crt
docker build -q -f deploy/Dockerfile -t qedact . >/dev/null
echo "built dist/ and the qedact image"
