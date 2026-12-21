#!/usr/bin/env bash
# Builds qedact, the generator and leakcheck with Rattle, proofs and all, into dist/, and the
# Docker image that holds them. Needs the compiler in third_party/rattle (scripts/build-rattle.sh).
set -euo pipefail
cd "$(dirname "$0")/.."

bazel build //qedact //demo/generator //demo/leakcheck
mkdir -p dist
for bin in qedact/qedact demo/generator/generator demo/leakcheck/leakcheck; do
    install -m 0755 "bazel-bin/$bin" "dist/$(basename "$bin")"
done
# Trust for an https upstream: the host's CA bundle (Debian's path; CA_BUNDLE to change).
install -m 0644 "${CA_BUNDLE:-/etc/ssl/certs/ca-certificates.crt}" dist/ca-certificates.crt
docker build -q -t qedact . >/dev/null
echo "built dist/ and the qedact image"
