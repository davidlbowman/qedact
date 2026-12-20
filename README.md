# QEDact

**Find and redact PHI and PII that gets logged by accident.**

QEDact is a service in an OpenTelemetry pipeline. It scans every trace, log and metric for protected health information (PHI) and other personal information (PII), redacts what it finds, and flags where it came from, so the code that logged it can be fixed. It doesn't need to know the data beforehand. Detection is done by [Presidio](https://github.com/data-privacy-stack/presidio), the standard open-source detector, running two NER models alongside pattern and checksum recognizers. qedact itself is a small Rust service that connects Presidio to the pipeline.

> **Status: working demo.** Detection is statistical, so it can't promise to catch everything. QEDact is one layer of defense, not the only thing between real PHI and a backend; see [what it doesn't do](#what-it-doesnt-do). Its demo uses synthetic data only. Never point it at real patient data without your own testing and review.

## How it works

```
app (OTel SDK) ──▶ OTel Collector ──▶ qedact ──▶ backend
                                       │
                                       └──▶ Presidio (detection; no network access)
```

For each request, qedact:

1. **Decodes the OTLP protobuf** and visits every string an app could have put PHI in. That covers resource, scope, span, event, link, log and metric attributes, at any nesting depth, plus span names, status messages, log bodies, event names, and metric names and descriptions.
2. **Takes JSON apart.** A string with JSON in it, such as `loaded patient {"name": ...}`, is parsed, and each value is scanned on its own. A JSON dump scanned as one text confuses the models.
3. **Redacts values under sensitive keys whole**, without asking Presidio. These are keys like `patient.*`, `*.mrn`, `*.ssn`, `dob`, `*email*`, `enduser.*`, `client.address`, and headers like `authorization` and `x-*`. Their names say what they carry, and a bare `48291337` can't be recognized as an MRN without them.
4. **Sends every other string to Presidio** in batches, and caches the answers.
5. **Replaces each detection with its type**, as in `lab results ready for <PERSON> (<MEDICAL_RECORD_NUMBER>)`, and forwards the request.
6. **Reports a finding for each kind of identifier in each field.** A finding is a log record of the service `qedact`, linked to the trace it came from. It never contains the value.

It **fails closed**. If Presidio can't be reached, qedact answers 503 and forwards nothing. The Collector keeps the data and retries, and it goes through once detection is back.

### Detection

Presidio runs three kinds of recognizer:

- **Two NER models** for names, places and dates in free text. Each one catches names the other misses.
  - [Stanford's clinical de-identification model](https://huggingface.co/StanfordAIMI/stanford-deidentifier-base) was trained on radiology reports. It's the one Presidio's own config recommends.
  - [`dslim/bert-base-NER`](https://huggingface.co/dslim/bert-base-NER) is a general model, trained on news.
- **Pattern and checksum recognizers** for emails, phone numbers, SSNs and ITINs, credit cards, IBANs, IP addresses, URLs, dates, and US passport, driver's license and bank numbers.
- **US healthcare recognizers**, which Presidio ships turned off: Medicare beneficiary IDs, health plan member IDs, claim, prescription, prior authorization and referral numbers, and medical licenses. qedact also adds two of its own:
  - **MRNs.** These have no standard shape, so this recognizer is site-specific; edit it to match yours.
  - **ZIP codes**, after a state or near words like "zip".

The setup is in `deploy/presidio/`. `deploy/qedact.toml` sets three things:
- which keys are redacted whole, and which are left alone (only identity the deployment sets, like `service.name`);
- the score thresholds;
- which detections are ignored. By default these are organizations, which aren't among HIPAA's identifiers and are the models' most common false positive.

### Flagging

Findings go to the same backend as the data, as logs of the service `qedact`. Each finding has these attributes:
- `qedact.entity`, `qedact.field` and `qedact.detector`;
- `qedact.source.service`, and `qedact.count`.

Each is also linked to the trace and span it came from.

- **The Grafana dashboard** *qedact: PHI and PII in telemetry* shows:
  - redactions by kind over time;
  - a table of the service and field each one came from;
  - the findings themselves, each linked to its trace.

  Fix the table's rows at the source. Redaction is the safety net.
- **The alert** *PHI or PII found in telemetry* fires when anything is redacted. Add a contact point to send it somewhere.
- **qedact's own stdout** gets each finding too, as a JSON line.

**Flag mode** (`QEDACT_MODE=flag`) reports findings and forwards the data unchanged. Use it to try a policy on a service before turning redaction on.

## Try it

You need Docker. The first build downloads the models and takes a few minutes.

```sh
docker compose up -d --build      # Grafana at http://localhost:3000
./scripts/leakcheck.sh            # one run through qedact, then a search for its PHI
HOSTILE=1 ./scripts/leakcheck.sh  # also send hand-made protobuf that hides PHI
QEDACT_MODE=flag ./scripts/leakcheck.sh   # flag mode: everything is reported, nothing redacted
```

If ports 3000 or 4318 are taken, set `GRAFANA_PORT` and `QEDACT_PORT`. Then open the qedact dashboard in Grafana.

**The generator** sends a clinic's traces and logs with synthetic PHI. It's logged the ways PHI really gets logged by accident:
- interpolated into log messages and errors, and dumped as JSON;
- in SQL text and URLs;
- in span names and status messages;
- in attributes, including nested maps and arrays.

Each run's patients are a pure function of its run id. Names come from fixed lists, phone numbers from the fictional 555-01xx range, emails from `example.org`, and IP addresses from documentation ranges.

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

qedact's findings for this run, by entity:
     20  DATE_TIME
     30  MEDICAL_RECORD_NUMBER
     35  PERSON
     60  SENSITIVE_KEY
     ...

PASS: data arrived and no planted PHI reached the backend
```

**The hostile tricks** are valid OTLP built to hide PHI from a proxy that reads it naively. All five are caught. qedact decodes protobuf as the Collector does, so:
- unknown fields are dropped;
- a duplicated field resolves to its last copy;
- a value 32 maps deep is still scanned.

Nesting is bounded by a check that doesn't recurse, so a nesting bomb is refused rather than overflowing the stack.

## Running it for real

- **Put qedact between two Collectors.** Apps send to the first Collector, which batches and retries into qedact. qedact forwards to a second Collector, which handles TLS, authentication and export to the vendor.
  - `QEDACT_UPSTREAM` is where qedact forwards to.
  - `QEDACT_UPSTREAM_HEADERS` adds headers such as an API key.
- **Narrow the network paths.** Apps and the first Collector reach only qedact. Presidio reaches nothing. Only qedact reaches the egress. `compose.yaml` does this with three networks.
- **No fallback route.** Apps send only to the first Collector, with no route around qedact. If qedact or Presidio is down, telemetry queues and then drops rather than leaking.
- **Size Presidio for your volume.**
  - On CPU, with both models, each new text takes about 100 ms. The cache absorbs repeated text, such as span names and templated messages.
  - Give Presidio more `WORKERS`, run several replicas, or use a GPU (`deploy/presidio/Dockerfile`).
- **Start in flag mode,** check the findings for false positives, adjust `qedact.toml` and the MRN recognizer, then switch to `redact`.
- **Keep the backend under a BAA** and treat it as a PHI system anyway. Redaction reduces exposure, but it isn't a guarantee.

## What it doesn't do

- **It can miss PHI.** NER models miss some names, especially unusual ones, names in short fragments, and names in languages other than English. Patterns miss identifiers with unexpected shapes. Measure it on your own data: point the leak checker's approach at samples of your telemetry.
- **It can redact things that aren't PHI.** Examples are a product named after a person, or a number that looks like an MRN. Flag mode exists to find these before enforcing.
- **It doesn't scan everything.**
  - Numbers aren't scanned. An MRN logged as an integer is caught only by key rules.
  - Bytes that aren't UTF-8 text aren't scanned.
  - In attribute keys, only unambiguous kinds such as emails, SSNs and MRNs are redacted.
- **No OTLP/JSON or gRPC into qedact.** The Collector in front converts both to protobuf over HTTP.
- **No images or files.** CSAM detection, if it's needed later, is a different problem:
  - Detection works by hash-matching against known material, for example PhotoDNA or Thorn's Safer, under agreements with organizations such as NCMEC.
  - It comes with legal reporting duties.
  - It applies to uploads and attachments, not telemetry.

  qedact's detector is the place a plug-in would go, but that would need its own design and legal review.

## Layout

- `qedact/`: the service, in Rust
- `tools/`: `generator`, `leakcheck`, and `synth`, the synthetic patients they share
- `deploy/`:
  - `presidio/`: Presidio's image, models and recognizers
  - `qedact.toml`: the policy
  - `collector.yaml`: the Collector in front
  - `grafana/`: the dashboard and alert
- `compose.yaml`: the demo stack
- `rattle/`: an earlier approach, paused. It was a redaction proxy proven correct in [Rattle](https://github.com/anthropics/rattle), with a verified `traceparent` parser and protobuf wire format. Its guarantee was "only allowlisted data leaves", which can't find PHI it wasn't told about, so detection replaced it. `scripts/build-rattle.sh` and `editors/` support it.

## Development

```sh
cargo test                        # unit tests: policy, detection merging, JSON, nesting
cargo clippy --all-targets
docker compose up -d --build qedact   # rebuild and restart the service
```
