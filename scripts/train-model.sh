#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

threads=${TRAIN_THREADS:-4}
base=models/multilingual-bert-ner-hrl
model=models/multilingual-bert-ner-telemetry
work=models/.training
published_sha256=5898ae0c7c94caa1ebffcfbcf2a2c72798171077f2fa26a3ecc409a3048a25f4

if [[ ! -s $base/model.safetensors ]]; then
    ./scripts/fetch-models.sh
fi
nice -n 15 bazel build //tools/trainset:make_trainset //tools/train:trainer
mkdir -p "$work"
./bazel-bin/tools/trainset/make_trainset --out "$work/train.jsonl" --count 40000 --seed 1
./bazel-bin/tools/trainset/make_trainset --out "$work/validation.jsonl" --count 2000 --seed 2 --id-prefix validation

resume=()
if [[ -s $work/run/training.json ]]; then
    resume=(--resume)
fi
nice -n 19 ./bazel-bin/tools/train/trainer --base "$base" --examples "$work/train.jsonl" --validation "$work/validation.jsonl" \
    --out "$work/run" "${resume[@]}" --threads "$threads" --frozen-layers 6 \
    --entity PERSON=PER --entity LOCATION=LOC --entity ORGANIZATION=ORG --entity DATE_TIME=DATE \
    --epochs 1 --tokens-per-step 2048 --learning-rate 3e-5 --warmup-fraction 0.1 --weight-decay 0.01 --largest-gradient-norm 1.0 \
    --seed 1 --checkpoint-every 100 --log-every 20

rm -rf "$model.partial"
mkdir -p "$model.partial"
cp "$work/run/config.json" "$work/run/vocab.txt" "$work/run/model.safetensors" "$model.partial/"
rm -rf "$model"
mv "$model.partial" "$model"
trained_sha256=$(sha256sum "$model/model.safetensors" | cut -d' ' -f1)
if [[ $trained_sha256 == "$published_sha256" ]]; then
    echo "$model is the model the README's numbers are for"
else
    echo "$model differs from the model the README's numbers are for (sha256 $trained_sha256, not $published_sha256)"
    echo "a different TRAIN_THREADS or CPU can round differently; run tools/eval to measure it"
fi
