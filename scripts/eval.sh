#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

[[ $# -gt 0 ]] || { echo "usage: scripts/eval.sh CORPUS [FLAG...], such as scripts/eval.sh prompts-dev --show-misses 20" >&2; exit 2; }
corpus=$1
shift
mode=()
case $corpus in prompts-* | tools-* | replies-*) mode=(--prompts) ;; esac
exec ./bazel-bin/tools/eval/eval --read-all --policy "${EVAL_POLICY:-apps/qedact/qedact.toml}" --models "${EVAL_MODELS:-models}" \
    "${mode[@]}" --corpus "tools/eval/corpus/$corpus.jsonl" "$@"
