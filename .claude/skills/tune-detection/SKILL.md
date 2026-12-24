---
name: tune-detection
description: Improve what qedact detects and measure it. Use when changing patterns, engine rules, the policy's thresholds, the training text or the name model, when adding an evaluation set, or when updating the scores in the docs.
---

# Tuning detection

## The loop

1. Score dev: `scripts/score.sh dev`. It runs ten sets on cores 8-31 and prints each beside its baseline, where one is saved.
2. Read the misses and false alarms in the `.txt` files it names. The totals hide things: a model once improved on every set while flagging "thanks" as a name.
3. If no set covers what you are fixing, add one first (below).
4. Change one thing. Prefer a rule in `detect/patterns` or `detect/engine` to retraining: minutes, not hours.
5. Run `tools/dev/check` on the packages you changed, then score dev again.

A missed value costs more than a false alarm. Break ties that way.

## Which split

- **dev**: tune on it freely.
- **`tamarillo-test`**, **`pii-trace-test`**, **`egemma-secrets-test`** and **`egemma-lookalikes-test`** (third-party): never tune on them or read their misses for ideas. They say how qedact does on text it has never seen.
- **test** and **held-out**: score once, at the end, with `scripts/score.sh test` and `scripts/score.sh held-out`. Never choose a rule, threshold or model from them. If you change something after seeing them, say so in `docs/detection.md`.

## Adding an evaluation set

Templates go in `tools/eval/src/`, a generator in `corpus.rs`, dev and test files in `cli/make_corpus.rs`, a name in the Makefile's `NAMED_EVALS`, and a lane in `scripts/score.sh`. If the prompt adapter reads it, add it to the `--prompts` list in `scripts/eval.sh`. `make_corpus --check` proves the files match their seeds.

Training text (`tools/trainset`) must share no names and no phrases with it. The tests in `tools/trainset/src/tests.rs` check this. Add the new set to them. When one fails, change the wording, never the test.

## Retraining

`scripts/train-model.sh` is the whole recipe: a first stage on names, then a second on styles and forms: four runs, whose mean is the model. A run takes about 16 minutes with `TRAIN_THREADS=24`. Two runs side by side with 10 threads each take 28 together, and the weights are the same.

- It replaces `models/multilingual-bert-ner-compact`, which is not in git. Copy that folder somewhere safe first.
- Adding a set to `evaluation_words` in `tools/trainset` changes the vocabulary text, and so the model. A set written after training stays out of it, and the docs say so.
- To change only the second stage, leave the text of `--stage names` alone and start from a kept first-stage model.
- Compare candidates with `SCORE_MODELS=<folder holding multilingual-bert-ner-compact> scripts/score.sh dev`. Compare against the shipped model, not only the last try.
- If the shipped model changes, update `deploy/model/SHA256SUMS`, which the script compares its result with.

## Finishing

1. Score test and held-out, and copy the `.json` files over `tools/eval/baseline-*.json`.
2. Update every place the scores appear: `README.md`, `docs/evaluation.md`, `docs/detection.md`, `docs/comparison.md`, `docs/security.md`, `docs/playground.md`, `docs/adapters/openrouter.md`, `tools/eval/README.md`, `tools/compare/README.md`, `apps/playground/src/coverage.rs`. Report what got worse as plainly as what got better.
3. `make check`, then `make image` and the leak checks once.
