#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

downloads=${THIRD_PARTY_DOWNLOADS:-$HOME/.cache/qedact-third-party}
corpus=tools/eval/corpus/third-party
rows_per_page=100
pages=30
parallel_requests=3

privy_revision=dc137a6a976f6b5bb8768e9bb51ec58df930ccd1
egemma_revision=46103d2b35a1c67c0216becc3307e12009778eb3
tamarillo_revision=6aff3d2484475f14b6cbb633308b083153d1a5e4
asq_phi_revision=d8dec91a3bc127f7b438384b897a036501cca765

matches() {
    echo "$1  $2" | sha256sum -c --status 2>/dev/null
}

fetch_page() {
    local dataset=$1 offset=$2 page=$3
    curl -fsS --retry 8 --retry-all-errors --retry-delay 5 \
        "https://datasets-server.huggingface.co/rows?dataset=$dataset&config=default&split=test&offset=$offset&length=$rows_per_page" |
        jq -c '.rows[].row' >"$page"
}

evenly_spaced_pages() {
    local dataset=$1 total=$2 rows=$3 folder
    folder=$(mktemp -d)
    for page in $(seq 0 $((pages - 1))); do
        fetch_page "$dataset" $((page * total / pages)) "$folder/$(printf %02d "$page")" &
        while [[ $(jobs -rp | wc -l) -ge $parallel_requests ]]; do wait -n; done
    done
    wait
    cat "$folder"/* >"$rows"
    rm -r "$folder"
}

privy_rows() {
    local archive=$downloads/privy-dataset.zip
    [[ -s $archive ]] || curl -fsSL --retry 3 -o "$archive" "https://huggingface.co/datasets/beki/privy/resolve/$privy_revision/privy-dataset.zip"
    unzip -p "$archive" test-small.json |
        jq -c '(length / 3000 | floor) as $step | [range(0; 3000)] as $picks | . as $all | $picks[] | $all[. * $step] | {full_text, masked, spans}' >"$1"
}

asq_phi_rows() {
    curl -fsSL --retry 3 -o "$1" "https://raw.githubusercontent.com/JamesWeatherhead/asq-phi/$asq_phi_revision/data/synthetic_clinical_queries.txt"
}

tamarillo_rows() {
    curl -fsSL --retry 3 -o "$1" "https://huggingface.co/datasets/Tamarillo/agent-pii-secrets-2026/resolve/$tamarillo_revision/data/phi4_ood_test.jsonl"
}

pii_trace_rows() {
    local offset
    for offset in 0 100 200 300 400; do
        curl -fsS --retry 8 --retry-all-errors --retry-delay 5 \
            "https://datasets-server.huggingface.co/rows?dataset=perplexity-ai/PII-TRACE&config=conversations&split=train&offset=$offset&length=$rows_per_page" | jq -c '.rows[].row'
    done >"$1"
}

egemma_rows() {
    local part rows=${!#}
    for part in "${@:1:$#-1}"; do
        curl -fsSL --retry 3 "https://huggingface.co/datasets/nekomimi-llc/egemma-pii-secrets-synthetic/resolve/$egemma_revision/$part.jsonl"
    done >"$rows"
}

import() {
    local source=$1 sha256=$2
    shift 2
    local rows=$downloads/$source.rows never_tuned=()
    case $source in tamarillo | pii-trace | egemma-*) never_tuned=(--never-tuned) ;; esac
    if ! matches "$sha256" "$rows"; then
        echo "fetching $source"
        "$@" "$rows"
        matches "$sha256" "$rows" || { echo "$source isn't what was scored here: $(sha256sum "$rows")" >&2; exit 1; }
    fi
    ./bazel-bin/tools/eval/import_corpus --source "$source" --rows "$rows" --out "$corpus" "${never_tuned[@]}"
}

mkdir -p "$downloads" "$corpus"
nice -n 10 bazel build //tools/eval:import_corpus
import privy 665adf8ca77a4547ac95b4266d8526b72afde5801fc59611c9dc8bbf75096ce8 privy_rows
import nemotron aed0f381aa6cbe35bcf70dda83ade9d21f2a8aad8498441dc32ab17e79ef8a32 evenly_spaced_pages nvidia/Nemotron-PII 100000
import gretel 3011436e9e5962b24abe28a01bdf1b9776c0fd2e007009746ff395ee9ff104c4 evenly_spaced_pages gretelai/gretel-pii-masking-en-v1 5000
import asq-phi cf00e424b8d2347d019f9f34e2ad1510cb4d853605410f8314bef44df8021fc8 asq_phi_rows
import tamarillo 5b60802dbe64eb0f2a4cee69aa417f5d3b9d26a2b734cedb826a7328550a931a tamarillo_rows
import pii-trace 6852cae664206280c3eeb961b44041d271b2578f781ead95591025c708f1fe46 pii_trace_rows
import egemma-secrets 6b06418785a6faccbf0cf40380f25ff66af604e0059c11ca9d0aa197f4a9ff56 egemma_rows secrets_in_context/test secrets_in_context/train
import egemma-lookalikes d6c9a6e075bfe9164ad8da04ff454f0aea038d72c5a0714eb100cee8cfe34888 egemma_rows llm_lookalikes/train
