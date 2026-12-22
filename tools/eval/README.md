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
| `--sample N` | scores only N texts spread evenly through the corpus, the same ones every run, for a fast signal (`make eval-quick` scores 200 of test) |
| `--spans FILE` | scores another system's detections recorded in FILE instead of running qedact: JSON lines, the first naming the system and its texts_per_second, then one per text with its id and hits (byte offsets, entity, score); `tools/compare` writes these |

- **Tune on dev, report on test.** Use `corpus/dev.jsonl` while changing detection, and `test.jsonl` to decide.
- **Leave the cache off.** The detector runs with no cache, so throughput is the detector's own.
  - It's measured over the `analyze` calls, in batches of 64 as the service sends them.
  - It moves with whatever else the machine is doing, so compare it only between quiet runs.
- **Run the unit tests** with `bazel test //tools/eval:tests`. They cover the scoring logic and the generator.

## What it measures

Each labeled value is checked against the detector's hits, which have already been filtered by the policy and merged.

- **Leak rate, the headline.** It's the share of labeled values that the hits don't cover completely, whatever entity the hits name. That share is what would reach the backend.
  - Only letters, digits and non-ASCII bytes count toward coverage. So `Smith, John` redacted as `<PERSON>, <PERSON>` counts as covered.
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

`bazel run //tools/eval:make_corpus` writes both files from fixed seeds. `--check` verifies that the committed files are what the seeds give.

`make_corpus --stream dev|test --texts N --out FILE` writes a stream instead: N texts of one split's templates from their own seed, shuffled, so each template comes back many times with new values, as telemetry does. Run `eval` on it without `--read-all` to measure what the detector learns from repetition. Score with the shipped policy, then with `[detect.slots] enabled = false` added to a copy of it, to see what template slots add. On the test stream, slots take the leak rate from 4.9% to 4.0% and false alarms from 300 to 304 per 1000 texts; strict mode leaks 0.2%.
- The generator is `src/corpus.rs`, with templates in `src/templates.rs` and the lists in `src/names.rs`.
- Labels come from filling slots, so they are exact by construction.
- **Test holds out some templates and formats.** Every fourth template of each category, and every fourth format of each value, is used only in test. Examples of held-out formats are `07.03.84`, `+1 212 555 0147` and `MRN0048213`. So tuning on dev isn't tuning on test.

Two more corpora hold what the ones above don't, 600 texts for dev and 1200 for test each, and every item names its field:
- `attributes-*.jsonl`: OpenTelemetry attributes by key. Most are infrastructure (`db.system.name`, `http.route`, `k8s.pod.name`, `code.function.name`); the rest are attributes that hold PHI, including ones that usually hold code. `make eval-attributes` scores it.
- `tools-*.jsonl`: what prompts carry besides messages: tool and parameter descriptions, JSON schema values, metadata, and machine-written tool results, some with PHI. `make eval-tools` scores it.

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

These numbers are for the shipped policy and both models, Stanford's and the multilingual one fine-tuned on telemetry, with `--read-all`, as the committed engine runs. They're saved in `baseline-test.json` and `baseline-dev.json`.

| | test | dev |
|---|---:|---:|
| **leak rate** | **1.9%** (44 of 2341) | 0.6% (7 of 1165) |
| missed outright | 1.5% | 0.3% |
| partly covered | 0.4% | 0.3% |
| character recall | 98.7% | 99.7% |
| type accuracy | 88.1% | 87.5% |
| false alarms per 1000 texts | 206.5 | 185.0 |
| of them `DATE_TIME` | 36.0 | 21.0 |
| negative texts with a hit | 35.1% | 37.0% |
| the same, not counting `DATE_TIME` | 27.9% | 32.2% |
| throughput, `NER_THREADS=4` on four pinned cores | 54 texts/s | 57 texts/s |

With `dslim/bert-base-NER` in place of the multilingual model, test leaked 5.0% with 296.0 false alarms per 1000 texts, and dev 3.1% with 264.0. Before keyed values, whole addresses, usernames and event timestamps, test leaked 11.9% with 550.5, and dev 12.7% with 544.0.

The other test sets, before and after the rules that tell machine names from people (docs/detection.md) and the policy that leaves UUIDs alone:

| Test set | Leak before | Leak after | False alarms per 1000 before | After |
|---|---:|---:|---:|---:|
| `test` | 1.9% | 1.9% | 296.5 | 206.5 |
| `prompts-test` | 1.9% | 1.7% | 240.8 | 104.2 |
| `attributes-test` | 1.4% | 1.4% | 403.3 | 74.2 |
| `tools-test` | 5.1% | 5.1% | 356.7 | 160.8 |

Leak rate on test, by entity:

| Entity | Values | Leak | Partial |
|---|---:|---:|---:|
| PERSON | 1092 | 0.5% | 0.1% |
| DATE_TIME | 291 | 0.3% | 0.3% |
| LOCATION | 221 | 2.7% | 1.4% |
| MEDICAL_RECORD_NUMBER | 126 | 19.0% | 1.6% |
| PHONE_NUMBER | 123 | 0.8% | 0 |
| EMAIL_ADDRESS | 108 | 0 | 0 |
| US_ZIP_CODE | 93 | 1.1% | 0 |
| IP_ADDRESS | 61 | 0 | 0 |
| US_HEALTH_INSURANCE_MEMBER_ID | 60 | 10.0% | 3.3% |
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
| printf | 5.9% | | neg_bait | 650 |
| url | 3.9% | | neg_infra | 406 |
| address | 3.2% | | neg_timestamp | 538 |
| json | 2.0% | | username | 275 |
| ids | 1.8% | | ids | 211 |
| exception | 1.2% | | logfmt | 109 |
| fragment | 1.0% | | exception | 22 |
| clinical | 0.9% | | url | 138 |
| name_forms | 0.8% | | sql | 175 |
| sql | 0.7% | | json | 140 |
| logfmt | 0.4% | | clinical | 150 |
| script | 0 | | neg_service | 100 |
| username | 0 | | header | 120 |
| dates | 0 | | name_forms | 82 |
| header | 0 | | address | 43 |

For names, the leak rate by origin on test is:
- names in a non-Latin script: 0 of 50 in every script (with dslim's model, 100% except Chinese at 88%);
- vietnamese 3.2%, african 1.7%, arabic 0.9%, anglo 0.4%;
- chinese, hispanic, japanese, korean, slavic, south_asian and the rest 0%.

### Where it is weakest

- **Identifiers with no key beside them.** With a key, prescription, claim, referral and license numbers no longer leak, but an MRN or member id named only by the sentence still does: 19% of MRNs and 10% of member ids leak on test.
  - `Loading chart for YAN YANG (⟦MR121160⟧)`, `viewed record ⟦H90303283⟧`, `emergency contact for ⟦MR412041⟧`, `"reference":"Patient/⟦H61361911⟧"`, and `has two active coverages (⟦UZD558991198⟧)` all leak.
  - The MRN recognizer is site-specific by design: give it your MRN's shape.
- **Bare fragments,** such as a lone `⟦E1058347⟧` or `by ⟦Niamh⟧`.
- **Usernames outside home folders and names in file names,** like `/var/uploads/⟦mfuentes⟧/` and `filename="Chikwanha_Akosua_labs_⟦20250507⟧.pdf"`.
- **JSON as one text.** The Stanford model often tags a run like `LAN","birthDate":"1980-03-08"},"eligible":false` as one `DATE_TIME`. That leaves `HE, ` of the name `HE, LAN` exposed. The service splits JSON, which avoids most of this.
- **False alarms the models make on code and bait:**
  - tool names: `urllib3`, `kube-proxy`, `kerberos`, `jackson` as `PERSON`;
  - bait as `PERSON`: `Lincoln` Navigator, `Grace` hopper, `Bell`'s palsy, `Marshall` the payload.
- **Dates that aren't event times but aren't PHI either,** such as `certificate expires 2025-09-11` or `release notes for March 2026`, are still flagged. A full machine timestamp is left alone unless a personal date word comes before it on its line.
