# demo/eval: how well detection works

A labeled benchmark and a scorer, so a change to detection is decided by numbers.

The leak checker (`demo/leakcheck`) only looks for values that the generator planted, and the generator was written together with the detector. So it can't tell whether detection generalizes. This corpus was written apart from both:
- its own name and place lists, none of them from `demo/synth`;
- its own templates, none of them from `demo/generator`.

All of it is synthetic:
- the names are invented combinations;
- phones are 555-01xx, or the UK's 020 7946 0xxx drama range;
- emails are at `example.org`, `example.com` and `example.net`;
- IPs are from the documentation ranges;
- SSNs and other ids are valid-shaped but random.

## Run it

```sh
bazel build //demo/eval:eval
NER_THREADS=8 ./bazel-bin/demo/eval/eval --read-all \
    --policy qedact/qedact.toml --models models --corpus demo/eval/corpus/test.jsonl \
    --compare demo/eval/baseline-test.json
```

| Flag | What it does |
|---|---|
| `--json OUT` | writes a summary, for a later `--compare` |
| `--compare BASELINE` | prints each metric before and after, with arrows, and whether it got better or worse |
| `--category NAME` | scores one category, or those with a prefix, as in `neg_*` |
| `--show-misses N` | prints N sample leaks and N false alarms, with the span marked `⟦…⟧` and the hits nearby |
| `--read-all` | turns off the engine's shortcuts past the name models, the template cache and the gate, so the models read every text |
| `--warmup FILE` | runs another corpus through the detector first, unscored, so the gate has seen traffic |

- **Tune on dev, report on test.** Use `corpus/dev.jsonl` while changing detection, and `test.jsonl` to decide.
- **Leave the cache off.** The detector runs with no cache, so throughput is the detector's own.
  - It's measured over the `analyze` calls, in batches of 64 as the service sends them.
  - It moves with whatever else the machine is doing, so compare it only between quiet runs.
- **Run the unit tests** with `bazel test //demo/eval:tests`. They cover the scoring logic and the generator.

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
- **Internal ids are left unlabeled.** These are request UUIDs, numeric user ids, order numbers and pod IPs. Hits on them are false alarms; the UUID recognizer's show up as `UUID`.
- **Each text is scanned whole.** The service also splits JSON found in a string, and redacts values under sensitive keys whole (see `qedact/redaction`). This benchmark measures text detection only. So its `json` and `logfmt` numbers are worse than what the service would forward.

## The corpus

`corpus/dev.jsonl` has 1000 texts and `corpus/test.jsonl` has 2000. Each is one JSON object per line:

```json
{"id":"test-printf-0007","category":"printf","text":"…","spans":[{"start":3,"end":11,"entity":"PERSON","origin":"hispanic"}]}
```

Offsets are bytes. A span may also have `"optional":true`. An item may also say which `"field"` of the telemetry it came from, and `"reviewed":false` marks labels that no one has checked yet. Eval leaves those items out.

`bazel run //demo/eval:make_corpus` writes both files from fixed seeds. `--check` verifies that the committed files are what the seeds give.
- The generator is `src/corpus.rs`, with templates in `src/templates.rs` and the lists in `src/names.rs`.
- Labels come from filling slots, so they are exact by construction.
- **Test holds out some templates and formats.** Every fourth template of each category, and every fourth format of each value, is used only in test. Examples of held-out formats are `07.03.84`, `+1 212 555 0147` and `MRN0048213`. So tuning on dev isn't tuning on test.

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
bazel build //demo/eval:label //demo/eval:eval
./bazel-bin/demo/eval/label capture --out ~/qedact-capture --requests 500
./bazel-bin/demo/eval/label build --out ~/mine.jsonl ~/qedact-capture
./bazel-bin/demo/eval/label review ~/mine.jsonl
./bazel-bin/demo/eval/eval --policy qedact/qedact.toml --models models --corpus ~/mine.jsonl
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

These numbers are for the shipped policy and both models, with `--read-all`, as the committed engine runs. They're saved in `baseline-test.json` and `baseline-dev.json`.

| | test | dev |
|---|---:|---:|
| **leak rate** | **11.9%** (278 of 2341) | 12.7% (148 of 1165) |
| missed outright | 7.0% | 7.3% |
| partly covered | 4.9% | 5.4% |
| character recall | 91.2% | 91.4% |
| type accuracy | 85.7% | 84.9% |
| false alarms per 1000 texts | 550.5 | 544.0 |
| of them `DATE_TIME` | 204.0 | 191.0 |
| negative texts with a hit | 65.2% | 68.4% |
| the same, not counting `DATE_TIME` | 43.6% | 51.3% |
| throughput, `NER_THREADS=8` | 72 texts/s | 73 texts/s |

Leak rate on test, by entity:

| Entity | Values | Leak | Partial |
|---|---:|---:|---:|
| PERSON | 1092 | 9.8% | 3.9% |
| DATE_TIME | 291 | 4.5% | 2.4% |
| LOCATION | 221 | 24.0% | 24.0% |
| MEDICAL_RECORD_NUMBER | 126 | 45.2% | 1.6% |
| PHONE_NUMBER | 123 | 0.8% | 0 |
| EMAIL_ADDRESS | 108 | 0.9% | 0 |
| US_ZIP_CODE | 93 | 0 | 0 |
| IP_ADDRESS | 61 | 0 | 0 |
| US_HEALTH_INSURANCE_MEMBER_ID | 60 | 25.0% | 5.0% |
| US_SSN | 49 | 0 | 0 |
| CREDIT_CARD | 36 | 0 | 0 |
| US_PRESCRIPTION_NUMBER | 23 | 60.9% | 4.3% |
| US_CLAIM_NUMBER | 19 | 36.8% | 15.8% |
| US_REFERRAL_NUMBER | 9 | 55.6% | 33.3% |
| US_DRIVER_LICENSE | 5 | 100% | 0 |
| IBAN, MBI, ITIN, prior auth, passport | 25 | 0 | 0 |

Leak rate on test, by category:

| Category | Leak | | Category | False alarms per 1000 texts |
|---|---:|---|---|---:|
| script | 67.2% | | neg_timestamp | 1392 |
| json | 20.0% | | neg_bait | 1183 |
| address | 17.7% | | neg_infra | 906 |
| logfmt | 14.0% | | printf | 615 |
| sql | 11.6% | | neg_service | 594 |
| exception | 10.8% | | clinical | 483 |
| fragment | 10.7% | | username | 463 |
| printf | 9.7% | | ids | 456 |
| username | 9.0% | | sql | 400 |
| url | 6.5% | | logfmt | 400 |
| ids | 6.4% | | url | 363 |
| clinical | 3.2% | | json | 350 |
| dates | 3.1% | | exception | 267 |
| name_forms | 1.5% | | name_forms | 246 |
| header | 1.4% | | address | 214 |

For names, the leak rate by origin on test is:
- names in a non-Latin script: 100%, except Chinese at 88%;
- vietnamese 19%, chinese 12%, arabic 11%;
- african 8.5% and south_asian 8.3%;
- anglo and hispanic 3.9%, slavic 2.6%, japanese 0%.

### Where it is weakest

- **Names in their own script** are missed almost completely. Both models are English WordPiece models: they tag the first Cyrillic, Greek or Arabic letter and leave the rest.
  - `patient ⟦Γιώργος Γεωργίου⟧ registered` gets a hit on `Γ` alone.
  - `⟦张敏⟧ (MRN 786270619) checked in` gets no hit on the name.
- **MRNs that aren't eight digits or `MRN`-prefixed.** 45% of them leak, even after `mrn=` or `MRN:`.
  - `MRN: ⟦6152-4115⟧`, `mrn=⟦G47-41535⟧`, `Patient/⟦MR637972⟧` and `patient ⟦H87457751⟧ has 3 open orders` all leak.
  - The recognizer is site-specific by design, but its context words don't reach letter-prefixed or dashed shapes.
- **Prescription, claim and referral numbers next to a key** rather than a word:
  - `rx=⟦RX5510593⟧` and `rx_number = '⟦RX8101915⟧'` leak;
  - `ref=⟦REF-34291933⟧` is caught only as `34291933`, so the `REF-` is left.
- **Driver licenses after a key name**, as in `dl_number=⟦C613-5726-0917⟧`. That template is held out of dev, so dev shows 0% where test shows 100%.
- **Member ids in JSON**, as in `"memberId":"⟦MBR33264477⟧"`. `memberId` isn't the context word `member`.
- **Street numbers and units.** The models tag `Bramble Rd` but not `13164`, or `Quarry Way` but not `Suite 629`. That leaves 24% of addresses partial.
- **Usernames in paths and LDAP DNs:** `/home/⟦vnaidu⟧/`, `uid=⟦xlopez⟧,ou=patients`, `C:\Users\⟦thanhv⟧\`.
- **Lone surnames and lowercase fragments:** `⟦Nkosi⟧`, `⟦Traoré⟧`, `first=bilal last=⟦el-amin⟧`.
- **JSON as one text.** The Stanford model often tags a run like `LAN","birthDate":"1980-03-08"},"eligible":false` as one `DATE_TIME`. That leaves `HE, ` of the name `HE, LAN` exposed. The service splits JSON, which avoids most of this.
- **False alarms the models make on log syntax:**
  - log levels and HTTP methods: `DEBUG`, `WARN` and `GET` as `PERSON` or `LOCATION`;
  - Java package prefixes: `java.lang`, `i.n.c.`, `o.h.e.j.s.`;
  - tool names: `kerberos`, `sudo`, `otel`, `jackson`;
  - weekdays in HTTP dates: `Sat`, `Fri`;
  - numbers as `PHONE_NUMBER`: `2295ms`, `amount=1485.22`, `collector:4318`, `processor[12568`;
  - region and cluster names as `LOCATION`: `us-west-oregon`, `cluster paris-9`;
  - bait as `PERSON`: `Lincoln` Navigator, `Grace` hopper, `Bell`'s palsy.
- **Event timestamps** make up 37% of false alarms, from both the Stanford model and the date recognizer.
