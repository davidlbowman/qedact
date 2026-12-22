#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

bazel build //apps/qedact //tools/generator //tools/leakcheck
mkdir -p dist/state/queue
for binary in apps/qedact/qedact tools/generator/generator tools/leakcheck/leakcheck; do
    install -m 0755 "bazel-bin/$binary" "dist/$(basename "$binary")"
done
host_ca_bundle=${CA_BUNDLE:-/etc/ssl/certs/ca-certificates.crt}
install -m 0644 "$host_ca_bundle" dist/ca-certificates.crt
docker build -q -f deploy/Dockerfile -t qedact . >/dev/null
echo "built dist/ and the qedact image"
