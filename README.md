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

> **Status: working demo.** Detection is statistical, so it can't promise to catch everything. QEDact is one layer of defense, not the only thing between real PHI and a backend; see [what it doesn't do](docs/security.md#what-it-doesnt-do). Its demo uses synthetic data only. Never point it at real patient data without your own testing and review.

## How well it works

On the held-out test set of [`tools/eval`](tools/eval/README.md), 2,000 labeled synthetic texts with every text read by the models:

| | Leak | False alarms per 1,000 texts |
|---|---:|---:|
| qedact | **1.9%** | 207 |
| qedact, strict mode | **0.3%** | 2,976 |
| Presidio 2.2 with Stanford's and dslim's models | 11.9% | 617 |
| OTel Collector `redaction` processor | 91.2% | 4 |

Names leak 0.5% of the time, names in non-Latin scripts not at all. With every text read by the models, qedact is 3.8× faster than Presidio running BERT models on the same four cores; on realistic telemetry, which repeats, 236× faster. The corpus is our own; see [evaluation](docs/evaluation.md) and [comparison](docs/comparison.md) for the method and caveats.

## Try it

You need Bazel (`bazelisk`) and the Rattle compiler, built once by `scripts/build-rattle.sh`. **That first build takes 4 to 6 hours and 32 GiB of memory**, and nothing here runs without it. There are no prebuilt binaries yet.

**See it work.** One command starts a local page, without Docker:

```sh
make demo          # then open http://127.0.0.1:14880
```

Paste a log line, a note or a prompt, and the page shows what gets redacted, which detector found it and why. The text stays on your machine and is never logged or stored. It works at once with the pattern rules alone, which miss most names and places. `make models` adds two language models, and `make train` tunes one of them for the accuracy above. The page says which are loaded. More in [the playground](docs/playground.md).

**Run the whole pipeline.** This needs Docker too:

```sh
make models        # the models, about 1.5 GB, checked by sha256
make train         # fine-tune the multilingual one on telemetry: half an hour on 4 cores
make image         # build and prove everything, then the image
make up            # Grafana at http://localhost:3000
make leakcheck     # one run through qedact, then a search for its PHI
```

If ports 3000, 4318 or 4317 are taken, set `GRAFANA_PORT`, `QEDACT_PORT` and `QEDACT_GRPC_PORT`. Then open the qedact dashboard in Grafana.

## Layout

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
  example/              a small adapter for plain-text notes, for the tests and the guide
core/                 shared by every adapter
  service/              the running service: mode, health, metrics, findings reports, reloads, draining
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

## Documentation

- [Architecture](docs/architecture.md): core and adapters, what an adapter does, and what is proved.
- [The OTLP adapter](docs/adapters/otlp.md): how a request is read, rewritten and forwarded, and what happens when the upstream is down.
- [The OpenRouter adapter](docs/adapters/openrouter.md): a proxy in front of an AI provider: stand-ins, blocking, streamed replies restored.
- [Adding an input](docs/adding-an-input.md): another AI provider's API in one description, or a whole new adapter.
- [Detection](docs/detection.md): the models, the recognizers, templates and slots, strict mode, and the telemetry model.
- [Adding your own data types](docs/custom-data-types.md): a new kind of identifier in a few lines of the policy, tried with `qedact check`.
- [Configuration](docs/configuration.md): the policy, reloads, who owns a finding, and every setting.
- [Evaluation](docs/evaluation.md) and [comparison](docs/comparison.md): how much it catches, and against what.
- [Operations](docs/operations.md): running it for real, flagging, metrics, Kubernetes, stopping.
- [The playground](docs/playground.md): paste text and see what gets redacted.
- [The demo](docs/demo.md): the generator, the leak checker and the hostile tricks.
- [Security and limits](docs/security.md): what it doesn't do, and the TLS review.
- [Development](docs/development.md): `make check` and `make verify`.
- [Tooling](docs/tooling.md): language servers, `tools/dev/check`, the lint and the crate map.

## License

[Apache 2.0](LICENSE). Use it for anything, including commercially. If you distribute it or something built from it, keep the [NOTICE](NOTICE) file, which credits David Bowman and the projects QEDact builds on.
