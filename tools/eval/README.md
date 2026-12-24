# tools/eval: how well detection works

A labeled benchmark and a scorer, so a change to detection is decided by numbers.

The leak checker (`tools/leakcheck`) only looks for values that the generator planted, and the generator was written together with the detector. So it can't tell whether detection generalizes. This corpus was written apart from both:
- its own name and place lists, none of them from `tools/synth`;
- its own templates, none of them from `tools/generator`.

All of it is synthetic:
- the names are invented combinations;
- phones are 555-01xx, or the UK's 020 7946 0xxx drama range;
- emails are at `example.org`, `example.com` and `example.net`;
- IPs are from the documentation ranges;
- SSNs and other ids are valid-shaped but random.

## Run it

```sh
bazel build //tools/eval:eval
NER_THREADS=8 ./bazel-bin/tools/eval/eval --read-all \
    --policy apps/qedact/qedact.toml --models models --corpus tools/eval/corpus/test.jsonl \
    --compare tools/eval/baseline-test.json
```

| Flag | What it does |
|---|---|
| `--json OUT` | writes a summary, for a later `--compare` |
| `--compare BASELINE` | prints each metric before and after, with arrows, and whether it got better or worse |
| `--category NAME` | scores one category, or those with a prefix, as in `neg_*` |
| `--show-misses N` | prints N sample leaks and N false alarms, with the span marked `⟦…⟧` and the hits nearby |
| `--read-all` | turns off the engine's shortcuts past the name models, the template cache and the gate, so the models read every text |
| `--warmup FILE` | runs another corpus through the detector first, unscored, so the gate has seen traffic |
| `--sample N` | scores only N texts spread evenly through the corpus, the same ones every run, for a fast signal (`make eval-quick` scores 200 of dev) |
| `--batch N` | texts handed to the detector in one call (64) |
| `--prompts` | scans as the prompt adapter does: texts cut into pieces, JSON kept whole, values under sensitive keys redacted; for `corpus/prompts-*.jsonl` and `tools-*.jsonl` |
| `--spans FILE` | scores another system's detections recorded in FILE instead of running qedact: JSON lines, the first naming the system and its texts_per_second, then one per text with its id and hits (byte offsets, entity, score); `tools/compare` writes these |

- **Tune on dev, report on test.** Use `corpus/dev.jsonl` while changing detection, and `test.jsonl` to decide.
- **Leave the cache off.** The detector runs with no cache, so throughput is the detector's own.
  - It's measured over the `analyze` calls, in batches of 64 as the service sends them.
  - It moves with whatever else the machine is doing, so compare it only between quiet runs.
- **Run the unit tests** with `bazel test //tools/eval:tests`. They cover the scoring logic and the generator.

## What it measures

Each labeled value is checked against the detector's hits, which have already been filtered by the policy and merged.

- **Leak rate, the headline.** It's the share of labeled values that the hits don't cover completely, whatever entity the hits name. That share is what would reach the backend.
  - Only letters and digits, in any script, count toward coverage. So `Smith, John` redacted as `<PERSON>, <PERSON>` counts as covered.
  - A value that is only partly covered still leaks. It's counted under *partial*, apart from values *missed* outright.
- **Character recall** is the share of the values' letters and digits that are covered.
- **False alarms** are hits that overlap no labeled span. They're counted in texts with PHI too.
  - They're reported per 1000 texts, by the hit's entity.
  - Also reported: the share of negative texts with any hit, and the same share counting no `DATE_TIME` hits.
- **Type accuracy** is secondary. For each covered value, it checks whether the hit overlapping it most has the value's entity.
- **The results are broken down** by entity, by category, and for names by origin, such as `arabic` or `script:greek`.

Some decisions behind the labels:

- **Dates.** qedact's policy redacts `DATE_TIME`, but an event timestamp isn't PHI.
  - Only dates tied to a person are labeled: birth, admission, discharge, service and appointment dates.
  - Log timestamps, expiry dates and partition dates are left unlabeled, so a hit on one is a false alarm. The `DATE_TIME` share of false alarms is reported on its own line.
- **Times of day** are optional spans. An optional span needn't be redacted, but a hit on it isn't a false alarm either. Examples:
  - `00:00:00` in a serialized date of birth;
  - `14:30` in an appointment time.
- **States** next to a city are optional too. HIPAA doesn't count a state as an identifier.
- **Usernames and email local parts made from a name** are labeled `PERSON`, as in `jsmith` and `/home/maria_g/`. Labeled emails are `EMAIL_ADDRESS`, including the URL-encoded `maria.g%40example.org`.
- **Internal ids are left unlabeled.** These are request UUIDs, numeric user ids, order numbers and pod IPs. Hits on them are false alarms; the UUID recognizer's show up as `UUID` if the policy turns that type on.
- **Each text is scanned whole.** The service also splits JSON found in a string, and redacts values under sensitive keys whole (see `adapters/otlp/redaction`). This benchmark measures text detection only. So its `json` and `logfmt` numbers are worse than what the service would forward.

## The corpus

`corpus/dev.jsonl` has 1000 texts and `corpus/test.jsonl` has 2000. Each is one JSON object per line:

```json
{"id":"test-printf-0007","category":"printf","text":"…","spans":[{"start":3,"end":11,"entity":"PERSON","origin":"hispanic"}]}
```

Offsets are bytes. A span may also have `"optional":true`. An item may also say which `"field"` of the telemetry it came from, and `"reviewed":false` marks labels that no one has checked yet. Eval leaves those items out.

`bazel run //tools/eval:make_corpus` writes them all from fixed seeds. `--check` verifies that the committed files are what the seeds give.

`make_corpus --stream dev|test --texts N --out FILE` writes a stream instead: N texts of one split's templates from their own seed, shuffled, so each template comes back many times with new values, as telemetry does. Run `eval` on it without `--read-all` to measure what the detector learns from repetition. Score with the shipped policy, then with `[detect.slots] enabled = false` added to a copy of it, to see what template slots add. On the test stream, slots take the leak rate from 0.5% to 0.4%, with false alarms at 118 and 119 per 1000 texts; strict mode leaks 0.1%.
- The generator is `src/corpus.rs`, with templates in `src/templates.rs` and the lists in `src/names.rs`. `src/filler.rs` fills a template's slots, and `src/identifiers.rs` and `src/dates.rs` make the numbers and dates in them.
- Labels come from filling slots, so they are exact by construction.
- **Test holds out some templates and formats.** Every fourth template of each category, and every fourth format of each value, is used only in test. Examples of held-out formats are `07.03.84`, `+1 212 555 0147` and `MRN0048213`. So tuning on dev isn't tuning on test.

**The held-out split** (`held-out.jsonl`, 4000 texts, and `prompts-`, `attributes-` and `tools-held-out.jsonl`) uses test's templates with names of its own, which are in no other split and which the training text leaves out. Tune nothing on it: score it once, when a model or a rule is final. Its scores are in `baseline-*held-out.json`.

Two more corpora hold what the ones above don't, 600 texts for dev and 1200 for test each, and every item names its field:
- `attributes-*.jsonl`: OpenTelemetry attributes by key. Most are infrastructure (`db.system.name`, `http.route`, `k8s.pod.name`, `code.function.name`); the rest are attributes that hold PHI, including ones that usually hold code. `make eval-attributes` scores it.
- `tools-*.jsonl`: what prompts carry besides messages: tool and parameter descriptions, JSON schema values, metadata, and machine-written tool results, some with PHI. `make eval-tools` scores it.

Three more, 82 or fewer texts for each attack and 50 or 100 for each language, and 350 and 700 replies, test what the others don't:
- `attacks-*.jsonl`: the same texts plain and in 23 disguises, from percent-encoding and base64 to look-alike letters, all capitals and typos. The category is the disguise. `make eval-attacks` scores it.
- `languages-*.jsonl`: requests in twelve languages other than English, three of which the training text leaves out. `make eval-languages` scores it.
- `replies-*.jsonl`: the short answers people type in a chat, most with nothing to find. No phrase of it is in the training text. `make eval-replies` scores it.

| Category | Dev | Test | What it holds |
|---|---:|---:|---|
| `printf` | 65 | 130 | log messages interpolating names and ids |
| `logfmt` | 55 | 110 | key=value and logfmt lines |
| `json` | 50 | 100 | JSON dumps, FHIR resources, Python and Java map dumps, YAML |
| `exception` | 45 | 90 | stack traces and exception messages in Java, Python, Go, .NET, Ruby, Node and Rust |
| `sql` | 40 | 80 | SQL with values, CQL, Mongo, Redis and Elasticsearch queries |
| `url` | 40 | 80 | URLs with query strings, access logs, encoded names and emails |
| `header` | 25 | 50 | HTTP and mail headers |
| `name_forms` | 55 | 110 | lowercase names, initials, `Last, First`, hyphenated and apostrophe names, titles |
| `username` | 40 | 80 | usernames and email local parts in paths, LDAP, Kerberos, sudo and SMTP |
| `script` | 25 | 50 | names in their own script: Cyrillic, Chinese, Japanese, Korean, Arabic, Devanagari, Greek, Hebrew, Thai, Vietnamese and Icelandic |
| `clinical` | 60 | 120 | free-text clinical notes |
| `fragment` | 50 | 100 | a value alone, or `patient=Jane` |
| `address` | 35 | 70 | streets, units, PO boxes, cities and ZIP codes |
| `dates` | 35 | 70 | dates of birth and of service, in 16 formats |
| `ids` | 45 | 90 | SSN, MRN, member id, MBI, card, IBAN, ITIN, license, passport, claim, Rx, prior authorization and referral numbers |
| `neg_service` | 90 | 180 | routes, SQL without values, enums and error codes |
| `neg_infra` | 90 | 180 | UUIDs, versions, pods, hosts, paths and Java classes |
| `neg_timestamp` | 65 | 130 | timestamps that aren't PHI |
| `neg_bait` | 90 | 180 | bait that looks like a name and isn't, listed below |

The bait includes:
- products: Dr. Pepper, Ford Explorer, Lincoln Navigator;
- regions and hosts named for places or people: `us-east-virginia`, `jordan`, `pool 'austin'`;
- software: Apache Kafka, Cassandra;
- eponyms: the Gauss method, Kalman filter, a `G20 Parkinson disease` code, Glasgow Coma Scale, Foley catheter;
- names used as words: `Marshall the payload`, `Will retry`, `Grace`.

About a third of each split is negatives. The names are drawn from these origins:
- anglo, hispanic, south_asian and arabic;
- chinese, japanese, korean and vietnamese;
- african (West, East and Southern), slavic, and other European, Turkish, Persian, Irish, Nordic, Pacific and Hebrew names.

## Test sets other people made

`scripts/fetch-third-party.sh` downloads eight public synthetic sets, checks their hashes, and has `import_corpus` (`third_party/`) write each as `corpus/third-party/SET-dev.jsonl` and `SET-test.jsonl`, which git ignores:

| Set | License | Texts |
|---|---|---:|
| `privy` | MIT | 3,000 |
| `nemotron` | CC BY 4.0, NVIDIA Corporation | 3,000 |
| `gretel` | Apache 2.0 | 3,000 |
| `asq-phi` | MIT | 1,051 |
| `tamarillo` | Apache 2.0 | 467 |
| `pii-trace` | MIT | 4,500 messages of 500 chats |
| `egemma-secrets` | CC0 | 1,937 |
| `egemma-lookalikes` | CC0 | 2,337 |

The last four have no dev file. They were scored once, and nothing is tuned on them: never write a rule from what they show.

`third_party/labels.rs` maps their labels to qedact's. A label for something qedact doesn't look for is optional. `SET-all-labels-test.jsonl` holds the same test texts with every label required, to see what is left alone. The scores are in [comparison](../../docs/comparison.md#on-test-sets-other-people-made).

## Measure on your own telemetry

The corpus above is synthetic, so it says how detection does on the shapes it was written with. Your telemetry has its own. `label` turns a sample of it into a corpus of the same format: it samples the texts qedact would scan, pre-labels them with the detector, and lets you correct the labels.

```sh
bazel build //tools/eval:label //tools/eval:eval
./bazel-bin/tools/eval/label capture --out ~/qedact-capture --requests 500
./bazel-bin/tools/eval/label build --out ~/mine.jsonl ~/qedact-capture
./bazel-bin/tools/eval/label review ~/mine.jsonl
./bazel-bin/tools/eval/eval --policy apps/qedact/qedact.toml --models models --corpus ~/mine.jsonl
```

1. **Get some telemetry.** Either way works:
   - `label capture` listens for OTLP/HTTP on `127.0.0.1:4319` and saves each request in a folder. Point an SDK's exporter or a Collector's `otlphttp` exporter at it, alongside the real one. It takes protobuf or JSON, gzipped or not. `--requests N` stops after N.
   - The OTel Collector's `file` exporter, with `format: json`. It writes one export request per line, and `label build` reads those files as they are, gzipped or not. Saved request bodies work too: JSON, or protobuf with `traces`, `logs` or `metrics` in the file name.
2. **Build the corpus.** `label build --out FILE INPUT...` reads every request and collects the texts qedact would scan. That includes keys, code locations and the strings inside JSON, and leaves out what the policy skips or redacts whole.
   - Texts are grouped by service, field and shape: numbers become `#` and capitalized words `A`. So a million log lines from one `logger.info` make one group, and a line seen once makes its own.
   - It keeps `--per-group` texts of each group (3), and stops at `--max-texts` (2000). Groups are visited in an order drawn from `--seed`, one text from each before a second from any.
   - The detector labels each text, with the models unless `--patterns-only`. Each item's category is its service.
   - Every item is written `"reviewed":false`.
3. **Review the labels.** `label review FILE` shows each unreviewed text with its labels marked `⟦…⟧1` and numbered. Enter accepts the text as it now stands. The other commands:
   - `r N` rejects label N;
   - `t N ENTITY` retypes it;
   - `+ ENTITY text` labels the first unlabeled occurrence of `text`;
   - `s` skips the text, `d` drops it from the corpus, `q` quits.

   The file is saved after every decision, so review can stop and pick up again. `--all` goes over reviewed texts too. You can also edit the file by hand: set `"reviewed":true` on items whose spans you've checked.
4. **Score it.** `eval --corpus FILE` scores the reviewed items only, and says how many it left out. Until a person checks them, the labels are the detector's own guesses, so scoring them would measure nothing.

**Keep it on this machine.** The capture folder and the corpus hold your telemetry as it is, PHI included.
- Nothing in `label` or `eval` sends anything anywhere. Capture listens on loopback unless you give it another address.
- Folders are created `0700` and files `0600`. `build` refuses to overwrite a file unless you pass `--force`.
- Don't commit these files, don't paste them into tickets, and delete them when you're done.

## Baseline

These numbers are for the shipped policy and its one model, the six-layer multilingual BERT that `scripts/train-model.sh` makes, with `--read-all`, as the committed engine runs. They're saved in `baseline-test.json` and `baseline-dev.json`.

| | test | dev |
|---|---:|---:|
| **leak rate** | **0.6%** (14 of 2341) | 0% (0 of 1165) |
| missed outright | 0.4% | 0% |
| partly covered | 0.2% | 0% |
| character recall | 99.7% | 100.0% |
| type accuracy | 90.5% | 91.4% |
| false alarms per 1000 texts | 107.5 | 72.0 |
| of them `DATE_TIME` | 23.5 | 13.0 |
| negative texts with a hit | 19.3% | 14.3% |
| the same, not counting `DATE_TIME` | 13.1% | 11.0% |
| throughput, `NER_THREADS=4` on four pinned cores | 217 texts/s | |

The other test sets:

| Test set | Leak | False alarms per 1000 texts |
|---|---:|---:|
| `prompts-test` | 0.2% | 45.8 |
| `attributes-test` | 0.7% | 59.2 |
| `tools-test` | 2.1% | 74.2 |
| `attacks-test` | 1.1% | 20.8 |
| `languages-test` | under 0.1% | 14.2 |
| `replies-test` | 0% | 32.9 |
| `secrets-test` | 0% | 190.8 |
| `chat-secrets-test` | 2.7% | 173.1 |
| `lookalikes-test` | nothing to leak | 323.3 |

Leak rate on test, by entity:

| Entity | Values | Leak | Partial |
|---|---:|---:|---:|
| PERSON | 1092 | 0.7% | 0.2% |
| DATE_TIME | 291 | 1.4% | 0.7% |
| LOCATION | 221 | 0.9% | 0 |
| MEDICAL_RECORD_NUMBER | 126 | 0 | 0 |
| PHONE_NUMBER | 123 | 0 | 0 |
| EMAIL_ADDRESS | 108 | 0 | 0 |
| US_ZIP_CODE | 93 | 0 | 0 |
| IP_ADDRESS | 61 | 0 | 0 |
| US_HEALTH_INSURANCE_MEMBER_ID | 60 | 0 | 0 |
| US_SSN | 49 | 0 | 0 |
| CREDIT_CARD | 36 | 0 | 0 |
| US_PRESCRIPTION_NUMBER | 23 | 0 | 0 |
| US_CLAIM_NUMBER | 19 | 0 | 0 |
| US_REFERRAL_NUMBER | 9 | 0 | 0 |
| US_DRIVER_LICENSE | 5 | 0 | 0 |
| IBAN, MBI, ITIN, prior auth, passport | 25 | 0 | 0 |

Leak rate on test, by category:

| Category | Leak | | Category | False alarms per 1000 texts |
|---|---:|---|---|---:|
| dates | 4.2% | | neg_bait | 350 |
| username | 2.2% | | neg_timestamp | 300 |
| exception | 1.2% | | sql | 138 |
| name_forms | 0.8% | | neg_infra | 128 |
| printf | 0.7% | | neg_service | 111 |
| url | 0.7% | | ids | 100 |
| clinical | 0.4% | | printf | 92 |
| json | 0.3% | | url | 88 |
| address | 0 | | username | 88 |
| fragment | 0 | | clinical | 67 |
| header | 0 | | logfmt | 55 |
| ids | 0 | | name_forms | 45 |
| logfmt | 0 | | dates | 43 |
| script | 0 | | json | 20 |
| sql | 0 | | address | 0 |
| | | | exception | 0 |
| | | | fragment | 0 |
| | | | header | 0 |
| | | | script | 0 |

For names, the leak rate by origin on test is:
- names in a non-Latin script: 0 of 50;
- chinese 3.0% and korean 2.6%, one name each, african 2.6%, hispanic 1.1%, anglo 0.4%;
- the rest 0%.

### Where it is weakest

- **Identifiers with no key beside them.** With a key, prescription, claim, referral and license numbers no longer leak, but a record or member number named only by the sentence can: 3.5% of MRNs leak on the held-out set.
  - A record number is still missed when it is grouped, as `⟦7-193-921⟧`, or has no telling word near enough.
  - The MRN recognizer is site-specific by design: give it your MRN's shape.
- **Bare fragments,** such as a lone `⟦E1058347⟧` or `by ⟦Niamh⟧`.
- **Usernames outside home folders and names in file names,** like `/var/uploads/⟦mfuentes⟧/` and `filename="Chikwanha_Akosua_labs_⟦20250507⟧.pdf"`.
- **False alarms the models make on code and bait:**
  - tool names and code: `kerberos`, `kafka`, `Hash`, and SQL such as `SET` as `PERSON`;
  - methods named after someone as `PERSON`: `Newton-Raphson`.
- **Dates that aren't event times but aren't PHI either,** such as `certificate expires 2025-09-11` or `release notes for March 2026`, are still flagged. A full machine timestamp is left alone unless a personal date word comes before it on its line.
