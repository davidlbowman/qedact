#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

threads=${TRAIN_THREADS:-4}
clinical=models/stanford-deidentifier-base
multilingual=models/multilingual-bert-ner-hrl
model=models/multilingual-bert-ner-compact
work=models/.training/compact
first=$work/first-stage
published_sha256=46c045cef79a54f6e66f624a32f4e117910bd9b8344f5eadb73da5313478fdb6

if [[ ! -s $multilingual/model.safetensors || ! -s $clinical/model.safetensors ]]; then
    ./scripts/fetch-models.sh
fi
nice -n 15 bazel build //tools/trainset:make_trainset //tools/train:make_student //tools/train:label_with_teachers //tools/train:trainer //tools/train:average_models
mkdir -p "$work"
./bazel-bin/tools/train/make_student --teacher "$multilingual" --out "$work/start" --layers 0,2,4,6,8,10 --new-label ID --new-label PHONE
./bazel-bin/tools/trainset/make_trainset --out "$work/synthetic.jsonl" --stage names --count 90000 --seed 1
./bazel-bin/tools/trainset/make_trainset --out "$work/validation.jsonl" --stage names --count 1500 --seed 2 --id-prefix validation
./bazel-bin/tools/trainset/make_trainset --out "$work/vocabulary.jsonl" --stage names --count 15000 --seed 3 --id-prefix vocabulary --vocabulary "$clinical/vocab.txt"

label() {
    NER_THREADS=$threads nice -n 19 ./bazel-bin/tools/train/label_with_teachers --judge "$clinical" --witness "$multilingual" \
        --examples "$1.jsonl" --out "$1-labeled.jsonl" \
        --entity PATIENT=PERSON --entity HCW=PERSON --entity PER=PERSON --entity HOSPITAL=LOCATION --entity LOC=LOCATION \
        --entity VENDOR=ORGANIZATION --entity ORG=ORGANIZATION --entity DATE=DATE_TIME --entity ID=MEDICAL_RECORD_NUMBER --entity PHONE=PHONE_NUMBER
}
label "$work/vocabulary"
cat "$work/synthetic.jsonl" "$work/vocabulary-labeled.jsonl" >"$work/blend.jsonl"

train() {
    local name=$1 base=$2 rate=$3 seed=$4 resume=()
    if [[ -s $work/run-$name/training.json ]]; then
        resume=(--resume)
    fi
    nice -n 19 ./bazel-bin/tools/train/trainer --base "$base" --examples "$work/$name.jsonl" --validation "$work/validation.jsonl" \
        --out "$work/run-$name" "${resume[@]}" --threads "$threads" \
        --entity PERSON=PER --entity LOCATION=LOC --entity ORGANIZATION=ORG --entity DATE_TIME=DATE --entity MEDICAL_RECORD_NUMBER=ID --entity PHONE_NUMBER=PHONE \
        --tokens-per-step 4096 --learning-rate "$rate" --warmup-fraction 0.1 --seed "$seed" --checkpoint-every 50 --log-every 50 --stop-at 450
}
train synthetic "$work/start" 5e-5 1
train blend "$work/start" 5e-5 1
rm -rf "$first"
./bazel-bin/tools/train/average_models --model "$work/run-synthetic" --model "$work/run-blend" --out "$first"

./bazel-bin/tools/trainset/make_trainset --out "$work/styles-vocabulary.jsonl" --count 15000 --seed 13 --id-prefix vocabulary --vocabulary "$clinical/vocab.txt"
label "$work/styles-vocabulary"
for run in 21:6 31:7; do
    text_seed=${run%:*} training_seed=${run#*:}
    ./bazel-bin/tools/trainset/make_trainset --out "$work/styles-text.jsonl" --count 90000 --seed "$text_seed"
    cat "$work/styles-text.jsonl" "$work/styles-vocabulary-labeled.jsonl" >"$work/styles-$text_seed.jsonl"
    train "styles-$text_seed" "$first" 4e-5 "$training_seed"
done

rm -rf "$model.partial"
./bazel-bin/tools/train/average_models --model "$work/run-styles-21" --model "$work/run-styles-31" --out "$model.partial"
rm -rf "$model"
mv "$model.partial" "$model"
trained_sha256=$(sha256sum "$model/model.safetensors" | cut -d' ' -f1)
if [[ $trained_sha256 == "$published_sha256" ]]; then
    echo "$model is the model the README's numbers are for"
else
    echo "$model differs from the model the README's numbers are for (sha256 $trained_sha256, not $published_sha256)"
    echo "a different CPU can round differently; run tools/eval to measure it"
fi
