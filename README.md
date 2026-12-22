# QEDact

**Find and redact PHI and PII that gets logged by accident.**

QEDact is a service in an OpenTelemetry pipeline. It scans every trace, log and metric for protected health information (PHI) and other personal information (PII). It redacts what it finds and flags where it came from, so the code that logged it can be fixed.

It doesn't need to know the data beforehand. It runs two NER models for names, places and dates, and Presidio's pattern and checksum recognizers for identifiers.

Everything is written in [Rattle](https://github.com/anthropics/rattle), except the LGTM backend it forwards to. That includes:
- the models' inference;
- the regex engine and the recognizers;
- protobuf, HTTP/1.1, HTTP/2 and gRPC, gzip, JSON and TOML;
- TLS 1.3 and the cryptography under it.

The parts where a bug would leak PHI are proved correct. The rest uses Rattle's Rust dialect, which the compiler proves memory-safe. That part is tested against the Python originals.

> **Status: working demo.** Detection is statistical, so it can't promise to catch everything. QEDact is one layer of defense, not the only thing between real PHI and a backend; see [what it doesn't do](#what-it-doesnt-do). Its demo uses synthetic data only. Never point it at real patient data without your own testing and review.

## How it works

```
app (OTel SDK) ──OTLP: gRPC, HTTP protobuf or HTTP JSON; TLS optional──▶ qedact ──OTLP/HTTP(S)──▶ backend (LGTM in the demo)
                                │
                                └── findings, as logs of the service `qedact`, to the same backend
```

qedact is one static binary. Its image is 4 MB, built `FROM scratch`; the models are mounted beside it. For each request, it:

1. **Reads OTLP** however an SDK or Collector sends it: gRPC on 4317, or protobuf or JSON over HTTP on 4318, plain or over TLS. JSON is turned into the same protobuf first, so everything after this step is one path.
2. **Reads the protobuf on the wire** and visits every string an app could have put PHI in. That covers:
   - resource, scope, span, event, link, log and metric attributes, at any nesting depth;
   - span names, status messages, log bodies and event names;
   - metric names and descriptions.
3. **Writes the request back out canonically.**
   - Only known fields are kept, in schema order.
   - A repeated singular field becomes its last copy, as the Collector would read it.

   So what is forwarded is exactly what was scanned, and protobuf tricks that hide PHI from a naive proxy fail.
4. **Takes JSON apart.** A string with JSON in it, such as `loaded patient {"name": ...}`, is parsed, and each value is scanned on its own. A JSON dump scanned as one text confuses the models.
5. **Redacts values under sensitive keys whole.** These are keys like `patient.*`, `*.mrn`, `*.ssn`, `dob`, `*email*`, `enduser.*`, `client.address`, and headers like `authorization`. Their names say what they carry, and a bare `48291337` can't be recognized as an MRN without them.
6. **Scans every other string** with the recognizers and both models, in one batch per request. It caches the answers.
7. **Replaces each detection with its type**, as in `lab results ready for <PERSON> (<MEDICAL_RECORD_NUMBER>)`, and forwards the request as protobuf, over TLS if the upstream is `https://`.
8. **Reports a finding for each kind of identifier in each field and line of code.** A finding is a log record of the service `qedact`, linked to the trace it came from. It never contains the value.

It **fails closed**. A request it can't read gets a 400, or INVALID_ARGUMENT over gRPC. Once a request is redacted, it waits in a bounded queue for the upstream, which is retried with backoff while it's down; when the queue is full, qedact answers 503 with `Retry-After`, or UNAVAILABLE, which SDKs retry. Either way, nothing unscanned is forwarded.

### Detection

**Two BERT NER models** find names, places and dates in free text. Each one catches names the other misses.
- [Stanford's clinical de-identification model](https://huggingface.co/StanfordAIMI/stanford-deidentifier-base) was trained on radiology reports. It's the one Presidio's own config recommends.
- A multilingual model fine-tuned on telemetry: [`Davlan/bert-base-multilingual-cased-ner-hrl`](https://huggingface.co/Davlan/bert-base-multilingual-cased-ner-hrl), multilingual BERT trained on news in ten languages, which `tools/train` fine-tunes on synthetic logs. It reads names in scripts that the English vocabularies can't spell; see [the telemetry model](#the-telemetry-model).

`detect/ner` runs them. It has the WordPiece tokenizer, the encoder on AVX2, Hugging Face's aggregation, and the spaCy token boundaries Presidio uses.
- On 394 test texts its tokens match transformers exactly. At full precision (`f32`), its scores are within 1e-5.
- By default its dense layers use 16-bit integers, which is faster. Entities still match transformers on 98.7% of the texts, and the evaluation's leak rate is unchanged.
- A log line takes about 3 ms of model time in a batch of 32.

**The models read each kind of line once.** Telemetry repeats a few hundred log lines and span names with different ids in them. So qedact swaps each text's digit runs, hex ids and UUIDs for a mark, which gives its *template*. A template the models have read reuses that reading, with its hits moved to where the text's own ids fall. The pattern recognizers still read every text in full.
- On realistic synthetic traffic, about 1 lettered text in 50 reaches the models.
- Concurrent requests share one model batch.
- Throughput end to end rose 28–43×: from about 270 to 7,600–12,700 texts a second on 32 cores. Median latency fell from 1.3 s to 47 ms.
- `tools/loadtest` measures this, against the engine or a running qedact.

**Presidio's recognizers** are ported to `detect/patterns`:
- emails, checked against the Public Suffix List;
- phone numbers, by a port of libphonenumber's matcher;
- SSNs and ITINs, credit cards (Luhn), IBANs (mod 97), IP and MAC addresses, URLs, UUIDs, dates and crypto addresses;
- US passport, driver's license and bank numbers;
- the US healthcare recognizers that Presidio ships turned off:
  - Medicare beneficiary IDs and health plan member IDs;
  - claim, prescription, prior authorization and referral numbers;
  - medical licenses (DEA checksum);
- qedact's own:
  - **MRNs.** These have no standard shape, so this recognizer is site-specific; edit it to match yours.
  - **ZIP codes**, after a state's code or name, or near words like "zip".
  - **Street addresses** whole: the house number, the street, and an apartment, suite or unit.
  - **Usernames** in home folders (`/home/…`, `/Users/…`, `C:\Users\…`), LDAP `uid=` and `cn=`, and @mentions. Shared accounts like `root`, `postgres` and `ubuntu` are left alone.
  - **ISO date-times** whole, such as `2024-02-18T12:00:00`, which Presidio's date pattern cuts short.

**Values under sensitive keys in text.** A log line often says what it holds: `mrn=G47-41535`, `"memberId":"MBR113"`, `rx: RX-0420`, `MRN 9124-7449`, `WHERE last_name = 'Tran'`, or an `INSERT`'s columns and values. `[detect.keyed_values]` in the policy names the entity for each key, and the value after it is redacted whatever its shape.
- A key matches in any spelling (`patientId`, `patient_id` and `patient.id` are one key) and with any prefix (`patient_mrn` is an `mrn`). In a dotted key, the last part counts alone too, so `patient.first` is a `first`.
- Placeholders (`null`, `none`, `***`, `<REDACTED>`) and shared accounts are left alone. A key of three letters or fewer, like `rx` or `ref`, needs a digit in its value. A label followed only by a space, as in `MRN 9124-7449`, needs a value of five characters or more with a digit in it.

**Event timestamps aren't PHI.** A full machine timestamp, whether ISO 8601, an HTTP date, a web-server log stamp, a syslog stamp or epoch seconds or milliseconds since 2017, is the time something happened. qedact drops any hit inside one, and inside the timestamp, level and syslog source that open a log line. It doesn't drop them when a word like admit, birth, DOB, death, discharge, visit, appointment, surgery, scheduled or service comes earlier on the same line: then the timestamp dates the person's care, and it stays redacted. A date without a time is never treated as an event time, and neither is a date-time at exactly midnight, such as `1940-11-02T00:00:00Z`: that is a date serialized as a date-time.

**A phone number needs seven digits.** The models' "phone numbers" with fewer, such as ports, process ids and amounts, are dropped.

**What a template's slots hold.** Telemetry repeats a few thousand log lines with different values, so qedact learns them as it goes. Lines of one service and field with the same number of tokens, half of their words the same, are one template. The words that never change are its static part, and the runs between them are its slots: `audit: ‹user› viewed record ‹id› at ‹time›`. For each slot it keeps how often each entity was detected there and whether the values held digits, never the values themselves.
- **A slot the detectors mostly find is redacted where they miss.** Once a slot has been seen eight times and one entity was detected in at least half of them, a value the detectors missed there is redacted as that entity, if its shape (with or without digits) is one the entity had. This catches the names a model finds in nine lines of ten, and names in scripts the models half read.
- **An identifier slot after a sensitive word is redacted.** A slot whose values hold digits and never repeat, right after a word the policy's `keyed_values` name as a key (`fetch /api/patients/‹id›/documents`), is redacted as that key's entity.
- It holds at most `max_templates` templates and forgets the least recently seen half when full; evidence halves every `half_life` sightings, so a slot whose values change kind stops being inferred.
- The cost is about one hash per word. A cached answer is dropped only when its own template learns something new.

**Strict mode** (`[detect] mode = "strict"`) is for teams that need every value caught and can afford to lose words. It redacts every token that nothing shows safe, as `UNVERIFIED_VALUE` from the detector `StrictMode`, on top of what the detectors find:
- a token in a template's static part, once the template has been seen `min_observations` times;
- a slot whose values come from a small closed set seen many times, such as a status;
- a safe shape: punctuation, an integer of up to four digits, a decimal, a measurement (`31ms`, `4.5MB`, `16Fr`), a protocol word (`GET`, `INFO`, `true`), a lowercase English stop word, an upper-case SQL keyword, and, unless turned off, UUIDs and hex hashes of 16 or more characters;
- an event timestamp, and a key in `key=value` text;
- a value under an allowed key (`[detect.strict] allow_keys`; by default OTel's infrastructure attributes such as `k8s.*`, `host.name`, `http.request.method`, `http.response.status_code` and `db.system`, plus durations, sizes, counts, levels and trace ids).

Free text in a slot, a word in a template not seen often enough yet, and anything over 256 bytes that has no template are redacted. Findings name `StrictMode`, so the dashboard shows why.

Context words raise scores, as Presidio's enhancer does. The port was compared with Presidio on 26,000 synthetic lines:
- All 85,313 hits match Presidio's spans and entities.
- Four scores differ, all for one word.
- The port runs about 180 times faster.

**The regex engine**, `detect/regex`, is linear-time. A lazy DFA finds where a match can start, and a Pike VM finds its bounds. A pattern like `(a+)+$` can't stall it.

**The policy**, `apps/qedact/qedact.toml`, decides what is scanned and what counts. Every string in every trace, log and metric is scanned unless the policy says otherwise.

- `[keys] redact`: patterns for attribute keys whose whole value is replaced with `<REDACTED>`, whatever it holds. Their names say they carry identifiers, so qedact doesn't rely on detection for them.
  - Each pattern must match the whole key.
  - Nested keys are matched alone: in `patient = {mrn = ...}`, both `patient` and `mrn` match.
  - The shipped list covers keys with a word like `patient`, `mrn`, `ssn`, `dob`, `email`, `phone`, `zip` or `member_id` as a dotted, dashed or underscored part; a key that is just `address` (but not `server.address`, a host name); OpenTelemetry's `enduser.*`, `user.*`, `client.address` and peer addresses; and headers that carry credentials or identities.
- `[keys] skip`: keys left as they are. Only identity the deployment sets, like `service.name`, never something the app writes, since an app can put PHI under any key it uses.
- `[detect]`:
  - `score_threshold`, the lowest score that counts (0.4), and `min_length`, below which text isn't scanned (3).
  - `ignore_entities`: found but not redacted. By default `ORGANIZATION`, which isn't among HIPAA's identifiers and is the models' most common false positive (a clinic's own name, a vendor, a lab panel like `CMP`), and `MISC`, the general model's catch-all.
  - `template_cache` (default 100000): most telemetry repeats a few hundred log lines with different ids, so the models read each shape once. A text with its digit runs, hex ids and UUIDs masked is a template, and a text whose template was read reuses that reading, its hits moved to where its own runs fall. `0` makes the models read every text.
  - `gate = { known_after = 0, words = 200000 }`, off by default: when `known_after` is set, a text whose words all appeared in at least that many texts the models read, none of them inside an entity, skips the models. It remembers `words` words.
  - `mode`: `"standard"`, the default, or `"strict"` (see [strict mode](#detection)).
- `[detect.slots]`: what qedact learns from a template's slots (see [detection](#detection)). `enabled` (true), `min_observations` (8 sightings before a slot or template counts), `min_share` (0.5 of sightings detected as one entity), `max_templates` (10000), and `half_life` (1000 sightings).
- `[detect.strict]`: for strict mode. `allow_keys`, patterns for attribute keys whose values are safe (replacing the default list); `allow_uuids` and `allow_hex_ids` (both true), whether those shapes are safe.
- `[detect.keyed_values]`: for each entity, patterns for the keys whose values in text are that entity (see [detection](#detection)). Patterns are written in lower snake case, match the whole key, and any prefix is allowed. The shipped table covers names (`first_name`, `given`, `patient`, `username`, `login`), MRNs and patient ids, prescription, member, claim and referral numbers, driver's licenses, SSNs, dates of birth, death, admission, discharge and service, street lines, cities and ZIP codes.
- `[detect.entity_thresholds]`: per-entity thresholds. `URL = 0.6`, because a dotted name like `clinic.lab_results` scores 0.5 as a URL, and a URL with a scheme 0.6.
- `[detect.keys] entities`: attribute keys are scanned only for kinds with an unambiguous shape, like emails and SSNs. A name model's guess would rename the attribute, and keys rarely hold PHI.
- `[[detect.models]]`: the name models, which find what has no fixed shape: names, places, and loosely written dates and ids. Each catches names the other misses.
  - `path` is inside `QEDACT_MODELS`; `labels` maps the model's labels to entities; `low_scores` scales down labels the model over-uses, as Presidio does for the Stanford model's `ID`.
  - `precision` is `"int16"`, the default, which rounds the dense layers to 16-bit integers and is faster, or `"f32"`, exactly as trained.
  - The shipped models are Stanford's clinical de-identification model, trained on radiology reports, and a multilingual model fine-tuned on telemetry, for names in any script and in prose that isn't clinical. `dslim/bert-base-NER`, the general English model qedact shipped before, is still fetched and works with `labels = { PER = "PERSON", LOC = "LOCATION", ORG = "ORGANIZATION", MISC = "MISC" }`.

### How much it catches

`tools/eval` holds 3,000 labeled synthetic texts written apart from the demo's generator, a third of them telemetry with no PHI. On its held-out test set:

| | |
|---|---|
| Labeled values that leak (not wholly redacted) | **1.9%**: 1.5% missed, 0.4% partly covered (5.0% with the English model shipped before, 11.9% before keyed values, addresses and usernames) |
| Of names | 0.5% (6.9% before) |
| Of names in non-Latin scripts | 0 of 67 (65.7% before) |
| Of phone numbers, emails, SSNs, IPs, ZIP codes, cards, dates | under 1.2% |
| Of locations | 2.7% |
| Of prescription, claim and referral numbers | 0% |
| Of MRNs and member ids | 19% and 10%, most of them with no key beside them |
| False alarms | 297 per 1,000 texts (296 before, 555 before keyed values), 37 of them dates |

Those texts are scored one by one, so nothing learned from templates shows. Real telemetry repeats, so `make_corpus --stream` writes 10,000 texts of the held-out templates, shuffled, each template coming back with new values, and the detector runs over them in order:

| On the held-out stream | Leak | False alarms per 1,000 texts |
|---|---:|---:|
| without template slots | 1.8% | 310 |
| with them, the default | **1.5%** | 314 |
| strict mode | **0.2%**, all partly covered | 2,421 |

Slots cut leaks of MRNs from 13.1% to 10.1%, of names from 0.8% to 0.6%, and of member ids from 9.2% to 7.9%. Strict mode lets almost nothing through, at the cost of most free text: on the same texts one by one, with nothing learned, it leaks 0.3% (the number of a PO box, which is a short integer) with 2,976 false alarms per 1,000 texts.

The weak spots are:
- identifiers with no key beside them and a shape the recognizers don't know, such as a bare `E1058347`;
- usernames inside paths and names inside file names, such as `/var/uploads/mfuentes/`;
- false alarms from the models on code: `java.lang`, `urllib3`, `kube-proxy` as names.

Run `bazel run //tools/eval:eval -- --policy … --compare tools/eval/baseline-test.json` to see what a change does.

### The telemetry model

qedact used to run Stanford's model with `dslim/bert-base-NER`, and both have English vocabularies. A name in another script is mostly unknown tokens to them, so it leaked: 65.7% of the test set's 67. Before fine-tuning, the share of unknown word pieces in the dev set's non-Latin names was:

| Script | Stanford's vocabulary | dslim's |
|---|---:|---:|
| Arabic, Devanagari | 100% | 0% |
| Hebrew | 100% | 13% |
| Chinese | 90% | 70% |
| Japanese | 50% | 50% |
| Cyrillic | 20% | 0% |
| Korean, Thai | 100% | 100% |

[`Davlan/bert-base-multilingual-cased-ner-hrl`](https://huggingface.co/Davlan/bert-base-multilingual-cased-ner-hrl) is multilingual BERT, with a 119,547-piece vocabulary covering 104 languages, trained for NER on news in ten languages. It's a WordPiece BERT, so `detect/ner` runs it as it is. Used as it comes, in place of dslim's model, it cut the test leak rate from 5.0% to 3.1%, but Thai names still leaked, and it calls code words names. So qedact fine-tunes it on telemetry.

**Training is Rattle too.** `tools/train` has:
- the backward pass of every layer: embeddings, LayerNorm, attention, GELU, the dense layers, and the classifier with cross-entropy;
- AdamW with linear warmup and decay, gradient clipping and f32 master weights;
- frozen layers, checkpoints that a run resumes from, and safetensors that `detect/ner` loads and runs in int16 like any other model.

Its tests check every tensor's gradient against finite differences, and that its forward pass gives what `detect/ner` infers.

**The training data is synthetic and disjoint from the evaluation.** `tools/trainset` writes 40,000 labeled telemetry lines with its own templates, names and places. A third of them are negatives: code identifiers, stack frames, enum states, SQL, drug names, eponyms, fonts and brands. Names come in fourteen non-Latin scripts and as Latin names with accents, lowercase and upper-case forms, lone surnames and given names, initials, family-name-first order, and usernames made from names.
- Labels: `PER`, `LOC` and `ORG`, and `DATE` for birth and care dates, with B-/I- tags. Event timestamps are labeled as nothing.
- Its tests check three things:
  - no name or place word it labels is in `tools/eval`'s name lists or the demo's, matching words as written and with accents folded;
  - no fragment of three words or more from `tools/eval`'s templates appears in its templates;
  - none of its decoy terms appears in an eval template.

**Method.** One epoch: 571 steps of about 2,048 tokens. The embeddings and the lowest 6 of the 12 layers are frozen, so 42.5 million parameters are trained.
- AdamW: peak learning rate 3e-5, 10% warmup, then linear decay to 0; weight decay 0.01 on weights but not biases or norms; gradients clipped to norm 1.0; seed 1.
- On 4 cores it reads about 770 tokens/s, and takes 30 minutes.
- Training loss falls from 0.71 at step 20 to under 0.005 by step 240.

To reproduce it:

```sh
./scripts/train-model.sh    # fetches the base model if needed; TRAIN_THREADS (4)
```

The script prints whether the model it made is bit for bit the one measured here. It resumes from its last checkpoint if stopped.

**Results.** On the held-out test set, with every text read by the models, on four cores:

| Models | Leak | Of names | Non-Latin names | False alarms per 1,000 | Texts/s |
|---|---:|---:|---:|---:|---:|
| Stanford + dslim, before | 5.0% | 6.9% | 65.7% | 296 | 55.6 |
| Stanford + multilingual, as it comes | 3.1% | 2.8% | 10.4% | 282 | 55.4 |
| Stanford + multilingual fine-tuned, **the default** | **1.9%** | **0.5%** | **0%** | 297 | 54.2 |
| multilingual fine-tuned alone | 5.6% | 4.4% | 1.5% | 134 | 106.9 |

The fine-tuned model alone is twice as fast, with half the false alarms, but it leaks more names, dates, phones and record numbers than the pair: Stanford's clinical model catches those. To use it, drop Stanford's `[[detect.models]]` entry from the policy. It was tuned only on dev: the hard negatives were added after dev showed it calling code words names. The test split was run once, to report.

### How it compares

`scripts/compare.sh` runs other detectors over the same held-out texts on the same four cores, and scores each with the same scorer. The method, every number and the caveats are in [tools/compare](tools/compare/README.md).

| On the held-out test set, four cores | Leak | False alarms per 1,000 | Texts/s |
|---|---:|---:|---:|
| qedact | **1.9%** | 297 | 54.9 |
| qedact strict | **0.3%** | 2,976 | 56.3 |
| Presidio 2.2 with Stanford's and dslim's models | 11.9% | 617 | 14.6 |
| Presidio 2.2 defaults (spaCy), batched | 31.4% | 688 | 456.7 |
| Philter 1.0.3 | 19.1% | 903 | 200.8 |
| GLiNER multi-PII | 24.2% | 241 | 7.2 |
| scrubadub 2.0.1 | 53.8% | 240 | 265.4 |
| OTel Collector `redaction` processor | 91.2% | 4 | 42,516 |

- **Speed against Presidio running BERT models.** When every text goes through the models, qedact is 3.8× faster. On realistic telemetry, once it has seen some traffic, it is 236× faster: 4,314 texts/s against 18.2.
- **Against Presidio's defaults.** spaCy reads a text 8× faster than qedact's two BERT models, but leaks sixteen times as much.
- **Names in non-Latin scripts.** qedact leaks none of the test set's 67; GLiNER's multilingual model leaks 6%.
- **Where others do better:**
  - GLiNER raises fewer false alarms: 241 against 297.
  - Philter catches more of the record numbers that have no key beside them.
- **The corpus is our own.** qedact's rules were tuned on its dev split, its model was fine-tuned on separate synthetic data, and the others ran untuned.

### What is proved

Rattle checks proofs as part of the build, so a build that succeeds has proved these:

- **Detected bytes never reach the output.** `detect/splice` proves, for the `redact` that every redaction goes through:
  - **Merging:** of detections sorted by start, every one lies inside one of the merged spans, however they overlap.
  - **Redacting** gives exactly the spec's text: what lies between pieces is copied, and each piece is replaced by its label. If the pieces aren't in order and inside the text, the whole text is replaced instead.
  - **Non-interference:** let the pieces be the merge of a sorted list of detections. Then the output is the same for every text of the same length that agrees with this one outside the detections. No byte inside a detection can change what leaves, so no detected value can be read back from the output.
- **`libs/protobuf`: the protobuf wire format.**
  - Varints and fields are read and written correctly, with round-trip proofs, and every offset read lies inside its input.
  - **Well-formed by construction.** Every message qedact writes, at every level of nesting, is a sequence of whole fields: the type that holds its bytes can't be built any other way. A replaced text field is exactly its key, the replacement's length and the replacement. A nested message is exactly its key, its length and its bytes. A copied field is copied byte for byte, and only if it is one whole field.

  Planting a bug in the code or in the spec of either makes the build fail.
- **gzip's compression** is Rattle's verified zlib. `libs/gzip` adds the header, CRC and size checks around it.
- **`libs/tls/frame`: TLS's byte framing.** The readers for records, handshake messages, length-prefixed vectors and DER elements never fail to return. Each gives exactly its spec, and each part it finds lies inside its parent. All of TLS's parsing goes through them.

What the proofs don't cover:
- **The walk over a request** decides which fields are text to scan and which are copied. It is in Rattle's Rust dialect, as is the step in `detect/engine` that turns detections into pieces.
  - Both are tested, by the OTLP golden and hostile-protobuf tests and by the leak checker, not proved.
  - A request the walk can't parse is refused whole, with a 400, and nothing of it is forwarded.
- **What the detectors miss.** The proofs cover what was detected.

Everything else uses Rattle's Rust dialect:
- The compiler proves it memory-safe, with no `unsafe` anywhere.
- Arithmetic that would overflow aborts.
- Its behavior is tested, not proved. Detection is tested against Presidio, transformers and spaCy, and the whole path end to end by the leak checker.

### Flagging

Findings go to the same backend as the data, as logs of the service `qedact`. Each finding has these attributes:
- `qedact.entity`, `qedact.field` and `qedact.detector`;
- `qedact.source.service` and `qedact.count`;
- `qedact.source.code`: the line of code that logged it, as `billing/claims.py:214 (submit_claim)`. It is taken from the record's `code.*` attributes, which OTel's logging bridges set. Anything detected in the location, such as a username in a path, is redacted from the finding too.

Each is also linked to the trace and span it came from.

- **The Grafana dashboard** *qedact: PHI and PII in telemetry* shows:
  - redactions by kind over time;
  - a table of the service, line of code and field each one came from;
  - the findings themselves, each linked to its trace.

  Fix the table's rows at the source. Redaction is the safety net.
- **The alert** *PHI or PII found in telemetry* fires when anything is redacted. Add a contact point to send it somewhere.
- **qedact's own stderr** gets a JSON line for each request.
- **qedact's own health** is on the dashboard's *qedact itself* row: requests by outcome, detection time, the queue, the upstream, and policy reloads. See [watching qedact](#watching-qedact).

**Flag mode** (`QEDACT_MODE=flag`) reports findings and forwards the data unchanged. Use it to try a policy on a service before turning redaction on.

## Try it

You need Docker, Bazel (`bazelisk`), and the Rattle compiler, built once by `scripts/build-rattle.sh`. Its first build takes 4–6 hours and 32 GiB of memory; later runs rebuild from the compiler already built. Rattle's bootstrap needs GNU coreutils: on Ubuntu 25.10 and later, which default to uutils, the script puts GNU's on `PATH` from the `gnu-coreutils` package.

`scripts/build.sh` copies the host's CA bundle into the image, as the roots an `https://` upstream is checked against; set `CA_BUNDLE` to use another.

```sh
./scripts/fetch-models.sh         # the models, about 1.5 GB, checked by sha256
./scripts/train-model.sh          # fine-tune the multilingual one on telemetry: half an hour on 4 cores
./scripts/build.sh                # build and prove everything, then the image
docker compose up -d              # Grafana at http://localhost:3000
./scripts/leakcheck.sh            # one run through qedact, then a search for its PHI
HOSTILE=1 ./scripts/leakcheck.sh  # also send hand-made protobuf that hides PHI
QEDACT_MODE=flag ./scripts/leakcheck.sh   # flag mode: everything is reported, nothing redacted
STRICT=1 ./scripts/leakcheck.sh   # strict mode, with the shipped policy's mode set to strict
```

If ports 3000, 4318 or 4317 are taken, set `GRAFANA_PORT`, `QEDACT_PORT` and `QEDACT_GRPC_PORT`. Then open the qedact dashboard in Grafana.

**The generator** sends a clinic's traces and logs with synthetic PHI. It's logged the ways PHI really gets logged by accident:
- interpolated into log messages and errors, and dumped as JSON;
- in SQL text and URLs;
- in span names and status messages;
- in attributes, including nested maps and arrays.

Each run's patients are a pure function of its run id. All of it is fictional:
- names come from fixed lists;
- phone numbers come from the fictional 555-01xx range;
- emails use `example.org`;
- IP addresses come from documentation ranges.

**The leak checker** rebuilds every value the run planted and searches Tempo and Loki for it. It passes only if the run's data arrived and none of its PHI did. It also reports two things:
- whether text that isn't PHI arrived intact, as a check for over-redaction;
- the findings qedact reported for the run.

```
Planted values that reached the backend:
    full name                  0 of   5
    medical record number      0 of   5
    social security number     0 of   5
    date of birth              0 of  15
    ...
    health plan member id      0 of   5

PASS: data arrived and no planted PHI reached the backend
```

In flag mode the same check fails, which shows it can see a leak.

**The hostile tricks** are five kinds of valid OTLP built to hide PHI from a proxy that reads it naively:
- PHI in a field OTLP doesn't define;
- a repeated value or key whose last copy holds PHI;
- PHI in maps nested 32 deep;
- PHI inside the value of a key that is otherwise allowed.

The canonical rewrite catches all five. Nesting is bounded without recursion, so a nesting bomb is refused rather than overflowing the stack.

## Running it for real

- **Point apps at qedact directly, or at a Collector in front of it.** qedact takes gRPC and HTTP, protobuf or JSON, and queues and retries toward the upstream itself, so SDKs need no Collector. A Collector in front helps with batching.
- **Turn on TLS.**
  - **Listeners:** `QEDACT_TLS_CERT` (a PEM chain, leaf first) and `QEDACT_TLS_KEY` (EC P-256 or Ed25519; RSA keys aren't supported for serving) put both listeners on TLS 1.3. ALPN is `h2` for gRPC and `http/1.1` for HTTP.
  - **Upstream:** an `https://` `QEDACT_UPSTREAM` is checked against `QEDACT_CA_FILE` (default: the image's bundled roots). `QEDACT_UPSTREAM_CERT` and `QEDACT_UPSTREAM_KEY` present a client certificate, if the upstream needs mTLS.
  - **Headers:** `QEDACT_UPSTREAM_HEADERS` adds headers such as an API key.
  - **Health checks** use a plain port bound to loopback (`QEDACT_HEALTH_LISTEN`, 127.0.0.1:13133), so they work with TLS on.
- **Narrow the network paths.** Apps reach only qedact, and only qedact reaches the egress. `compose.yaml` does this with two networks.
- **No fallback route.** Give apps no route around qedact. If it's down, telemetry queues and then drops rather than leaking.
- **Size it for your volume.**
  - Templates make repeated lines nearly free. A line of a new shape takes a few ms of model time, spread over every core.
  - `QEDACT_THREADS` sets how many connections are served at once, and `NER_THREADS` how many threads the models use.
  - The cache absorbs repeated text, such as span names and templated messages.
- **Start in flag mode,** check the findings for false positives, adjust `qedact.toml` and the MRN recognizer, then switch to `redact`.
- **Keep the backend under a BAA** and treat it as a PHI system anyway. Redaction reduces exposure, but it isn't a guarantee.

### When the upstream is down

qedact sends upstream the way the OTel Collector's exporters do by default.
- **A queue:** a redacted request waits in a bounded in-memory queue (`QEDACT_QUEUE_SIZE`, 1000 requests), and the client gets its success as soon as it's queued. `QEDACT_QUEUE_CONSUMERS` (10) send from it at once.
- **Retries:** a connection error, 429, 502, 503 or 504 is retried with exponential backoff and jitter: first after about `QEDACT_RETRY_INITIAL` (5 s), growing by half each time up to `QEDACT_RETRY_MAX_INTERVAL` (30 s), and never sooner than the upstream's `Retry-After`. After `QEDACT_RETRY_MAX_ELAPSED` (300 s; `off` for no limit) the request is dropped, with a log line and `qedact_exports_dropped_total{reason="retries_exhausted"}`.
- **No retry for refusals:** any other 4xx from the upstream is dropped at once, as `reason="rejected"`.
- **Back-pressure when full:** a full queue answers new requests 503 with `Retry-After`, or UNAVAILABLE over gRPC, so the SDK keeps the data and retries. Findings and qedact's own metrics that find the queue full are dropped and counted (`reason="queue_full"`).
- **Limits:** the queue holds at most `QEDACT_QUEUE_SIZE` requests and `QEDACT_QUEUE_MAX_MIB` (1024) MiB of gzipped requests, whichever is reached first.
- **Where the queue lives:** three choices, by `QEDACT_QUEUE`.
  - `memory` (the default): fastest, but whatever the queue holds is lost if qedact crashes or is killed.
  - `disk`: each request is written to its own file in `QEDACT_QUEUE_DIR` (`/var/lib/qedact/queue`), fsynced with its folder, before the client gets its success. After a crash or SIGKILL, the next start sends everything still there, oldest first. Delivery is at least once, as with the Collector's persistent queue: a request that was being sent when qedact died is sent again, so the upstream may see it twice. Each record carries a SHA-256, so one torn or damaged by a crash is dropped and counted (`qedact_queue_discarded_total`) rather than sent. The folder and files are readable by qedact's user only; the requests in it are already redacted. When the folder can't be written, the client gets 503. Give it a volume that outlives the container.
  - `off`: each request goes upstream before qedact answers, and the upstream's answer is passed back, so the SDK holds the data until the backend has it. That is slower and ties the SDK to the upstream's latency.
- **The cost of disk:** detection dominates. On 4 cores, a disk queue served 13.8 requests a second against 13.7 in memory, with 6 ms more at the median, from the two fsyncs per request.
- **Crash-tested:** with the upstream down, 136 requests acknowledged then SIGKILL: all 136 were delivered after the restart. With the upstream slow and 400 requests in flight or queued at the SIGKILL: all 400 delivered, 10 of them twice (one per consumer that was mid-send).

### Watching qedact

- **Metrics:** `GET /metrics` on the health listener serves Prometheus text. The same metrics are pushed upstream as OTLP every `QEDACT_METRICS_INTERVAL` (15 s; `off` to stop), as the service `qedact`, so the backend has them with no scrape config. The dashboard's *qedact itself* row draws them.

| OTel name | Prometheus name | What it counts |
|---|---|---|
| `qedact.requests` | `qedact_requests_total` | export requests, by `signal`, `protocol` and `outcome`: `accepted`, `invalid`, `too_large`, `queue_full`, `draining`, `upstream_rejected`, `upstream_unavailable`, `failed` |
| `qedact.request.size` | `qedact_request_size_bytes_total` | protobuf bytes received, after decompression |
| `qedact.findings` | `qedact_findings_total` | values found, by `entity`, `service` and the owning `team` |
| `qedact.redactions` | `qedact_redactions_total` | values replaced; none in flag mode |
| `qedact.detection.duration` | `qedact_detection_duration_seconds` | detection time per request, a histogram |
| `qedact.detector.texts`, `.cache.hits`, `.model.reads`, `.template.reuses`, `.gate.skips` | `qedact_detector_*_total` | texts given to the detector, and how each was answered |
| `qedact.slot.inferred` | `qedact_slot_inferred_total` | values redacted because of what their template's slot holds |
| `qedact.strict.redacted` | `qedact_strict_redacted_total` | values strict mode redacted that no detector found |
| `qedact.upstream.duration` | `qedact_upstream_duration_seconds` | time per send upstream, a histogram |
| `qedact.upstream.errors` | `qedact_upstream_errors_total` | failed sends, by `status`: an HTTP status or `connection` |
| `qedact.exports.sent`, `.retried`, `.dropped` | `qedact_exports_*_total` | sends delivered, retried, and given up on, by `reason` |
| `qedact.queue.size`, `.capacity` | `qedact_queue_size`, `qedact_queue_capacity` | requests waiting or being sent, and the most the queue holds |
| `qedact.queue.stored` | `qedact_queue_stored_bytes` | gzipped bytes in the queue |
| `qedact.queue.recovered`, `.discarded` | `qedact_queue_recovered_total`, `qedact_queue_discarded_total` | requests a disk queue found at start, and records it dropped as damaged, by `reason`: `torn` or `corrupt` |
| `qedact.policy.reloads` | `qedact_policy_reloads_total` | policy changes, by `outcome`: `applied` or `refused` |

- **Logs:** a JSON line on stderr for each request, finding, retry given up on, and policy reload.

### Changing the policy

qedact reads the policy file again every `QEDACT_POLICY_RELOAD` seconds (10; `off` to stop), and at once on SIGHUP. A changed policy is checked in full before it's used: one that doesn't parse, or whose models don't load, is refused with a log line and `qedact_policy_reloads_total{outcome="refused"}`, and the running policy stays. A good one replaces it between requests, and cached detections are dropped so every text is read under the new rules.

Changing a model's path or settings, or `template_cache` or `gate`, loads the models again. For a few seconds both sets are in memory, so leave room for twice the models' size.

With Docker, mount the policy's folder rather than the file itself: most editors save by replacing the file, and a container that mounts a single file keeps seeing the old one. The demo's `compose.yaml` mounts the one file, so there, restart qedact after an edit, or write the file in place.

### Who owns a finding

A finding is routed to the team that owns the code that logged it, so the fix lands with the people who can make it.
- **From CODEOWNERS:** `QEDACT_CODEOWNERS` names a CODEOWNERS file, read with GitHub's rules: gitignore-style patterns, and the last matching line wins. The first owner on the line is the team; all of them are the contact.
- **From the policy:** `[[owners.rules]]` entries name a `team`, an optional `contact`, and `paths` (CODEOWNERS patterns), `services` (`service.name` values) or both. They are checked after the CODEOWNERS file, and again the last match wins, so a policy rule can claim a service whatever the file says.
- **Paths:** the path is taken from the finding's code location (`qedact.source.code`). `[owners] code_roots = ["/srv/app/"]` strips build prefixes so paths match the repository. Locations longer than 1024 bytes are left unowned.
- **Where it shows:** findings carry `qedact.owner.team` and `qedact.owner.contact`, `qedact_findings_total` has a `team` label, and the dashboard groups by team. The alert in `deploy/grafana/alerting.yaml` fires once per team, and its notification policy routes on `qedact_owner_team`: point each route at that team's contact point.
- **Reloads:** both files are read again with the policy, so editing either changes routing without a restart.

```toml
[owners]
code_roots = ["/srv/app/"]

[[owners.rules]]
team = "labs"
contact = "#labs-oncall"
paths = ["clinic/labs/"]

[[owners.rules]]
team = "patient-portal"
services = ["patient-portal"]
```

The demo mounts `deploy/demo/CODEOWNERS`, which gives its three code folders to `@clinic/labs`, `@clinic/patients` and `@clinic/billing`.

### On Kubernetes

`deploy/helm/qedact` is a Helm chart, in one of two roles.
- **`role: gateway`** (the default): a Deployment of qedact behind a Service on 4317 and 4318, with an HPA, a PodDisruptionBudget, anti-affinity across nodes, and probes on `/healthz` and `/readyz`. Pods carry Prometheus scrape annotations, and `metrics.serviceMonitor.enabled` adds a ServiceMonitor. With `queue.type: disk` and `queue.disk.persistent: true` it becomes a StatefulSet with a volume per pod, so a restarted pod sends what it held; otherwise a disk queue uses an `emptyDir`, which survives a crash of the container but not of the pod.
- **`role: sidecar`:** qedact runs beside an app (`sidecar.app.*`) in each pod, and the app sends to `http://localhost:4318`.
- **Models:** `models.source` is `image` (an image built `FROM` qedact's with the models at `models.path`), `persistentVolumeClaim`, or `initContainer` (an image with `sh`, whose `models.initContainer.sourcePath` is copied into an `emptyDir`).
- **Policy and owners:** `policy.content` (or `policy.existingConfigMap`) and `policy.codeowners` become ConfigMaps mounted as folders, so edits reach qedact through its reload.
- **TLS and upstream:** `tls.secretName` serves both listeners over TLS from a `kubernetes.io/tls` Secret; `upstream.caConfigMap`, `upstream.clientCertificateSecret` and `upstream.headersSecret` set up an `https` upstream.
- **Locked down:** non-root (65534), a read-only root filesystem, every capability dropped, seccomp `RuntimeDefault`, no service account token, and a NetworkPolicy that admits OTLP and metrics and lets out only DNS and the upstream's ports.

The chart passes `helm lint`, and `helm template` renders for the gateway, sidecar, disk, persistent, TLS, PVC and init-container variants, every one valid under `kubeconform -strict`. It has not yet been installed on a live cluster.

```sh
helm install qedact deploy/helm/qedact \
  --set upstream.endpoint=http://otel-collector.observability:4318 \
  --set-file policy.content=apps/qedact/qedact.toml \
  --set models.source=persistentVolumeClaim --set models.persistentVolumeClaim.claimName=qedact-models
```

### Stopping

On SIGTERM or SIGINT, as Docker and Kubernetes send, qedact stops taking requests (503 with `Connection: close`, or UNAVAILABLE, and `/readyz` fails), finishes those in flight, pushes its metrics once more, and sends what's in the queue. It exits 0 once that's done or `QEDACT_SHUTDOWN_TIMEOUT` (10 s) passes, logging what was left. A second signal exits at once. Give the orchestrator a longer grace period than the timeout; `compose.yaml` gives 15 s. With a disk queue, what wasn't sent by then stays on disk for the next start.

The image is `FROM scratch` and runs as user 65534 with no shell, so it suits a read-only root filesystem; the disk queue's folder is created owned by that user.

### Settings

| Variable | Default | What it sets |
|---|---|---|
| `QEDACT_UPSTREAM` | required | where redacted telemetry goes, as `http(s)://host:4318` |
| `QEDACT_UPSTREAM_HEADERS` | none | headers for the upstream, as `k=v,k=v` |
| `QEDACT_CA_FILE` | the image's bundle | PEM roots for an `https://` upstream |
| `QEDACT_UPSTREAM_CERT`, `QEDACT_UPSTREAM_KEY` | none | a client certificate for an upstream that asks (mTLS) |
| `QEDACT_TIMEOUT` | 30 | seconds to wait for the upstream |
| `QEDACT_TLS_CERT`, `QEDACT_TLS_KEY` | none | serve both listeners over TLS 1.3 |
| `QEDACT_LISTEN` | `0.0.0.0:4318` | OTLP/HTTP |
| `QEDACT_GRPC_LISTEN` | `0.0.0.0:4317` | OTLP/gRPC, or `off` |
| `QEDACT_HEALTH_LISTEN` | `127.0.0.1:13133` | plain HTTP for `/healthz`, `/readyz` and `/metrics` |
| `QEDACT_THREADS`, `QEDACT_GRPC_CONNECTIONS` | 16, 64 | connections served at once |
| `QEDACT_MAX_BODY_MIB` | 64 | the largest request, after decompression |
| `QEDACT_POLICY` | `/etc/qedact/qedact.toml` | the policy file |
| `QEDACT_POLICY_RELOAD` | 10 | seconds between checks of the policy file, or `off` |
| `QEDACT_MODELS` | `/models` | the folder the policy's model paths are in |
| `QEDACT_CACHE` | 100000 | texts whose detections are kept |
| `QEDACT_MODE` | `redact` | `redact`, or `flag` to report and forward unchanged |
| `QEDACT_NO_FINDING_LOGS` | unset | set to send no findings upstream |
| `QEDACT_QUEUE` | `memory` | `memory`, `disk` to keep the queue on disk across crashes, or `off` to wait for the upstream before answering |
| `QEDACT_QUEUE_DIR` | `/var/lib/qedact/queue` | the folder a disk queue keeps its requests in |
| `QEDACT_QUEUE_SIZE`, `QEDACT_QUEUE_MAX_MIB` | 1000, 1024 | the most requests, and gzipped MiB, the queue holds |
| `QEDACT_QUEUE_CONSUMERS` | 10 | sends from the queue at once |
| `QEDACT_CODEOWNERS` | none | a CODEOWNERS file whose owners findings are routed to |
| `QEDACT_RETRY_INITIAL`, `QEDACT_RETRY_MAX_INTERVAL` | 5, 30 | seconds before the first retry, and the longest wait between retries |
| `QEDACT_RETRY_MAX_ELAPSED` | 300 | seconds after which a request is dropped, or `off` |
| `QEDACT_METRICS_INTERVAL` | 15 | seconds between metric pushes upstream, or `off` |
| `QEDACT_SHUTDOWN_TIMEOUT` | 10 | seconds to drain on SIGTERM |

Seconds may be fractional, as `0.5`.

## What it doesn't do

- **It misses PHI.** On the evaluation's held-out set, 1.9% of labeled values aren't wholly redacted; see [how much it catches](#how-much-it-catches). NER models miss some names, especially lone surnames, lowercase fragments and names inside file names. Patterns miss identifiers with unexpected shapes when no key names them. Measure it on your own data: label samples of your telemetry the way `tools/eval` does.
- **It can redact things that aren't PHI.** Examples are a product named after a person, or a number that looks like an MRN. Flag mode exists to find these before enforcing. Strict mode redacts far more: most free text. It also lets short integers through as safe, so a four-digit PO box or house number can leak.
- **What it learns from templates can be fooled by repetition.** A value that never changes within a template, such as one patient's name in a heartbeat logged every minute, becomes part of the template's static part. The detectors still read it, but strict mode no longer redacts it as unverified, and slot evidence can't see it.
- **Its queue is in memory.** What it holds when qedact crashes or is killed is lost; see [when the upstream is down](#when-the-upstream-is-down).
- **It doesn't scan everything.**
  - Numbers aren't scanned. An MRN logged as an integer is caught only by key rules.
  - Bytes that aren't UTF-8 text aren't scanned.
  - In attribute keys, only unambiguous kinds such as emails, SSNs and MRNs are redacted.
- **Its protocols have limits.**
  - gRPC: unary Export calls only, with gzip as the only encoding; zstd and snappy are refused.
  - TLS: version 1.3 only, without session resumption or revocation checks (OCSP, CRLs). Certificates with name constraints are refused. The listener can't ask for client certificates.
  - The TLS code is new and hasn't had a third-party audit. It has had one review, with fuzzing and timing tests; see [TLS security review](#tls-security-review). Rattle has no AES-NI, so ChaCha20-Poly1305 is preferred. For an internet-facing endpoint, put an audited TLS proxy in front.
- **Its ports differ from Presidio in small ways**, each noted in its crate:
  - Texts over 510 tokens are read in overlapping windows, where transformers truncates or chunks.
  - Case folding in the regex engine is ASCII-only.
  - Context lemmas are approximated without spaCy's tagger.
- **No images or files.** CSAM detection, if it's needed later, is a different problem:
  - Detection works by hash-matching against known material, for example PhotoDNA or Thorn's Safer, under agreements with organizations such as NCMEC.
  - It comes with legal reporting duties.
  - It applies to uploads and attachments, not telemetry.

  qedact's detector is the place a plug-in would go, but that would need its own design and legal review.

## TLS security review

`libs/tls` and `libs/crypto` were reviewed on 2026-12-21 by an AI agent, not a security firm. This narrows the "unaudited" caveat but doesn't remove it.

**What was checked:**
- The handshake against RFC 8446: message order, HelloRetryRequest, downgrade sentinels, the transcript, CertificateVerify and Finished, key changes at record boundaries, KeyUpdate, padding and content types, record sizes, alerts and truncation.
- Path validation against RFC 5280 (CA flags, path lengths, key usage, extended key usage, validity, critical extensions, name constraints) and name matching against RFC 6125 and 9525 (wildcards, IP addresses).
- Signatures and key exchange against RFC 8017, 7748 and 8032: PSS parameters, ECDSA ranges and point checks, canonical Ed25519 encodings and s < L, the all-zero X25519 secret.
- The random generator: seeding, reseeding and forking.

**What was found and fixed**, each with a regression test:

| Severity | Finding | Fix |
|---|---|---|
| High | A HelloRetryRequest cookie too large to echo back tripped an assertion and aborted the client. Anyone on the path could send it, before the server is authenticated. | Cookies over 16 KiB are refused with illegal_parameter. |
| High | An RSA-PSS salt length near 2^64 in a certificate's signature parameters overflowed and aborted the client. Any server could send one. | Checked arithmetic in PSS verification, and salts over 1024 bytes are refused. |
| Medium | A chain of certificates that issue each other made path building exponential, so a server could stall a client. | At most 100 signature checks per chain. |
| Low | EncryptedExtensions could carry extensions the client never offered. | Refused with unsupported_extension. |
| Low | A malformed HelloRetryRequest cookie was sent back empty instead of being refused. | decode_error. |
| Low | A server accepted change_cipher_spec before any ClientHello. | unexpected_message. |
| Low | PSS and RSA key parameters were read loosely, allowing trailing data. | Read strictly. |
| Low | After a fork, a child process would repeat its parent's random numbers. Nothing in qedact forks. | The generator reseeds when the process id changes. |
| Low | Over-long host names and ALPN protocols from configuration aborted the process. | Configuration errors. |
| Hardening | Keys stayed in freed memory. | Traffic secrets, the key schedule, key shares, AEAD keys and signing keys are zeroed on drop. This is best effort: the compiler may keep copies, and intermediate values aren't covered. |

**How it was tested:**
- **Fuzzing.** A seeded mutation fuzzer in `libs/tls`'s tests mutates ClientHellos, ServerHellos, the encrypted server flight (both before and after it's signed), post-handshake records, X.509 chains and PEM keys. Three campaigns, about 17 minutes and 57 million cases in all, found no panic, hang or slow case; the slowest case took 78 ms. Each unit-test run repeats 480 cases. To run longer, set `QEDACT_FUZZ_SECONDS_PER_TARGET` and `QEDACT_FUZZ_SEED`.
- **Timing.** `bazel run //libs/crypto:timing` is a dudect-style test. It compares a fixed secret against random ones for each secret-dependent primitive. At 10× scale on a loaded 32-core machine, every primitive stayed under |t| = 4.5, the level below which no leak is detected:
  - AES-GCM, ChaCha20-Poly1305 and tag comparison;
  - HMAC;
  - X25519;
  - P-256 scalar multiplication, ECDH and ECDSA signing;
  - Ed25519 signing.

  This is statistical evidence on one machine and one build, not proof. The comparison of short byte strings is near the timer's resolution.
- **Interoperability with OpenSSL 3.5.5:**
  - every suite and group, in both directions;
  - HelloRetryRequest both ways;
  - KeyUpdate;
  - record padding and 512-byte fragments;
  - without middlebox compatibility;
  - optional and required client certificates.
- **Malformed input:** malformed first flights each get the right alert.
- **Real sites:** fetches from Google, Cloudflare and example.com over all three suites.
- **Not run:** tlsfuzzer.

**What remains:**
- **No third-party audit.**
- **No AES-NI.** AES is bitsliced, so it is constant time but slow, and ChaCha20-Poly1305 is preferred.
- **Constant time is only evidenced, not proved:**
  - the timing tests;
  - branch-free code;
  - nothing that checks the compiled code.
- **The listener can't ask for client certificates.**
- **No revocation checks:** no OCSP or CRLs.
- **No name constraints:** certificates with them are refused.
- **No session resumption.**
- **Plaintext alerts during the handshake.** A plaintext alert after keys are in use is accepted, and can only end the handshake.

## Layout

The code is grouped by what it does. Every folder with a `BUILD.bazel` is one Rattle crate.

```
qedact/          the service: takes OTLP, redacts, forwards, reports findings
  qedact.toml      the policy
  redaction/       one request's texts, their redaction and its findings, shared with loadtest
detect/          what finds PHI
  patterns/        Presidio's recognizers, ported
  ner/             BERT inference for the models
  train/           fine-tuning them: backpropagation, AdamW, checkpoints
  regex/           the regex engine the patterns and the policy use
  splice/          the proved merge and redaction step
  engine/          detection as the service runs it: policy, recognizers, models, merge
io/              reading and writing
  otlp/            OTLP's schema, walked and rewritten on the wire; OTLP/JSON
  wire/            the proved protobuf wire format
  http/            HTTP/1.1 server and client, plain or TLS
  http2/ grpc/     HTTP/2 (h2c or TLS) and unary gRPC, for OTLP/gRPC
  tls/             TLS 1.3 client and server, X.509; tls/frame is its proved framing
  crypto/          SHA-2, HMAC/HKDF, AES-GCM, ChaCha20-Poly1305, X25519, Ed25519, P-256/384, RSA
  gzip/ json/ toml/ hex/ base64/
  settings/        environment settings, shared by qedact and the tools
tools/            the test harness
  generator/       sends a clinic's telemetry with synthetic PHI
  leakcheck/       searches the backend for anything that leaked
  synth/           the synthetic patients both of those share, and OTLP value builders
  eval/            a labeled, held-out corpus and scorer: leak rate, false alarms
  loadtest/        realistic traffic, against the engine or a running qedact
  compare/         Presidio, Philter, scrubadub, GLiNER and the Collector on the same corpus
  trainset/        synthetic labeled telemetry to fine-tune on, disjoint from eval's
  random/          the seeded SplitMix64 every demo tool draws from
  cli/             flag parsing, settings and failure for the demo tools
deploy/grafana/  the dashboard, and the alert routed by owning team
deploy/helm/     the Helm chart, as a gateway or a sidecar
deploy/demo/     the demo's CODEOWNERS
scripts/         build, fetch and train the models, run the leak check and the comparison, build Rattle
compose.yaml     the demo stack
third_party/rattle/   the Rattle compiler, a submodule
tools/editors/         Rattle support for Neovim (scripts/install-nvim.sh)
```

A crate's code is in `src/`; the service's is at the top of `qedact/`. Where a crate is proved, its specs are in `specs/` and its proofs in `proofs/`.

## Development

For Neovim with LazyVim, `scripts/install-nvim.sh` builds tree-sitter parsers for Rattle and AnTT into Neovim's site folder, links `antt` for its language server once the Rattle build has made it, and links `tools/editors/nvim/rattle.lua` into the LazyVim plugins. It needs `tree-sitter` 0.25 or later, Node and a C compiler; run it again to update. AnTT's language server reads the nearest `antt-project.json`, so a crate's `proofs/` resolve their imports only where one is present.

```sh
bazel test //...                  # every crate's tests; building them checks the proofs
bazel build //apps/qedact         # the service, at O3
bazel test //detect/ner:tests --test_env=NER_MODELS=$PWD/models   # also against the real models
./scripts/build.sh && docker compose up -d qedact                 # rebuild and restart the service
```
