# Comparison

## How it compares

`scripts/compare.sh` runs other detectors over the same held-out texts on the same four cores, and scores each with the same scorer. The method, every number and the caveats are in [tools/compare](../tools/compare/README.md).

| On the held-out test set, four cores | Leak | False alarms per 1,000 | Texts/s |
|---|---:|---:|---:|
| qedact | **0.6%** | 156 | 226.4 |
| qedact strict | **0.1%** | 3,075 | 222.3 |
| Presidio 2.2 with Stanford's and dslim's models | 11.9% | 617 | 14.6 |
| Presidio 2.2 defaults (spaCy), batched | 31.4% | 688 | 456.7 |
| Philter 1.0.3 | 19.1% | 903 | 200.8 |
| GLiNER multi-PII | 24.2% | 241 | 7.2 |
| scrubadub 2.0.1 | 53.8% | 240 | 265.4 |
| OTel Collector `redaction` processor | 91.2% | 4 | 42,516 |

- **Speed against Presidio running BERT models.** When every text goes through the model, qedact is 15× faster: it runs one six-layer model where that Presidio runs two of twelve. On realistic telemetry, once it has seen some traffic, it handles 15,430 texts/s against 18.2.
- **Against Presidio's defaults.** spaCy reads a text 2× faster than qedact's model, but leaks more than 50 times as much.
- **Names in non-Latin scripts.** qedact leaks none of the test set's; GLiNER's multilingual model leaks 6%.
- **When it was measured.** qedact's leaks, false alarms and speed here are for its current model. Its strict-mode and live-traffic speeds, and the other tools' rows, are from an earlier run on the same texts.
- **The corpus is our own.** qedact's rules were tuned on its dev split, its model was fine-tuned on separate synthetic data, and the others ran untuned.
