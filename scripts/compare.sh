#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/shared.sh

cores=${COMPARE_CORES:-28-31}
core_count=$(taskset -c "$cores" nproc)
max_load=${COMPARE_MAX_LOAD:-20}
stream_texts=${COMPARE_STREAM_TEXTS:-10000}
traffic_requests=${COMPARE_TRAFFIC_REQUESTS:-20}
traffic_warmup_requests=${COMPARE_TRAFFIC_WARMUP_REQUESTS:-100}
traffic_systems=${COMPARE_TRAFFIC_SYSTEMS:-qedact qedact-after-warmup presidio-defaults presidio-defaults-batched presidio-qedact-models presidio-qedact-models-batched}
splits=${COMPARE_SPLITS:-dev test stream-test}
systems=${COMPARE_SYSTEMS:-qedact qedact-one-at-a-time qedact-strict presidio-defaults presidio-defaults-batched presidio-qedact-models presidio-qedact-models-batched otel-collector-redaction otel-collector-transform philter-ucsf scrubadub gliner-multi-pii}
stream_systems=${COMPARE_STREAM_SYSTEMS:-qedact qedact-one-at-a-time qedact-strict presidio-defaults presidio-qedact-models otel-collector-redaction otel-collector-transform}

compare=tools/compare
work=$compare/work
results=$compare/results
recorded=$compare/detections
third_party=tools/eval/corpus/third-party
third_party_sets="privy|nemotron|gretel|asq-phi|tamarillo|pii-trace|egemma-secrets|egemma-lookalikes"
network=qedact-compare

presidio_base=ghcr.io/data-privacy-stack/presidio-analyzer:2.2.366@sha256:036d2f9b3c274fb36497383acef8f2d5aea528a014801c2c3040fb067990c79c
collector_image=otel/opentelemetry-collector-contrib:0.167.0@sha256:f563e1c93442c64c14b6922c9ec92ef611b74af509987e17014e685d64f2b8d0
python_image=python:3.11-slim@sha256:d53230baf257e695b3d3096b8bfe47bb24ebde171eb74b9d3c5164cf017849cf

mkdir -p "$work" "$results" "$recorded"
chmod a+rwx "$work"
shipped_policy=apps/qedact/qedact.toml
strict_policy=$work/qedact-strict.toml
write_strict_policy "$strict_policy"

wait_for_quiet_machine() {
    while true; do
        load=$(cut -d' ' -f1 /proc/loadavg)
        if awk -v current="$load" -v limit="$max_load" 'BEGIN { exit !(current <= limit) }'; then
            return
        fi
        echo "compare: load $load is over $max_load; waiting"
        sleep 60
    done
}

corpus_of() {
    if [[ $1 == stream-test ]]; then
        echo "$work/stream-test.jsonl"
    elif [[ $1 =~ ^($third_party_sets)- ]]; then
        echo "$third_party/$1.jsonl"
    else
        echo "tools/eval/corpus/$1.jsonl"
    fi
}

wants() {
    local split=$1 system=$2
    [[ " $systems " == *" $system "* ]] || return 1
    [[ $split != stream-* ]] || [[ " $stream_systems " == *" $system "* ]]
}

build() {
    nice -n 15 bazel build //tools/eval:eval //tools/eval:make_corpus
    if [[ " $splits " == *" stream-test "* && ! -s $work/stream-test.jsonl ]]; then
        ./bazel-bin/tools/eval/make_corpus --stream test --texts "$stream_texts" --out "$work/stream-test.jsonl"
    fi
    nice -n 15 docker build -q -t qedact-compare-presidio-models:1 "$compare/presidio" >/dev/null
    for detector in philter scrubadub gliner; do
        nice -n 15 docker build -q -t "qedact-compare-$detector:1" "$compare/python/$detector" >/dev/null
    done
}

in_container() {
    local name=$1 image=$2 options=()
    shift 2
    while [[ $1 != -- ]]; do
        options+=("$1")
        shift
    done
    shift
    docker run --rm --name "qedact-compare-$name" \
        --cpus="$core_count" --cpuset-cpus="$cores" --cpu-shares=256 \
        -e OMP_NUM_THREADS="$core_count" -e MKL_NUM_THREADS="$core_count" -e OPENBLAS_NUM_THREADS="$core_count" \
        -v "$PWD/$compare/runners:/runners:ro" -v "$PWD/$work:/work" -v "$PWD/tools/eval/corpus:/corpus:ro" \
        -v "$PWD/apps/qedact/qedact.toml:/policy/qedact.toml:ro" -w /runners "${options[@]}" "$image" python "$@"
}

detect_in_container() {
    local system=$1 image=$2 script=$3 corpus=$4 detections=$5
    in_container "$system" "$image" -- "$script" "$(container_path "$corpus")" "$(container_path "$detections")"
}

container_path() {
    case $1 in
        tools/eval/corpus/*) echo "/corpus/${1#tools/eval/corpus/}" ;;
        "$work"/*) echo "/work/${1#"$work"/}" ;;
    esac
}

run_collector() {
    local pipeline=$1 corpus=$2 detections=$3
    docker network create "$network" >/dev/null 2>&1 || true
    rm -f "$work/collector-$pipeline-output.jsonl"
    docker run -d --rm --name qedact-compare-collector --network "$network" --network-alias collector \
        --cpus="$core_count" --cpuset-cpus="$cores" --cpu-shares=256 --user "$(id -u):$(id -g)" \
        -v "$PWD/$compare/collector/config.yaml:/etc/otelcol-contrib/config.yaml:ro" -v "$PWD/$work:/detections" \
        "$collector_image" >/dev/null
    in_container "collector-client" "$python_image" --network "$network" -- \
        collector_runner.py "$pipeline" "$(container_path "$corpus")" "$(container_path "$detections")" "/work/collector-$pipeline-output.jsonl" || true
    docker rm -f qedact-compare-collector >/dev/null 2>&1 || true
    docker network rm "$network" >/dev/null 2>&1 || true
}

on_the_cores() {
    taskset -c "$cores" nice -n 15 env NER_THREADS="$core_count" NER_TEAM="$core_count" "$@"
}

headline() {
    grep -E 'leak rate|false alarms  |throughput'
}

run_qedact() {
    local policy=$1 corpus=$2 json=$3
    shift 3
    on_the_cores ./bazel-bin/tools/eval/eval --policy "$policy" --models models --corpus "$corpus" --json "$json" "$@" 2>/dev/null | headline
}

detect_and_score() {
    local split=$1 system=$2
    local corpus detections
    corpus=$(corpus_of "$split")
    detections=$work/$system-$split.jsonl
    local scores=$results/$system-$split.json
    local qedact_mode=()
    [[ $split == stream-* ]] || qedact_mode=(--read-all)
    wait_for_quiet_machine
    echo "== $system on $split (load $(cut -d' ' -f1 /proc/loadavg))"
    case $system in
        qedact) run_qedact "$shipped_policy" "$corpus" "$scores" "${qedact_mode[@]}"; return ;;
        qedact-one-at-a-time) run_qedact "$shipped_policy" "$corpus" "$scores" "${qedact_mode[@]}" --batch 1; return ;;
        qedact-strict) run_qedact "$strict_policy" "$corpus" "$scores" "${qedact_mode[@]}"; return ;;
        presidio-*) presidio_on "$system" "$corpus" "$detections" ;;
        otel-collector-redaction) run_collector redaction "$corpus" "$detections" ;;
        otel-collector-transform) run_collector transform "$corpus" "$detections" ;;
        philter-ucsf) detect_in_container "$system" qedact-compare-philter:1 philter_runner.py "$corpus" "$detections" ;;
        scrubadub) detect_in_container "$system" qedact-compare-scrubadub:1 scrubadub_runner.py "$corpus" "$detections" ;;
        gliner-multi-pii) detect_in_container "$system" qedact-compare-gliner:1 gliner_runner.py "$corpus" "$detections" ;;
        *) echo "compare: no system $system" >&2; exit 1 ;;
    esac
    [[ $split != dev && $split != test ]] || cp "$detections" "$recorded/"
    ./bazel-bin/tools/eval/eval --spans "$detections" --corpus "$corpus" --json "$scores" 2>/dev/null | headline
}

presidio_on() {
    local system=$1 corpus=$2 detections=$3
    local batching=${system#presidio-defaults}
    batching=${batching#presidio-qedact-models}
    case $system in
        presidio-defaults*) in_container "$system" "$presidio_base" -e PYTHONPATH=/app -- presidio_runner.py "defaults$batching" "$(container_path "$corpus")" "$(container_path "$detections")" ;;
        presidio-qedact-models*) in_container "$system" qedact-compare-presidio-models:1 -e PYTHONPATH=/app -- presidio_runner.py "with-qedact-models$batching" "$(container_path "$corpus")" "$(container_path "$detections")" /policy/qedact.toml ;;
    esac
}

record_traffic_timing() {
    local system=$1 texts=$2 texts_per_second=$3
    jq -n --arg system "$system" --argjson texts "$texts" --argjson texts_per_second "$texts_per_second" --argjson cores "$core_count" \
        '{system: $system, texts: $texts, cores: $cores, texts_per_second: $texts_per_second, texts_per_second_per_core: ($texts_per_second / $cores)}' \
        > "$results/traffic/$system.json"
    printf '%-26s %8d texts %10.1f texts/s\n' "$system" "$texts" "$texts_per_second"
}

qedact_on_traffic() {
    local system=$1 warmup=$2 requests=$3
    local measured
    measured=$(on_the_cores ./bazel-bin/tools/loadtest/loadtest engine --warmup "$warmup" --requests "$requests" --concurrency 1 | sed -n 's/^texts: \([0-9]*\), \([0-9.]*\) texts\/s.*/\1 \2/p')
    record_traffic_timing "$system" "${measured% *}" "${measured#* }"
}

time_on_traffic() {
    nice -n 15 bazel build //tools/loadtest
    mkdir -p "$results/traffic"
    local traffic=$work/traffic.jsonl
    ./bazel-bin/tools/loadtest/loadtest dump --requests "$traffic_requests" | jq -c '{id: ("traffic-" + (input_line_number | tostring)), text: .}' > "$traffic"
    local texts
    texts=$(wc -l < "$traffic")
    for system in $traffic_systems; do
        wait_for_quiet_machine
        case $system in
            qedact) qedact_on_traffic "$system" 0 "$traffic_requests" ;;
            qedact-after-warmup) qedact_on_traffic "$system" "$traffic_warmup_requests" "$traffic_warmup_requests" ;;
            presidio-*)
                presidio_on "$system" "$traffic" "$work/$system-traffic.jsonl" 2>/dev/null
                record_traffic_timing "$system" "$texts" "$(head -1 "$work/$system-traffic.jsonl" | jq '.texts_per_second')"
                ;;
        esac
    done
}

summarize() {
    printf '%-26s %-24s %8s %10s %12s %14s\n' system split leak "alarms/1k" "texts/s" "texts/s/core"
    for result in "$results"/*.json; do
        jq -r --arg cores "$core_count" --arg name "$(basename "$result" .json)" --arg sets "$third_party_sets" '
            ($name | capture("^(?<system>.+?)-(?<split>stream-test|((" + $sets + ")(-all-labels)?-)?(dev|test))$")) as $label
            | [$label.system, $label.split, .overall.leak_rate * 100, .overall.false_alarms_per_1000,
               (.overall.texts_per_second // 0), (.overall.texts_per_second // 0) / ($cores | tonumber)]
            | @tsv' "$result"
    done | sort | awk -F'\t' '{ printf "%-26s %-24s %7.1f%% %10.1f %12.1f %14.1f\n", $1, $2, $3, $4, $5, $6 }'
}

case ${1:-all} in
    build) build ;;
    summary) summarize ;;
    traffic) time_on_traffic ;;
    all)
        build
        for split in $splits; do
            for system in $systems; do
                if wants "$split" "$system"; then
                    detect_and_score "$split" "$system"
                fi
            done
        done
        summarize
        ;;
    *) echo "usage: scripts/compare.sh [all|build|summary|traffic]" >&2; exit 2 ;;
esac
