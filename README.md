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

It **fails closed**. A request it can't read gets a 400, or INVALID_ARGUMENT over gRPC. If the upstream is down, it answers 503 with `Retry-After`, or UNAVAILABLE, which SDKs retry. Either way, nothing unscanned is forwarded.

### Detection

**Two BERT NER models** find names, places and dates in free text. Each one catches names the other misses.
- [Stanford's clinical de-identification model](https://huggingface.co/StanfordAIMI/stanford-deidentifier-base) was trained on radiology reports. It's the one Presidio's own config recommends.
- [`dslim/bert-base-NER`](https://huggingface.co/dslim/bert-base-NER) is a general model, trained on news.

`detect/ner` runs them. It has the WordPiece tokenizer, the encoder on AVX2, Hugging Face's aggregation, and the spaCy token boundaries Presidio uses.
- On 394 test texts its tokens match transformers exactly. At full precision (`f32`), its scores are within 1e-5.
- By default its dense layers use 16-bit integers, which is faster. Entities still match transformers on 98.7% of the texts, and the evaluation's leak rate is unchanged.
- A log line takes about 3 ms of model time in a batch of 32.

**The models read each kind of line once.** Telemetry repeats a few hundred log lines and span names with different ids in them. So qedact swaps each text's digit runs, hex ids and UUIDs for a mark, which gives its *template*. A template the models have read reuses that reading, with its hits moved to where the text's own ids fall. The pattern recognizers still read every text in full.
- On realistic synthetic traffic, about 1 lettered text in 50 reaches the models.
- Concurrent requests share one model batch.
- Throughput end to end rose 28–43×: from about 270 to 7,600–12,700 texts a second on 32 cores. Median latency fell from 1.3 s to 47 ms.
- `demo/loadtest` measures this, against the engine or a running qedact.

**Presidio's recognizers** are ported to `detect/patterns`:
- emails, checked against the Public Suffix List;
- phone numbers, by a port of libphonenumber's matcher;
- SSNs and ITINs, credit cards (Luhn), IBANs (mod 97), IP and MAC addresses, URLs, UUIDs, dates and crypto addresses;
- US passport, driver's license and bank numbers;
- the US healthcare recognizers that Presidio ships turned off:
  - Medicare beneficiary IDs and health plan member IDs;
  - claim, prescription, prior authorization and referral numbers;
  - medical licenses (DEA checksum);
- two of qedact's own:
  - **MRNs.** These have no standard shape, so this recognizer is site-specific; edit it to match yours.
  - **ZIP codes**, after a state or near words like "zip".

Context words raise scores, as Presidio's enhancer does. The port was compared with Presidio on 26,000 synthetic lines:
- All 85,313 hits match Presidio's spans and entities.
- Four scores differ, all for one word.
- The port runs about 180 times faster.

**The regex engine**, `detect/regex`, is linear-time. A lazy DFA finds where a match can start, and a Pike VM finds its bounds. A pattern like `(a+)+$` can't stall it.

**The policy**, `qedact/qedact.toml`, decides what is scanned and what counts. Every string in every trace, log and metric is scanned unless the policy says otherwise.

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
- `[detect.entity_thresholds]`: per-entity thresholds. `URL = 0.6`, because a dotted name like `clinic.lab_results` scores 0.5 as a URL, and a URL with a scheme 0.6.
- `[detect.keys] entities`: attribute keys are scanned only for kinds with an unambiguous shape, like emails and SSNs. A name model's guess would rename the attribute, and keys rarely hold PHI.
- `[[detect.models]]`: the name models, which find what has no fixed shape: names, places, and loosely written dates and ids. Each catches names the other misses.
  - `path` is inside `QEDACT_MODELS`; `labels` maps the model's labels to entities; `low_scores` scales down labels the model over-uses, as Presidio does for the Stanford model's `ID`.
  - `precision` is `"int16"`, the default, which rounds the dense layers to 16-bit integers and is faster, or `"f32"`, exactly as trained.
  - The shipped models are Stanford's clinical de-identification model, trained on radiology reports, and a general model trained on news, for names in prose that isn't clinical.

### How much it catches

`demo/eval` holds 3,000 labeled synthetic texts written apart from the demo's generator, a third of them telemetry with no PHI. On its held-out test set:

| | |
|---|---|
| Labeled values that leak (not wholly redacted) | **11.9%**: 7.0% missed, 4.9% partly covered |
| Of names | 9.8% |
| Of phone numbers, emails, SSNs, IPs, ZIP codes, cards | under 1% |
| Of locations | 24%, all partial: a street number or suite left behind |
| Of MRNs and member ids in unusual shapes | 25–45% |
| False alarms | 555 per 1,000 texts, 206 of them event timestamps |

The weak spots are:
- names in non-Latin scripts;
- identifiers whose shape the recognizers don't know, even after a key like `mrn=`;
- usernames in paths;
- street numbers.

Run `bazel run //demo/eval:eval -- --policy … --compare demo/eval/baseline-test.json` to see what a change does.

### What is proved

Rattle checks proofs as part of the build, so a build that succeeds has proved these:

- **`detect/splice`: merging and redacting.**
  - **Merging:** of detections sorted by start, every one lies inside one of the merged spans. So everything detected is redacted, however detections overlap.
  - **Redacting** gives exactly the spec's text: what lies between pieces is copied, and each piece is replaced by its label.
    - It needs the pieces in order and inside the text.
    - `fits` checks that, and qedact runs it before every redaction.

  Planting a bug in the code or in the spec makes the build fail.
- **`io/wire`: the protobuf wire format.**
  - Varints and fields are read and written correctly, with round-trip proofs.
  - Every offset read lies inside its input.
- **gzip's compression** is Rattle's verified zlib. `io/gzip` adds the header, CRC and size checks around it.
- **`io/tls/frame`: TLS's byte framing.** The readers for records, handshake messages, length-prefixed vectors and DER elements never fail to return. Each gives exactly its spec, and each part it finds lies inside its parent. All of TLS's parsing goes through them.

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

**Flag mode** (`QEDACT_MODE=flag`) reports findings and forwards the data unchanged. Use it to try a policy on a service before turning redaction on.

## Try it

You need Docker, Bazel (`bazelisk`), and the Rattle compiler, built once by `scripts/build-rattle.sh`. Its first build takes 4–6 hours and 32 GiB of memory; later runs rebuild from the compiler already built. Rattle's bootstrap needs GNU coreutils: on Ubuntu 25.10 and later, which default to uutils, the script puts GNU's on `PATH` from the `gnu-coreutils` package.

`scripts/build.sh` copies the host's CA bundle into the image, as the roots an `https://` upstream is checked against; set `CA_BUNDLE` to use another.

```sh
./scripts/fetch-models.sh         # the two models, about 830 MB, checked by sha256
./scripts/build.sh                # build and prove everything, then the image
docker compose up -d              # Grafana at http://localhost:3000
./scripts/leakcheck.sh            # one run through qedact, then a search for its PHI
HOSTILE=1 ./scripts/leakcheck.sh  # also send hand-made protobuf that hides PHI
QEDACT_MODE=flag ./scripts/leakcheck.sh   # flag mode: everything is reported, nothing redacted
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

- **Point apps at qedact directly, or at a Collector in front of it.** qedact takes gRPC and HTTP, protobuf or JSON, so SDKs need no Collector. A Collector in front helps with batching and retries.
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

## What it doesn't do

- **It misses PHI.** On the evaluation's held-out set, 11.9% of labeled values aren't wholly redacted; see [how much it catches](#how-much-it-catches). NER models miss some names, especially in non-Latin scripts, lone surnames and lowercase fragments. Patterns miss identifiers with unexpected shapes. Measure it on your own data: label samples of your telemetry the way `demo/eval` does.
- **It can redact things that aren't PHI.** Examples are a product named after a person, or a number that looks like an MRN. Flag mode exists to find these before enforcing.
- **It doesn't scan everything.**
  - Numbers aren't scanned. An MRN logged as an integer is caught only by key rules.
  - Bytes that aren't UTF-8 text aren't scanned.
  - In attribute keys, only unambiguous kinds such as emails, SSNs and MRNs are redacted.
- **Its protocols have limits.**
  - gRPC: unary Export calls only, with gzip as the only encoding; zstd and snappy are refused.
  - TLS: version 1.3 only, without session resumption or revocation checks (OCSP, CRLs). Certificates with name constraints are refused. The listener can't ask for client certificates.
  - The TLS code is new and hasn't been audited. It is tested against the RFC vectors, Wycheproof and OpenSSL, and written to be constant time where secrets are involved, but that hasn't been measured. Rattle has no AES-NI, so ChaCha20-Poly1305 is preferred. For an internet-facing endpoint, put an audited TLS proxy in front until it has had a review.
- **Its ports differ from Presidio in small ways**, each noted in its crate:
  - Texts over 510 tokens are read in overlapping windows, where transformers truncates or chunks.
  - Case folding in the regex engine is ASCII-only.
  - Context lemmas are approximated without spaCy's tagger.
- **No images or files.** CSAM detection, if it's needed later, is a different problem:
  - Detection works by hash-matching against known material, for example PhotoDNA or Thorn's Safer, under agreements with organizations such as NCMEC.
  - It comes with legal reporting duties.
  - It applies to uploads and attachments, not telemetry.

  qedact's detector is the place a plug-in would go, but that would need its own design and legal review.

## Layout

The code is grouped by what it does. Every folder with a `BUILD.bazel` is one Rattle crate.

```
qedact/          the service: takes OTLP, redacts, forwards, reports findings
  qedact.toml      the policy
  redaction/       one request's texts, their redaction and its findings, shared with loadtest
detect/          what finds PHI
  patterns/        Presidio's recognizers, ported
  ner/             BERT inference for the two models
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
  gzip/ json/ toml/
demo/            the test harness
  generator/       sends a clinic's telemetry with synthetic PHI
  leakcheck/       searches the backend for anything that leaked
  synth/           the synthetic patients both of those share, and OTLP value builders
  eval/            a labeled, held-out corpus and scorer: leak rate, false alarms
  loadtest/        realistic traffic, against the engine or a running qedact
  random/          the seeded SplitMix64 every demo tool draws from
  cli/             flag parsing, settings and failure for the demo tools
deploy/grafana/  the dashboard and alert
scripts/         build, fetch the models, run the leak check, build Rattle
compose.yaml     the demo stack
third_party/rattle/   the Rattle compiler, a submodule
editors/         Rattle support for Neovim (scripts/install-nvim.sh)
```

A crate's code is in `src/`; the service's is at the top of `qedact/`. Where a crate is proved, its specs are in `specs/` and its proofs in `proofs/`.

## Development

For Neovim with LazyVim, `scripts/install-nvim.sh` builds tree-sitter parsers for Rattle and AnTT into Neovim's site folder, links `antt` for its language server once the Rattle build has made it, and links `editors/nvim/rattle.lua` into the LazyVim plugins. It needs `tree-sitter` 0.25 or later, Node and a C compiler; run it again to update. AnTT's language server reads the nearest `antt-project.json`, so a crate's `proofs/` resolve their imports only where one is present.

```sh
bazel test //...                  # every crate's tests; building them checks the proofs
bazel build //qedact              # the service, at O3
bazel test //detect/ner:tests --test_env=NER_MODELS=$PWD/models   # also against the real models
./scripts/build.sh && docker compose up -d qedact                 # rebuild and restart the service
```
