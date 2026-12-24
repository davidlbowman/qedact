# tools/compare: qedact against other detectors

Every system reads the same texts, on the same four cores, and `tools/eval`'s scorer grades what each one found. The texts are tools/eval's labeled corpus: `dev` (1,000 texts), `test` (2,000, held out), and a stream of 10,000 texts of the test templates in which each template comes back with new values, as telemetry does.

## Run it

```sh
./scripts/fetch-models.sh
./scripts/compare.sh            # build, detect with every system, score, print a table
./scripts/compare.sh traffic    # time qedact and Presidio on realistic telemetry
./scripts/compare.sh summary    # print the table again from tools/compare/results
```

| Setting | Default | |
|---|---|---|
| `COMPARE_CORES` | `28-31` | the cores every system is pinned to |
| `COMPARE_SYSTEMS` | all of them | which systems run |
| `COMPARE_SPLITS` | `dev test stream-test` | which texts; `privy-test`, `nemotron-test`, `gretel-test`, `asq-phi-test`, `tamarillo-test`, `pii-trace-test`, `egemma-secrets-test` and `egemma-lookalikes-test` too, after `scripts/fetch-third-party.sh` |
| `COMPARE_STREAM_SYSTEMS` | qedact, Presidio, the Collector | which systems run on the stream |
| `COMPARE_STREAM_TEXTS` | `10000` | how many texts the stream has |
| `COMPARE_MAX_LOAD` | `20` | a run waits while the machine's load is above this |
| `COMPARE_TRAFFIC_REQUESTS` | `20` | requests of loadtest traffic for the timing run |
| `COMPARE_TRAFFIC_WARMUP_REQUESTS` | `100` | requests qedact reads before, and then is timed on, in the after-warmup run |
| `COMPARE_TRAFFIC_SYSTEMS` | qedact cold and after warmup, Presidio | which systems the timing run times |

The images are pinned by digest and the Python packages by version. Each run's detections are kept in `detections/` (dev and test) so they can be scored again without the containers; scores are in `results/`, and timings on telemetry traffic in `results/traffic/`.

## The systems

| System | What runs |
|---|---|
| `qedact` | `eval --read-all`: every text through the default model, batches of 64, no template cache, as the service would with nothing learned |
| `qedact-one-at-a-time` | the same, one text per call |
| `qedact-strict` | the shipped policy with `[detect] mode = "strict"` |
| `presidio-defaults` | Presidio 2.2.366's `AnalyzerEngine()` as shipped: spaCy `en_core_web_lg` and its recognizers |
| `presidio-qedact-models` | Presidio 2.2.366 with the two BERT models qedact ran before it fine-tuned its own (`stanford-deidentifier-base` through its transformers engine, `dslim/bert-base-NER` as a recognizer), its own recognizers, MRN and ZIP recognizers like qedact's first policy, and qedact's thresholds |
| `-batched` | the same Presidio through `BatchAnalyzerEngine`, 64 texts a batch |
| `otel-collector-redaction` | the Collector contrib 0.167.0 `redaction` processor, `blocked_values` for cards, IPs, emails and SSNs, the text as an attribute |
| `otel-collector-transform` | the Collector's `transform` processor with `replace_pattern` recipes for emails, SSNs, cards, phones and IPs, the text as the body |
| `philter-ucsf` | Philter 1.0.3 with its `philter_delta` configuration, a folder of notes at once |
| `scrubadub` | scrubadub 2.0.1's default detectors plus its spaCy `en_core_web_lg` entity detector |
| `gliner-multi-pii` | `urchade/gliner_multi_pii-v1` with 15 PHI labels at threshold 0.5, one text at a time |

## Results

On the held-out test set (2,000 texts, 2,341 labeled values), four cores:

| System | Leak | Missed | Partial | False alarms per 1,000 | Texts/s | Per core |
|---|---:|---:|---:|---:|---:|---:|
| qedact | **0.6%** | 0.4% | 0.2% | 108 | 217.2 | 54.3 |
| qedact, one at a time | 0.6% | 0.4% | 0.2% | 108 | 84.5 | 21.1 |
| qedact strict | **0.2%** | 0.0% | 0.2% | 3,075 | 216.7 | 54.2 |
| Presidio with Stanford's and dslim's models | 11.9% | 6.9% | 5.0% | 617 | 14.6 | 3.6 |
| Presidio with Stanford's and dslim's models, batched | 11.9% | 6.9% | 5.0% | 617 | 14.2 | 3.6 |
| Presidio defaults | 31.4% | 23.4% | 8.0% | 688 | 244.8 | 61.2 |
| Presidio defaults, batched | 31.4% | 23.4% | 8.0% | 688 | 456.7 | 114.2 |
| Philter | 19.1% | 5.5% | 13.6% | 903 | 200.8 | 50.2 |
| GLiNER multi-PII | 24.2% | 23.2% | 1.0% | 241 | 7.2 | 1.8 |
| scrubadub | 53.8% | 49.9% | 4.0% | 240 | 265.4 | 66.3 |
| Collector `transform` | 88.0% | 86.5% | 1.5% | 23 | 40,311 | 10,078 |
| Collector `redaction` | 91.2% | 90.9% | 0.3% | 4 | 42,516 | 10,629 |

Leak rate by entity on the test set:

| Entity (values) | qedact | strict | Presidio, Stanford + dslim | Presidio defaults | Philter | GLiNER | scrubadub | Collector `redaction` |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| PERSON (1,092) | **0.7%** | 0% | 9.8% | 38.6% | 22.1% | 7.6% | 36.0% | 99.5% |
| DATE_TIME (291) | **1.4%** | 1.4% | 4.5% | 8.6% | 0% | 21.0% | 92.4% | 100% |
| LOCATION (221) | **0.9%** | 0% | 24.0% | 53.4% | 31.2% | 39.4% | 86.9% | 100% |
| MEDICAL_RECORD_NUMBER (126) | **0%** | 0% | 45.2% | 28.6% | 7.1% | 80.2% | 82.5% | 100% |
| PHONE_NUMBER (123) | **0%** | 0% | 0.8% | 5.7% | 5.7% | 12.2% | 6.5% | 100% |
| EMAIL_ADDRESS (108) | **0%** | 0% | 0.9% | 2.8% | 13.9% | 21.3% | 2.8% | 5.6% |
| US_ZIP_CODE (93) | **0%** | 0% | **0%** | 62.4% | 0% | 26.9% | 88.2% | 100% |
| IP_ADDRESS (61) | **0%** | 0% | 0% | 0% | 100% | 36.1% | 93.4% | 23.0% |
| US_HEALTH_INSURANCE_MEMBER_ID (60) | **0%** | 0% | 25.0% | 65.0% | 3.3% | 80.0% | 81.7% | 100% |
| US_SSN (49) | **0%** | 0% | 0% | 0% | 12.2% | 16.3% | 8.2% | 24.5% |
| CREDIT_CARD (36) | **0%** | 0% | 0% | 0% | 33.3% | 55.6% | 83.3% | 69.4% |

On the stream of 10,000 test-template texts, where qedact runs as the service does and learns template slots:

| System | Leak | False alarms per 1,000 | Texts/s |
|---|---:|---:|---:|
| qedact | **0.4%** | 119 | 247.9 |
| qedact strict | **0.1%** | 2,453 | 268.8 |
| Presidio with Stanford's and dslim's models | 12.1% | 610 | 14.9 |
| Presidio defaults | 30.3% | 681 | 260.7 |
| Collector `transform` | 89.1% | 24 | 42,845 |
| Collector `redaction` | 92.0% | 3 | 41,969 |

The stream's texts nearly all carry PHI, so the template cache saves little on it. Real telemetry is mostly free of PHI and far more repetitive. `scripts/compare.sh traffic` times the systems on `tools/loadtest`'s traffic: a clinic's spans and logs, 3% of log lines and 1% of traces with PHI. That is 6,338 texts in 20 requests, on four cores; this traffic has no labels, so it measures speed only:

| System | Texts/s | Per core |
|---|---:|---:|
| qedact, after 100 requests of warm-up (32,256 texts measured) | **15,430** | 3,858 |
| qedact, cold: the first 20 requests | 2,279 | 570 |
| Presidio defaults, batched | 782 | 196 |
| Presidio defaults | 288 | 72 |
| Presidio with Stanford's and dslim's models | 18.2 | 4.6 |

## What the numbers say

- **qedact leaks least of the detectors that leave text readable:** 0.6% against Presidio's 11.9% with Stanford's and dslim's models, Philter's 19.1%, GLiNER's 24.2% and Presidio's defaults at 31.4%. It raises about a fifth of the false alarms of Presidio and a seventh of Philter's.
- **The gain is qedact's own.** Presidio running Stanford's and dslim's models leaks 11.9%, which is what qedact leaked with them before it had rules of its own. Its keyed values, whole addresses, usernames and timestamp rules brought that to 5.0%, and its own model and more rules to 0.6%.
- **Names in non-Latin scripts:** qedact leaks none on the test set, GLiNER's multilingual model 6.0%.
- **Speed against Presidio with the BERT models:** 15× faster with every text read (6× one text at a time), and more than 800× faster on realistic telemetry once qedact has seen some traffic. Cold, on the first 20 requests, it is 125× faster. Part of this is a smaller model: qedact's default is one of six layers, and Presidio's are two of twelve.
- **Speed against Presidio's defaults:** qedact is 20× faster on warmed-up telemetry, but Presidio's spaCy model, batched, reads a text 2× faster than qedact's model does. The defaults leak more than 50 times as much.
- **Where others win:** the Collector's processors are thousands of times faster, being a few regexes, and raise almost no false alarms. They leak about 90%, because nothing in them looks for names, places, dates or record numbers.
- **Strict mode** leaks 0.2% where Philter leaks 19.1%, at a cost of 3,075 false alarms against Philter's 903.

## Caveats

- **The corpus is ours.** It was written in this repository, apart from the demo's generator, and qedact's rules were tuned on its dev split. The test split is held out, but it comes from the same hand. The other systems were run as shipped, or set up with the models qedact shipped before, and were not tuned. qedact's multilingual model was fine-tuned on `tools/trainset`'s synthetic telemetry, which shares no name, place or template fragment with this corpus, as its tests check. Numbers on someone else's data differ: [four sets other people made](../../docs/comparison.md#on-test-sets-other-people-made) show by how much, though their speeds in `results/` were measured on a busy machine and mean nothing; `tools/eval`'s `label` tool makes such a set from real telemetry.
- **The labels follow qedact's choices.** Organization names and event timestamps are not PHI here, so a system that redacts them raises false alarms.
- **Untyped systems.** Philter and the Collector say only that something was redacted, so their type accuracy isn't scored; their leak rates are.
- **Timing.**
  - qedact is pinned with `taskset` and runs at `nice 15`. Containers get `--cpus=4`, `--cpuset-cpus` on the same cores, and `--cpu-shares=256`. Torch and BLAS threads are set to 4.
  - Presidio's defaults are mostly single-threaded, so the extra cores don't help them.
  - qedact's models run in 16-bit integers; Presidio's run in 32-bit floats through PyTorch.
  - Philter's time includes reading and writing a file per text. The Collector's includes OTLP/JSON over HTTP in requests of 64 texts.
  - qedact's rows are for its current model, except on telemetry traffic, which was timed with the first-stage model of the same size. The other systems' rows are from an earlier run on the same cores.
  - The machine was shared, with a load of 3 to 12 on 32 cores during the runs, so take the timings as ±10%.
- **Philter needed two changes to run:**
  - Python 3.10, because its patterns use inline flags that Python 3.11 refuses;
  - reading its inputs as UTF-8, because its encoding detection misreads some of them.
- **GLiNER's labels and threshold are ours.** It has no fixed label set.

## Not compared

- **Datadog Sensitive Data Scanner.** Its library rules are listed by name in Datadog's documentation, but their patterns aren't published, and an imitation would not be Datadog's.
- **AWS Comprehend Medical and Google Cloud DLP.** They need cloud accounts, and running them would send the corpus off this machine.
- **The i2b2/n2c2 de-identification sets.** They need a PhysioNet data use agreement, which only a person can sign.
