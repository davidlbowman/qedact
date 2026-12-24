#!/usr/bin/env bash

compact_model=models/multilingual-bert-ner-compact
shipped_policy=apps/qedact/qedact.toml

published_model_sha256() {
    awk '$2 == "model.safetensors" { print $1 }' deploy/model/SHA256SUMS
}

published_model_tag() {
    local sha256
    sha256=$(published_model_sha256)
    echo "model-${sha256:0:12}"
}

stop() {
    echo "$(basename "$0" .sh): $1" >&2
    exit 1
}

matches() {
    echo "$1  $2" | sha256sum -c --status 2>/dev/null
}

write_strict_policy() {
    sed '/^\[detect\]$/a mode = "strict"' "$shipped_policy" >"$1"
}

start_qedact() {
    local otlp_port=$1 health_port=$2
    shift 2
    env QEDACT_UPSTREAM=http://127.0.0.1:9 QEDACT_QUEUE=off QEDACT_NO_FINDING_LOGS=1 QEDACT_METRICS_INTERVAL=off \
        QEDACT_LISTEN="127.0.0.1:$otlp_port" QEDACT_GRPC_LISTEN=off QEDACT_HEALTH_LISTEN="127.0.0.1:$health_port" \
        QEDACT_POLICY="$shipped_policy" QEDACT_MODELS=models "$@" ./bazel-bin/apps/qedact/qedact >/dev/null 2>&1 &
    qedact=$!
}

wait_until_answering() {
    local url
    for _ in $(seq 240); do
        for url in "$@"; do
            curl -sf "$url" >/dev/null || { sleep 0.5; continue 2; }
        done
        return
    done
    echo "no answer from $* after 120 seconds" >&2
    return 1
}
