# Architecture

```
app (OTel SDK) ──OTLP: gRPC, HTTP protobuf or HTTP JSON; TLS optional──▶ qedact ──OTLP/HTTP(S)──▶ backend (LGTM in the demo)
                                │
                                └── findings, as logs of the service `qedact`, to the same backend
```

qedact is one detection service with adapters for its inputs. Each adapter speaks one protocol; everything that decides what is PHI and what happens to it is shared.

```
apps/qedact          reads the settings, loads the policy and models, starts the adapters
  │
  ├── adapters/otlp      OTLP in (gRPC, HTTP protobuf or JSON), redacted OTLP out, queue and retries
  ├── adapters/prompts   a JSON request to an AI provider in, stand-ins out to it, the reply restored
  │     └── formats/openrouter   one API's description: chat completions
  ├── adapters/json      any JSON or text in, the same redacted and its findings in the answer
  ├── adapters/clickhouse    INSERTs over HTTP, redacted and forwarded to ClickHouse
  │
  └── core/
        service            the running service: mode, health, metrics, findings reports, policy reloads, draining
        detection          the policy and models in use, swapped whole on reload, and who owns each finding
        findings           what a finding is, how hits add up to findings, and findings as OTLP logs
        telemetry          qedact's own logs, metrics registry and identity
```

`detect/` does the detecting and the proved redaction, and knows nothing of protocols. `libs/` holds the protocols and formats any adapter can use.

## Where things are

Each top-level folder answers one question: what runs, what plugs in, what is shared, and what is tooling. Every folder with a `BUILD.bazel` is one Rattle crate.

```
apps/playground/      a local page to paste text into and see what gets redacted
apps/qedact/          the service binary: settings, startup, and the adapters it runs
  qedact.toml           the policy
adapters/             one per kind of input
  otlp/                 OTLP in and out: the handlers, the sending queue, retries, the upstream
    redaction/            one request's texts, their redaction and its findings, shared with the tools
  prompts/              an inline proxy in front of an AI provider, with stand-ins
    format/               what the proxy has to be told about a provider's API
    formats/openrouter/   that description for OpenRouter-style chat completions
    formats/example/      a small made-up API, for the tests and the guide
    redaction/            a request's texts, their stand-ins, and the reply put back
    request_texts/        the proved walk over a request's texts, and their rewriting
    stand_ins/            the proved naming of stand-ins and their restoring
    testing/              what a format's tests share
  json/                 the JSON scan API
    redaction/            any JSON document's texts, their redaction and its findings
  clickhouse/           the proxy for INSERTs: statements, settings, rows, column types
  example/              a small adapter for plain-text notes, for the tests and the guide
core/                 shared by every adapter
  service/              the running service: mode, health, metrics, findings reports, reloads, draining
    testing/              what an adapter's tests share
  detection/            the policy and models in use, reloaded whole
  findings/             findings, their owners, and findings as OTLP logs
  telemetry/            qedact's own logs, metrics registry and identity
detect/               what finds PHI
  engine/               detection as the service runs it: policy, recognizers, models, merge
  patterns/             Presidio's recognizers, ported
  ner/                  BERT inference for the models
  regex/                the regex engine the patterns and the policy use
  splice/               the proved merge and redaction step
libs/                 protocols and formats
  otlp/                 OTLP's schema, walked and rewritten on the wire; OTLP/JSON; builders
  protobuf/             the proved protobuf wire format
  http/                 HTTP/1.1 server and client, plain or TLS
  http2/ grpc/          HTTP/2 (h2c or TLS) and unary gRPC, for OTLP/gRPC
  tls/                  TLS 1.3 client and server, X.509; tls/frame is its proved framing
  crypto/               SHA-2, HMAC/HKDF, AES-GCM, ChaCha20-Poly1305, X25519, Ed25519, P-256/384, RSA
  gzip/ json/ toml/ hex/ base64/
  settings/             environment settings, shared by the service and the tools
tools/                everything that tests, measures or trains it
  generator/            sends a clinic's telemetry with synthetic PHI
  leakcheck/            searches the backend for anything that leaked
  clickhousecheck/      sends rows through the ClickHouse adapter and searches the table for what leaked
  leaks/                finding planted values in what arrived
  synth/                the synthetic patients both of those share, and OTLP value builders
  eval/                 a labeled, held-out corpus and scorer: leak rate, false alarms
  loadtest/             realistic traffic, against the engine or a running qedact
  compare/              Presidio, Philter, scrubadub, GLiNER and the Collector on the same corpus
  train/                fine-tuning the models: backpropagation, AdamW, checkpoints
  trainset/             synthetic labeled telemetry to fine-tune on, disjoint from eval's
  random/               the seeded SplitMix64 every tool draws from
  cli/                  flag parsing, settings and failure for the tools
deploy/               how it ships
  Dockerfile            the image, FROM scratch
  helm/                 the Helm chart, as a gateway or a sidecar
  grafana/              the dashboard, and the alert routed by owning team
  demo/                 the demo's CODEOWNERS
docs/                 everything below this README
scripts/              build, fetch and train the models, run the leak check and the comparison, build Rattle
Makefile              one entry point for all of it
compose.yaml          the demo stack
third_party/rattle/   the Rattle compiler, a submodule
```

A crate's code is in `src/`; a binary's is at the top of its folder. Where a crate is proved, its specs are in `specs/` and its proofs in `proofs/`.

## What an adapter does

An adapter turns its traffic into texts with their context, asks the core what to do with them, writes the redactions back, and forwards the result. The core gives it:

- `Detection::inspect(|policy, detector| ...)`: the policy and detector in use, as one snapshot, so a whole request is read under one policy even while a reload lands. The adapter collects its texts, calls `detector.analyze_from(texts, origins, policy)` for their hits, and redacts each text with `engine::redact`, which is proved to hide every detected byte.
- `findings::add` and `findings::tally`: hits become findings, one per service, field, line of code, entity and detector, with a count, the highest score and the first trace. A finding never holds the value.
- `Service::record_detection(signal, findings, stats)`: the detection metrics, by entity, service and owning team.
- `Service::report(findings, sink)`: a log line per finding, and the findings as OTLP logs to the backend.
- `Service::push_metrics(sink)`: qedact's metrics as OTLP.
- `Service::lifecycle`: whether qedact is draining, and the requests in flight.

A `TelemetrySink` is where the core's own telemetry goes: `fn send(&self, signal: Signal, request: &[u8], metrics: &Metrics)`. The OTLP adapter is one, sending through its queue to the same backend as the data. That is the only place the core knows OTLP: it writes qedact's own findings and metrics in it, whatever the input was.

Every adapter implements `service::Adapter`: `serve(service, sink)` runs until the process ends, `status()` gives its fields for the startup log, and an adapter that queues also says what is unsent when qedact stops. `apps/qedact/adapters.rs` is the only file that names them. [Adding an input](adding-an-input.md) shows how to write one, and how to teach the prompt adapter another API without writing one.

The core decides nothing about delivery. The OTLP adapter queues and retries, as the Collector does ([the OTLP adapter](adapters/otlp.md)). The prompt adapter is inline: it answers the caller directly, with the provider's reply or a refusal, and sends its findings through the `TelemetrySink` it's given. It replaces values with keyed stand-ins rather than type labels, through the same proved `splice::redact`, and so its output is not covered by the non-interference proof, which is about labels.

The prompt adapter's engine knows no API. A `prompt_format::Format` tells it the routes, the few places that aren't scanned, the attachments, how a streamed reply carries text, and the shape of an error. OpenRouter's is `adapters/prompts/formats/openrouter` ([its document](adapters/openrouter.md)).

## What is proved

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

- **`adapters/prompts/request_texts` and `stand_ins`: requests to an AI provider and their replies**, for every format. Every string of a request reaches the scanner unless a listed field exempts it, whatever the lists are; two values never share a stand-in; a reply, whole or streamed, gets exactly the originals back; and none of it can panic. [The adapter's document](adapters/openrouter.md#what-is-proved) has the details.

What the proofs don't cover:
- **The walk over a request** decides which fields are text to scan and which are copied. It is in Rattle's Rust dialect, as is the step in `detect/engine` that turns detections into pieces.
  - Both are tested, by the OTLP golden and hostile-protobuf tests and by the leak checker, not proved.
  - A request the walk can't parse is refused whole, with a 400, and nothing of it is forwarded.
- **What the detectors miss.** The proofs cover what was detected.

Everything else uses Rattle's Rust dialect:
- The compiler proves it memory-safe, with no `unsafe` anywhere.
- Arithmetic that would overflow aborts.
- Its behavior is tested, not proved. Detection is tested against Presidio, transformers and spaCy, and the whole path end to end by the leak checker.
