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
apps/qedact/          the service binary: settings, startup, the adapters it runs, and `qedact check`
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
  patterns/             Presidio's recognizers, ported, and qedact's own
  ner/                  BERT inference for the models
  regex/                regular expressions, parsed and compiled for the matcher
  matcher/              the proved matching of a compiled expression
  checksums/            the proved check digits and assigned ranges
  strict/               the proved search for what strict mode hides
  hits/                 detections, merged and redacted: proved from the hits to the bytes
  splice/               the proved replacing of ranges that hits/ rests on
  json_lines/           the texts a detector command reads, one JSON string a line
libs/                 protocols and formats
  otlp/                 OTLP: OTLP/JSON, builders, and in otlp/walk the proved walk over a request
  protobuf/             the proved protobuf wire format
  http/                 HTTP/1.1 server and client, plain or TLS
  http2/ grpc/          HTTP/2 (h2c or TLS) and unary gRPC, for OTLP/gRPC
  tls/                  TLS 1.3 client and server, X.509; tls/frame is its proved framing
  crypto/               SHA-2, HMAC/HKDF, AES-GCM, ChaCha20-Poly1305, X25519, Ed25519, P-256/384, RSA
    timing/               the timing test of its secret-dependent code
  gzip/ json/ toml/ hex/ base64/
  scratch/              where a test may write files
  settings/             environment settings, shared by the service and the tools
tools/                everything that tests, measures or trains it
  generator/            sends a clinic's telemetry with synthetic PHI
  leakcheck/            searches the backend for anything that leaked
  clickhousecheck/      sends rows through the ClickHouse adapter and searches the table for what leaked
  leaks/                finding planted values in what arrived, for the leak checks
  promptcheck/          sends chat requests through the prompt adapter and searches mock-llm for what leaked
  crashcheck/           sends records while its script kills qedact, and checks that the disk queue lost none
  promptload/           the latency the prompt adapter adds
  mock-llm/             a pretend AI provider that echoes what it is sent
  synth/                the synthetic patients the demo and the leak checks share, and OTLP value builders
  eval/                 labeled texts and a scorer: leak rate, false alarms
  loadtest/             realistic traffic, against the engine or a running qedact
  compare/              Presidio, Philter, scrubadub, GLiNER and the Collector on the same corpus
  train/                fine-tuning the models: backpropagation, AdamW, checkpoints
  trainset/             synthetic labeled telemetry to fine-tune on, disjoint from eval's
  random/               the seeded SplitMix64 every tool draws from
  cli/                  flag parsing, settings and failure for the tools
  dev/                  the lint, the crate map and `tools/dev/check`
  claude/               language servers for Claude Code
deploy/               how it ships
  Dockerfile            the image, FROM scratch
  helm/                 the Helm chart, as a gateway or a sidecar
  grafana/              the dashboard, and the alert routed by owning team
  demo/                 the demo's CODEOWNERS
  model/                the published model's license, description and checksums
docs/                 what the README links to
licenses/             the licenses of the work qedact's binaries contain
scripts/              what the Makefile runs: images, models, evals, leak checks, the comparison, the compiler
Makefile              one entry point for all of it; `make help` lists it
compose.yaml          the demo stack
third_party/rattle/   the Rattle compiler, a submodule
```

A crate's code is in `src/`, and its commands in `cli/` where it has both. Only `apps/qedact` keeps its files at the top of its folder. Where a crate is proved, its specs are in `specs/` and its proofs in `proofs/`.

## What an adapter does

An adapter turns its traffic into texts with their context, asks the core what to do with them, writes the redactions back, and forwards the result. The core gives it:

- `Detection::inspect(|policy, detector| ...)`: the policy and detector in use, as one snapshot, so a whole request is read under one policy even while a reload lands. The adapter collects its texts, calls `detector.analyze_from(texts, origins, policy)` for their hits, and redacts each text with `engine::redact`, which is proved to hide every detected byte.
- `findings::add` and `findings::tally`: hits become findings, one per service, field, line of code, entity and detector, with a count, the highest score and the first trace. A finding never holds the value.
- `Service::record_detection(signal, findings, stats)`: the detection metrics, by entity, service and owning team.
- `Service::report(findings, sink)`: a log line per finding, and the findings as OTLP logs to the backend.
- `Service::push_metrics(sink)`: qedact's metrics as OTLP.
- `Service::lifecycle`: whether qedact is draining, and the requests in flight.

A `TelemetrySink` is where the core's own telemetry goes: `fn send(&self, signal: Signal, request: &[u8], metrics: &Metrics)`. The OTLP adapter is one, sending through its queue to the same backend as the data. Without `QEDACT_UPSTREAM` the sink is `NoTelemetrySink`, and findings stay in the log and `/metrics`. That is the only place the core knows OTLP: it writes qedact's own findings and metrics in it, whatever the input was.

Every adapter implements `service::Adapter`: `serve(service, sink)` runs until the process ends, `status()` gives its fields for the startup log, and an adapter that queues also says what is unsent when qedact stops. `apps/qedact/adapters.rs` is the only file that turns them on. [Adding an input](adding-an-input.md) shows how to write one, and how to teach the prompt adapter another API without writing one.

The core decides nothing about delivery. The OTLP adapter queues and retries, as the Collector does ([the OTLP adapter](adapters/otlp.md)). The prompt adapter is inline: it answers the caller directly, with the provider's reply or a refusal, and sends its findings through the `TelemetrySink` it's given. It replaces values with keyed stand-ins rather than type labels, through the same proved `splice::redact`, and so its output is not covered by the non-interference proof, which is about labels.

The prompt adapter's engine knows no API. A `prompt_format::Format` tells it the routes, the few places that aren't scanned, the attachments, how a streamed reply carries text, and the shape of an error. OpenRouter's is `adapters/prompts/formats/openrouter` ([its document](adapters/openrouter.md)).

## What is proved

Rattle checks proofs as part of the build, so a build that succeeds has proved what follows. Planting a bug in the code or in its spec makes the build fail.

**What was detected never reaches the output**
- `detect/hits` and `detect/splice`: whatever hits come in, every one lies inside a merged span, however they overlap. What lies between the spans is copied and each span is replaced by its label. If the spans don't fit the text, the whole text is replaced instead.
- **Non-interference:** the output is the same for every text of the same length that agrees with this one outside the detections. No byte inside a detection can change what leaves, so no detected value can be read back from it.
- `detect/strict`: in strict mode every byte of a text is in a separator, in a token that the written rules call safe, or in a span that is redacted.

**Every text reaches the scanner**
- `libs/otlp/walk`, for telemetry: every text field in OTLP's schema is asked about once, at any depth, what the answer says is what's written, and every other known field is copied. A request it can't parse is refused whole.
- `adapters/prompts/request_texts`, for prompts and JSON: every string is scanned unless a listed field or word exempts it, whatever the lists are.

**Prompts get their originals back**
- `adapters/prompts/stand_ins`: two values never share a stand-in, and a reply, whole or streamed, gets exactly the originals back. [The adapter's document](adapters/openrouter.md#what-is-proved) has the details.

**Detection does what its rules say**
- `detect/matcher`: every match reported is a match of the compiled expression, and none is reported only when there is none, for expressions without lookarounds of several characters.
- `detect/checksums`: Luhn, DEA, IBAN, bech32, base58, SSN, MAC and UUID checks equal their written rules.

**Protocols and formats**
- `libs/protobuf`: varints and fields read back as written, and every offset read lies inside its input. Every message qedact writes is a sequence of whole fields at every level of nesting: the type that holds its bytes can't be built any other way.
- `libs/tls/frame`: the readers for records, handshake messages, length-prefixed vectors and DER elements give exactly their spec, and each part they find lies inside its parent. All of TLS's parsing goes through them.
- `libs/crypto`: SHA-256 equals FIPS 180-4, HMAC-SHA256 equals RFC 2104, and the constant-time comparison is right.
- `libs/json`: a string written out reads back. `libs/hex` and `libs/base64` equal their specs, and decoding an encoding gives the bytes back. `libs/http2`: HPACK's integers equal their spec.
- `adapters/otlp`, the disk queue's records: a file is read back only if it is exactly a record that was written, with its signal, length and SHA-256, and every written record reads back as its payload.
- `libs/gzip` wraps Rattle's verified zlib in the header, CRC and size checks.

**Input can't crash it.** A panic ends the whole process, so the crates that read untrusted bytes are proved never to panic: `libs/http`, `http2`, `grpc`, `gzip`, `json`, `toml`, the ciphers, curves and signatures of `libs/crypto`, and the proved crates above.

### What isn't

- **What the detectors miss.** The proofs cover what was detected, which is why the leak rates are [measured](evaluation.md).
- **The code between the proved parts**, such as turning a model's output into hits, compiling an expression, reading JSON inside a text, and delivery. It uses Rattle's Rust dialect:
  - The compiler proves it memory-safe, with no `unsafe` anywhere.
  - Arithmetic that would overflow aborts.
  - Its behavior is tested. Detection is tested against Presidio, transformers and spaCy, and the whole path end to end by the leak checks.
- **That an exempt field holds no PHI.** The proofs take the lists of exempt fields as given.
