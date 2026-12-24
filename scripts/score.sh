#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

split=${1:-dev}
all_cores=8-31
lane_cores=(8-15 16-23 24-31)
export EVAL_MODELS=${SCORE_MODELS:-models} EVAL_POLICY=${SCORE_POLICY:-apps/qedact/qedact.toml} NER_THREADS=8
case $split in
    dev | test) lanes=("attacks-$split chat-secrets-$split lookalikes-$split" "languages-$split attributes-$split tools-$split" "$split prompts-$split replies-$split secrets-$split") ;;
    held-out) lanes=("tools-held-out" "attributes-held-out prompts-held-out" "held-out") ;;
    *) echo "usage: scripts/score.sh dev|test|held-out" >&2; exit 2 ;;
esac
out=${SCORE_OUT:-${TMPDIR:-/tmp}/qedact-score-$(id -u)}/$split
mkdir -p "$out"
taskset -c "$all_cores" nice -n 10 bazel build //tools/eval:eval //tools/eval:make_corpus 2>"$out/build.log" || { cat "$out/build.log" >&2; exit 1; }

[[ $split == held-out ]] || ./bazel-bin/tools/eval/make_corpus --secrets >/dev/null

score_lane() {
    local cores=$1 corpus
    shift
    for corpus in "$@"; do
        taskset -c "$cores" nice -n 10 ./scripts/eval.sh "$corpus" --show-misses 400 --json "$out/$corpus.json" \
            >"$out/$corpus.txt" 2>"$out/$corpus.err"
    done
}

first_number() {
    [[ -s $2 ]] && grep -o "\"$1\":[0-9.]*" "$2" | head -1 | cut -d: -f2 || echo -
}

lane_ids=()
for lane in 0 1 2; do
    read -ra corpora <<<"${lanes[$lane]}"
    score_lane "${lane_cores[$lane]}" "${corpora[@]}" &
    lane_ids+=($!)
done
failed=0
for lane_id in "${lane_ids[@]}"; do wait "$lane_id" || failed=1; done
[[ $failed == 0 ]] || { echo "a corpus failed to score; see $out/*.err" >&2; exit 1; }

printf '%-22s %10s %10s %14s %10s\n' corpus leak baseline "alarms/1000" baseline
for corpus in ${lanes[*]}; do
    baseline=tools/eval/baseline-$corpus.json
    printf '%-22s %10s %10s %14s %10s\n' "$corpus" "$(first_number leak_rate "$out/$corpus.json")" "$(first_number leak_rate "$baseline")" \
        "$(first_number false_alarms_per_1000 "$out/$corpus.json")" "$(first_number false_alarms_per_1000 "$baseline")"
done
echo "every miss and false alarm: $out/*.txt"
