#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

binaries=(apps/playground/playground apps/qedact/qedact tools/generator/generator tools/leakcheck/leakcheck
    tools/mock-llm/mock_llm tools/promptcheck/promptcheck tools/promptload/promptload)
bazel build "${binaries[@]}"
mkdir -p dist/state/queue
for binary in "${binaries[@]}"; do
    name=$(basename "$binary")
    install -m 0755 "bazel-bin/$binary" "dist/${name//_/-}"
done
install -m 0644 "${CA_BUNDLE:-/etc/ssl/certs/ca-certificates.crt}" dist/ca-certificates.crt
./scripts/collect-licenses.sh dist/THIRD_PARTY_LICENSES
docker build -q -f deploy/Dockerfile -t qedact . >/dev/null
echo "built dist/ and the qedact image"
